use crate::model::{Board, Card, CardPatch, Error, Result};
use crate::store::Store;
use jiff::civil::Date;
use serde_json::{Map, Value, json};
use std::io::{BufRead, Write};

const DEFAULT_PROTOCOL_VERSION: &str = "2025-06-18";

const TOOL_NAMES: [&str; 14] = [
    "get_board",
    "search_cards",
    "create_card",
    "update_card",
    "move_card",
    "archive_card",
    "restore_card",
    "delete_card",
    "delete_archived_card",
    "clear_archive",
    "create_column",
    "rename_column",
    "reorder_column",
    "delete_column",
];

/// A small MCP server (JSON-RPC 2.0 over stdio) that edits the shared board file directly.
/// It works whether or not the GUI app is running.
pub struct McpServer {
    store: Store,
}

impl McpServer {
    pub fn new(store: Store) -> Self {
        Self { store }
    }

    pub fn run_stdio(&self) -> std::io::Result<()> {
        let stdin = std::io::stdin();
        let stdout = std::io::stdout();
        let mut out = stdout.lock();
        for line in stdin.lock().lines() {
            let line = line?;
            if let Some(response) = self.handle_line(&line) {
                out.write_all(response.as_bytes())?;
                out.write_all(b"\n")?;
                out.flush()?;
            }
        }
        Ok(())
    }

    pub fn handle_line(&self, line: &str) -> Option<String> {
        let line = line.trim();
        if line.is_empty() {
            return None;
        }
        let message: Value = match serde_json::from_str(line) {
            Ok(message) => message,
            Err(e) => {
                return Some(
                    rpc_error(Value::Null, -32700, format!("Parse error: {e}")).to_string(),
                );
            }
        };
        self.handle_message(message)
            .map(|response| response.to_string())
    }

