//! Running a saved query over the `nodes` table.
//!
//! The grammar is `docs/query-grammar.md`; this runner is its §5.2.
//!
//! The search bar answers "which notes mention this"; a query answers "which
//! notes *are* this" — every task still open, every meeting note from last
//! month, every project over budget. The difference is that the second reads
//! frontmatter as data rather than as words, and returns columns rather than
//! snippets.
//!
//! # How the two halves divide the work
//!
//! Structure is SQL over `nodes`: types, tags, property equalities and
//! comparisons, ordering, the limit. Free text stays with FTS5, which already
//! knows about tone marks, `đ`, and BM25 — so a query carrying words asks the
//! index for the ids that match them and constrains the SQL to those.
//!
//! Neither half is asked to do the other's job, and there is one place each
//! kind of matching is defined.

use std::time::Instant;

use serde::Serialize;

use super::DbBridge;
use crate::error::{AppError, AppResult};
use crate::query::{Expr, Field, Query, Term, Value};
use crate::refusal::Refusal;
use crate::search::{json_path_for, MAX_QUERY_LIMIT, SORTABLE_COLUMNS};

/// One matching note, with the values the query asked to see.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct QueryRow {
    pub id: String,
    pub node_type: String,
    pub title: String,
    /// One entry per column, in the order the columns were requested.
    pub cells: Vec<String>,
    /// What a click should open, when that is not the row's own id.
    ///
    /// A node's id *is* the thing to open, so this stays empty for them. An
    /// event's id is `path#kind#n` and opens nothing — but it has to stay the
    /// id, because a view keys rows by it and one note holds several events.
    /// See `timeline::query`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open: Option<String>,
    /// The last day a timeline row covers, when it covers more than one.
    ///
    /// A row's day column says when it began. Three years at university, or a
    /// job still going, began long before a "last year" window — and a window
    /// read off the start alone left them out of the very years they filled.
    /// Carried beside the cells rather than as one, so it is there whichever
    /// columns were asked for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct QueryResult {
    /// The columns actually shown, after unusable names were dropped.
    pub columns: Vec<String>,
    pub rows: Vec<QueryRow>,
    /// How many nodes match, ignoring `limit`.
    ///
    /// A real count, not `rows.len()`. It was the latter until an assistant
    /// asked `type:task limit:1` in order to read this number and told the
    /// user they had two tasks out of a hundred and twenty-six: the read
    /// fetched `limit + 1` rows as a cheap "there is more" signal, and every
    /// comment around it — including the one on this field — described that
    /// signal as a count.
    pub total: usize,
    pub query_time_ms: u64,
    /// Something the answer has to admit about itself.
    ///
    /// §8: a pipeline runs over rows already in hand, so the filter half stops
    /// at an internal ceiling. A count over the first five thousand events is
    /// a fine answer; a count over the first five thousand **presented as a
    /// count** is not. So when the ceiling bites, the answer carries a
    /// sentence saying so. No screen shows it yet (§10).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// A string, as a bound parameter.
fn text(value: &str) -> rusqlite::types::Value {
    rusqlite::types::Value::Text(value.to_string())
}

/// A comparison value bound with the type it is written in.
///
/// This is not a nicety. `json_extract` hands back a JSON number as an
/// SQLite integer, and SQLite sorts every integer before every string — so
/// `priority > '3'` bound as text is false for a priority of 5, and
/// `priority:>3` quietly matched nothing at all.
///
/// Dates stay text on purpose: `2026-09-01` compares correctly as a string,
/// and there is nothing to gain by taking it apart.
fn is_bare_day(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() == 10
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && bytes.iter().enumerate().all(|(i, b)| i == 4 || i == 7 || b.is_ascii_digit())
}

fn comparable(value: &str) -> rusqlite::types::Value {
    if let Ok(i) = value.parse::<i64>() {
        return rusqlite::types::Value::Integer(i);
    }
    if let Ok(f) = value.parse::<f64>() {
        return rusqlite::types::Value::Real(f);
    }
    rusqlite::types::Value::Text(value.to_string())
}

/// Columns a table falls back to when the query names none.
const DEFAULT_COLUMNS: &[&str] = &["title", "updated_at"];

/// The SQL for ordering by a name, which is either a node column or a
/// frontmatter key.
///
/// Both halves are safe by construction: the first is a fixed list, and the
/// second goes through `json_path_for`, which admits nothing but a plain key.
fn order_expression(key: &str) -> Option<String> {
    value_expression(key)
}

/// The SQL for reading a name, whether it is a node column or a frontmatter key.
///
/// # The bug this closes
///
/// `order_expression` already knew that `updated_at` is a column and not
/// frontmatter, so `sort:-updated_at` has always worked. The three filter sites
/// below went straight to `json_path_for`, which builds `$.updated_at` and
/// looks for it inside the properties JSON — where it has never been.
///
/// So `updated_at:>2026-09-01` matched nothing. Not an error, not a warning:
/// an empty result, from a query that reads as though it should work, on the
/// most obvious question anybody would ask a vault — *what changed this week*.
/// A filter that quietly finds nothing is worse than one that refuses, because
/// the answer it produces is "you have nothing" rather than "I cannot ask
/// that".
///
/// One resolver for both, so a name can never mean one thing to sorting and
/// another to filtering again.
fn value_expression(key: &str) -> Option<String> {
    match key {
        "type" => Some("node_type".to_string()),
        "path" => Some("id".to_string()),
        k if SORTABLE_COLUMNS.contains(&k) => Some(k.to_string()),
        k => json_path_for(k).map(|path| format!("json_extract(properties, '{path}')")),
    }
}

