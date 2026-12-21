//! User-defined formatting modes stored in SQLite (`custom_modes` table).

use serde::{Deserialize, Serialize};

use super::db::Database;
use crate::error::{AppError, Result};

/// Prefix used to reference a saved custom mode in `active_mode` and `per_app_modes`.
pub const CUSTOM_MODE_PREFIX: &str = "custom:";

/// Maximum allowed length (in Unicode scalar values) for a custom mode name.
pub const MAX_CUSTOM_MODE_NAME_LEN: usize = 60;

/// Maximum allowed length (in Unicode scalar values) for a custom mode prompt.
pub const MAX_CUSTOM_MODE_PROMPT_LEN: usize = 2000;

/// Default icon identifier when none is provided.
pub const DEFAULT_CUSTOM_MODE_ICON: &str = "sparkles";

const MAX_CUSTOM_MODE_ICON_LEN: usize = 32;
const MAX_CUSTOM_MODE_LANGUAGE_LEN: usize = 16;
const DEFAULT_ACTIVE_MODE_JSON: &str = "\"dictation\"";
const SELECT_CUSTOM_MODE_COLUMNS: &str =
    "id, name, prompt, icon, default_language, sort_order, created_at, updated_at";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomMode {
    pub id: String,
    pub name: String,
    pub prompt: String,
    pub icon: String,
    #[serde(default)]
    pub default_language: Option<String>,
    pub sort_order: i64,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomModeInput {
    pub name: String,
    pub prompt: String,
    pub icon: String,
    #[serde(default)]
    pub default_language: Option<String>,
}

pub fn format_custom_mode_id(id: &str) -> String {
    format!("{CUSTOM_MODE_PREFIX}{id}")
}

pub fn parse_custom_mode_id(mode: &str) -> Option<&str> {
    mode.strip_prefix(CUSTOM_MODE_PREFIX)
        .filter(|s| !s.is_empty())
}

struct ValidatedCustomModeInput {
    name: String,
    prompt: String,
    icon: String,
    default_language: Option<String>,
}

pub struct CustomModeRepository<'a> {
    db: &'a Database,
}

impl<'a> CustomModeRepository<'a> {
    pub fn new(db: &'a Database) -> Self {
        Self { db }
    }

    pub fn get_all(&self) -> Result<Vec<CustomMode>> {
        self.db.with_conn(|c| {
            let sql = format!(
                "SELECT {SELECT_CUSTOM_MODE_COLUMNS} FROM custom_modes \
                 ORDER BY sort_order ASC, created_at ASC, id ASC"
            );
            let mut stmt = c.prepare(&sql)?;
            let rows = stmt.query_map([], row_to_custom_mode)?;
            Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
        })
    }

    pub fn get(&self, id: &str) -> Result<Option<CustomMode>> {
        self.db.with_conn(|c| get_by_id(c, id))
    }

    pub fn create(&self, input: &CustomModeInput) -> Result<CustomMode> {
        let validated = validate_input(input)?;
        let id = uuid::Uuid::new_v4().to_string();
        self.db.with_conn(|c| {
            c.execute(
                "INSERT INTO custom_modes (id, name, prompt, icon, default_language, sort_order)
                 SELECT ?1, ?2, ?3, ?4, ?5, COALESCE(MAX(sort_order), -1) + 1
                 FROM custom_modes",
                rusqlite::params![
                    id,
                    validated.name,
                    validated.prompt,
                    validated.icon,
                    validated.default_language,
                ],
            )?;
            get_by_id(c, &id)?
                .ok_or_else(|| AppError::storage("Inserted custom mode could not be loaded"))
        })
    }

    pub fn update(&self, id: &str, input: &CustomModeInput) -> Result<CustomMode> {
        let validated = validate_input(input)?;
        self.db.with_conn(|c| {
            let updated = c.execute(
                "UPDATE custom_modes
                 SET name = ?1, prompt = ?2, icon = ?3, default_language = ?4,
                     updated_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
                 WHERE id = ?5",
                rusqlite::params![
                    validated.name,
                    validated.prompt,
                    validated.icon,
                    validated.default_language,
                    id,
                ],
            )?;
            if updated == 0 {
                return Err(AppError::invalid_input(format!(
                    "Custom mode not found: {id}"
                )));
            }
            get_by_id(c, id)?
                .ok_or_else(|| AppError::storage("Updated custom mode could not be loaded"))
        })
    }