    pub fn handle_message(&self, message: Value) -> Option<Value> {
        let Some(object) = message.as_object() else {
            return Some(rpc_error(Value::Null, -32600, "Invalid Request"));
        };
        let id = object.get("id").cloned();
        let Some(method) = object.get("method").and_then(Value::as_str) else {
            return Some(rpc_error(
                id.unwrap_or(Value::Null),
                -32600,
                "Invalid Request: missing method",
            ));
        };
        if object.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
            return id.map(|id| rpc_error(id, -32600, "Invalid Request: jsonrpc must be \"2.0\""));
        }
        // Notifications (no id) never get a response. We only need initialize/list/call,
        // so ignoring notifications such as notifications/initialized is enough.
        let id = id?;
        let params = object.get("params").cloned().unwrap_or(Value::Null);
        let outcome = match method {
            "initialize" => Ok(self.initialize_result(&params)),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({"tools": tools()})),
            "tools/call" => self.call_tool(&params),
            other => Err((-32601, format!("Method not found: {other}"))),
        };
        Some(match outcome {
            Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
            Err((code, message)) => rpc_error(id, code, message),
        })
    }

    fn initialize_result(&self, params: &Value) -> Value {
        let version = params
            .get("protocolVersion")
            .and_then(Value::as_str)
            .unwrap_or(DEFAULT_PROTOCOL_VERSION);
        json!({
            "protocolVersion": version,
            "capabilities": {"tools": {"listChanged": false}},
            "serverInfo": {"name": "kanban", "version": env!("CARGO_PKG_VERSION")},
            "instructions": format!(
                "Manage the local Kanban board stored at {}. Changes are written straight to the board file and show up in the Kanban app when it is open; the app does not need to be running. Call get_board first to learn column and card ids. archive_card is reversible with restore_card; delete_card, delete_archived_card and clear_archive are permanent.",
                self.store.path().display()
            )
        })
    }

    fn call_tool(&self, params: &Value) -> std::result::Result<Value, (i64, String)> {
        let params = params
            .as_object()
            .ok_or_else(|| (-32602, "params must be an object".to_string()))?;
        let name = params
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| (-32602, "tools/call requires a string 'name'".to_string()))?;
        if !TOOL_NAMES.contains(&name) {
            return Err((-32602, format!("Unknown tool: {name}")));
        }
        let args = match params.get("arguments") {
            None | Some(Value::Null) => Map::new(),
            Some(Value::Object(map)) => map.clone(),
            Some(_) => {
                return Err((
                    -32602,
                    "tools/call 'arguments' must be an object".to_string(),
                ));
            }
        };
        Ok(match self.run_tool(name, &args) {
            Ok(value) => {
                let text =
                    serde_json::to_string_pretty(&value).unwrap_or_else(|_| value.to_string());
                json!({"content": [{"type": "text", "text": text}], "isError": false})
            }
            Err(e) => {
                json!({"content": [{"type": "text", "text": e.to_string()}], "isError": true})
            }
        })
    }

    fn run_tool(&self, name: &str, args: &Map<String, Value>) -> Result<Value> {
        match name {
            "get_board" => self.tool_get_board(),
            "search_cards" => self.tool_search_cards(args),
            "create_card" => self.tool_create_card(args),
            "update_card" => self.tool_update_card(args),
            "move_card" => self.tool_move_card(args),
            "archive_card" => self.tool_archive_card(args),
            "restore_card" => self.tool_restore_card(args),
            "delete_card" => self.tool_delete_card(args),
            "delete_archived_card" => self.tool_delete_archived_card(args),
            "clear_archive" => self.tool_clear_archive(),
            "create_column" => self.tool_create_column(args),
            "rename_column" => self.tool_rename_column(args),
            "reorder_column" => self.tool_reorder_column(args),
            "delete_column" => self.tool_delete_column(args),
            _ => Err(Error::Invalid(format!("unknown tool: {name}"))),
        }
    }

    fn tool_get_board(&self) -> Result<Value> {
        self.store.read(board_value)
    }

    fn tool_search_cards(&self, args: &Map<String, Value>) -> Result<Value> {
        let query = optional_str(args, "query")?.unwrap_or("");
        let column_id = optional_u64(args, "column_id")?;
        let include_archived = optional_bool(args, "include_archived")?.unwrap_or(false);
        self.store.read(|board| {
            let column_title = match column_id {
                Some(id) => Some(
                    board
                        .columns
                        .iter()
                        .find(|c| c.id == id)
                        .map(|c| c.title.clone())
                        .ok_or_else(|| Error::Invalid(format!("column {id} not found")))?,
                ),
                None => None,
            };
            let mut matches = Vec::new();
            for column in &board.columns {
                if column_id.is_some_and(|id| id != column.id) {
                    continue;
                }
                for card in &column.cards {
                    if card.matches_text(query) {
                        matches.push(json!({
                            "archived": false,
                            "column_id": column.id,
                            "column_title": column.title,
                            "card": card_value(card)?,
                        }));
                    }
                }
            }
            if include_archived {
                for archived in &board.archive {
                    if !archived.card.matches_text(query) {
                        continue;
                    }
                    if let Some(title) = &column_title
                        && *title != archived.column
                    {
                        continue;
                    }
                    matches.push(json!({
                        "archived": true,
                        "column_id": null,
                        "column_title": archived.column,
                        "archived_at": serde_json::to_value(archived.archived_at)?,
                        "card": card_value(&archived.card)?,
                    }));
                }
            }
            Ok(json!({"matches": matches}))
        })
    }

    fn tool_create_card(&self, args: &Map<String, Value>) -> Result<Value> {
        let column_id = require_u64(args, "column_id")?;
        let title = require_str(args, "title")?;
        let description = optional_str(args, "description")?.unwrap_or("");
        let due = match args.get("due") {
            None => None,
            Some(v) => parse_due(v)?,
        };
        let color = match args.get("color") {
            None | Some(Value::Null) => None,
            Some(v) => Some(parse_color(v)?),
        };
        let tags = match args.get("tags") {
            None | Some(Value::Null) => Vec::new(),
            Some(v) => parse_string_array(v, "tags")?,
        };
        let card = self
            .store
            .update(|board| board.add_card(column_id, title, description, due, color, tags))?;
        Ok(json!({"card": card_value(&card)?, "column_id": column_id}))
    }

    fn tool_update_card(&self, args: &Map<String, Value>) -> Result<Value> {
        let card_id = require_u64(args, "card_id")?;
        let mut patch = CardPatch::default();
        if let Some(v) = args.get("title") {
            let title = v
                .as_str()
                .ok_or_else(|| Error::Invalid("argument 'title' must be a string".into()))?;
            patch.title = Some(title.to_string());
        }
        if let Some(v) = args.get("description") {
            let description = v
                .as_str()
                .ok_or_else(|| Error::Invalid("argument 'description' must be a string".into()))?;
            patch.description = Some(description.to_string());
        }
        if let Some(v) = args.get("due") {
            patch.due = Some(parse_due(v)?);
        }
        if let Some(v) = args.get("color") {
            patch.color = Some(if v.is_null() {
                None
            } else {
                Some(parse_color(v)?)
            });
        }
        if let Some(v) = args.get("tags") {
            patch.tags = Some(parse_string_array(v, "tags")?);
        }
        let (card, column_id) = self.store.update(|board| {
            let card = board.update_card(card_id, patch)?;
            let (ci, _) = board
                .find(card_id)
                .ok_or_else(|| Error::Invalid(format!("card {card_id} not found")))?;
            Ok((card, board.columns[ci].id))
        })?;
        Ok(json!({"card": card_value(&card)?, "column_id": column_id}))
    }

    fn tool_move_card(&self, args: &Map<String, Value>) -> Result<Value> {
        let card_id = require_u64(args, "card_id")?;
        let to_column_id = require_u64(args, "to_column_id")?;
        let before_card_id = optional_u64(args, "before_card_id")?;
        let (card, position) = self.store.update(|board| {
            let card = board.move_card(card_id, to_column_id, before_card_id)?;
            let (_, position) = board
                .find(card_id)
                .ok_or_else(|| Error::Invalid(format!("card {card_id} not found")))?;
            Ok((card, position))
        })?;
        Ok(json!({"card": card_value(&card)?, "column_id": to_column_id, "position": position}))
    }

    fn tool_archive_card(&self, args: &Map<String, Value>) -> Result<Value> {
        let card_id = require_u64(args, "card_id")?;
        self.store.update(|board| {
            if board.archive_card(card_id) {
                Ok(())
            } else {
                Err(Error::Invalid(format!("card {card_id} not found")))
            }
        })?;
        Ok(json!({"archived": true, "card_id": card_id}))
    }

    fn tool_restore_card(&self, args: &Map<String, Value>) -> Result<Value> {
        let card_id = require_u64(args, "card_id")?;
        let column_id = optional_u64(args, "column_id")?;
        let (card, column_id) = self
            .store
            .update(|board| board.restore_archived(card_id, column_id))?;
        Ok(json!({"card": card_value(&card)?, "column_id": column_id}))
    }

    fn tool_delete_card(&self, args: &Map<String, Value>) -> Result<Value> {
        let card_id = require_u64(args, "card_id")?;
        let card = self.store.update(|board| board.delete_card(card_id))?;
        Ok(json!({"deleted": true, "card": card_value(&card)?}))
    }

    fn tool_delete_archived_card(&self, args: &Map<String, Value>) -> Result<Value> {
        let card_id = require_u64(args, "card_id")?;
        let card = self.store.update(|board| board.delete_archived(card_id))?;
        Ok(json!({"deleted": true, "card": card_value(&card)?}))
    }

    fn tool_clear_archive(&self) -> Result<Value> {
        let cleared = self.store.update(|board| Ok(board.clear_archive()))?;
        Ok(json!({"cleared": cleared}))
    }

    fn tool_create_column(&self, args: &Map<String, Value>) -> Result<Value> {
        let title = require_str(args, "title")?;
        let id = self.store.update(|board| board.create_column(title))?;
        Ok(json!({"id": id, "title": title.trim()}))
    }

    fn tool_rename_column(&self, args: &Map<String, Value>) -> Result<Value> {
        let column_id = require_u64(args, "column_id")?;
        let title = require_str(args, "title")?;
        self.store
            .update(|board| board.rename_column(column_id, title))?;
        Ok(json!({"renamed": true, "column_id": column_id, "title": title.trim()}))
    }

    fn tool_reorder_column(&self, args: &Map<String, Value>) -> Result<Value> {
        let column_id = require_u64(args, "column_id")?;
        let new_index = usize::try_from(require_u64(args, "new_index")?)
            .map_err(|_| Error::Invalid("argument 'new_index' is too large".into()))?;
        let order = self.store.update(|board| {
            board.reorder_column(column_id, new_index)?;
            Ok(board
                .columns
                .iter()
                .map(|c| json!({"id": c.id, "title": c.title}))
                .collect::<Vec<_>>())
        })?;
        Ok(json!({"order": order}))
    }

    fn tool_delete_column(&self, args: &Map<String, Value>) -> Result<Value> {
        let column_id = require_u64(args, "column_id")?;
        let archived_cards = self.store.update(|board| board.delete_column(column_id))?;
        Ok(json!({"deleted": true, "column_id": column_id, "archived_cards": archived_cards}))
    }
}

