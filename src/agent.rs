//! Headless board operations for the OpenCode agent plugin.
//!
//! The plugin calls `kanban agent <operation> --path <session-directory>` and
//! sends a JSON request body on stdin for mutations. Every response is JSON on
//! stdout. Project resolution, locking and atomic writes stay in this binary so
//! the app and the agent share one board implementation.

use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::Command;

use jiff::civil::Date;
use serde::{Deserialize, Deserializer, Serialize, de::DeserializeOwned};

use crate::model::{Board, Card, CardPatch, Column, Error, Result};
use crate::settings::{self, Settings};
use crate::store::Store;
use crate::workspace;

const USAGE: &str = "\
Usage: kanban agent <operation> [--path <session-directory>]

Operations:
  ping            Check that this binary supports agent operations
  resolve         Resolve the session directory to a workspace project
  read            Read the active project board as JSON
  card-add        Add a card (JSON body on stdin)
  card-update     Update a card (JSON body on stdin)
  card-move       Move a card between columns (JSON body on stdin)
  column-add      Add a column (JSON body on stdin)
  column-update   Rename or recolor a column (JSON body on stdin)
  column-delete   Delete a column and archive its cards (JSON body on stdin)
  card-archive    Archive one card (JSON body on stdin)
  card-delete     Permanently delete one card (JSON body on stdin)
";

#[derive(Clone, Debug, Serialize)]
pub struct ProjectInfo {
    pub name: String,
    pub dir: String,
    pub board_path: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct WorktreeInfo {
    pub path: String,
    pub branch: Option<String>,
    pub tag: String,
}

#[derive(Clone, Debug)]
pub struct ProjectContext {
    pub project: ProjectInfo,
    pub worktree: Option<WorktreeInfo>,
    pub board_path: PathBuf,
    pub board_exists: bool,
}

#[derive(Debug, Serialize)]
struct Response<T: Serialize> {
    project: ProjectInfo,
    worktree: Option<WorktreeInfo>,
    #[serde(flatten)]
    result: T,
}

#[derive(Debug, Serialize)]
struct ResolveResult {
    board_exists: bool,
}

#[derive(Debug, Serialize)]
struct ReadResult {
    board_exists: bool,
    columns: Vec<Column>,
    archive_count: usize,
}

#[derive(Debug, Serialize)]
struct AddCardResult {
    card: Card,
    column_id: u64,
    column_title: String,
}

#[derive(Debug, Serialize)]
struct UpdateCardResult {
    card: Card,
}

#[derive(Debug, Serialize)]
struct MoveCardResult {
    card: Card,
    column_id: u64,
    column_title: String,
}

#[derive(Debug, Serialize)]
struct AddColumnResult {
    column: Column,
}

#[derive(Debug, Serialize)]
struct UpdateColumnResult {
    column: Column,
}

#[derive(Debug, Serialize)]
struct DeleteColumnResult {
    column_id: u64,
    title: String,
    archived_cards: usize,
}

#[derive(Debug, Serialize)]
struct ArchiveCardResult {
    card: Card,
    column: String,
}

#[derive(Debug, Serialize)]
struct DeleteCardResult {
    card: Card,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
enum ColumnRef {
    Id(u64),
    Name(String),
}

#[derive(Debug, Deserialize)]
struct AddCardRequest {
    column: ColumnRef,
    title: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    due: Option<Date>,
    #[serde(default)]
    color: Option<[u8; 3]>,
    #[serde(default)]
    tags: Vec<String>,
}

fn double_option<'de, D, T>(deserializer: D) -> std::result::Result<Option<Option<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

#[derive(Debug, Deserialize)]
struct UpdateCardRequest {
    card_id: u64,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default, deserialize_with = "double_option")]
    due: Option<Option<Date>>,
    #[serde(default, deserialize_with = "double_option")]
    color: Option<Option<[u8; 3]>>,
    #[serde(default)]
    tags: Option<Vec<String>>,
}

#[derive(Debug, Deserialize)]
struct MoveCardRequest {
    card_id: u64,
    column: ColumnRef,
    #[serde(default)]
    before_card_id: Option<u64>,
}

#[derive(Debug, Deserialize)]
struct AddColumnRequest {
    title: String,
}

#[derive(Debug, Deserialize)]
struct UpdateColumnRequest {
    column_id: u64,
    #[serde(default)]
    title: Option<String>,
    #[serde(default, deserialize_with = "double_option")]
    color: Option<Option<[u8; 3]>>,
}

