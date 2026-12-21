//! Transcription history CRUD + full-text search.

use serde::{Deserialize, Serialize};

use super::db::Database;
use crate::error::Result;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TranscriptionEntry {
    pub id: String,
    #[serde(default)]
    pub created_at: String,
    pub text_raw: String,
    pub text_formatted: String,
    #[serde(default = "default_lang")]
    pub source_lang: String,
    #[serde(default)]
    pub target_lang: Option<String>,
    #[serde(default = "default_mode")]
    pub mode: String,
    #[serde(default)]
    pub stt_engine: String,
    #[serde(default)]
    pub stt_confidence: Option<f32>,
    #[serde(default)]
    pub llm_engine: Option<String>,
    #[serde(default)]
    pub duration_ms: Option<i64>,
    #[serde(default)]
    pub word_count: i64,
    #[serde(default)]
    pub character_count: i64,
    #[serde(default)]
    pub is_pinned: bool,
    #[serde(default)]
    pub app_context: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub segments: Option<Vec<crate::stt::TranscriptSegment>>,
}

fn default_lang() -> String {
    "id".to_string()
}
fn default_mode() -> String {
    "dictation".to_string()
}

/// Filter for listing history.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HistoryFilter {
    pub mode: Option<String>,
    pub source_lang: Option<String>,
    pub pinned_only: Option<bool>,
    pub limit: Option<u32>,
    pub offset: Option<u32>,
}

/// Lifetime usage totals aggregated over the whole transcriptions table.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HistoryTotals {
    pub total_sessions: i64,
    pub total_words: i64,
    pub total_duration_ms: i64,
}

pub struct HistoryRepository<'a> {
    db: &'a Database,
}

impl<'a> HistoryRepository<'a> {
    pub fn new(db: &'a Database) -> Self {
        Self { db }
    }