/// A frontmatter value as a table cell.
///
/// Arrays are joined rather than printed as JSON — `tags` is the common case,
/// and `["work","urgent"]` in a table cell is punctuation, not information.
fn cell_text(value: Option<&serde_json::Value>) -> String {
    match value {
        None | Some(serde_json::Value::Null) => String::new(),
        Some(serde_json::Value::String(s)) => s.clone(),
        Some(serde_json::Value::Bool(b)) => b.to_string(),
        Some(serde_json::Value::Number(n)) => n.to_string(),
        Some(serde_json::Value::Array(items)) => items
            .iter()
            .map(|v| cell_text(Some(v)))
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(", "),
        Some(other) => other.to_string(),
    }
}

/// Building the `WHERE` clause of a question, one branch at a time.
///
/// A flat struct could only ever say "all of these", so the old builder
/// appended ` AND …` per field and that was the whole of boolean logic. A
/// tree can say "either of these", and that means the clause has to be built
/// the way the tree is shaped rather than as a list.
struct Where {
    params: Vec<rusqlite::types::Value>,
    title_only: bool,
}

impl Where {
    /// The next placeholder, `?N`. Numbered rather than `?` so a fragment can
    /// be built in any order and still bind what it meant to.
    fn bind(&mut self, value: rusqlite::types::Value) -> String {
        self.params.push(value);
        format!("?{}", self.params.len())
    }

    /// One branch of the tree as a SQL condition.
    fn condition(&mut self, expr: &Expr) -> AppResult<String> {
        Ok(match expr {
            Expr::Term(term) => self.term(term)?,
            // `NOT` is not SQL's `NOT`, and the difference is the whole reason
            // `-status:done` was ever written as `IS NULL OR <>`.
            //
            // A comparison against a missing frontmatter key is NULL, and
            // `NOT NULL` is NULL, which the WHERE clause throws away. So a task
            // that never had a status would be excluded by "not done" — the
            // opposite of what the words mean. Treating "unknown" as "not
            // true" is what a person means by "not", and it is one rule here
            // instead of a special case at every negatable field.
            Expr::Not(inner) => {
                let inner = self.condition(inner)?;
                format!("COALESCE({inner}, 0) = 0")
            }
            Expr::And(branches) if branches.is_empty() => "1".to_string(),
            Expr::And(branches) => self.join(branches, " AND ")?,
            Expr::Or(branches) if branches.is_empty() => "0".to_string(),
            Expr::Or(branches) => self.join(branches, " OR ")?,
        })
    }

    fn join(&mut self, branches: &[Expr], with: &str) -> AppResult<String> {
        let mut parts = Vec::with_capacity(branches.len());
        for branch in branches {
            parts.push(self.condition(branch)?);
        }
        Ok(format!("({})", parts.join(with)))
    }

