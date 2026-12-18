//! Custom dictionary CRUD + hotword listing.

use serde::{Deserialize, Serialize};

use super::db::Database;
use crate::error::{AppError, Result};

/// Sentinel language code for dictionary entries boosted across all STT languages.
pub const UNIVERSAL_LANGUAGE: &str = "all";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DictionaryEntry {
    pub id: String,
    pub word: String,
    #[serde(default)]
    pub pronunciation: Option<String>,
    #[serde(default = "default_category")]
    pub category: String,
    #[serde(default)]
    pub replacement: Option<String>,
    #[serde(default = "default_lang")]
    pub language: String,
    #[serde(default)]
    pub usage_count: i64,
    #[serde(default = "default_true")]
    pub is_active: bool,
}

fn default_category() -> String {
    "custom".to_string()
}
fn default_lang() -> String {
    "id".to_string()
}
fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DictFilter {
    pub category: Option<String>,
    pub language: Option<String>,
}

pub struct DictionaryRepository<'a> {
    db: &'a Database,
}

/// Bind the shared upsert parameters and run the statement. Kept as an
/// execute helper rather than a `Params` factory so the borrow of the
/// `is_active` conversion stays within the call.
fn execute_upsert(stmt: &mut rusqlite::Statement<'_>, e: &DictionaryEntry) -> Result<()> {
    stmt.execute(rusqlite::params![
        e.id,
        e.word,
        e.pronunciation,
        e.category,
        e.replacement,
        e.language,
        e.usage_count,
        e.is_active as i32,
    ])?;
    Ok(())
}

impl<'a> DictionaryRepository<'a> {
    pub fn new(db: &'a Database) -> Self {
        Self { db }
    }