    pub fn insert(&self, e: &TranscriptionEntry) -> Result<()> {
        let segments_json = serialize_segments(e.segments.as_deref())?;
        self.db.with_conn(|c| {
            c.execute(
                "INSERT INTO transcriptions
                 (id, text_raw, text_formatted, source_lang, target_lang, mode,
                  stt_engine, stt_confidence, llm_engine, duration_ms,
                  word_count, character_count, is_pinned, app_context, segments_json)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15)",
                rusqlite::params![
                    e.id,
                    e.text_raw,
                    e.text_formatted,
                    e.source_lang,
                    e.target_lang,
                    e.mode,
                    e.stt_engine,
                    e.stt_confidence,
                    e.llm_engine,
                    e.duration_ms,
                    e.word_count,
                    e.character_count,
                    e.is_pinned as i32,
                    e.app_context,
                    segments_json,
                ],
            )?;
            Ok(())
        })
    }

    pub fn list(&self, filter: &HistoryFilter) -> Result<Vec<TranscriptionEntry>> {
        self.db.with_conn(|c| {
            let mut sql =
                format!("SELECT {SELECT_TRANSCRIPTIONS_COLUMNS} FROM transcriptions t WHERE 1=1");
            append_filter_clauses(&mut sql, filter);
            query_with_filter(c, &sql, filter, None)
        })
    }

    /// Lifetime totals aggregated over the whole table — independent of the
    /// list `LIMIT` used for the paginated history view. Powers the usage
    /// dashboard so totals never silently cap or shrink as old rows scroll
    /// past the 100-row list window. File transcriptions are excluded: they
    /// are not the user's own dictation time or words.
    pub fn totals(&self) -> Result<HistoryTotals> {
        self.db.with_conn(|c| {
            let row = c.query_row(
                "SELECT COUNT(*),
                        COALESCE(SUM(word_count), 0),
                        COALESCE(SUM(duration_ms), 0)
                 FROM transcriptions
                 WHERE mode != 'file'",
                [],
                |r| {
                    Ok(HistoryTotals {
                        total_sessions: r.get(0)?,
                        total_words: r.get(1)?,
                        total_duration_ms: r.get(2)?,
                    })
                },
            )?;
            Ok(row)
        })
    }

    /// Return the total number of entries in the transcriptions table.
    pub fn count(&self) -> Result<i64> {
        self.db.with_conn(|c| {
            let count: i64 =
                c.query_row("SELECT COUNT(*) FROM transcriptions", [], |r| r.get(0))?;
            Ok(count)
        })
    }

    pub fn search(&self, query: &str, filter: &HistoryFilter) -> Result<Vec<TranscriptionEntry>> {
        self.db.with_conn(|c| {
            let mut sql = format!(
                "SELECT {SELECT_TRANSCRIPTIONS_COLUMNS} \
                 FROM transcriptions t \
                 JOIN transcriptions_fts f ON f.rowid = t.rowid \
                 WHERE transcriptions_fts MATCH :query"
            );
            append_filter_clauses(&mut sql, filter);
            let safe = sanitize_fts5(query);
            query_with_filter(c, &sql, filter, Some(&safe))
        })
    }

    pub fn get(&self, id: &str) -> Result<Option<TranscriptionEntry>> {
        self.db.with_conn(|c| {
            let sql = format!(
                "SELECT {SELECT_TRANSCRIPTIONS_COLUMNS} FROM transcriptions t WHERE t.id = ?1"
            );
            let mut stmt = c.prepare(&sql)?;
            let mut rows = stmt.query_map([id], row_to_entry)?;
            match rows.next() {
                Some(r) => Ok(Some(r?)),
                None => Ok(None),
            }
        })
    }

    pub fn set_pinned(&self, id: &str, pinned: bool) -> Result<()> {
        self.db.with_conn(|c| {
            c.execute(
                "UPDATE transcriptions SET is_pinned = ?1 WHERE id = ?2",
                rusqlite::params![pinned as i32, id],
            )?;
            Ok(())
        })
    }

    pub fn delete(&self, id: &str) -> Result<()> {
        self.db.with_conn(|c| {
            c.execute("DELETE FROM transcriptions WHERE id = ?1", [id])?;
            Ok(())
        })
    }

    /// Delete all history entries. When `keep_pinned` is true, pinned entries
    /// are preserved. Returns the number of rows removed.
    pub fn clear(&self, keep_pinned: bool) -> Result<usize> {
        self.db.with_conn(|c| {
            let n = if keep_pinned {
                c.execute("DELETE FROM transcriptions WHERE is_pinned = 0", [])?
            } else {
                c.execute("DELETE FROM transcriptions", [])?
            };
            Ok(n)
        })
    }

    /// Prune unpinned history older than the specified number of days.
    /// A `days` of `0` disables pruning: the SQL expression `'-0 days'` would
    /// otherwise match every row, deleting all unpinned history.
    pub fn prune_old_history(&self, days: u32) -> Result<usize> {
        if days == 0 {
            tracing::debug!("History pruning disabled (retention days = 0)");
            return Ok(0);
        }
        self.db.with_conn(|c| {
            let n = c.execute(
                "DELETE FROM transcriptions
                 WHERE is_pinned = 0
                   AND created_at < strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-' || ?1 || ' days')",
                rusqlite::params![days],
            )?;
            Ok(n)
        })
    }
}

/// Escape FTS5 special characters and operators from user input so queries
/// containing AND/OR/NOT/NEAR/*/etc. are treated as literal text.
/// Escape FTS5 special characters from user input and append `*` (prefix
/// wildcard) to each word so that partial input matches completed words.
///
/// `"menye"` → `"menye"*` which matches `menyesuaikan`, `menyebutkan`, etc.
fn sanitize_fts5(query: &str) -> String {
    // Characters that carry special meaning in FTS5 syntax.
    const SPECIAL: &[char] = &['"', '*', '^', '(', ')', ':', '~', ','];
    let cleaned: String = query.chars().filter(|c| !SPECIAL.contains(c)).collect();
    let words: Vec<&str> = cleaned.split_whitespace().collect();
    if words.is_empty() {
        "\"\"".to_string()
    } else {
        // `"` is already removed by the SPECIAL filter above, so each word is
        // safe to wrap directly in a quoted prefix token.
        words
            .iter()
            .map(|w| format!("\"{w}\"*"))
            .collect::<Vec<String>>()
            .join(" ")
    }
}