#[derive(Debug, Deserialize)]
struct ColumnIdRequest {
    column_id: u64,
}

#[derive(Debug, Deserialize)]
struct CardIdRequest {
    card_id: u64,
}

/// Run the `agent` subcommand. Returns the process exit code.
pub fn main(args: &[String]) -> i32 {
    match dispatch(args) {
        Ok(()) => 0,
        Err(message) => {
            eprintln!("error: {message}");
            1
        }
    }
}

fn dispatch(args: &[String]) -> std::result::Result<(), String> {
    let mut operation: Option<String> = None;
    let mut path: Option<PathBuf> = None;
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        if arg == "--help" || arg == "-h" {
            print!("{USAGE}");
            return Ok(());
        }
        if arg == "--path" {
            let value = args
                .get(index + 1)
                .ok_or_else(|| "--path needs a directory".to_string())?;
            path = Some(PathBuf::from(value));
            index += 2;
            continue;
        }
        if let Some(value) = arg.strip_prefix("--path=") {
            path = Some(PathBuf::from(value));
            index += 1;
            continue;
        }
        if arg.starts_with('-') {
            return Err(format!("unknown option {arg}"));
        }
        if operation.is_some() {
            return Err(format!("unexpected argument {arg}"));
        }
        operation = Some(arg.clone());
        index += 1;
    }

    let operation = operation.ok_or_else(|| format!("missing operation\n\n{USAGE}"))?;
    if operation == "ping" {
        let value = serde_json::json!({
            "ok": true,
            "agent": "kanban",
            "version": env!("CARGO_PKG_VERSION"),
        });
        print_json(&value).map_err(|e| e.to_string())?;
        return Ok(());
    }
    if operation == "help" {
        print!("{USAGE}");
        return Ok(());
    }

    let directory =
        path.unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    let context = resolve_project(&directory).map_err(|e| e.to_string())?;
    let output = match operation.as_str() {
        "resolve" => to_value(Response {
            project: context.project.clone(),
            worktree: context.worktree.clone(),
            result: ResolveResult {
                board_exists: context.board_exists,
            },
        }),
        "read" => {
            let result = read_board(&context).map_err(|e| e.to_string())?;
            to_value(Response {
                project: context.project.clone(),
                worktree: context.worktree.clone(),
                result,
            })
        }
        "card-add" => {
            let request: AddCardRequest = read_request()?;
            let result = add_card(&context, request).map_err(|e| e.to_string())?;
            to_value(Response {
                project: context.project.clone(),
                worktree: context.worktree.clone(),
                result,
            })
        }
        "card-update" => {
            let request: UpdateCardRequest = read_request()?;
            let result = update_card(&context, request).map_err(|e| e.to_string())?;
            to_value(Response {
                project: context.project.clone(),
                worktree: context.worktree.clone(),
                result,
            })
        }
        "card-move" => {
            let request: MoveCardRequest = read_request()?;
            let result = move_card(&context, request).map_err(|e| e.to_string())?;
            to_value(Response {
                project: context.project.clone(),
                worktree: context.worktree.clone(),
                result,
            })
        }
        "column-add" => {
            let request: AddColumnRequest = read_request()?;
            let result = add_column(&context, request).map_err(|e| e.to_string())?;
            to_value(Response {
                project: context.project.clone(),
                worktree: context.worktree.clone(),
                result,
            })
        }
        "column-update" => {
            let request: UpdateColumnRequest = read_request()?;
            let result = update_column(&context, request).map_err(|e| e.to_string())?;
            to_value(Response {
                project: context.project.clone(),
                worktree: context.worktree.clone(),
                result,
            })
        }
        "column-delete" => {
            let request: ColumnIdRequest = read_request()?;
            let result = delete_column(&context, request).map_err(|e| e.to_string())?;
            to_value(Response {
                project: context.project.clone(),
                worktree: context.worktree.clone(),
                result,
            })
        }
        "card-archive" => {
            let request: CardIdRequest = read_request()?;
            let result = archive_card(&context, request).map_err(|e| e.to_string())?;
            to_value(Response {
                project: context.project.clone(),
                worktree: context.worktree.clone(),
                result,
            })
        }
        "card-delete" => {
            let request: CardIdRequest = read_request()?;
            let result = delete_card(&context, request).map_err(|e| e.to_string())?;
            to_value(Response {
                project: context.project.clone(),
                worktree: context.worktree.clone(),
                result,
            })
        }
        other => return Err(format!("unknown operation {other}\n\n{USAGE}")),
    }
    .map_err(|e| e.to_string())?;
    print_json(&output).map_err(|e| e.to_string())
}