fn rpc_error(id: Value, code: i64, message: impl Into<String>) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {"code": code, "message": message.into()}
    })
}

fn card_value(card: &Card) -> Result<Value> {
    Ok(serde_json::to_value(card)?)
}

fn board_value(board: &Board) -> Result<Value> {
    let mut columns = Vec::with_capacity(board.columns.len());
    for column in &board.columns {
        let cards = column
            .cards
            .iter()
            .map(card_value)
            .collect::<Result<Vec<_>>>()?;
        columns.push(json!({
            "id": column.id,
            "title": column.title,
            "sort": column.sort,
            "color": column.color,
            "cards": cards,
        }));
    }
    Ok(json!({
        "columns": columns,
        "archive": serde_json::to_value(&board.archive)?,
    }))
}

fn require_u64(args: &Map<String, Value>, key: &str) -> Result<u64> {
    match args.get(key) {
        None => Err(Error::Invalid(format!("missing required argument '{key}'"))),
        Some(Value::Number(n)) => n.as_u64().ok_or_else(|| {
            Error::Invalid(format!("argument '{key}' must be a non-negative integer"))
        }),
        Some(_) => Err(Error::Invalid(format!(
            "argument '{key}' must be a non-negative integer"
        ))),
    }
}

fn optional_u64(args: &Map<String, Value>, key: &str) -> Result<Option<u64>> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(n)) => n.as_u64().map(Some).ok_or_else(|| {
            Error::Invalid(format!("argument '{key}' must be a non-negative integer"))
        }),
        Some(_) => Err(Error::Invalid(format!(
            "argument '{key}' must be a non-negative integer"
        ))),
    }
}