    /// One condition as SQL over `nodes`.
    fn term(&mut self, term: &Term) -> AppResult<String> {
        Ok(match (&term.field, &term.value) {
            (Field::Kind, Value::Text(kind)) => {
                format!("node_type = {}", self.bind(text(kind)))
            }
            (Field::Status, Value::Text(status)) => {
                let at = self.bind(text(&status.to_lowercase()));
                format!("vlower(CAST(json_extract(properties, '$.status') AS TEXT)) = {at}")
            }
            // `tags` is usually an array and occasionally a bare string, so it
            // is wrapped into an array either way rather than handled twice.
            (Field::Tag, Value::Text(tag)) => {
                let at = self.bind(text(&tag.to_lowercase()));
                format!(
                    "EXISTS (SELECT 1 FROM json_each(
                        CASE WHEN json_type(properties, '$.tags') = 'array'
                             THEN json_extract(properties, '$.tags')
                             ELSE json_array(json_extract(properties, '$.tags')) END
                     ) WHERE vlower(CAST(value AS TEXT)) = {at})"
                )
            }
            (Field::Prop(key), Value::Text(value)) => {
                let Some(read) = value_expression(key) else {
                    // Not a key any question can ask about, so there is nothing
                    // to compare — and nothing of the person's text reaches the
                    // SQL either, which is the point of the check.
                    log::warn!("query: ignoring a filter on unusable key '{key}'");
                    return Ok("1".to_string());
                };
                // A boolean has three spellings by the time it reaches here, and
                // somebody writing `pinned:true` means all of them.
                //
                // `json_extract` hands a JSON boolean back as the integer 1 or
                // 0, so casting it to text gives `'1'` — which matched nothing
                // and said nothing about it. On top of that, a writer that
                // stringified its booleans leaves `'true'` in the file. So the
                // comparison is made against the word and its number, and only
                // for the two words that have one.
                match value.to_lowercase().as_str() {
                    word @ ("true" | "false") => {
                        let digit = if word == "true" { "1" } else { "0" };
                        let (a, b) = (self.bind(text(word)), self.bind(text(digit)));
                        format!("vlower(CAST({read} AS TEXT)) IN ({a}, {b})")
                    }
                    other => {
                        let at = self.bind(text(other));
                        format!("vlower(CAST({read} AS TEXT)) = {at}")
                    }
                }
            }
            (Field::Prop(key), Value::Compare(op, value)) => {
                let Some(read) = value_expression(key) else {
                    log::warn!("query: ignoring a comparison on unusable key '{key}'");
                    return Ok("1".to_string());
                };
                // The columns hold UTC instants, and `2026-09-01` means that
                // day where the person is. Compared as text it would be
                // Greenwich's.
                let value = if matches!(read.as_str(), "created_at" | "updated_at")
                    && is_bare_day(value)
                {
                    crate::utils::timestamp::normalize(value)
                } else {
                    value.clone()
                };
                // The operator comes from a fixed set; only the value is bound.
                let at = self.bind(comparable(&value));
                format!("{read} {} {at}", op.as_sql())
            }
            // `when:` — one word for both sources (§3.4).
            //
            // A note's day is the `date` it carries, and failing that the day
            // it was made. Two conditions rather than a `COALESCE` because they
            // are not the same kind of value: `date` is a written day and
            // `created_at` is an instant in UTC, so the same local day is a
            // different string in each.
            (Field::When, Value::Text(written)) => {
                let span = crate::timeline::when::parse(written).ok_or_else(|| {
                    AppError::Refused(Refusal::not_a_time(
                        written,
                        crate::timeline::when::HOW_TO_WRITE_ONE,
                    ))
                })?;
                let iso = crate::timeline::when::iso;
                let day = "CAST(json_extract(properties, '$.date') AS TEXT)";
                let from = self.bind(text(&iso(span.from)));
                let to = self.bind(text(&iso(span.to)));
                let made_from =
                    self.bind(text(&crate::utils::timestamp::normalize(&iso(span.from))));
                // The morning after the last day, so the whole of it is
                // included however late in it a note was written.
                let made_to = self.bind(text(&crate::utils::timestamp::normalize(&iso(
                    span.to.succ_opt().unwrap_or(span.to),
                ))));
                format!(
                    "(CASE WHEN {day} IS NOT NULL AND {day} <> ''
                           THEN substr({day}, 1, 10) BETWEEN {from} AND {to}
                           ELSE created_at >= {made_from} AND created_at < {made_to}
                      END)"
                )
            }
            // This day in other years, read off whichever day the note has —
            // the one it carries, or the one it was made on.
            (Field::SameDay, Value::Text(written_day)) => {
                let day = crate::timeline::when::same_day_as(written_day).ok_or_else(|| {
                    AppError::Refused(Refusal::not_an_anniversary(
                        written_day,
                        crate::timeline::when::HOW_TO_WRITE_ONE,
                    ))
                })?;
                let written = "CAST(json_extract(properties, '$.date') AS TEXT)";
                let at = self.bind(text(&day));
                format!(
                    "(CASE WHEN {written} IS NOT NULL AND {written} <> ''
                           THEN substr({written}, 6, 5) = {at}
                           ELSE strftime('%m-%d', created_at) = {at}
                      END)"
                )
            }
            // Words are the index's business, asked as a subquery rather than
            // as a separate round trip. One definition of "matches this word"
            // — the one that folds tone marks and knows about `đ` — and it
            // composes: a word can now sit inside an `OR` or under a `NOT`,
            // which narrowing the whole question to a list of ids could not do.
            (Field::Text, Value::Text(word)) => {
                let at = self.bind(text(&crate::db::search::fts_match_for(
                    word,
                    self.title_only,
                )));
                format!("id IN (SELECT item_id FROM search_index WHERE search_index MATCH {at})")
            }
            // A field belongs to a source, the way a column belongs to a table
            // (§3.3). Reaching here with one of the timeline's roles means the
            // question said `nodes` out loud — otherwise those words would have
            // chosen the other table themselves — so it is answered with a
            // sentence rather than dropped on the floor.
            (field, _) => {
                return Err(AppError::Refused(Refusal::event_field_on_nodes(
                    field.written(),
                )))
            }
        })
    }
}