fn print_json<T: Serialize>(value: &T) -> Result<()> {
    let text = serde_json::to_string_pretty(value)?;
    println!("{text}");
    Ok(())
}

fn to_value<T: Serialize>(value: T) -> Result<serde_json::Value> {
    Ok(serde_json::to_value(value)?)
}

fn read_request<T: DeserializeOwned>() -> std::result::Result<T, String> {
    let mut text = String::new();
    io::stdin()
        .read_to_string(&mut text)
        .map_err(|e| format!("could not read request: {e}"))?;
    if text.trim().is_empty() {
        return Err("expected a JSON request body on stdin".to_string());
    }
    serde_json::from_str(&text).map_err(|e| format!("invalid JSON request: {e}"))
}

fn git_output(directory: &Path, args: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(directory)
        .args(args)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

struct GitProject {
    main_root: PathBuf,
    session_root: PathBuf,
    branch: Option<String>,
}

fn git_project(directory: &Path) -> Option<GitProject> {
    let session_root = git_output(directory, &["rev-parse", "--show-toplevel"])?;
    let session_root = fs::canonicalize(session_root).ok()?;
    let main_root = git_main_root(directory, &session_root)?;
    let branch = git_output(directory, &["rev-parse", "--abbrev-ref", "HEAD"])
        .filter(|name| !name.is_empty() && name != "HEAD");
    Some(GitProject {
        main_root,
        session_root,
        branch,
    })
}

fn git_main_root(directory: &Path, session_root: &Path) -> Option<PathBuf> {
    if let Some(list) = git_output(directory, &["worktree", "list", "--porcelain"]) {
        for line in list.lines() {
            if let Some(path) = line.strip_prefix("worktree ")
                && let Ok(path) = fs::canonicalize(path)
            {
                return Some(path);
            }
        }
    }
    let common = git_output(
        directory,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    )?;
    let common = fs::canonicalize(common).ok()?;
    if common.file_name().and_then(|name| name.to_str()) == Some(".git") {
        return common.parent().and_then(|p| fs::canonicalize(p).ok());
    }
    Some(session_root.to_path_buf())
}

fn worktree_info(session_directory: &Path, git: &GitProject) -> Option<WorktreeInfo> {
    if git.main_root == git.session_root {
        return None;
    }
    let fallback = git
        .session_root
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "worktree".to_string());
    let raw = git
        .branch
        .clone()
        .filter(|name| !name.trim().is_empty())
        .unwrap_or(fallback);
    let normalized = raw.trim().replace('/', "-");
    Some(WorktreeInfo {
        path: session_directory.to_string_lossy().into_owned(),
        branch: git.branch.clone(),
        tag: format!("worktree:{normalized}"),
    })
}

fn resolve_project(directory: &Path) -> Result<ProjectContext> {
    resolve_project_with_settings(directory, &settings::path())
}