    pub fn delete(&self, id: &str) -> Result<()> {
        if id.trim().is_empty() {
            return Err(AppError::invalid_input("Custom mode ID is required"));
        }
        let mode_ref = format_custom_mode_id(id);
        let mode_ref_json = serde_json::to_string(&mode_ref)?;
        self.db.with_conn(|c| {
            let tx = c.unchecked_transaction()?;
            let deleted = tx.execute("DELETE FROM custom_modes WHERE id = ?1", [id])?;
            if deleted == 0 {
                return Err(AppError::invalid_input(format!(
                    "Custom mode not found: {id}"
                )));
            }
            tx.execute("DELETE FROM per_app_modes WHERE mode_id = ?1", [&mode_ref])?;
            tx.execute(
                "UPDATE settings
                 SET value = ?1, updated_at = datetime('now')
                 WHERE key = 'active_mode' AND value = ?2",
                rusqlite::params![DEFAULT_ACTIVE_MODE_JSON, mode_ref_json],
            )?;
            tx.commit()?;
            Ok(())
        })
    }
}

fn validate_input(input: &CustomModeInput) -> Result<ValidatedCustomModeInput> {
    let name = validate_bounded_text(&input.name, "name", MAX_CUSTOM_MODE_NAME_LEN)?;
    let prompt = validate_bounded_text(&input.prompt, "prompt", MAX_CUSTOM_MODE_PROMPT_LEN)?;
    let icon = validate_icon(&input.icon)?;
    let default_language = validate_language(input.default_language.as_deref())?;
    Ok(ValidatedCustomModeInput {
        name,
        prompt,
        icon,
        default_language,
    })
}

fn validate_bounded_text(raw: &str, field: &str, max_len: usize) -> Result<String> {
    let trimmed = raw.trim();
    let len = trimmed.chars().count();
    if len == 0 {
        return Err(AppError::invalid_input(format!(
            "Custom mode {field} is required"
        )));
    }
    if len > max_len {
        return Err(AppError::invalid_input(format!(
            "Custom mode {field} exceeds {max_len} characters"
        )));
    }
    Ok(trimmed.to_string())
}

fn validate_icon(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(DEFAULT_CUSTOM_MODE_ICON.to_string());
    }
    let valid = trimmed.len() <= MAX_CUSTOM_MODE_ICON_LEN
        && trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-');
    if !valid {
        return Err(AppError::invalid_input(
            "Custom mode icon must be 1-32 ASCII alphanumeric or hyphen characters",
        ));
    }
    Ok(trimmed.to_string())
}

fn validate_language(raw: Option<&str>) -> Result<Option<String>> {
    let Some(value) = raw else {
        return Ok(None);
    };
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let valid = trimmed.chars().count() <= MAX_CUSTOM_MODE_LANGUAGE_LEN
        && !trimmed.chars().any(char::is_control);
    if !valid {
        return Err(AppError::invalid_input(
            "Custom mode default_language must be at most 16 printable characters",
        ));
    }
    Ok(Some(trimmed.to_string()))
}

fn get_by_id(conn: &rusqlite::Connection, id: &str) -> Result<Option<CustomMode>> {
    let sql = format!("SELECT {SELECT_CUSTOM_MODE_COLUMNS} FROM custom_modes WHERE id = ?1");
    let mut stmt = conn.prepare(&sql)?;
    let mut rows = stmt.query_map([id], row_to_custom_mode)?;
    match rows.next() {
        Some(row) => Ok(Some(row?)),
        None => Ok(None),
    }
}

fn row_to_custom_mode(r: &rusqlite::Row) -> rusqlite::Result<CustomMode> {
    Ok(CustomMode {
        id: r.get(0)?,
        name: r.get(1)?,
        prompt: r.get(2)?,
        icon: r.get(3)?,
        default_language: r.get(4)?,
        sort_order: r.get(5)?,
        created_at: r.get(6)?,
        updated_at: r.get(7)?,
    })
}