const SELECT_TRANSCRIPTIONS_COLUMNS: &str =
    "t.id, t.created_at, t.text_raw, t.text_formatted, t.source_lang, t.target_lang, \
     t.mode, t.stt_engine, t.stt_confidence, t.llm_engine, t.duration_ms, \
     t.word_count, t.character_count, t.is_pinned, t.app_context, t.segments_json";

fn append_filter_clauses(sql: &mut String, filter: &HistoryFilter) {
    if filter.mode.is_some() {
        sql.push_str(" AND t.mode = :mode");
    }
    if filter.source_lang.is_some() {
        sql.push_str(" AND t.source_lang = :lang");
    }
    if filter.pinned_only == Some(true) {
        sql.push_str(" AND t.is_pinned = 1");
    }
    // `t.id DESC` breaks ties on second-granularity `created_at` so offset
    // pagination never duplicates or skips rows at page boundaries (L-8).
    sql.push_str(" ORDER BY t.created_at DESC, t.id DESC LIMIT :limit OFFSET :offset");
}

fn query_with_filter(
    conn: &rusqlite::Connection,
    sql: &str,
    filter: &HistoryFilter,
    query: Option<&str>,
) -> Result<Vec<TranscriptionEntry>> {
    let limit = filter.limit.unwrap_or(100).min(10000) as i64;
    let offset = filter.offset.unwrap_or(0) as i64;
    let mut stmt = conn.prepare(sql)?;
    let mut params: Vec<(&str, &dyn rusqlite::ToSql)> = Vec::new();
    if let Some(ref q) = query {
        params.push((":query", q));
    }
    if let Some(ref mode) = filter.mode {
        params.push((":mode", mode));
    }
    if let Some(ref lang) = filter.source_lang {
        params.push((":lang", lang));
    }
    params.push((":limit", &limit));
    params.push((":offset", &offset));
    let rows = stmt.query_map(params.as_slice(), row_to_entry)?;
    Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
}

fn serialize_segments(
    segments: Option<&[crate::stt::TranscriptSegment]>,
) -> Result<Option<String>> {
    match segments {
        Some(segs) if !segs.is_empty() => Ok(Some(serde_json::to_string(segs)?)),
        _ => Ok(None),
    }
}

fn deserialize_segments(
    raw: Option<String>,
    entry_id: &str,
) -> Option<Vec<crate::stt::TranscriptSegment>> {
    let json = raw?;
    if json.trim().is_empty() {
        return None;
    }
    match serde_json::from_str::<Vec<crate::stt::TranscriptSegment>>(&json) {
        Ok(segs) if !segs.is_empty() => Some(segs),
        Ok(_) => None,
        Err(err) => {
            tracing::warn!("Ignoring invalid segments_json for transcription {entry_id}: {err}");
            None
        }
    }
}