fn resolve_project_with_settings(directory: &Path, settings_path: &Path) -> Result<ProjectContext> {
    let session_directory = fs::canonicalize(directory)
        .map_err(|e| Error::Invalid(format!("cannot access {}: {e}", directory.display())))?;
    if !session_directory.is_dir() {
        return Err(Error::Invalid(format!(
            "{} is not a directory",
            session_directory.display()
        )));
    }
    let (settings, _) = Settings::load(settings_path)?;
    let root_input = settings.workspace_root.to_string_lossy().into_owned();
    let root_path = settings::normalize_root(&root_input);
    let workspace_root = fs::canonicalize(&root_path).map_err(|e| {
        Error::Invalid(format!(
            "kanban workspace root {} is not accessible: {e}",
            root_path.display()
        ))
    })?;

    let (project_dir, worktree) =
        if let Ok(relative) = session_directory.strip_prefix(&workspace_root) {
            let git = git_project(&session_directory);
            if let Some(git) = git
                && git.main_root != git.session_root
                && git.main_root.parent() == Some(workspace_root.as_path())
            {
                let project_dir = git.main_root.clone();
                check_project_dir(&project_dir, &workspace_root)?;
                let worktree = worktree_info(&session_directory, &git);
                (project_dir, worktree)
            } else {
                let first = relative.components().next().ok_or_else(|| {
                    Error::Invalid(format!(
                        "{} is the workspace root, not a project folder",
                        session_directory.display()
                    ))
                })?;
                let name = first.as_os_str().to_string_lossy().into_owned();
                if name.starts_with('.') {
                    return Err(Error::Invalid(format!(
                        "{} is a hidden folder, not a kanban project",
                        session_directory.display()
                    )));
                }
                let project_dir = workspace_root.join(&name);
                check_project_dir(&project_dir, &workspace_root)?;
                (project_dir, None)
            }
        } else {
            let git = git_project(&session_directory).ok_or_else(|| {
                Error::Invalid(format!(
                    "{} is outside the kanban workspace {}",
                    session_directory.display(),
                    workspace_root.display()
                ))
            })?;
            if git.main_root == git.session_root {
                return Err(Error::Invalid(format!(
                    "{} is outside the kanban workspace {}",
                    session_directory.display(),
                    workspace_root.display()
                )));
            }
            let project_dir = git.main_root.clone();
            check_project_dir(&project_dir, &workspace_root)?;
            let worktree = worktree_info(&session_directory, &git);
            (project_dir, worktree)
        };

    let name = project_dir
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .ok_or_else(|| Error::Invalid("project folder has no name".to_string()))?;
    let board_path = workspace::board_path(&project_dir);
    let board_exists = board_path.is_file();
    Ok(ProjectContext {
        project: ProjectInfo {
            name,
            dir: project_dir.to_string_lossy().into_owned(),
            board_path: board_path.to_string_lossy().into_owned(),
        },
        worktree,
        board_path,
        board_exists,
    })
}

fn check_project_dir(project_dir: &Path, workspace_root: &Path) -> Result<()> {
    let canonical = fs::canonicalize(project_dir).map_err(|e| {
        Error::Invalid(format!(
            "project folder {} is not accessible: {e}",
            project_dir.display()
        ))
    })?;
    if canonical.parent() != Some(workspace_root) {
        return Err(Error::Invalid(format!(
            "project {} is not directly inside the kanban workspace {}",
            canonical.display(),
            workspace_root.display()
        )));
    }
    let name = canonical
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    if name.starts_with('.') {
        return Err(Error::Invalid(format!(
            "project {} is a hidden folder",
            canonical.display()
        )));
    }
    if !canonical.is_dir() {
        return Err(Error::Invalid(format!(
            "project {} is not a directory",
            canonical.display()
        )));
    }
    Ok(())
}

fn store(context: &ProjectContext) -> Store {
    Store::new(context.board_path.clone())
}

fn read_board(context: &ProjectContext) -> Result<ReadResult> {
    let board = store(context).load_strict()?;
    Ok(ReadResult {
        board_exists: context.board_exists,
        columns: board.columns,
        archive_count: board.archive.len(),
    })
}

fn resolve_column_id(board: &Board, column: &ColumnRef) -> Result<u64> {
    match column {
        ColumnRef::Id(id) => {
            if board.columns.iter().any(|c| c.id == *id) {
                Ok(*id)
            } else {
                Err(Error::Invalid(format!("column {id} not found")))
            }
        }
        ColumnRef::Name(raw) => {
            let name = raw.trim();
            if let Ok(id) = name.parse::<u64>()
                && board.columns.iter().any(|c| c.id == id)
            {
                return Ok(id);
            }
            let matches: Vec<u64> = board
                .columns
                .iter()
                .filter(|c| c.title.eq_ignore_ascii_case(name))
                .map(|c| c.id)
                .collect();
            match matches.as_slice() {
                [id] => Ok(*id),
                [] => {
                    let available = board
                        .columns
                        .iter()
                        .map(|c| c.title.as_str())
                        .collect::<Vec<_>>()
                        .join(", ");
                    Err(Error::Invalid(format!(
                        "column '{name}' not found; columns: {available}"
                    )))
                }
                _ => Err(Error::Invalid(format!(
                    "column title '{name}' is ambiguous; use the column id"
                ))),
            }
        }
    }
}

fn column_title(board: &Board, column_id: u64) -> Result<String> {
    board
        .columns
        .iter()
        .find(|c| c.id == column_id)
        .map(|c| c.title.clone())
        .ok_or_else(|| Error::Invalid(format!("column {column_id} not found")))
}