fn require_str<'a>(args: &'a Map<String, Value>, key: &str) -> Result<&'a str> {
    match args.get(key) {
        None => Err(Error::Invalid(format!("missing required argument '{key}'"))),
        Some(Value::String(s)) => Ok(s),
        Some(_) => Err(Error::Invalid(format!("argument '{key}' must be a string"))),
    }
}

fn optional_str<'a>(args: &'a Map<String, Value>, key: &str) -> Result<Option<&'a str>> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s)),
        Some(_) => Err(Error::Invalid(format!("argument '{key}' must be a string"))),
    }
}

fn optional_bool(args: &Map<String, Value>, key: &str) -> Result<Option<bool>> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(_) => Err(Error::Invalid(format!(
            "argument '{key}' must be a boolean"
        ))),
    }
}

fn parse_due(value: &Value) -> Result<Option<Date>> {
    if value.is_null() {
        return Ok(None);
    }
    let s = value.as_str().ok_or_else(|| {
        Error::Invalid("argument 'due' must be a YYYY-MM-DD string or null".into())
    })?;
    let date = s
        .parse::<Date>()
        .map_err(|e| Error::Invalid(format!("invalid due date {s:?}: {e}")))?;
    Ok(Some(date))
}

fn parse_color(value: &Value) -> Result<[u8; 3]> {
    let Some(parts) = value.as_array().filter(|parts| parts.len() == 3) else {
        return Err(Error::Invalid(
            "argument 'color' must be an array of three integers from 0 to 255".into(),
        ));
    };
    let mut rgb = [0u8; 3];
    for (i, part) in parts.iter().enumerate() {
        let n = part.as_u64().filter(|n| *n <= 255).ok_or_else(|| {
            Error::Invalid(
                "argument 'color' must be an array of three integers from 0 to 255".into(),
            )
        })?;
        rgb[i] = n as u8;
    }
    Ok(rgb)
}