fn row_to_entry(r: &rusqlite::Row) -> rusqlite::Result<TranscriptionEntry> {
    let id: String = r.get(0)?;
    let segments_raw: Option<String> = r.get(15)?;
    let segments = deserialize_segments(segments_raw, &id);
    Ok(TranscriptionEntry {
        id,
        created_at: r.get(1)?,
        text_raw: r.get(2)?,
        text_formatted: r.get(3)?,
        source_lang: r.get(4)?,
        target_lang: r.get(5)?,
        mode: r.get(6)?,
        stt_engine: r.get(7)?,
        stt_confidence: r.get(8)?,
        llm_engine: r.get(9)?,
        duration_ms: r.get(10)?,
        word_count: r.get(11)?,
        character_count: r.get(12)?,
        is_pinned: r.get::<_, i32>(13)? != 0,
        app_context: r.get(14)?,
        segments,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(id: &str, text: &str) -> TranscriptionEntry {
        TranscriptionEntry {
            id: id.to_string(),
            created_at: String::new(),
            text_raw: text.to_string(),
            text_formatted: text.to_string(),
            source_lang: "id".to_string(),
            target_lang: None,
            mode: "dictation".to_string(),
            stt_engine: "groq".to_string(),
            stt_confidence: Some(0.9),
            llm_engine: Some("rule_based".to_string()),
            duration_ms: Some(1000),
            word_count: text.split_whitespace().count() as i64,
            character_count: text.len() as i64,
            is_pinned: false,
            app_context: None,
            segments: None,
        }
    }

    #[test]
    fn insert_list_search_delete() {
        let db = Database::open_in_memory().unwrap();
        let repo = HistoryRepository::new(&db);
        repo.insert(&sample("a", "halo dunia voxitype")).unwrap();
        repo.insert(&sample("b", "selamat pagi")).unwrap();

        let all = repo.list(&HistoryFilter::default()).unwrap();
        assert_eq!(all.len(), 2);

        let found = repo.search("voxitype", &HistoryFilter::default()).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].id, "a");

        // Multi-word search (non-consecutive) should find the matching entry
        let found_multi = repo
            .search("halo voxitype", &HistoryFilter::default())
            .unwrap();
        assert_eq!(found_multi.len(), 1);
        assert_eq!(found_multi[0].id, "a");

        // Prefix search — partial word matches completed words
        let found_prefix = repo.search("voxi", &HistoryFilter::default()).unwrap();
        assert_eq!(found_prefix.len(), 1);
        assert_eq!(found_prefix[0].id, "a");

        let found_prefix = repo.search("hal", &HistoryFilter::default()).unwrap();
        assert_eq!(found_prefix.len(), 1);
        assert_eq!(found_prefix[0].id, "a");

        repo.set_pinned("a", true).unwrap();
        let pinned = repo
            .list(&HistoryFilter {
                pinned_only: Some(true),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(pinned.len(), 1);

        repo.delete("b").unwrap();
        assert_eq!(repo.list(&HistoryFilter::default()).unwrap().len(), 1);
    }

    #[test]
    fn totals_aggregate_over_full_table() {
        let db = Database::open_in_memory().unwrap();
        let repo = HistoryRepository::new(&db);

        // Empty table → all zeros (COALESCE guards the NULL SUM).
        let empty = repo.totals().unwrap();
        assert_eq!(empty.total_sessions, 0);
        assert_eq!(empty.total_words, 0);
        assert_eq!(empty.total_duration_ms, 0);

        // sample() has word_count = split_whitespace().count(), duration_ms = 1000.
        repo.insert(&sample("a", "satu dua tiga")).unwrap(); // 3 words
        repo.insert(&sample("b", "empat lima")).unwrap(); // 2 words

        let t = repo.totals().unwrap();
        assert_eq!(t.total_sessions, 2);
        assert_eq!(t.total_words, 5);
        assert_eq!(t.total_duration_ms, 2000);

        let mut file = sample("c", "rekaman rapat panjang");
        file.mode = "file".to_string();
        repo.insert(&file).unwrap();
        assert_eq!(repo.totals().unwrap().total_sessions, 2);
    }

    #[test]
    fn clear_respects_pinned() {
        let db = Database::open_in_memory().unwrap();
        let repo = HistoryRepository::new(&db);
        repo.insert(&sample("a", "satu")).unwrap();
        repo.insert(&sample("b", "dua")).unwrap();
        repo.insert(&sample("c", "tiga")).unwrap();
        repo.set_pinned("b", true).unwrap();

        // keep_pinned=true removes only unpinned entries.
        let removed = repo.clear(true).unwrap();
        assert_eq!(removed, 2);
        let remaining = repo.list(&HistoryFilter::default()).unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].id, "b");

        // FTS stays in sync after the bulk delete.
        assert_eq!(
            repo.search("satu", &HistoryFilter::default())
                .unwrap()
                .len(),
            0
        );

        // keep_pinned=false wipes everything.
        let removed = repo.clear(false).unwrap();
        assert_eq!(removed, 1);
        assert_eq!(repo.list(&HistoryFilter::default()).unwrap().len(), 0);
    }

    #[test]
    fn list_paginates_deterministically_on_same_timestamp() {
        // Drop the index to force a rowid scan instead of an index-ordered
        // scan, so the query's own tie-break must supply the stable order.
        let temp_dir =
            std::env::temp_dir().join(format!("voxitype_paging_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&temp_dir).unwrap();
        let db_path = temp_dir.join("voxitype.db");
        let db = Database::open(&db_path).unwrap();
        db.with_conn(|c| {
            c.execute("DROP INDEX IF EXISTS idx_transcriptions_created_at", [])?;
            Ok(())
        })
        .unwrap();
        let repo = HistoryRepository::new(&db);

        // Rows are inserted in ascending id order at one timestamp, so the
        // natural scan order is the reverse of the id DESC tie-break order.
        const ROW_COUNT: u32 = 10;
        for n in 0..ROW_COUNT {
            db.with_conn(|c| {
                c.execute(
                    "INSERT INTO transcriptions (id, created_at, text_raw, text_formatted)
                     VALUES (?1, '2026-01-01T00:00:00Z', 'x', 'x')",
                    [format!("row-{n}")],
                )?;
                Ok(())
            })
            .unwrap();
        }

        let mut expected: Vec<String> = (0..ROW_COUNT).map(|n| format!("row-{n}")).collect();
        expected.sort();
        expected.reverse();

        let mut actual = Vec::new();
        for offset in 0..ROW_COUNT {
            let page = repo
                .list(&HistoryFilter {
                    limit: Some(1),
                    offset: Some(offset),
                    ..Default::default()
                })
                .unwrap();
            assert_eq!(page.len(), 1, "offset {offset} must return exactly one row");
            actual.push(page[0].id.clone());
        }
        assert_eq!(
            actual, expected,
            "page sequence must follow id DESC with no duplicate or skipped row"
        );

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn count_returns_entry_count() {
        let db = Database::open_in_memory().unwrap();
        let repo = HistoryRepository::new(&db);
        assert_eq!(repo.count().unwrap(), 0);
        repo.insert(&sample("a", "satu")).unwrap();
        repo.insert(&sample("b", "dua")).unwrap();
        assert_eq!(repo.count().unwrap(), 2);
    }

    /// Insert a row with an explicit ancient timestamp so it falls outside any
    /// realistic retention window.
    fn insert_ancient(repo: &HistoryRepository, id: &str) {
        repo.db
            .with_conn(|c| {
                c.execute(
                    "INSERT INTO transcriptions (id, created_at, text_raw, text_formatted)
                     VALUES (?1, '2000-01-01T00:00:00Z', 'x', 'x')",
                    [id],
                )?;
                Ok(())
            })
            .unwrap();
    }

    #[test]
    fn prune_zero_days_is_disabled() {
        let db = Database::open_in_memory().unwrap();
        let repo = HistoryRepository::new(&db);
        insert_ancient(&repo, "old-1");
        insert_ancient(&repo, "old-2");

        assert_eq!(repo.prune_old_history(0).unwrap(), 0);
        assert_eq!(
            repo.count().unwrap(),
            2,
            "days = 0 must be treated as disabled, not delete-everything"
        );
    }

    #[test]
    fn prune_with_retention_days_deletes_ancient_unpinned_rows() {
        let db = Database::open_in_memory().unwrap();
        let repo = HistoryRepository::new(&db);
        insert_ancient(&repo, "old-1");
        // Pinned ancient rows are always preserved.
        insert_ancient(&repo, "old-pinned");
        repo.set_pinned("old-pinned", true).unwrap();
        // A fresh row is kept.
        repo.insert(&sample("fresh", "baru")).unwrap();

        assert_eq!(repo.prune_old_history(90).unwrap(), 1);
        let remaining = repo.list(&HistoryFilter::default()).unwrap();
        let ids: Vec<&str> = remaining.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids.len(), 2);
        assert!(ids.contains(&"old-pinned"));
        assert!(ids.contains(&"fresh"));
    }
}