fn add_card(context: &ProjectContext, request: AddCardRequest) -> Result<AddCardResult> {
    let worktree_tag = context.worktree.as_ref().map(|w| w.tag.clone());
    store(context).update(|board| {
        let column_id = resolve_column_id(board, &request.column)?;
        let mut tags = request.tags;
        if let Some(tag) = worktree_tag
            && !tags.iter().any(|t| t == &tag)
        {
            tags.push(tag);
        }
        let card = board.add_card(
            column_id,
            &request.title,
            &request.description,
            request.due,
            request.color,
            tags,
        )?;
        let title = column_title(board, column_id)?;
        Ok(AddCardResult {
            card,
            column_id,
            column_title: title,
        })
    })
}

fn update_card(context: &ProjectContext, request: UpdateCardRequest) -> Result<UpdateCardResult> {
    store(context).update(|board| {
        let card = board.update_card(
            request.card_id,
            CardPatch {
                title: request.title,
                description: request.description,
                due: request.due,
                color: request.color,
                tags: request.tags,
            },
        )?;
        Ok(UpdateCardResult { card })
    })
}

fn move_card(context: &ProjectContext, request: MoveCardRequest) -> Result<MoveCardResult> {
    store(context).update(|board| {
        let column_id = resolve_column_id(board, &request.column)?;
        let card = board.move_card(request.card_id, column_id, request.before_card_id)?;
        let title = column_title(board, column_id)?;
        Ok(MoveCardResult {
            card,
            column_id,
            column_title: title,
        })
    })
}

fn add_column(context: &ProjectContext, request: AddColumnRequest) -> Result<AddColumnResult> {
    store(context).update(|board| {
        let id = board.create_column(&request.title)?;
        let column = board
            .columns
            .iter()
            .find(|c| c.id == id)
            .cloned()
            .ok_or_else(|| Error::Invalid(format!("column {id} not found after create")))?;
        Ok(AddColumnResult { column })
    })
}

fn update_column(
    context: &ProjectContext,
    request: UpdateColumnRequest,
) -> Result<UpdateColumnResult> {
    store(context).update(|board| {
        if !board.columns.iter().any(|c| c.id == request.column_id) {
            return Err(Error::Invalid(format!(
                "column {} not found",
                request.column_id
            )));
        }
        if let Some(title) = request.title {
            board.rename_column(request.column_id, &title)?;
        }
        if let Some(color) = request.color
            && let Some(column) = board.columns.iter_mut().find(|c| c.id == request.column_id)
        {
            column.color = color;
        }
        let column = board
            .columns
            .iter()
            .find(|c| c.id == request.column_id)
            .cloned()
            .ok_or_else(|| Error::Invalid(format!("column {} not found", request.column_id)))?;
        Ok(UpdateColumnResult { column })
    })
}

fn delete_column(context: &ProjectContext, request: ColumnIdRequest) -> Result<DeleteColumnResult> {
    store(context).update(|board| {
        let title = column_title(board, request.column_id)?;
        let archived_cards = board.delete_column(request.column_id)?;
        Ok(DeleteColumnResult {
            column_id: request.column_id,
            title,
            archived_cards,
        })
    })
}

fn archive_card(context: &ProjectContext, request: CardIdRequest) -> Result<ArchiveCardResult> {
    store(context).update(|board| {
        let (ci, i) = board
            .find(request.card_id)
            .ok_or_else(|| Error::Invalid(format!("card {} not found", request.card_id)))?;
        let column = board.columns[ci].title.clone();
        let card = board.columns[ci].cards[i].clone();
        if !board.archive_card(request.card_id) {
            return Err(Error::Invalid(format!(
                "card {} not found",
                request.card_id
            )));
        }
        Ok(ArchiveCardResult { card, column })
    })
}