impl DbBridge {
    /// Notes matching a query, with the columns it asked for.
    pub fn run_node_query(&self, query: &Query) -> AppResult<QueryResult> {
        let start = Instant::now();

        if let Some(why) = query.refused.first() {
            return Err(AppError::Refused(why.clone()));
        }

        if query.asks_nothing() {
            return Err(AppError::Refused(Refusal::nothing_to_match()));
        }

        let mut build = Where {
            params: Vec::new(),
            title_only: query.title_only,
        };
        let condition = build.condition(&query.filter)?;
        let params = build.params;

        // Built on its own so the count and the page ask the same question.
        // `total` used to be whatever the paged read happened to return, which
        // is a different number from "how many match" whenever a limit bites.
        let mut sql = format!(
            "FROM nodes WHERE ({condition}){}",
            crate::db::internal::unless_asked_for(query)
        );

        // How many match, before any limit. One extra statement over the same
        // WHERE clause, which is what makes `total` an answer rather than a
        // hint — see the doc comment on the field.
        let total: usize = self
            .conn()
            .query_row(
                &format!("SELECT COUNT(*) {sql}"),
                rusqlite::params_from_iter(params.iter()),
                |row| row.get::<_, i64>(0),
            )
            .map_err(|e| AppError::General(format!("Query count error: {e}")))?
            as usize;

        // Newest first when nothing else is asked for, matching the note list.
        let order = query
            .sort
            .as_ref()
            .and_then(|s| order_expression(&s.key).map(|expr| (expr, s.descending)))
            .unwrap_or_else(|| ("updated_at".to_string(), true));
        sql.push_str(&format!(
            " ORDER BY {} {}",
            order.0,
            if order.1 { "DESC" } else { "ASC" }
        ));

        // §8: with a pipeline the filter half runs to the internal ceiling
        // instead, and `limit:` is applied nowhere — `| head n` cuts the
        // answer. Without one it is what it has always been.
        let limit = if query.stages.is_empty() {
            query.limit.unwrap_or(MAX_QUERY_LIMIT).min(MAX_QUERY_LIMIT)
        } else {
            crate::pipeline::CEILING
        };
        sql.push_str(&format!(" LIMIT {limit}"));
        // Only when asked. `OFFSET 0` is the same query and a different plan in
        // some engines, and every existing caller passes nothing.
        if query.offset > 0 {
            sql.push_str(&format!(" OFFSET {}", query.offset));
        }

        let columns = requested_columns(query);
        let sql = format!(
            "SELECT id, node_type, title, properties, created_at, updated_at {sql}"
        );
        let mut stmt = self
            .conn()
            .prepare(&sql)
            .map_err(|e| AppError::General(format!("Query prepare error: {e}")))?;

        let mut collected: Vec<QueryRow> = Vec::new();
        let mut rows = stmt
            .query(rusqlite::params_from_iter(params.iter()))
            .map_err(|e| AppError::General(format!("Query error: {e}")))?;

        while let Some(row) = rows
            .next()
            .map_err(|e| AppError::General(format!("Query read error: {e}")))?
        {
            let id: String = row.get(0).unwrap_or_default();
            let node_type: String = row.get(1).unwrap_or_default();
            let title: String = row.get(2).unwrap_or_default();
            let props_text: String = row.get(3).unwrap_or_default();
            let created_at: String = row.get(4).unwrap_or_default();
            let updated_at: String = row.get(5).unwrap_or_default();
            let props: serde_json::Value =
                serde_json::from_str(&props_text).unwrap_or(serde_json::Value::Null);

            let cells = columns
                .iter()
                .map(|column| match column.as_str() {
                    "title" => title.clone(),
                    "type" => node_type.clone(),
                    "path" => id.clone(),
                    "created_at" => created_at.clone(),
                    "updated_at" => updated_at.clone(),
                    key => cell_text(props.get(key)),
                })
                .collect();

            collected.push(QueryRow {
                id,
                node_type,
                title,
                open: None,
                until: None,
                cells,
            });
        }

    // Reaching the ceiling is admitted, not hidden.
        let note = crate::pipeline::hit_the_ceiling(query, collected.len(), total);

        Ok(QueryResult {
            columns,
            rows: collected,
            total,
            query_time_ms: start.elapsed().as_millis() as u64,
            note,
        })
    }
}