    /// Upsert statement shared by single and batch writes. The conflict target
    /// must match the NOCASE unique index so casing variants collapse into one
    /// row.
    const UPSERT_SQL: &'static str = "INSERT INTO dictionary_entries
                   (id, word, pronunciation, category, replacement, language, usage_count, is_active)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8)
                 ON CONFLICT(word COLLATE NOCASE, language) DO UPDATE SET
                   pronunciation=excluded.pronunciation,
                   category=excluded.category,
                   replacement=excluded.replacement,
                   is_active=excluded.is_active,
                   updated_at=datetime('now')";

    /// Update an existing dictionary entry in place by `id`.
    ///
    /// Rejects renames that collide with another row under the
    /// `(word COLLATE NOCASE, language)` unique index instead of overwriting it,
    /// and reports missing ids explicitly.
    pub fn update_by_id(&self, e: &DictionaryEntry) -> Result<()> {
        let updated = self.db.with_conn(|c| {
            match c.execute(
                "UPDATE dictionary_entries
                 SET word = ?2, pronunciation = ?3, category = ?4, replacement = ?5, language = ?6, is_active = ?7, updated_at = datetime('now')
                 WHERE id = ?1",
                rusqlite::params![
                    e.id,
                    e.word,
                    e.pronunciation,
                    e.category,
                    e.replacement,
                    e.language,
                    e.is_active as i32,
                ],
            ) {
                Ok(count) => Ok(count),
                Err(rusqlite::Error::SqliteFailure(err, _))
                    if err.code == rusqlite::ErrorCode::ConstraintViolation =>
                {
                    Err(AppError::invalid_input(
                        "Dictionary word already exists for this language",
                    ))
                }
                Err(err) => Err(err.into()),
            }
        })?;
        if updated == 0 {
            return Err(AppError::invalid_input("Dictionary entry not found"));
        }
        Ok(())
    }

    pub fn upsert(&self, e: &DictionaryEntry) -> Result<()> {
        self.db.with_conn(|c| {
            let mut stmt = c.prepare(Self::UPSERT_SQL)?;
            execute_upsert(&mut stmt, e)
        })
    }

    /// Upsert a batch of entries in a single transaction. Returns the number
    /// of rows actually written: within-batch duplicates collapse via the
    /// NOCASE upsert, so this counts distinct `(word, language)` keys rather
    /// than reporting `entries.len()`. The word is ASCII-lowercased because
    /// SQLite's `NOCASE` collation folds ASCII letters only, matching the
    /// unique index exactly. (Summing the per-statement row counts would
    /// over-report: the `DO UPDATE` branch of an upsert also counts as a
    /// changed row.)
    pub fn upsert_many(&self, entries: &[DictionaryEntry]) -> Result<u32> {
        let mut keys = std::collections::HashSet::with_capacity(entries.len());
        let rows_written = entries
            .iter()
            .filter(|entry| keys.insert((entry.word.to_ascii_lowercase(), entry.language.clone())))
            .count() as u32;

        self.db.with_conn(|c| {
            let tx = c.unchecked_transaction()?;
            {
                let mut stmt = tx.prepare(Self::UPSERT_SQL)?;
                for entry in entries {
                    execute_upsert(&mut stmt, entry)?;
                }
            }
            tx.commit()?;
            Ok(rows_written)
        })
    }

    pub fn get_all(&self, filter: &DictFilter) -> Result<Vec<DictionaryEntry>> {
        self.db.with_conn(|c| {
            let mut sql = String::from(
                "SELECT id, word, pronunciation, category, replacement, language, usage_count, is_active
                 FROM dictionary_entries WHERE 1=1",
            );
            if filter.category.is_some() {
                sql.push_str(" AND category = :cat");
            }
            if filter.language.is_some() {
                sql.push_str(" AND language = :lang");
            }
            sql.push_str(" ORDER BY word COLLATE NOCASE ASC");

            let mut stmt = c.prepare(&sql)?;
            let cat = filter.category.clone().unwrap_or_default();
            let lang = filter.language.clone().unwrap_or_default();
            let mut params: Vec<(&str, &dyn rusqlite::ToSql)> = Vec::new();
            if filter.category.is_some() {
                params.push((":cat", &cat));
            }
            if filter.language.is_some() {
                params.push((":lang", &lang));
            }
            let rows = stmt.query_map(params.as_slice(), row_to_entry)?;
            Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
        })
    }

    pub fn delete(&self, id: &str) -> Result<()> {
        self.db.with_conn(|c| {
            c.execute("DELETE FROM dictionary_entries WHERE id = ?1", [id])?;
            Ok(())
        })
    }

    /// Active words, used to bias STT (hotword prompt).
    pub fn get_hotwords(&self) -> Result<Vec<String>> {
        self.db.with_conn(|c| {
            let mut stmt = c.prepare("SELECT word FROM dictionary_entries WHERE is_active = 1")?;
            let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
            Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
        })
    }

    /// Active words for a specific language, used to bias STT without
    /// introducing cross-language interference when the target language is
    /// known.
    pub fn get_hotwords_by_language(&self, language: &str) -> Result<Vec<String>> {
        self.db.with_conn(|c| {
            let mut stmt = c.prepare(
                "SELECT word FROM dictionary_entries WHERE is_active = 1 AND language = ?1",
            )?;
            let rows = stmt.query_map([language], |r| r.get::<_, String>(0))?;
            Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
        })
    }

    /// Active hotwords for an STT request: always includes Universal (`"all"`)
    /// words; on `"auto"` includes language-specific entries only when
    /// `include_all_on_auto` is true.
    pub fn get_hotwords_for_stt(
        &self,
        language: &str,
        include_all_on_auto: bool,
    ) -> Result<Vec<String>> {
        let lang = language.trim();
        let is_auto = lang.is_empty() || lang.eq_ignore_ascii_case("auto");
        self.db.with_conn(|c| {
            let sql = if is_auto && include_all_on_auto {
                "SELECT DISTINCT word FROM dictionary_entries \
                 WHERE is_active = 1 ORDER BY word COLLATE NOCASE ASC"
            } else {
                "SELECT DISTINCT word FROM dictionary_entries \
                 WHERE is_active = 1 AND (language = ?1 OR language = ?2) \
                 ORDER BY word COLLATE NOCASE ASC"
            };
            let mut stmt = c.prepare(sql)?;
            let target = if is_auto { UNIVERSAL_LANGUAGE } else { lang };
            let params: &[&dyn rusqlite::ToSql] = if is_auto && include_all_on_auto {
                &[]
            } else {
                &[&target, &UNIVERSAL_LANGUAGE]
            };
            let rows = stmt.query_map(params, |r| r.get::<_, String>(0))?;
            Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
        })
    }

    /// Active entries that define a non-empty replacement, as `(word, replacement)`.
    pub fn get_replacements(&self) -> Result<Vec<(String, String)>> {
        self.db.with_conn(|c| {
            let mut stmt = c.prepare(
                "SELECT word, replacement FROM dictionary_entries
                 WHERE is_active = 1 AND replacement IS NOT NULL AND replacement <> ''",
            )?;
            let rows =
                stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
            Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
        })
    }

    /// Toggle the active flag for an entry.
    pub fn set_active(&self, id: &str, active: bool) -> Result<()> {
        self.db.with_conn(|c| {
            c.execute(
                "UPDATE dictionary_entries SET is_active = ?2, updated_at = datetime('now')
                 WHERE id = ?1",
                rusqlite::params![id, active as i32],
            )?;
            Ok(())
        })
    }
}

