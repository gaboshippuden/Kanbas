//! Core data model. Mirrors the web app's `types.ts`, minus the
//! collaboration fields (workspaces, assignees, comments) that are out of scope
//! for the local-first desktop build.

use jiff::civil::Date;

pub fn now_rfc3339() -> String {
    jiff::Timestamp::now().to_string()
}

pub fn today() -> Date {
    jiff::Zoned::now().date()
}

pub fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tag {
    pub id: String,
    pub label: String,
    /// Background color as `#RRGGBB`. Text color is derived from it.
    pub color: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ChecklistItem {
    pub id: String,
    pub text: String,
    pub done: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub id: String,
    pub column_id: String,
    pub title: String,
    pub description: String,
    /// References into `Board::tags`, in display order.
    pub tag_ids: Vec<String>,
    pub due_date: Option<Date>,
    pub checklist: Vec<ChecklistItem>,
    /// Ticked off (My tasks' checkbox, the card's "Mark done"): drawn struck through.
    pub done: bool,
    /// Taken off the My tasks list (it stays on its board).
    pub cleared: bool,
    pub created_at: String,
    /// The old built-in canvas (JSON). Kept as it was in the database; no longer used.
    pub canvas_data: Option<String>,
    /// The card's FigCraft document (a `.figcraft` archive). Stored in its own table
    /// (`Db::save_card_doc`), never by a board save; shared so board snapshots stay cheap.
    pub canvas_doc: Option<std::sync::Arc<Vec<u8>>>,
}

impl Card {
    pub fn new(column_id: &str, title: &str) -> Self {
        Self {
            id: new_id(),
            column_id: column_id.to_owned(),
            title: title.to_owned(),
            description: String::new(),
            tag_ids: Vec::new(),
            due_date: None,
            checklist: Vec::new(),
            done: false,
            cleared: false,
            created_at: now_rfc3339(),
            canvas_data: None,
            canvas_doc: None,
        }
    }

    pub fn checklist_progress(&self) -> Option<(usize, usize)> {
        if self.checklist.is_empty() {
            None
        } else {
            let done = self.checklist.iter().filter(|i| i.done).count();
            Some((done, self.checklist.len()))
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Column {
    pub id: String,
    pub title: String,
    pub color: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Board {
    pub id: String,
    pub name: String,
    /// The board's colour mark (sidebar, Home) as `#RRGGBB`; `None` picks one from its id
    /// ([`Board::mark_color`]).
    pub color: Option<String>,
    pub created_at: String,
    pub columns: Vec<Column>,
    /// All cards on the board. Order within a column is the order in this vec.
    pub cards: Vec<Card>,
    pub tags: Vec<Tag>,
}

impl Board {
    pub fn new(name: &str) -> Self {
        let columns = DEFAULT_COLUMNS
            .iter()
            .map(|(title, color)| Column {
                id: new_id(),
                title: (*title).to_owned(),
                color: (*color).to_owned(),
            })
            .collect();
        Self {
            id: new_id(),
            name: name.to_owned(),
            color: None,
            created_at: now_rfc3339(),
            columns,
            cards: Vec::new(),
            tags: Vec::new(),
        }
    }

    /// The colour mark to show: the chosen one, or one of [`BOARD_COLORS`] picked from the id, so
    /// boards without a choice still differ and keep their colour.
    pub fn mark_color(&self) -> &str {
        if let Some(c) = self.color.as_deref() {
            return c;
        }
        // FNV-1a: stable across runs and platforms (unlike the std hasher).
        let h = self.id.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3));
        BOARD_COLORS[(h % BOARD_COLORS.len() as u64) as usize]
    }

    pub fn card(&self, id: &str) -> Option<&Card> {
        self.cards.iter().find(|c| c.id == id)
    }

    pub fn tag(&self, id: &str) -> Option<&Tag> {
        self.tags.iter().find(|t| t.id == id)
    }

    pub fn cards_in<'a>(&'a self, column_id: &'a str) -> impl Iterator<Item = &'a Card> + 'a {
        self.cards.iter().filter(move |c| c.column_id == column_id)
    }

    /// Move a card into `column_id`, placing it right before the card `before`
    /// (or at the end of the column when `before` is `None`).
    pub fn move_card_before(&mut self, card_id: &str, column_id: &str, before: Option<&str>) {
        if before == Some(card_id) {
            return;
        }
        let Some(from) = self.cards.iter().position(|c| c.id == card_id) else {
            return;
        };
        let mut card = self.cards.remove(from);
        card.column_id = column_id.to_owned();
        let insert_at = before
            .and_then(|b| self.cards.iter().position(|c| c.id == b))
            .or_else(|| {
                self.cards
                    .iter()
                    .rposition(|c| c.column_id == column_id)
                    .map(|i| i + 1)
            })
            .unwrap_or(self.cards.len());
        self.cards.insert(insert_at, card);
    }

    /// Move a column so it sits right before `before` (or last when `None`).
    pub fn move_column_before(&mut self, column_id: &str, before: Option<&str>) {
        if before == Some(column_id) {
            return;
        }
        let Some(from) = self.columns.iter().position(|c| c.id == column_id) else {
            return;
        };
        let col = self.columns.remove(from);
        let at = before
            .and_then(|b| self.columns.iter().position(|c| c.id == b))
            .unwrap_or(self.columns.len());
        self.columns.insert(at, col);
    }

    pub fn delete_column(&mut self, column_id: &str) {
        self.columns.retain(|c| c.id != column_id);
        self.cards.retain(|c| c.column_id != column_id);
    }

    pub fn delete_tag(&mut self, tag_id: &str) {
        self.tags.retain(|t| t.id != tag_id);
        for card in &mut self.cards {
            card.tag_ids.retain(|t| t != tag_id);
        }
    }
}

pub const DEFAULT_COLUMNS: [(&str, &str); 4] = [
    ("To Do", "#E2E2E5"),
    ("In Progress", "#F2C94C"),
    ("Completed", "#5E6AD2"),
    ("Blocked", "#EB5757"),
];

/// Column status colours, tuned for the dark theme.
pub const COLUMN_COLORS: [&str; 10] = [
    "#8D8F97", "#E2E2E5", "#F2C94C", "#F2994A", "#EB5757", "#BB87FC", "#5E6AD2", "#4EA7FC",
    "#4CB782", "#5E6068",
];

/// Board marks: the palette's saturated colours (no greys), offered in the sidebar's picker.
pub const BOARD_COLORS: [&str; 7] = ["#5E6AD2", "#4EA7FC", "#4CB782", "#F2C94C", "#F2994A", "#EB5757", "#BB87FC"];

/// Tag dot colours.
pub const TAG_COLORS: [&str; 7] = ["#BB87FC", "#4EA7FC", "#EB5757", "#F2994A", "#F2C94C", "#4CB782", "#8D8F97"];

/// Colour names accepted wherever a colour is given (JSON import, MCP), mapped to the palette.
pub const COLOR_NAMES: [(&str, &str); 10] = [
    ("gray", "#8D8F97"),
    ("white", "#E2E2E5"),
    ("yellow", "#F2C94C"),
    ("orange", "#F2994A"),
    ("red", "#EB5757"),
    ("purple", "#BB87FC"),
    ("indigo", "#5E6AD2"),
    ("blue", "#4EA7FC"),
    ("green", "#4CB782"),
    ("dark", "#5E6068"),
];

/// A colour as `#RRGGBB` (upper case), from `#rrggbb`, `rrggbb` or a palette name.
pub fn normalize_color(s: &str) -> Option<String> {
    let s = s.trim();
    let named = if s.eq_ignore_ascii_case("grey") { "gray" } else { s };
    if let Some((_, hex)) = COLOR_NAMES.iter().find(|(n, _)| n.eq_ignore_ascii_case(named)) {
        return Some((*hex).to_owned());
    }
    let hex = s.strip_prefix('#').unwrap_or(s);
    (hex.len() == 6 && hex.chars().all(|c| c.is_ascii_hexdigit())).then(|| format!("#{}", hex.to_ascii_uppercase()))
}