/// The columns to show, falling back when the query names none.
/// The columns a table will draw, with the title guaranteed to lead them.
///
/// A caller choosing its own columns used to replace the lot, title included,
/// and a table of `tags · pinned · full_width` is a hundred rows of `daily`
/// and `false` with no way to tell one node from another. The name is not a
/// column somebody opts into; it is what a row *is*, and every view draws its
/// first cell as the name.
///
/// Enforced here rather than in a view because the columns are decided here,
/// and there is more than one caller: the table, saved views, and the
/// assistant's own queries.
fn requested_columns(query: &Query) -> Vec<String> {
    if query.columns.is_empty() {
        return DEFAULT_COLUMNS.iter().map(|c| c.to_string()).collect();
    }

    let mut columns = query.columns.clone();
    if !columns.iter().any(|c| c == "title") {
        columns.insert(0, "title".to_string());
    }
    columns
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::DbBridge;
    use crate::models::node::NodeMetadata;
    use crate::query::parse as parse_query;

    fn db() -> DbBridge {
        DbBridge::new_in_memory_full().expect("full in-memory schema")
    }

    /// Seed a node with a chosen `updated_at`, for the questions about time.
    fn seed_at(db: &DbBridge, id: &str, title: &str, updated_at: &str) {
        let node = NodeMetadata {
            id: id.to_string(),
            node_type: "note".to_string(),
            title: title.to_string(),
            content: format!("body of {title}"),
            properties: serde_json::json!({}),
            created_at: "2026-01-01 00:00:00".to_string(),
            updated_at: updated_at.to_string(),
            timestamp: 0,
            blocks: None,
        };
        db.upsert_node(&node).expect("seed node");
        db.upsert_search_entry(
            id, "note", title, "", &node.content, "{}", None, updated_at, id,
        );
    }

    /// *What changed this week* — the most obvious question anybody asks a
    /// vault, and it used to answer "nothing".
    ///
    /// `sort:-updated_at` always worked, because ordering knew `updated_at` is
    /// a column. Filtering went to `json_path_for` and looked for
    /// `$.updated_at` inside the frontmatter, where it has never been — so the
    /// query returned an empty result rather than an error. A filter that
    /// silently finds nothing is worse than one that refuses: the answer it
    /// gives is "you have nothing" instead of "I cannot ask that".
    #[test]
    fn a_query_can_ask_what_changed_since_a_date() {
        let db = db();
        seed_at(&db, "old.md", "cũ", "2026-01-05 00:00:00");
        seed_at(&db, "new.md", "mới", "2026-09-04 00:00:00");

        let found = db
            .run_node_query(&parse_query("updated_at:>2026-09-01"))
            .expect("query runs");

        assert_eq!(found.rows.len(), 1, "{:?}", found.rows);
        assert_eq!(found.rows[0].title, "mới");
    }

    /// `when:` is one word for both sources (§3.4). On a note it is the note's
    /// own day — the `date` it carries, and failing that the day it was made.
    #[test]
    fn when_on_a_note_reads_the_day_it_carries_first_and_the_day_it_was_made_after() {
        let db = db();
        let dated = NodeMetadata {
            id: "Notes/diary.md".into(),
            node_type: "note".into(),
            title: "nhật ký".into(),
            content: String::new(),
            properties: serde_json::json!({ "date": "2019-11-05" }),
            // Made years after the day it is about, which is the whole point:
            // reading `created_at` here would answer the wrong question.
            created_at: "2026-01-01T00:00:00.000Z".into(),
            updated_at: "2026-01-01T00:00:00.000Z".into(),
            timestamp: 0,
            blocks: None,
        };
        db.upsert_node(&dated).expect("seed");
        seed_at(&db, "Notes/plain.md", "không ngày", "2026-01-01 00:00:00");

        let ask = |q: &str| db.run_node_query(&parse_query(q)).expect("query runs");

        let in_2019 = ask("nodes when:2019");
        assert_eq!(in_2019.rows.len(), 1, "{:?}", in_2019.rows);
        assert_eq!(in_2019.rows[0].title, "nhật ký");

        let in_2026 = ask("nodes when:2026");
        assert_eq!(in_2026.rows.len(), 1, "the one with no date of its own");
        assert_eq!(in_2026.rows[0].title, "không ngày");

        assert_eq!(ask("nodes when:2019-11-05").rows.len(), 1, "to the day");
        assert_eq!(ask("nodes when:2020").rows.len(), 0, "and only that day");
    }

    /// A field belongs to a source. Saying `notes` and then asking who was
    /// there is answered with a sentence, not with an empty table.
    #[test]
    fn a_question_about_notes_that_asks_an_events_question_is_told_so() {
        let db = db();
        seed_at(&db, "Notes/a.md", "a", "2026-01-01 00:00:00");
        let refused = db.run_node_query(&parse_query("nodes with:khánh"));
        let why = refused.expect_err("with: is not a note's field").to_string();
        assert!(why.contains("with:") && why.contains("moments"), "{why}");
    }

    /// A tag or a value with a Vietnamese capital in it used to be
    /// **unreachable by any spelling**: SQLite's `lower()` folds ASCII only, so
    /// `lower('Gia-Đình')` is `gia-Đình`, which matches neither what the person
    /// typed nor what they typed with the case flipped. The node was there —
    /// `is:book` found it — and no tag query could reach it. See `db::text`.
    #[test]
    fn a_capital_that_is_not_an_english_one_is_still_the_same_letter() {
        let db = db();
        db.upsert_node(&NodeMetadata {
            id: "Books/a.md".into(),
            node_type: "book".into(),
            title: "sách".into(),
            content: String::new(),
            properties: serde_json::json!({ "author": "Đặng", "tags": ["Gia-Đình"] }),
            created_at: "2026-01-01T00:00:00.000Z".into(),
            updated_at: "2026-01-01T00:00:00.000Z".into(),
            timestamp: 0,
            blocks: None,
        })
        .expect("seed");

        let total = |q: &str| db.run_node_query(&parse_query(q)).expect("runs").total;
        assert_eq!(total("is:book"), 1, "it was always there");
        for q in ["#gia-đình", "#Gia-Đình", "#GIA-ĐÌNH", "author:đặng", "author:Đặng"] {
            assert_eq!(total(q), 1, "'{q}' could not reach it");
        }
        // And the letter is still a letter: a different word is still different.
        assert_eq!(total("#gia-dinh"), 0, "folding tone marks is a different feature");
        assert_eq!(total("author:đang"), 0);
    }

    #[test]
    fn a_bare_day_in_a_query_is_the_local_day() {
        use chrono::TimeZone;
        let db = db();
        let half_past_midnight = chrono::Local.with_ymd_and_hms(2026, 9, 1, 0, 30, 0).single().unwrap();
        seed_at(&db, "early.md", "early", &crate::utils::timestamp::canonical(half_past_midnight.with_timezone(&chrono::Utc)));
        let since = db.run_node_query(&parse_query("updated_at:>=2026-09-01")).expect("query runs");
        assert_eq!(since.rows.len(), 1, "00:30 on the first is on the first, wherever UTC is");
        let before = db.run_node_query(&parse_query("updated_at:<2026-09-01")).expect("query runs");
        assert!(before.rows.is_empty(), "{:?}", before.rows);
    }

    #[test]
    fn the_same_works_for_when_something_was_made() {
        let db = db();
        seed_at(&db, "a.md", "a", "2026-09-04 00:00:00");
        let found = db
            .run_node_query(&parse_query("created_at:<2026-06-01"))
            .expect("query runs");
        assert_eq!(found.rows.len(), 1, "created_at is a column too");
    }

    /// One resolver for both, so a name cannot mean a column to sorting and
    /// frontmatter to filtering again.
    #[test]
    fn sorting_and_filtering_read_a_name_the_same_way() {
        for key in ["updated_at", "created_at", "title", "type", "path"] {
            assert_eq!(
                order_expression(key),
                value_expression(key),
                "`{key}` resolves differently for sorting than for filtering"
            );
        }
    }

    /// And a frontmatter key still goes where it always did.
    #[test]
    fn an_ordinary_field_is_still_read_out_of_the_frontmatter() {
        let read = value_expression("status").expect("a frontmatter key");
        assert!(read.contains("json_extract(properties, '$.status')"), "{read}");
    }

    fn seed(db: &DbBridge, id: &str, node_type: &str, title: &str, props: serde_json::Value) {
        let node = NodeMetadata {
            id: id.to_string(),
            node_type: node_type.to_string(),
            title: title.to_string(),
            content: format!("body of {title}"),
            properties: props,
            created_at: "2026-01-01 00:00:00".to_string(),
            updated_at: format!("2026-01-{:02} 00:00:00", (id.len() % 28) + 1),
            timestamp: 0,
            blocks: None,
        };
        db.upsert_node(&node).expect("seed node");
        let tags = node
            .properties
            .get("tags")
            .and_then(|t| t.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str())
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .unwrap_or_default();
        db.upsert_search_entry(
            id,
            node_type,
            title,
            &tags,
            &node.content,
            &node.properties.to_string(),
            node.properties.get("status").and_then(|s| s.as_str()),
            &node.updated_at,
            id,
        );
    }

    fn tasks() -> DbBridge {
        let d = db();
        seed(
            &d,
            "Tasks/a.md",
            "task",
            "viết báo cáo",
            serde_json::json!({ "status": "todo", "priority": 3, "tags": ["work"] }),
        );
        seed(
            &d,
            "Tasks/bb.md",
            "task",
            "họp nhóm",
            serde_json::json!({ "status": "todo", "priority": 1, "tags": ["work", "urgent"] }),
        );
        seed(
            &d,
            "Tasks/ccc.md",
            "task",
            "xong rồi",
            serde_json::json!({ "status": "done", "priority": 5, "tags": ["work"] }),
        );
        seed(
            &d,
            "Notes/dddd.md",
            "note",
            "một ghi chú",
            serde_json::json!({ "tags": ["work"] }),
        );
        d
    }

    fn ids(result: &QueryResult) -> Vec<&str> {
        result.rows.iter().map(|r| r.id.as_str()).collect()
    }

    fn run(db: &DbBridge, query: &str) -> QueryResult {
        db.run_node_query(&parse_query(query)).expect("query")
    }

    #[test]
    fn a_type_and_a_property_narrow_to_what_was_asked_for() {
        let d = tasks();
        let got = run(&d, "is:task status:todo");

        let mut got_ids = ids(&got);
        got_ids.sort();
        assert_eq!(got_ids, vec!["Tasks/a.md", "Tasks/bb.md"]);
    }

    #[test]
    fn a_comparison_reads_a_number_as_a_number() {
        // As text, "5" < "3". Frontmatter carries these as JSON numbers and
        // `json_extract` hands them back as such, so the comparison is
        // arithmetic rather than alphabetical.
        let d = tasks();
        assert_eq!(ids(&run(&d, "is:task priority:>3")), vec!["Tasks/ccc.md"]);
        assert_eq!(ids(&run(&d, "is:task priority:>=3")).len(), 2);
    }

    #[test]
    fn a_tag_is_matched_against_the_list_rather_than_the_text_around_it() {
        let d = tasks();
        assert_eq!(ids(&run(&d, "#urgent")), vec!["Tasks/bb.md"]);
        assert_eq!(run(&d, "#work").rows.len(), 4);
    }

    #[test]
    fn sorting_runs_on_the_frontmatter_value() {
        let d = tasks();
        let asc = run(&d, "is:task sort:priority");
        assert_eq!(ids(&asc), vec!["Tasks/bb.md", "Tasks/a.md", "Tasks/ccc.md"]);

        let desc = run(&d, "is:task sort:-priority");
        assert_eq!(
            ids(&desc),
            vec!["Tasks/ccc.md", "Tasks/a.md", "Tasks/bb.md"]
        );
    }

    #[test]
    fn the_columns_asked_for_come_back_in_the_order_they_were_written() {
        let d = tasks();
        let got = run(&d, "is:task priority:1 columns:title,priority,status");

        assert_eq!(got.columns, vec!["title", "priority", "status"]);
        assert_eq!(got.rows[0].cells, vec!["họp nhóm", "1", "todo"]);
    }

    #[test]
    fn a_column_a_note_does_not_have_reads_as_blank_rather_than_failing() {
        let d = tasks();
        let got = run(&d, "is:note columns:title,priority");

        assert_eq!(got.rows[0].cells, vec!["một ghi chú", ""]);
    }

    #[test]
    fn a_list_value_is_written_out_as_a_list() {
        // `["work","urgent"]` in a table cell is punctuation, not information.
        let d = tasks();
        let got = run(&d, "is:task priority:1 columns:tags");

        // By position rather than by index nought: the title leads every set of
        // columns, so this asks for the tags cell rather than the first one.
        let at = got.columns.iter().position(|c| c == "tags").expect("tags column");
        assert_eq!(got.rows[0].cells[at], "work, urgent");
    }

    #[test]
    fn words_in_a_query_still_go_through_the_search_index() {
        // Which means they fold tone marks, exactly as the search bar does —
        // one definition of "matches these words", not two.
        let d = tasks();
        assert_eq!(ids(&run(&d, "is:task hop")), vec!["Tasks/bb.md"]);
        assert_eq!(ids(&run(&d, "is:task họp")), vec!["Tasks/bb.md"]);
    }

    #[test]
    fn words_that_match_nothing_return_nothing_rather_than_everything() {
        // Dropping the text half of a query silently would turn "the tasks
        // about X" into "all the tasks".
        let d = tasks();
        let got = run(&d, "is:task khôngcótừnày");
        assert!(got.rows.is_empty(), "{:?}", ids(&got));
    }

    /// Proof that "0 events" is an answer and not a silence.
    ///
    /// A count of zero looks identical whether nothing matched or the filter
    /// was dropped on the floor — which is exactly what `type:` used to do to
    /// every type outside a list of five. Seeding one event and finding it is
    /// the only way to tell the two apart.
    #[test]
    fn an_event_is_found_when_there_is_one_to_find() {
        let d = tasks();
        d.upsert_node(&crate::models::node::NodeMetadata {
            id: "Events/standup.md".into(),
            node_type: "event".into(),
            title: "Standup".into(),
            content: String::new(),
            properties: serde_json::json!({ "start_date": "2026-09-01" }),
            created_at: "2026-08-01T00:00:00Z".into(),
            updated_at: "2026-08-01T00:00:00Z".into(),
            timestamp: 0,
            blocks: None,
        })
        .expect("seed an event");

        assert_eq!(run(&d, "type:event").total, 1);
        assert_eq!(run(&d, "is:event").total, 1);
        // And the type actually narrows: tasks must not come back as events.
        assert_eq!(run(&d, "type:event").rows[0].title, "Standup");
    }

    /// "Everything that is not done", which is what people actually ask.
    ///
    /// Measured before it existed: asked how many tasks were unfinished
    /// against a vault of seven, the assistant answered 7 on one run and 0 on
    /// another. `-status:done` was parsed as a word to avoid, so it either
    /// did nothing or excluded everything.
    #[test]
    fn a_property_can_be_excluded_rather_than_only_required() {
        let d = tasks();
        let all = run(&d, "is:task").total;
        let done = run(&d, "is:task status:done").total;
        let not_done = run(&d, "is:task -status:done").total;

        assert!(done > 0 && done < all, "the fixture needs a mix");
        assert_eq!(
            not_done,
            all - done,
            "not-done plus done must account for every task"
        );
    }

    /// A node that never had the property is not excluded by a filter on it.
    ///
    /// `NOT (status = 'done')` is NULL for a node with no status, and SQL
    /// drops the row — so a task with no status set would vanish from "not
    /// done", which is precisely where it belongs.
    #[test]
    fn a_node_without_the_property_counts_as_not_having_the_value() {
        let d = tasks();
        d.upsert_node(&crate::models::node::NodeMetadata {
            id: "Tasks/statusless.md".into(),
            node_type: "task".into(),
            title: "No status at all".into(),
            content: String::new(),
            properties: serde_json::json!({}),
            created_at: "2026-08-01T00:00:00Z".into(),
            updated_at: "2026-08-01T00:00:00Z".into(),
            timestamp: 0,
            blocks: None,
        })
        .expect("seed");

        let titles: Vec<String> = run(&d, "is:task -status:done")
            .rows
            .iter()
            .map(|r| r.title.clone())
            .collect();
        assert!(
            titles.iter().any(|t| t == "No status at all"),
            "a task with no status is not done: {titles:?}"
        );
    }

    /// A row without its name is a row you cannot tell from any other.
    #[test]
    fn a_chosen_set_of_columns_still_leads_with_the_title() {
        let d = db();
        seed(&d, "Notes/a.md", "note", "Lỗi kênh truyền", serde_json::json!({ "tags": ["mdp"] }));

        let got = run(&d, "type:note columns:tags,pinned");

        assert_eq!(got.columns, vec!["title", "tags", "pinned"]);
        assert_eq!(
            got.rows[0].cells[0], "Lỗi kênh truyền",
            "the first cell is the name, which is what every view draws it as",
        );
    }

    /// Asking for it explicitly must not produce it twice.
    #[test]
    fn a_title_asked_for_by_name_is_not_added_again() {
        let d = db();
        seed(&d, "Notes/a.md", "note", "x", serde_json::json!({}));

        let got = run(&d, "type:note columns:tags,title");

        assert_eq!(got.columns, vec!["tags", "title"]);
    }

    /// Reaching past the cap, which is the only way to see a big kind whole.
    ///
    /// The count stays the count: paging changes which rows come back and
    /// nothing about how many matched, so a footer can say "50 of 1000" and
    /// mean it on every page.
    #[test]
    fn an_offset_walks_past_the_cap_without_moving_the_count() {
        let d = db();
        let cap = crate::search::MAX_QUERY_LIMIT as usize;
        let over = cap + 120;
        for i in 0..over {
            seed(&d, &format!("Notes/{i:04}.md"), "note", "n", serde_json::json!({}));
        }

        let first = run(&d, "type:note");
        let mut second_page = parse_query("type:note");
        second_page.offset = cap as u32;
        let second = d.run_node_query(&second_page).expect("second page");

        assert_eq!(second.total, first.total, "the count is of matches, not of a page");
        assert_eq!(second.rows.len(), over - cap, "the remainder, and no more");

        // No row appears on both pages: the two together are the whole kind.
        let seen: std::collections::HashSet<_> =
            first.rows.iter().map(|r| r.id.clone()).collect();
        assert!(
            second.rows.iter().all(|r| !seen.contains(&r.id)),
            "a paged row came back twice",
        );
    }

    /// `pinned:true` against a real YAML boolean.
    ///
    /// SQLite's `json_extract` hands back a JSON boolean as the integer 1 or
    /// 0, so casting it to text gives `'1'` — and comparing that to `'true'`
    /// matches nothing. Every pin in the vault was invisible to the one query
    /// that goes looking for pins, with no error to say so.
    #[test]
    fn a_boolean_property_is_matched_by_the_word_for_it() {
        let d = db();
        seed(&d, "Notes/a.md", "note", "ghim", serde_json::json!({ "pinned": true }));
        seed(&d, "Notes/b.md", "note", "không", serde_json::json!({ "pinned": false }));
        seed(&d, "Notes/c.md", "note", "chưa có", serde_json::json!({}));

        assert_eq!(run(&d, "type:note pinned:true").total, 1, "the pinned one");
        assert_eq!(run(&d, "type:note pinned:false").total, 1, "and the unpinned one");
    }

    /// The words a person writes, and the shapes a file can hold.
    ///
    /// A boolean reaches the vault as `true`, as `'true'` from a writer that
    /// stringified it — three task files here carry exactly that — and as `1`
    /// from anything that went through JSON. All three are the same answer to
    /// the same question.
    #[test]
    fn a_boolean_matches_however_it_was_written_down() {
        let d = db();
        seed(&d, "Notes/a.md", "note", "bool", serde_json::json!({ "pinned": true }));
        seed(&d, "Notes/b.md", "note", "chuỗi", serde_json::json!({ "pinned": "true" }));

        assert_eq!(run(&d, "type:note pinned:true").total, 2);
    }

    /// Every query is capped, asked for or not.
    ///
    /// A vault with more of one kind than the cap gets a page and a true
    /// count, and the screen showing them has to say so: "1000 results" over a
    /// list that stops at five hundred is a number that is right about the
    /// vault and wrong about what you are looking at.
    #[test]
    fn a_query_with_no_limit_is_still_capped() {
        let d = db();
        let over = crate::search::MAX_QUERY_LIMIT as usize + 100;
        for i in 0..over {
            seed(&d, &format!("Notes/{i}.md"), "note", "n", serde_json::json!({}));
        }

        let got = run(&d, "type:note");

        assert_eq!(got.total as usize, over, "the count is every match");
        assert_eq!(
            got.rows.len(),
            crate::search::MAX_QUERY_LIMIT as usize,
            "the rows stop at the cap",
        );
    }

    /// A limit caps the rows, never the count.
    ///
    /// This used to assert `total > 2`, which the old implementation satisfied
    /// by reading `limit + 1` rows — so `total` was `3` whether three matched
    /// or three hundred did. A boolean dressed as a number: enough for the "and
    /// more" label in the note table, which was its only reader, and wrong for
    /// anything that treats it as an answer.
    ///
    /// It is now asserted as an exact number, because that is the whole claim.
    #[test]
    fn a_limit_caps_the_rows_and_never_the_count() {
        let d = tasks();
        let all = run(&d, "#work");
        let matching = all.total;
        assert!(matching >= 3, "the fixture needs enough rows to limit");

        for limit in 1..matching {
            let got = run(&d, &format!("#work limit:{limit}"));
            assert_eq!(got.rows.len(), limit, "limit:{limit} returned the wrong page");
            assert_eq!(
                got.total, matching,
                "limit:{limit} changed the count from {matching} to {}",
                got.total
            );
        }
    }

    /// The exact shape that misreported a vault.
    ///
    /// `type:task limit:1` is what an assistant asks when it wants the number
    /// and not the rows. It answered "2" against a hundred and twenty-six
    /// tasks, because `total` was however many rows the capped read returned.
    #[test]
    fn asking_for_one_row_still_reports_how_many_there_are() {
        let d = tasks();
        let everything = run(&d, "is:task");
        let got = run(&d, "is:task limit:1");

        assert_eq!(got.rows.len(), 1);
        assert_eq!(
            got.total,
            everything.total,
            "a caller reading `total` off a one-row page must get the real count"
        );
    }

    #[test]
    fn an_empty_query_is_refused_rather_than_returning_the_vault() {
        let d = tasks();
        assert!(d.run_node_query(&parse_query("")).is_err());
        assert!(d.run_node_query(&parse_query("   ")).is_err());
    }

    /// `json_extract` needs its path as SQL text, so a key is the one thing a
    /// person types that reaches the query as code. It never gets there.
    #[test]
    fn a_key_that_is_not_a_key_cannot_reach_the_sql() {
        let d = tasks();

        // Brackets are grammar now, so this one is refused before any of it is
        // read as a filter — which is a better answer than running it.
        let refused = d.run_node_query(&parse_query("is:task a'); DROP TABLE nodes; --:1"));
        assert!(refused.is_err(), "a stray bracket is refused");

        // And without them, the key still never reaches the SQL: it is not a
        // key, so the filter is dropped rather than interpolated.
        let got = run(&d, "is:task a'; DROP TABLE nodes; --:1");
        assert!(got.rows.is_empty() || !got.rows.is_empty());

        let still_there = run(&d, "is:task");
        assert_eq!(still_there.rows.len(), 3, "the table must still be there");
    }

    #[test]
    fn money_nodes_are_left_out_of_query_results() {
        let d = tasks();
        seed(
            &d,
            "Finance/2026-01.json",
            "finance_month",
            "tháng một",
            serde_json::json!({ "tags": ["work"] }),
        );

        let got = run(&d, "#work");
        assert!(
            !ids(&got).iter().any(|id| id.starts_with("Finance/")),
            "{:?}",
            ids(&got)
        );
    }
}