fn parse_string_array(value: &Value, key: &str) -> Result<Vec<String>> {
    let Some(items) = value.as_array() else {
        return Err(Error::Invalid(format!(
            "argument '{key}' must be an array of strings"
        )));
    };
    items
        .iter()
        .enumerate()
        .map(|(i, item)| {
            item.as_str()
                .map(str::to_string)
                .ok_or_else(|| Error::Invalid(format!("argument '{key}[{i}]' must be a string")))
        })
        .collect()
}

fn nullable(schema: Value) -> Value {
    json!({"anyOf": [schema, {"type": "null"}]})
}

fn color_schema(nullable_color: bool) -> Value {
    let schema = json!({
        "type": "array",
        "items": {"type": "integer", "minimum": 0, "maximum": 255},
        "minItems": 3,
        "maxItems": 3,
        "description": "RGB triple, for example [62, 99, 221]."
    });
    if nullable_color {
        nullable(schema)
    } else {
        schema
    }
}

fn tool_def(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": {
            "type": "object",
            "properties": properties,
            "required": required,
            "additionalProperties": false,
        }
    })
}

fn tools() -> Vec<Value> {
    vec![
        tool_def(
            "get_board",
            "Read the whole Kanban board: columns in order with their cards, plus the archive.",
            json!({}),
            &[],
        ),
        tool_def(
            "search_cards",
            "Find cards by case-insensitive text in title, description or tags. With no query, lists all matching cards.",
            json!({
                "query": {"type": "string", "description": "Text to look for. Empty or omitted matches every card."},
                "column_id": {"type": "integer", "description": "Only search this column."},
                "include_archived": {"type": "boolean", "description": "Also search archived cards (default false)."}
            }),
            &[],
        ),
        tool_def(
            "create_card",
            "Add a new card at the end of a column.",
            json!({
                "column_id": {"type": "integer", "description": "Target column id."},
                "title": {"type": "string", "description": "Card title."},
                "description": {"type": "string", "description": "Optional description."},
                "due": nullable(json!({"type": "string", "description": "Due date as YYYY-MM-DD."})),
                "color": color_schema(true),
                "tags": {"type": "array", "items": {"type": "string"}}
            }),
            &["column_id", "title"],
        ),
        tool_def(
            "update_card",
            "Edit one or more fields of an active card. Omitted fields stay unchanged; due: null and color: null clear them, tags: [] clears tags.",
            json!({
                "card_id": {"type": "integer", "description": "Active card id."},
                "title": {"type": "string"},
                "description": {"type": "string"},
                "due": nullable(json!({"type": "string", "description": "Due date as YYYY-MM-DD, or null to clear."})),
                "color": color_schema(true),
                "tags": {"type": "array", "items": {"type": "string"}}
            }),
            &["card_id"],
        ),
        tool_def(
            "move_card",
            "Move a card to another column and optional position. Omit before_card_id to append to the end.",
            json!({
                "card_id": {"type": "integer", "description": "Active card id."},
                "to_column_id": {"type": "integer", "description": "Destination column id."},
                "before_card_id": {"type": "integer", "description": "Insert before this card in the destination column."}
            }),
            &["card_id", "to_column_id"],
        ),
        tool_def(
            "archive_card",
            "Check off / complete a card: move it from its column to the archive. Reversible with restore_card.",
            json!({"card_id": {"type": "integer", "description": "Active card id."}}),
            &["card_id"],
        ),
        tool_def(
            "restore_card",
            "Restore an archived card to a column. Defaults to the column it was archived from, or the first column.",
            json!({
                "card_id": {"type": "integer", "description": "Archived card id."},
                "column_id": {"type": "integer", "description": "Target column id; optional."}
            }),
            &["card_id"],
        ),
        tool_def(
            "delete_card",
            "Permanently delete an active card. Prefer archive_card unless the card must be gone for good.",
            json!({"card_id": {"type": "integer", "description": "Active card id."}}),
            &["card_id"],
        ),
        tool_def(
            "delete_archived_card",
            "Permanently delete one card from the archive.",
            json!({"card_id": {"type": "integer", "description": "Archived card id."}}),
            &["card_id"],
        ),
        tool_def(
            "clear_archive",
            "Permanently delete every card in the archive.",
            json!({}),
            &[],
        ),
        tool_def(
            "create_column",
            "Add a new column at the end of the board.",
            json!({"title": {"type": "string", "description": "Column title."}}),
            &["title"],
        ),
        tool_def(
            "rename_column",
            "Rename a column.",
            json!({
                "column_id": {"type": "integer", "description": "Column id."},
                "title": {"type": "string", "description": "New title."}
            }),
            &["column_id", "title"],
        ),
        tool_def(
            "reorder_column",
            "Move a column to a new zero-based position in the board order.",
            json!({
                "column_id": {"type": "integer", "description": "Column id."},
                "new_index": {"type": "integer", "minimum": 0, "description": "Target zero-based position."}
            }),
            &["column_id", "new_index"],
        ),
        tool_def(
            "delete_column",
            "Delete a column. Its cards are moved to the archive, like the UI does.",
            json!({"column_id": {"type": "integer", "description": "Column id."}}),
            &["column_id"],
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::temp_store;

    fn request(server: &McpServer, method: &str, params: Value) -> Value {
        let response = server
            .handle_message(json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}))
            .expect("request must get a response");
        assert_eq!(response["jsonrpc"], "2.0");
        response
    }

    fn call(server: &McpServer, name: &str, arguments: Value) -> Value {
        let response = request(
            server,
            "tools/call",
            json!({"name": name, "arguments": arguments}),
        );
        assert!(
            response.get("result").is_some(),
            "protocol error: {response}"
        );
        response["result"].clone()
    }

    fn call_json(server: &McpServer, name: &str, arguments: Value) -> Value {
        let result = call(server, name, arguments);
        assert_eq!(result["isError"], false, "tool failed: {result}");
        serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap()
    }

    #[test]
    fn initialize_and_tool_list() {
        let (store, dir) = temp_store("mcp-init");
        let server = McpServer::new(store);

        let init = request(
            &server,
            "initialize",
            json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "test", "version": "1"}}),
        );
        assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
        assert_eq!(
            init["result"]["capabilities"]["tools"]["listChanged"],
            false
        );
        assert_eq!(init["result"]["serverInfo"]["name"], "kanban");

        let list = request(&server, "tools/list", json!({}));
        let names: Vec<&str> = list["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|tool| tool["name"].as_str().unwrap())
            .collect();
        assert_eq!(names.len(), TOOL_NAMES.len());
        for name in TOOL_NAMES {
            assert!(names.contains(&name), "missing tool {name}");
        }

        // Notifications and pings.
        assert!(
            server
                .handle_message(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))
                .is_none()
        );
        assert_eq!(request(&server, "ping", json!({}))["result"], json!({}));

        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn card_tools_roundtrip() {
        let (store, dir) = temp_store("mcp-cards");
        let server = McpServer::new(store.clone());

        let board = call_json(&server, "get_board", json!({}));
        let todo = board["columns"][0]["id"].as_u64().unwrap();
        let doing = board["columns"][1]["id"].as_u64().unwrap();

        let created = call_json(
            &server,
            "create_card",
            json!({"column_id": todo, "title": "  Task  ", "description": "Details", "due": "2026-12-31", "color": [1, 2, 3], "tags": ["work", " work ", "", "urgent"]}),
        );
        let card_id = created["card"]["id"].as_u64().unwrap();
        assert_eq!(created["card"]["title"], "Task");
        assert_eq!(created["card"]["tags"], json!(["work", "urgent"]));

        let updated = call_json(
            &server,
            "update_card",
            json!({"card_id": card_id, "title": "Task 2", "due": null, "color": null, "tags": ["home"]}),
        );
        assert_eq!(updated["card"]["title"], "Task 2");
        assert_eq!(updated["card"]["due"], Value::Null);
        assert_eq!(updated["card"]["color"], Value::Null);
        assert_eq!(updated["card"]["tags"], json!(["home"]));

        let found = call_json(&server, "search_cards", json!({"query": "task 2"}));
        assert_eq!(found["matches"].as_array().unwrap().len(), 1);
        assert_eq!(found["matches"][0]["column_id"], todo);

        let moved = call_json(
            &server,
            "move_card",
            json!({"card_id": card_id, "to_column_id": doing}),
        );
        assert_eq!(moved["column_id"], doing);
        assert_eq!(moved["position"], 0);

        call_json(&server, "archive_card", json!({"card_id": card_id}));
        let archived = call_json(
            &server,
            "search_cards",
            json!({"query": "task", "include_archived": true}),
        );
        assert_eq!(archived["matches"].as_array().unwrap().len(), 1);
        assert_eq!(archived["matches"][0]["archived"], true);

        // The GUI-less tool writes the same file the app reads.
        let board_file = store.load_strict().unwrap();
        assert_eq!(board_file.archive[0].card.title, "Task 2");

        let restored = call_json(
            &server,
            "restore_card",
            json!({"card_id": card_id, "column_id": doing}),
        );
        assert_eq!(restored["column_id"], doing);

        call_json(&server, "archive_card", json!({"card_id": card_id}));
        call_json(&server, "delete_archived_card", json!({"card_id": card_id}));
        call_json(
            &server,
            "create_card",
            json!({"column_id": doing, "title": "Keep"}),
        );
        let missing = call(&server, "archive_card", json!({"card_id": card_id}));
        assert_eq!(missing["isError"], true);
        let cleared = call_json(&server, "clear_archive", json!({}));
        assert_eq!(cleared["cleared"], 0);

        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn column_tools_and_errors() {
        let (store, dir) = temp_store("mcp-columns");
        let server = McpServer::new(store);

        let created = call_json(&server, "create_column", json!({"title": " Review "}));
        let id = created["id"].as_u64().unwrap();
        assert_eq!(created["title"], "Review");
        assert_eq!(
            call_json(
                &server,
                "rename_column",
                json!({"column_id": id, "title": "QA"})
            )["title"],
            "QA"
        );
        let reordered = call_json(
            &server,
            "reorder_column",
            json!({"column_id": id, "new_index": 0}),
        );
        assert_eq!(reordered["order"][0]["id"], id);

        let card = call_json(
            &server,
            "create_card",
            json!({"column_id": id, "title": "Check"}),
        );
        let card_id = card["card"]["id"].as_u64().unwrap();
        let deleted = call_json(&server, "delete_column", json!({"column_id": id}));
        assert_eq!(deleted["archived_cards"], 1);

        // Tool-level errors are isError results, protocol errors have an error object.
        let bad_args = call(
            &server,
            "create_card",
            json!({"column_id": 9999, "title": "Nope"}),
        );
        assert_eq!(bad_args["isError"], true);
        assert!(
            bad_args["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("not found")
        );
        let empty_title = call(&server, "create_column", json!({"title": "  "}));
        assert_eq!(empty_title["isError"], true);

        let unknown = request(
            &server,
            "tools/call",
            json!({"name": "nope", "arguments": {}}),
        );
        assert_eq!(unknown["error"]["code"], -32602);
        let unknown_method = request(&server, "foo/bar", json!({}));
        assert_eq!(unknown_method["error"]["code"], -32601);
        let parse_error: Value =
            serde_json::from_str(&server.handle_line("{broken").unwrap()).unwrap();
        assert_eq!(parse_error["error"]["code"], -32700);

        // Deleting the column archived its card.
        assert_eq!(
            server.store.load_strict().unwrap().archive[0].card.id,
            card_id
        );

        let _ = std::fs::remove_dir_all(dir);
    }
}