/// Apply `(word -> replacement)` substitutions to `text`.
///
/// Matching is case-insensitive and bounded by non-alphanumeric characters so
/// "JS" replaces the standalone token but not the "js" inside "jsx".
pub fn apply_replacements(text: &str, replacements: &[(String, String)]) -> String {
    let mut out = text.to_string();
    for (word, replacement) in replacements {
        if word.is_empty() {
            continue;
        }
        out = replace_word_ci(&out, word, replacement);
    }
    out
}

fn replace_word_ci(haystack: &str, needle: &str, replacement: &str) -> String {
    let needle_lower = needle.to_lowercase();
    if needle_lower.is_empty() {
        return haystack.to_string();
    }

    // Lowercase the haystack while recording, for every byte offset in the
    // lowercased string, the corresponding byte offset in the original. We
    // search in the lowercased text but slice the original, so this mapping is
    // required to stay panic-free when lowercasing changes byte lengths (e.g.
    // 'İ' -> "i̇" is 2 -> 3 bytes). Without it, offsets from the lowercased
    // string can land out of bounds or mid-UTF-8-char in the original.
    let mut hay_lower = String::with_capacity(haystack.len());
    let mut offsets: Vec<usize> = Vec::with_capacity(haystack.len() + 1);
    for (orig_off, ch) in haystack.char_indices() {
        for lc in ch.to_lowercase() {
            for _ in 0..lc.len_utf8() {
                offsets.push(orig_off);
            }
            hay_lower.push(lc);
        }
    }
    offsets.push(haystack.len()); // sentinel for end-of-string

    let mut result = String::with_capacity(haystack.len());
    let mut cursor = 0usize; // byte offset into `hay_lower`

    while let Some(rel) = hay_lower[cursor..].find(&needle_lower) {
        let lstart = cursor + rel;
        let lend = lstart + needle_lower.len();
        let ostart = offsets[lstart];
        let oend = offsets[lend];

        let before_ok = ostart == 0
            || !haystack[..ostart]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_alphanumeric());
        let after_ok = oend == haystack.len()
            || !haystack[oend..]
                .chars()
                .next()
                .is_some_and(|c| c.is_alphanumeric());

        result.push_str(&haystack[offsets[cursor]..ostart]);
        if before_ok && after_ok {
            result.push_str(replacement);
        } else {
            result.push_str(&haystack[ostart..oend]);
        }
        cursor = lend;
    }
    result.push_str(&haystack[offsets[cursor]..]);
    result
}

