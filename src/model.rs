use jiff::{Timestamp, civil::Date};
use serde::{Deserialize, Serialize};

#[derive(Debug)]
pub enum Error {
    Invalid(String),
    Io(std::io::Error),
    Parse(serde_json::Error),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Invalid(msg) => f.write_str(msg),
            Error::Io(e) => write!(f, "I/O error: {e}"),
            Error::Parse(e) => write!(f, "could not parse board file: {e}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Io(e) => Some(e),
            Error::Parse(e) => Some(e),
            Error::Invalid(_) => None,
        }
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Error::Parse(e)
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// The window colour theme. Stored in app-wide settings, not in board files.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum ThemeMode {
    #[default]
    System,
    Light,
    Dark,
}

impl ThemeMode {
    pub const ALL: [ThemeMode; 3] = [ThemeMode::System, ThemeMode::Light, ThemeMode::Dark];

    pub fn label(self) -> &'static str {
        match self {
            ThemeMode::System => "System",
            ThemeMode::Light => "Light",
            ThemeMode::Dark => "Dark",
        }
    }

    /// Whether the window uses the dark palette.
    pub fn is_dark(self, system_dark: bool) -> bool {
        match self {
            ThemeMode::System => system_dark,
            ThemeMode::Light => false,
            ThemeMode::Dark => true,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum SortMode {
    #[default]
    Manual,
    Title,
    DueDate,
}

impl SortMode {
    pub const ALL: [SortMode; 3] = [SortMode::Manual, SortMode::Title, SortMode::DueDate];

    pub fn label(self) -> &'static str {
        match self {
            SortMode::Manual => "Manual",
            SortMode::Title => "Title",
            SortMode::DueDate => "Due date",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Default, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct Card {
    pub id: u64,
    pub title: String,
    pub description: String,
    pub due: Option<Date>,
    pub color: Option<[u8; 3]>,
    pub tags: Vec<String>,
}

impl Card {
    /// Case-insensitive text match over title, description and tags.
    pub fn matches_text(&self, query: &str) -> bool {
        let f = query.trim().to_lowercase();
        f.is_empty()
            || self.title.to_lowercase().contains(&f)
            || self.description.to_lowercase().contains(&f)
            || self.tags.iter().any(|t| t.to_lowercase().contains(&f))
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Column {
    pub id: u64,
    pub title: String,
    #[serde(default)]
    pub sort: SortMode,
    /// Accent color shown as the column's border.
    #[serde(default)]
    pub color: Option<[u8; 3]>,
    #[serde(default)]
    pub cards: Vec<Card>,
}

impl Column {
    /// Indices into `cards` in display order, according to the column's sort mode.
    /// Sorting is a view only, so the manual order is never lost.
    pub fn display_order(&self) -> Vec<usize> {
        let mut idx: Vec<usize> = (0..self.cards.len()).collect();
        match self.sort {
            SortMode::Manual => {}
            SortMode::Title => idx.sort_by_key(|&i| self.cards[i].title.to_lowercase()),
            // Cards without a due date go last.
            SortMode::DueDate => {
                idx.sort_by_key(|&i| (self.cards[i].due.is_none(), self.cards[i].due))
            }
        }
        idx
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Archived {
    pub card: Card,
    pub column: String,
    pub archived_at: Timestamp,
}

pub const SCHEMA_VERSION: u32 = 1;

fn default_schema_version() -> u32 {
    SCHEMA_VERSION
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(default)]
pub struct Board {
    /// Format version. Old files without the field load as version 1.
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    pub next_id: u64,
    pub columns: Vec<Column>,
    pub archive: Vec<Archived>,
    /// Archived cards older than this many days are deleted. 0 = keep forever.
    pub archive_days: u32,
    /// Seconds a checked-off card lingers before moving to the archive.
    pub check_delay: f64,
}

impl Default for Board {
    fn default() -> Self {
        let mut b = Board {
            schema_version: SCHEMA_VERSION,
            next_id: 1,
            columns: vec![],
            archive: vec![],
            archive_days: 0,
            check_delay: 2.5,
        };
        for t in ["To do", "In progress", "Done"] {
            b.add_column(t);
        }
        b
    }
}

/// Partial update for a card. `None` leaves a field alone; for nullable fields,
/// `Some(None)` clears it.
#[derive(Default, Debug)]
pub struct CardPatch {
    pub title: Option<String>,
    pub description: Option<String>,
    pub due: Option<Option<Date>>,
    pub color: Option<Option<[u8; 3]>>,
    pub tags: Option<Vec<String>>,
}

fn clean_title(title: &str, what: &str) -> Result<String> {
    let title = title.trim();
    if title.is_empty() {
        return Err(Error::Invalid(format!("{what} title must not be empty")));
    }
    Ok(title.to_string())
}

pub fn normalize_tags<I: IntoIterator<Item = String>>(tags: I) -> Vec<String> {
    let mut tags: Vec<String> = tags
        .into_iter()
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
        .collect();
    tags.dedup();
    tags
}

impl Board {
    pub fn new_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id - 1
    }

    pub fn add_column(&mut self, title: &str) {
        let id = self.new_id();
        self.columns.push(Column {
            id,
            title: title.into(),
            sort: SortMode::Manual,
            color: None,
            cards: vec![],
        });
    }

    fn column_index(&self, column_id: u64) -> Result<usize> {
        self.columns
            .iter()
            .position(|c| c.id == column_id)
            .ok_or_else(|| Error::Invalid(format!("column {column_id} not found")))
    }

    /// Returns (column index, card index) of a card.
    pub fn find(&self, card_id: u64) -> Option<(usize, usize)> {
        self.columns.iter().enumerate().find_map(|(ci, c)| {
            c.cards
                .iter()
                .position(|k| k.id == card_id)
                .map(|i| (ci, i))
        })
    }

    pub fn take(&mut self, card_id: u64) -> Option<(usize, Card)> {
        let (ci, i) = self.find(card_id)?;
        Some((ci, self.columns[ci].cards.remove(i)))
    }

    /// Check off a card: move it to the archive. Returns whether the card existed.
    pub fn archive_card(&mut self, card_id: u64) -> bool {
        if let Some((ci, card)) = self.take(card_id) {
            let column = self.columns[ci].title.clone();
            self.push_archive(card, column);
            true
        } else {
            false
        }
    }

    pub fn push_archive(&mut self, card: Card, column: String) {
        self.archive.insert(
            0,
            Archived {
                card,
                column,
                archived_at: Timestamp::now(),
            },
        );
        self.prune_archive();
    }

    /// How many archived cards a limit of `days` would delete (0 = keep forever).
    pub fn expired_count(&self, days: u32) -> usize {
        self.archive.iter().filter(|a| expired(a, days)).count()
    }

    pub fn prune_archive(&mut self) {
        let days = self.archive_days;
        self.archive.retain(|a| !expired(a, days));
    }

    /// Put an archived card back into the column it came from (or the first column).
    pub fn restore(&mut self, archive_idx: usize) {
        if self.columns.is_empty() {
            self.add_column("To do");
        }
        let a = self.archive.remove(archive_idx);
        let ci = self
            .columns
            .iter()
            .position(|c| c.title == a.column)
            .unwrap_or(0);
        self.columns[ci].cards.push(a.card);
    }

    pub fn create_column(&mut self, title: &str) -> Result<u64> {
        let title = clean_title(title, "column")?;
        let id = self.new_id();
        self.columns.push(Column {
            id,
            title,
            sort: SortMode::Manual,
            color: None,
            cards: vec![],
        });
        Ok(id)
    }

    pub fn rename_column(&mut self, column_id: u64, title: &str) -> Result<()> {
        let title = clean_title(title, "column")?;
        let ci = self.column_index(column_id)?;
        self.columns[ci].title = title;
        Ok(())
    }

    pub fn reorder_column(&mut self, column_id: u64, new_index: usize) -> Result<()> {
        let ci = self.column_index(column_id)?;
        if new_index >= self.columns.len() {
            return Err(Error::Invalid(format!(
                "new_index {new_index} out of range (board has {} columns)",
                self.columns.len()
            )));
        }
        let column = self.columns.remove(ci);
        self.columns.insert(new_index, column);
        Ok(())
    }

    /// Delete a column, archiving its cards like the UI does. Returns the number of cards archived.
    pub fn delete_column(&mut self, column_id: u64) -> Result<usize> {
        let ci = self.column_index(column_id)?;
        let column = self.columns.remove(ci);
        let archived = column.cards.len();
        for card in column.cards {
            self.push_archive(card, column.title.clone());
        }
        Ok(archived)
    }

    pub fn add_card(
        &mut self,
        column_id: u64,
        title: &str,
        description: &str,
        due: Option<Date>,
        color: Option<[u8; 3]>,
        tags: Vec<String>,
    ) -> Result<Card> {
        let title = clean_title(title, "card")?;
        let ci = self.column_index(column_id)?;
        let card = Card {
            id: self.new_id(),
            title,
            description: description.to_string(),
            due,
            color,
            tags: normalize_tags(tags),
        };
        self.columns[ci].cards.push(card.clone());
        Ok(card)
    }

    pub fn update_card(&mut self, card_id: u64, patch: CardPatch) -> Result<Card> {
        let (ci, i) = self
            .find(card_id)
            .ok_or_else(|| Error::Invalid(format!("card {card_id} not found")))?;
        let title = match patch.title {
            Some(title) => Some(clean_title(&title, "card")?),
            None => None,
        };
        let card = &mut self.columns[ci].cards[i];
        if let Some(title) = title {
            card.title = title;
        }
        if let Some(description) = patch.description {
            card.description = description;
        }
        if let Some(due) = patch.due {
            card.due = due;
        }
        if let Some(color) = patch.color {
            card.color = color;
        }
        if let Some(tags) = patch.tags {
            card.tags = normalize_tags(tags);
        }
        Ok(card.clone())
    }

    pub fn move_card(
        &mut self,
        card_id: u64,
        to_column_id: u64,
        before_card_id: Option<u64>,
    ) -> Result<Card> {
        let to_ci = self.column_index(to_column_id)?;
        if self.find(card_id).is_none() {
            return Err(Error::Invalid(format!("card {card_id} not found")));
        }
        if let Some(before) = before_card_id {
            if before == card_id {
                return Err(Error::Invalid(
                    "before_card_id must not be the moved card".into(),
                ));
            }
            if !self.columns[to_ci].cards.iter().any(|c| c.id == before) {
                return Err(Error::Invalid(format!(
                    "card {before} not found in column {to_column_id}"
                )));
            }
        }
        let (_, card) = self
            .take(card_id)
            .ok_or_else(|| Error::Invalid(format!("card {card_id} not found")))?;
        let target = &mut self.columns[to_ci];
        let at = before_card_id
            .and_then(|id| target.cards.iter().position(|c| c.id == id))
            .unwrap_or(target.cards.len());
        target.cards.insert(at, card.clone());
        Ok(card)
    }

    pub fn delete_card(&mut self, card_id: u64) -> Result<Card> {
        self.take(card_id)
            .map(|(_, card)| card)
            .ok_or_else(|| Error::Invalid(format!("card {card_id} not found")))
    }

    /// Restore an archived card by id. Returns the card and its target column id.
    pub fn restore_archived(
        &mut self,
        card_id: u64,
        column_id: Option<u64>,
    ) -> Result<(Card, u64)> {
        let ai = self
            .archive
            .iter()
            .position(|a| a.card.id == card_id)
            .ok_or_else(|| Error::Invalid(format!("archived card {card_id} not found")))?;
        let target_ci = match column_id {
            Some(column_id) => self.column_index(column_id)?,
            None => {
                if self.columns.is_empty() {
                    self.add_column("To do");
                }
                let column = self.archive[ai].column.clone();
                self.columns
                    .iter()
                    .position(|c| c.title == column)
                    .unwrap_or(0)
            }
        };
        let card = self.archive.remove(ai).card;
        self.columns[target_ci].cards.push(card.clone());
        Ok((card, self.columns[target_ci].id))
    }

    pub fn delete_archived(&mut self, card_id: u64) -> Result<Card> {
        let ai = self
            .archive
            .iter()
            .position(|a| a.card.id == card_id)
            .ok_or_else(|| Error::Invalid(format!("archived card {card_id} not found")))?;
        Ok(self.archive.remove(ai).card)
    }

    pub fn clear_archive(&mut self) -> usize {
        let n = self.archive.len();
        self.archive.clear();
        n
    }
}

fn expired(a: &Archived, days: u32) -> bool {
    days > 0 && Timestamp::now().duration_since(a.archived_at).as_secs() > i64::from(days) * 86_400
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn card_lifecycle() {
        let mut b = Board::default();
        let todo = b.columns[0].id;
        let doing = b.columns[1].id;

        let card = b
            .add_card(
                todo,
                "  Write docs ",
                "desc",
                Some("2026-12-31".parse().unwrap()),
                Some([1, 2, 3]),
                vec![" a ".into(), "".into(), "a".into(), "b".into()],
            )
            .unwrap();
        assert_eq!(card.title, "Write docs");
        assert_eq!(card.tags, ["a", "b"]);

        let updated = b
            .update_card(
                card.id,
                CardPatch {
                    title: Some("Write more docs".into()),
                    due: Some(None),
                    tags: Some(vec!["x".into()]),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(updated.title, "Write more docs");
        assert_eq!(updated.due, None);
        assert_eq!(updated.tags, ["x"]);

        // Move to Doing before an existing card.
        let second = b.add_card(doing, "Second", "", None, None, vec![]).unwrap();
        let first = b.add_card(doing, "First", "", None, None, vec![]).unwrap();
        b.move_card(card.id, doing, Some(second.id)).unwrap();
        let doing_col = b.columns.iter().find(|c| c.id == doing).unwrap();
        assert_eq!(
            doing_col.cards.iter().map(|c| c.id).collect::<Vec<_>>(),
            [card.id, second.id, first.id]
        );

        // Moving before itself or to a missing column fails without changing the board.
        assert!(b.move_card(card.id, doing, Some(card.id)).is_err());
        assert!(b.move_card(card.id, 999, None).is_err());

        assert!(b.archive_card(card.id));
        assert!(!b.archive_card(card.id));
        assert!(b.find(card.id).is_none());
        assert_eq!(b.archive[0].card.id, card.id);
        assert_eq!(b.archive[0].column, "In progress");

        let (restored, col_id) = b.restore_archived(card.id, Some(todo)).unwrap();
        assert_eq!(restored.id, card.id);
        assert_eq!(col_id, todo);
        assert_eq!(b.columns[0].cards.last().unwrap().id, card.id);

        assert_eq!(b.delete_card(card.id).unwrap().id, card.id);
        assert!(b.delete_card(card.id).is_err());
    }

    #[test]
    fn column_lifecycle_archives_cards() {
        let mut b = Board::default();
        let id = b.create_column("Review").unwrap();
        b.rename_column(id, "QA").unwrap();
        assert!(b.rename_column(id, "   ").is_err());
        b.reorder_column(id, 0).unwrap();
        assert_eq!(b.columns[0].id, id);
        assert!(b.reorder_column(id, 99).is_err());

        let card = b.add_card(id, "Check", "", None, None, vec![]).unwrap();
        assert_eq!(b.delete_column(id).unwrap(), 1);
        assert_eq!(b.archive[0].card.id, card.id);
        assert!(b.delete_column(id).is_err());
        assert_eq!(b.delete_archived(card.id).unwrap().id, card.id);
        assert!(b.delete_archived(card.id).is_err());
    }

    #[test]
    fn search_matches_text() {
        let card = Card {
            title: "Fix Login".into(),
            description: "reset password".into(),
            tags: vec!["Urgent".into()],
            ..Default::default()
        };
        assert!(card.matches_text("login"));
        assert!(card.matches_text("PASSWORD"));
        assert!(card.matches_text("urg"));
        assert!(card.matches_text("  "));
        assert!(!card.matches_text("billing"));
    }
}