fn delete_card(context: &ProjectContext, request: CardIdRequest) -> Result<DeleteCardResult> {
    store(context).update(|board| {
        let card = board.delete_card(request.card_id)?;
        Ok(DeleteCardResult { card })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNT: AtomicU64 = AtomicU64::new(0);

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "kanban-agent-test-{tag}-{}-{}",
            std::process::id(),
            COUNT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn settings_file(root: &Path, workspace: &Path) -> PathBuf {
        let path = root.join("settings.json");
        let settings = Settings {
            workspace_root: workspace.to_path_buf(),
            ..Settings::default()
        };
        settings.save(&path).unwrap();
        path
    }

    fn git(directory: &Path, args: &[&str]) {
        let status = Command::new("git")
            .arg("-C")
            .arg(directory)
            .args(args)
            .output()
            .unwrap();
        assert!(
            status.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&status.stderr)
        );
    }

    #[test]
    fn resolves_nested_project_and_rejects_outside() {
        let root = temp_dir("resolve");
        let workspace = root.join("Projects");
        fs::create_dir_all(workspace.join("alpha/src")).unwrap();
        fs::create_dir_all(root.join("elsewhere")).unwrap();
        let settings = settings_file(&root, &workspace);
        git(&workspace.join("alpha/src"), &["init", "-q"]);

        let context =
            resolve_project_with_settings(&workspace.join("alpha/src"), &settings).unwrap();
        assert_eq!(context.project.name, "alpha");
        assert_eq!(
            context.board_path,
            workspace.join("alpha/.kanban/board.json")
        );
        assert!(context.worktree.is_none());
        assert!(!context.board_exists);

        assert!(resolve_project_with_settings(&workspace, &settings).is_err());
        assert!(resolve_project_with_settings(&root.join("elsewhere"), &settings).is_err());

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn read_is_lazy_and_mutations_create_board_with_worktree_tag() {
        let root = temp_dir("worktree");
        let workspace = root.join("Projects");
        fs::create_dir_all(&workspace).unwrap();
        let repo = workspace.join("mailbox");
        fs::create_dir_all(&repo).unwrap();
        let settings = settings_file(&root, &workspace);

        git(&repo, &["init", "-q"]);
        git(
            &repo,
            &[
                "-c",
                "user.name=test",
                "-c",
                "user.email=test@example.com",
                "commit",
                "-q",
                "--allow-empty",
                "-m",
                "init",
            ],
        );
        let worktree = root.join("neon-planet");
        git(
            &repo,
            &[
                "worktree",
                "add",
                "-q",
                worktree.to_str().unwrap(),
                "-b",
                "feature/foo",
            ],
        );

        let context = resolve_project_with_settings(&worktree, &settings).unwrap();
        assert_eq!(context.project.name, "mailbox");
        assert_eq!(context.board_path, repo.join(".kanban/board.json"));
        let wt = context.worktree.as_ref().unwrap();
        assert_eq!(wt.tag, "worktree:feature-foo");
        assert_eq!(wt.branch.as_deref(), Some("feature/foo"));
        assert!(!context.board_exists);

        let read = read_board(&context).unwrap();
        assert!(!read.board_exists);
        assert_eq!(read.columns.len(), 3);
        assert!(!context.board_path.exists());

        let added = add_card(
            &context,
            AddCardRequest {
                column: ColumnRef::Name("To do".into()),
                title: "Plan worktree".into(),
                description: "Write cards".into(),
                due: None,
                color: None,
                tags: vec!["milestone:v1".into()],
            },
        )
        .unwrap();
        assert_eq!(added.card.title, "Plan worktree");
        assert_eq!(
            added.card.tags,
            vec!["milestone:v1".to_string(), wt.tag.clone()]
        );
        assert!(context.board_path.is_file());

        let updated = update_card(
            &context,
            UpdateCardRequest {
                card_id: added.card.id,
                title: Some("Plan worktree work".into()),
                description: Some("Updated".into()),
                due: Some(Some("2026-12-31".parse().unwrap())),
                color: Some(Some([1, 2, 3])),
                tags: Some(vec!["milestone:v1".into(), wt.tag.clone()]),
            },
        )
        .unwrap();
        assert_eq!(updated.card.title, "Plan worktree work");
        assert!(updated.card.due.is_some());
        assert_eq!(updated.card.color, Some([1, 2, 3]));

        let moved = move_card(
            &context,
            MoveCardRequest {
                card_id: added.card.id,
                column: ColumnRef::Name("Done".into()),
                before_card_id: None,
            },
        )
        .unwrap();
        assert_eq!(moved.column_title, "Done");

        let archived = archive_card(
            &context,
            CardIdRequest {
                card_id: added.card.id,
            },
        )
        .unwrap();
        assert_eq!(archived.card.id, added.card.id);
        assert_eq!(archived.column, "Done");
        let board = store(&context).load_strict().unwrap();
        assert_eq!(board.archive.len(), 1);
        assert_eq!(board.archive[0].card.id, added.card.id);

        let _ = fs::remove_dir_all(root);
    }
}