fn row_to_entry(r: &rusqlite::Row) -> rusqlite::Result<DictionaryEntry> {
    Ok(DictionaryEntry {
        id: r.get(0)?,
        word: r.get(1)?,
        pronunciation: r.get(2)?,
        category: r.get(3)?,
        replacement: r.get(4)?,
        language: r.get(5)?,
        usage_count: r.get(6)?,
        is_active: r.get::<_, i32>(7)? != 0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upsert_and_hotwords() {
        let db = Database::open_in_memory().unwrap();
        let repo = DictionaryRepository::new(&db);
        repo.upsert(&DictionaryEntry {
            id: "1".into(),
            word: "VoxiType".into(),
            pronunciation: None,
            category: "custom".into(),
            replacement: None,
            language: "id".into(),
            usage_count: 0,
            is_active: true,
        })
        .unwrap();

        let hot = repo.get_hotwords().unwrap();
        assert_eq!(hot, vec!["VoxiType".to_string()]);

        assert_eq!(repo.get_all(&DictFilter::default()).unwrap().len(), 1);
        repo.delete("1").unwrap();
        assert!(repo.get_all(&DictFilter::default()).unwrap().is_empty());
    }

    #[test]
    fn replacements_are_word_bounded_and_case_insensitive() {
        let reps = vec![
            ("js".to_string(), "JavaScript".to_string()),
            ("voxitype".to_string(), "VoxiType".to_string()),
        ];
        // "js" replaced, but "jsx" left intact.
        let out = apply_replacements("i love js and jsx in voxitype", &reps);
        assert_eq!(out, "i love JavaScript and jsx in VoxiType");
    }

    #[test]
    fn replacements_handle_punctuation_boundaries() {
        let reps = vec![("api".to_string(), "API".to_string())];
        assert_eq!(
            apply_replacements("the api, please", &reps),
            "the API, please"
        );
    }

    #[test]
    fn replacements_survive_length_changing_lowercase() {
        // 'İ' (U+0130) lowercases to "i̇" (2 bytes -> 3 bytes). A naive
        // implementation that derives offsets from the lowercased string but
        // slices the original panics here. Must not panic and must still
        // replace the surrounding word.
        let reps = vec![("hello".to_string(), "hi".to_string())];
        let out = apply_replacements("İ hello world", &reps);
        assert_eq!(out, "İ hi world");
    }

    #[test]
    fn hotwords_filtered_by_language() {
        let db = Database::open_in_memory().unwrap();
        let repo = DictionaryRepository::new(&db);
        repo.upsert(&DictionaryEntry {
            id: "1".into(),
            word: "halo".into(),
            pronunciation: None,
            category: "custom".into(),
            replacement: None,
            language: "id".into(),
            usage_count: 0,
            is_active: true,
        })
        .unwrap();
        repo.upsert(&DictionaryEntry {
            id: "2".into(),
            word: "hello".into(),
            pronunciation: None,
            category: "custom".into(),
            replacement: None,
            language: "en".into(),
            usage_count: 0,
            is_active: true,
        })
        .unwrap();
        assert_eq!(repo.get_hotwords_by_language("id").unwrap(), vec!["halo"]);
        assert_eq!(repo.get_hotwords_by_language("en").unwrap(), vec!["hello"]);
        assert!(repo.get_hotwords_by_language("fr").unwrap().is_empty());
    }

    #[test]
    fn upsert_many_dedupes_case_insensitively_in_one_batch() {
        let db = Database::open_in_memory().unwrap();
        let repo = DictionaryRepository::new(&db);
        let first = DictionaryEntry {
            id: "1".into(),
            word: "js".into(),
            pronunciation: None,
            category: "custom".into(),
            replacement: Some("JavaScript".into()),
            language: "id".into(),
            usage_count: 0,
            is_active: true,
        };
        let second = DictionaryEntry {
            id: "2".into(),
            word: "JS".into(),
            replacement: Some("JavaScript ES2020".into()),
            ..first.clone()
        };

        assert_eq!(repo.upsert_many(&[first, second]).unwrap(), 1);

        let all = repo.get_all(&DictFilter::default()).unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].word, "js");
        assert_eq!(all[0].replacement.as_deref(), Some("JavaScript ES2020"));
    }

    #[test]
    fn upsert_many_reports_rows_actually_written() {
        let db = Database::open_in_memory().unwrap();
        let repo = DictionaryRepository::new(&db);
        let entry = |id: &str, word: &str| DictionaryEntry {
            id: id.into(),
            word: word.into(),
            pronunciation: None,
            category: "custom".into(),
            replacement: None,
            language: "id".into(),
            usage_count: 0,
            is_active: true,
        };

        // Three distinct words -> three rows written.
        assert_eq!(
            repo.upsert_many(&[entry("1", "alpha"), entry("2", "beta"), entry("3", "gamma"),])
                .unwrap(),
            3
        );

        // "Hello" and "hello" collapse into one row: one row written.
        assert_eq!(
            repo.upsert_many(&[entry("4", "Hello"), entry("5", "hello")])
                .unwrap(),
            1
        );
        assert_eq!(repo.get_all(&DictFilter::default()).unwrap().len(), 4);
    }

    #[test]
    fn upsert_same_word_different_case_updates_existing() {
        let db = Database::open_in_memory().unwrap();
        let repo = DictionaryRepository::new(&db);
        repo.upsert(&DictionaryEntry {
            id: "1".into(),
            word: "js".into(),
            pronunciation: None,
            category: "custom".into(),
            replacement: Some("JavaScript".into()),
            language: "id".into(),
            usage_count: 0,
            is_active: true,
        })
        .unwrap();
        repo.upsert(&DictionaryEntry {
            id: "2".into(),
            word: "JS".into(),
            pronunciation: None,
            category: "custom".into(),
            replacement: Some("JavaScript ES2020".into()),
            language: "id".into(),
            usage_count: 0,
            is_active: true,
        })
        .unwrap();

        let all = repo.get_all(&DictFilter::default()).unwrap();
        assert_eq!(all.len(), 1, "casing variants must collapse to one row");
        // The second upsert updated the existing row (original word kept).
        assert_eq!(all[0].replacement.as_deref(), Some("JavaScript ES2020"));
    }

    #[test]
    fn replacement_and_active_toggle() {
        let db = Database::open_in_memory().unwrap();
        let repo = DictionaryRepository::new(&db);
        repo.upsert(&DictionaryEntry {
            id: "1".into(),
            word: "js".into(),
            pronunciation: None,
            category: "custom".into(),
            replacement: Some("JavaScript".into()),
            language: "id".into(),
            usage_count: 0,
            is_active: true,
        })
        .unwrap();
        assert_eq!(repo.get_replacements().unwrap().len(), 1);
        repo.set_active("1", false).unwrap();
        assert!(repo.get_replacements().unwrap().is_empty());
        assert!(repo.get_hotwords().unwrap().is_empty());
    }

    #[test]
    fn update_by_id_updates_word_casing_and_rejects_duplicate_collision() {
        let db = Database::open_in_memory().unwrap();
        let repo = DictionaryRepository::new(&db);
        repo.upsert(&DictionaryEntry {
            id: "1".into(),
            word: "voxitype".into(),
            pronunciation: None,
            category: "custom".into(),
            replacement: Some("VoxiType".into()),
            language: "en".into(),
            usage_count: 0,
            is_active: true,
        })
        .unwrap();
        repo.upsert(&DictionaryEntry {
            id: "2".into(),
            word: "kubernetes".into(),
            pronunciation: None,
            category: "custom".into(),
            replacement: Some("K8s".into()),
            language: "en".into(),
            usage_count: 0,
            is_active: true,
        })
        .unwrap();

        // Changing ASCII capitalization on the same row updates `word` in place.
        repo.update_by_id(&DictionaryEntry {
            id: "1".into(),
            word: "VoxiType".into(),
            pronunciation: None,
            category: "custom".into(),
            replacement: Some("VoxiType App".into()),
            language: "en".into(),
            usage_count: 0,
            is_active: true,
        })
        .unwrap();

        // Attempting to rename row 1 onto existing row 2 ("KUBERNETES") must fail
        // without overwriting row 2 or deleting row 1.
        let collision_err = repo
            .update_by_id(&DictionaryEntry {
                id: "1".into(),
                word: "KUBERNETES".into(),
                pronunciation: None,
                category: "custom".into(),
                replacement: Some("Clobbered".into()),
                language: "en".into(),
                usage_count: 0,
                is_active: true,
            })
            .unwrap_err();
        assert_eq!(collision_err.code, crate::error::ErrorCode::InvalidInput);

        let missing_err = repo
            .update_by_id(&DictionaryEntry {
                id: "missing".into(),
                word: "other".into(),
                pronunciation: None,
                category: "custom".into(),
                replacement: None,
                language: "en".into(),
                usage_count: 0,
                is_active: true,
            })
            .unwrap_err();
        assert_eq!(missing_err.code, crate::error::ErrorCode::InvalidInput);

        let all = repo.get_all(&DictFilter::default()).unwrap();
        assert_eq!(all.len(), 2);
        let row1 = all.iter().find(|e| e.id == "1").unwrap();
        let row2 = all.iter().find(|e| e.id == "2").unwrap();
        assert_eq!(row1.word, "VoxiType");
        assert_eq!(row1.replacement.as_deref(), Some("VoxiType App"));
        assert_eq!(row2.word, "kubernetes");
        assert_eq!(row2.replacement.as_deref(), Some("K8s"));
    }
}
