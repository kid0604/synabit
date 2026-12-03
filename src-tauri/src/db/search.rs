use super::DbBridge;
use crate::error::{AppError, AppResult};
use rusqlite::params;
use std::time::Instant;

/// A term, plus a way for it to reach the `đ` shadow column.
///
/// `unicode61` folds tone marks but not `đ`, so `dong` and `đông` tokenize
/// differently and neither finds the other. The shadow column holds the `đ`
/// words with `đ` folded to `d`; matching a term against both places closes
/// the gap in both directions — `dong` reaches the folded `đông`, and `đông`
/// reaches it too because the term is folded on the way in.
///
/// Only when the term could possibly be involved. A term with no `d` and no
/// `đ` in it cannot match anything in that column, and adding the branch
/// anyway would grow every query for nothing.
fn with_d_stroke_branch(term: &str) -> String {
    let folded = quoted(&crate::search_fold::fold_d_stroke(term));
    let touches_d = term.chars().any(|c| matches!(c, 'd' | 'D' | 'đ' | 'Đ'));
    if !touches_d {
        return quoted(term);
    }
    format!("({} OR norm : {})", quoted(term), folded)
}

/// A term as an FTS5 string.
///
/// A bare word is allowed to contain a quote — `tag:"one mount"` is a
/// supported spelling, and so is a typo like `foo"bar`. Wrapping such a term
/// without escaping ends the FTS5 string early and the whole query comes back
/// as a syntax error, which in the feeds search meant results silently
/// stopping as you typed. FTS5 spells a literal quote as two of them.
fn quoted(term: &str) -> String {
    format!("\"{}\"", term.replace('"', "\"\""))
}

/// What one word matches, as an FTS5 expression.
///
/// Shared with `db::node_query`, which asks the index as a subquery so that a
/// word can sit inside an `OR` or under a `NOT`. One definition of "matches
/// this word" — the one that folds tone marks and knows about `đ`.
pub(crate) fn fts_match_for(term: &str, title_only: bool) -> String {
    // Already a phrase, written the way FTS5 writes one.
    if term.starts_with('"') && term.ends_with('"') && term.chars().count() > 1 {
        return term.to_string();
    }
    if title_only {
        return format!("title : {}", quoted(term));
    }
    with_d_stroke_branch(term)
}

/// How the `tags` column is written, and the only way it may be read.
///
/// # Why not a space
///
/// It was a space, at both ends: `join(" ")` going in and `split_whitespace()`
/// coming out. A tag with a space in it — and the tag grammar has
/// `read_wrapped` precisely so a vault can hold one — went in as two words and
/// came back as two tags. A real vault showed it at once: `#mô hình` and
/// `#tư duy` on one note were drawn as **four** tags, `mô`, `hình`, `tư`,
/// `duy`, none of which the person had ever written.
///
/// A newline instead. FTS5's `unicode61` tokenizer breaks on it exactly as it
/// breaks on a space, so searching a tag is unchanged, and `tags LIKE '%x%'`
/// never cared. But a tag cannot contain one, so splitting on it gives back
/// what was put in.
pub(crate) const TAG_SEP: char = '\n';

/// The tags of one item, ready for the column.
pub(crate) fn pack_tags<S: AsRef<str>>(tags: &[S]) -> String {
    tags.iter()
        .map(|t| t.as_ref().trim())
        .filter(|t| !t.is_empty())
        .collect::<Vec<_>>()
        .join(&TAG_SEP.to_string())
}

/// The tags back out, each one whole.
pub(crate) fn unpack_tags(packed: &str) -> Vec<String> {
    packed
        .split(TAG_SEP)
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_string)
        .collect()
}

impl DbBridge {
    /// Rebuild the entire FTS5 search index from all data tables.
    /// Called on app startup or when the user requests a reindex.
    pub fn reindex_search(&self) -> AppResult<()> {
        // Clear existing index, and the map that describes it.
        self.conn
            .execute("DELETE FROM search_index", [])
            .map_err(|e| AppError::General(format!("FTS Clear Error: {}", e)))?;
        self.conn
            .execute("DELETE FROM search_index_rowids", [])
            .map_err(|e| AppError::General(format!("FTS Rowid Map Clear Error: {}", e)))?;

        // The legacy `files` table is deliberately not indexed here.
        //
        // It is still read once, by the schema migration that copies it into
        // `nodes`, and after that its rows describe nothing: the identities in
        // it were replaced by content digests. Indexing them put entries into
        // search that opened nothing when clicked.

        // Boards need no pass of their own: they are `nodes` rows like anything
        // else, and are picked up by the query below.

        // Index nodes (Universal Core)
        let mut stmt = self.conn.prepare(
            "SELECT id, node_type, title, content, properties, updated_at FROM nodes WHERE node_type NOT LIKE 'finance_%'"
        ).map_err(|e| AppError::General(format!("FTS Reindex Query Error: {}", e)))?;
        let _ = stmt
            .query_map([], |row| {
                let id: String = row.get(0)?;
                let node_type: String = row.get(1)?;
                let title: String = row.get(2)?;
                let content: String = row.get(3)?;
                let properties: String = row.get(4)?;
                let date: String = row.get(5)?;
                // Attempt to extract tags, status, and priority from properties if present
                let mut tags_str = String::new();
                let mut status = None;
                let mut props_search = properties.clone();
                let mut search_path = id.clone();
                // A file node's body is not in the node — it is in `file_text`,
                // where extraction put it.
                //
                // This pass used to index `content`, which for a file node is
                // the empty string. So rebuilding the search index silently
                // erased the full text of every document in the vault, and
                // nothing put it back: extraction is recorded as done, so the
                // words were never read again.
                let content = if node_type == "file" {
                    self.file_text_joined(&id).unwrap_or_default()
                } else {
                    content
                };

                if let Ok(json_val) = serde_json::from_str::<serde_json::Value>(&properties) {
                    if let Some(p) = json_val.get("path").and_then(|v| v.as_str()) {
                        search_path = p.to_string();
                    }
                    if let Some(tags) = json_val.get("tags").and_then(|v| v.as_array()) {
                        let tags_vec: Vec<String> = tags
                            .iter()
                            .filter_map(|v| v.as_str().map(|s| s.to_string()))
                            .collect();
                        tags_str = pack_tags(&tags_vec);
                    }
                    if let Some(s) = json_val.get("status").and_then(|v| v.as_str()) {
                        status = Some(s.to_string());
                    }
                    // Extract priority to append to properties text for BM25 search
                    if let Some(p) = json_val.get("priority").and_then(|v| v.as_str()) {
                        props_search = format!("{} priority:{}", properties, p);
                    }
                }
                self.index_row(
                    None,
                    &id,
                    &node_type,
                    &title,
                    &tags_str,
                    &content,
                    &props_search,
                    &status.unwrap_or_default(),
                    &date,
                    &search_path,
                );
                Ok(())
            })
            .map_err(|e| AppError::General(format!("FTS Reindex Map Error: {}", e)))?
            .filter_map(|r| r.ok())
            .count();

        // Index node blocks
        let mut stmt = self
            .conn
            .prepare("SELECT block_id, node_id, content FROM node_blocks")
            .map_err(|e| AppError::General(format!("FTS Reindex Query Error: {}", e)))?;
        let _ = stmt
            .query_map([], |row| {
                let block_id: String = row.get(0)?;
                let node_id: String = row.get(1)?;
                let content: String = row.get(2)?;
                let item_id = format!("{}#{}", node_id, block_id);
                self.index_row(
                    None, &item_id, "block", &block_id, "", &content, "", "", "", &node_id,
                );
                Ok(())
            })
            .map_err(|e| AppError::General(format!("FTS Reindex Map Error: {}", e)))?
            .filter_map(|r| r.ok())
            .count();

        Ok(())
    }

    /// Where an item currently sits in the FTS index, if it is in there.
    ///
    /// This lookup is the whole point of `search_index_rowids`: asking the FTS
    /// table itself would mean reading every row.
    fn fts_rowid_for(&self, item_id: &str) -> Option<i64> {
        self.conn
            .query_row(
                "SELECT fts_rowid FROM search_index_rowids WHERE item_id = ?1",
                params![item_id],
                |r| r.get::<_, i64>(0),
            )
            .ok()
    }

    /// Insert one row into the FTS index and record where it landed.
    ///
    /// Pass `rowid: Some(_)` to place the row back where the item already lived,
    /// or `None` to let FTS5 choose — in which case the choice has to be written
    /// to the map here, since it is the only moment SQLite will report it.
    #[allow(clippy::too_many_arguments)]
    fn index_row(
        &self,
        rowid: Option<i64>,
        item_id: &str,
        item_type: &str,
        title: &str,
        tags: &str,
        content: &str,
        properties: &str,
        status: &str,
        date: &str,
        path: &str,
    ) {
        // Only the `đ` words, and only from the columns a person searches by
        // name — title, tags, body. Properties are machine keys; folding them
        // would add noise nobody is looking for.
        let norm =
            crate::search_fold::fold_d_stroke_words(&format!("{} {} {}", title, tags, content));

        let inserted = self.conn.execute(
            "INSERT INTO search_index (rowid, item_id, item_type, title, tags, content, properties, status, date, path, norm) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![rowid, item_id, item_type, title, tags, content, properties, status, date, path, norm],
        );

        if inserted.is_ok() && rowid.is_none() {
            let _ = self.conn.execute(
                "INSERT OR REPLACE INTO search_index_rowids (item_id, fts_rowid) VALUES (?1, ?2)",
                params![item_id, self.conn.last_insert_rowid()],
            );
        }
    }

    /// Insert or update a single entry in the FTS5 search index.
    ///
    /// FTS5 has no `ON CONFLICT`, so an update is a delete followed by an
    /// insert. The delete used to match on `item_id` and so read the entire
    /// index; it now goes straight to the row via the rowid map, and the
    /// reinsert reuses that same rowid so the map stays valid without a second
    /// write.
    ///
    /// Deliberately not wrapped in a transaction. The two statements are no
    /// less atomic than the pair they replace, and every caller here discards
    /// errors — a transaction that failed to open because some caller already
    /// held one would silently stop indexing rather than fail loudly. A torn
    /// write costs one stale entry, which a reindex repairs.
    #[allow(clippy::too_many_arguments)]
    pub fn upsert_search_entry(
        &self,
        item_id: &str,
        item_type: &str,
        title: &str,
        tags: &str,
        content: &str,
        properties: &str,
        status: Option<&str>,
        date: &str,
        path: &str,
    ) {
        if item_type.starts_with("finance_") {
            return;
        }

        let existing = self.fts_rowid_for(item_id);
        if let Some(rid) = existing {
            let _ = self
                .conn
                .execute("DELETE FROM search_index WHERE rowid = ?1", params![rid]);
        }

        // The same shape the `nodes` row holds; see `utils::timestamp`.
        let date = crate::utils::timestamp::normalize(date);
        self.index_row(
            existing,
            item_id,
            item_type,
            title,
            tags,
            content,
            properties,
            status.unwrap_or(""),
            &date,
            path,
        );
    }

    /// Remove an entry from the FTS5 search index.
    pub fn delete_search_entry(&self, item_id: &str) {
        if let Some(rid) = self.fts_rowid_for(item_id) {
            let _ = self
                .conn
                .execute("DELETE FROM search_index WHERE rowid = ?1", params![rid]);
        }
        let _ = self.conn.execute(
            "DELETE FROM search_index_rowids WHERE item_id = ?1",
            params![item_id],
        );
    }

    /// Perform a full-text search using FTS5 with BM25 ranking.
    /// How many indexed documents there are at all.
    ///
    /// The denominator for "how much of this vault does that word match" —
    /// see `syn::rag::discriminating`. A share means nothing without it, and a
    /// vault of nine notes and a vault of nine hundred want different answers
    /// from the same count.
    pub fn indexed_documents(&self) -> AppResult<u32> {
        Ok(self
            .conn
            .query_row("SELECT COUNT(*) FROM search_index", [], |row| row.get(0))
            .unwrap_or(0))
    }

    /// How many documents one word appears in.
    ///
    /// Asked of the index rather than guessed from a list, because which words
    /// are common is a property of **this** vault. `công` is in 44% of this
    /// one; in somebody else's it might be in none.
    ///
    /// Its own query rather than `search_fts`'s `total_count`, which on one
    /// branch reports the size of the page instead of the size of the match.
    pub fn documents_containing(&self, term: &str) -> AppResult<u32> {
        // Quoted, so a term carrying FTS5 syntax is a word rather than an
        // operator — and so a word with a `-` in it does not become NOT.
        let phrase = format!("\"{}\"", term.replace('"', ""));
        Ok(self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM search_index WHERE search_index MATCH ?1",
                [&phrase],
                |row| row.get(0),
            )
            .unwrap_or(0))
    }

    pub fn search_fts(
        &self,
        parsed: &crate::search::ParsedQuery,
        page: u32,
        per_page: u32,
    ) -> AppResult<crate::search::SearchResponse> {
        let start = Instant::now();

        // A question this path cannot honour is refused, not half-answered.
        //
        // This is the search box, the graph filter and the app's sidebars, and
        // it reads eight of `ParsedQuery`'s fields. Everything else it used to
        // drop **in silence**: measured, `#alpha OR #beta` came back with every
        // note in the vault, and so did `when:2019` and `NOT #alpha`. A filter
        // that quietly finds everything is the same bug as one that quietly
        // finds nothing — the answer is "here is your vault" instead of "I
        // cannot ask that."
        //
        // Named rather than lumped together, because the right move differs:
        // a timeline word has an answer on the Timeline tab, and a pipeline
        // has nowhere to go from the search box.
        if let Some(why) = parsed.refused.first() {
            return Err(AppError::Refused(why.clone()));
        }
        // Two lists, because they get two different sentences. The timeline's
        // words have an answer one tab over — Nexus asks every question of the
        // moments too — so the refusal says where. The rest have nowhere to
        // go since the query bar went, and a sentence pointing at the timeline
        // for `-#work` would be sending somebody to a second refusal.
        let for_the_timeline = [
            (parsed.when.is_some(), "when:"),
            (!parsed.with.is_empty(), "with:"),
            (!parsed.place.is_empty(), "place:"),
            (!parsed.about.is_empty(), "about:"),
            (parsed.shape.is_some(), "shape:"),
            (parsed.size.is_some(), "size:"),
        ];
        if let Some((_, what)) = for_the_timeline.into_iter().find(|(carried, _)| *carried) {
            return Err(AppError::Refused(crate::refusal::Refusal::on_the_timeline_tab(what)));
        }
        let beyond = [
            (parsed.has_pipeline, "a `|` step"),
            (!parsed.tag_exclusions.is_empty(), "-#tag"),
            (!parsed.property_exclusions.is_empty(), "-field:value"),
            (!parsed.property_ranges.is_empty(), "a comparison like rating:>3"),
        ];
        if let Some((_, what)) = beyond.into_iter().find(|(carried, _)| *carried) {
            return Err(AppError::Refused(crate::refusal::Refusal::beyond_the_search_box(
                what,
            )));
        }

        let offset = (page.saturating_sub(1)) * per_page;

        let has_fts_terms = !parsed.fts_terms.is_empty();
        let has_exclude = !parsed.exclude_terms.is_empty();

        // All parameter values collected here; SQL uses numbered placeholders ?N
        let mut param_values: Vec<String> = Vec::new();
        // Tracks the next available placeholder index (1-based for SQLite)
        let mut param_idx: usize = 1;

        // Build the SQL query dynamically
        let mut sql;
        let mut count_sql;

        if has_fts_terms || has_exclude {
            // Build FTS5 MATCH expression
            let mut match_parts: Vec<String> = Vec::new();
            for term in &parsed.fts_terms {
                if term.starts_with('"') && term.ends_with('"') {
                    // Phrase query — pass directly
                    match_parts.push(term.clone());
                } else if parsed.title_only {
                    // Restrict to title column
                    match_parts.push(format!("title : \"{}\"", term));
                } else {
                    // Search across title (boosted), tags, content with column weighting
                    // FTS5: {col1 col2} : term
                    match_parts.push(with_d_stroke_branch(term));
                }
            }
            // How many of the parts are terms to find, before the exclusions
            // are appended — the split `match_any` joins on.
            let wanted = match_parts.len();

            for term in &parsed.exclude_terms {
                match_parts.push(format!("NOT \"{}\"", term));
            }

            // `match_any` widens the terms to OR while exclusions stay AND:
            // "any of these words, none of those" is the only sensible reading
            // of a mixed query. Only the assistant's retrieval sets it — see
            // the field's doc comment for why a search box must not.
            let fts_expr = if parsed.match_any && wanted > 0 {
                let mut parts = vec![format!("({})", match_parts[..wanted].join(" OR "))];
                parts.extend(match_parts[wanted..].iter().cloned());
                parts.join(" AND ")
            } else {
                match_parts.join(" AND ")
            };
            param_values.push(fts_expr);
            param_idx += 1; // ?1 is used for the MATCH expression

            // Main query with BM25 ranking
            // bm25 weights: item_id=0, item_type=0, title=10, tags=5, content=1, properties=3
            sql = "SELECT item_id, item_type, title, snippet(search_index, 4, '<mark>', '</mark>', '…', 48) as snip, tags, date, path, bm25(search_index, 0.0, 0.0, 10.0, 5.0, 1.0, 3.0) as rank, status FROM search_index WHERE search_index MATCH ?1".to_string();
            count_sql = "SELECT COUNT(*) FROM search_index WHERE search_index MATCH ?1".to_string();
        } else {
            // No FTS terms — browse mode (filter only)
            sql = "SELECT item_id, item_type, title, substr(content, 1, 200) as snip, tags, date, path, 0.0 as rank, status FROM search_index WHERE 1=1".to_string();
            count_sql = "SELECT COUNT(*) FROM search_index WHERE 1=1".to_string();
        }

        // The kinds nobody put there. See `db::internal` — a search for
        // `nhà bà nội` used to answer with a line of an RSS state file.
        let hide = crate::db::internal::unless_asked_for_type(parsed.type_filter.as_deref());
        sql.push_str(&hide);
        count_sql.push_str(&hide);

        // Apply filters — all use parameterized placeholders
        if let Some(type_val) = &parsed.type_filter {
            sql.push_str(&format!(" AND item_type = ?{}", param_idx));
            count_sql.push_str(&format!(" AND item_type = ?{}", param_idx));
            param_values.push(type_val.clone());
            param_idx += 1;
        }

        for tag in &parsed.tag_filters {
            sql.push_str(&format!(" AND tags LIKE ?{}", param_idx));
            count_sql.push_str(&format!(" AND tags LIKE ?{}", param_idx));
            param_values.push(format!("%{}%", tag));
            param_idx += 1;
        }

        if let Some(status_val) = &parsed.status_filter {
            sql.push_str(&format!(" AND status = ?{}", param_idx));
            count_sql.push_str(&format!(" AND status = ?{}", param_idx));
            param_values.push(status_val.clone());
            param_idx += 1;
        }

        // Apply generic property filters
        //
        // Read as a value, not as a substring of the raw JSON. `LIKE
        // '%priority:1%'` is what this used to be, and it matched
        // `priority:10` as readily as `priority:1` — and `status:do` matched
        // `status:done`. A filter that quietly returns more than it was asked
        // for is worse than one that returns nothing.
        //
        // The key goes into the SQL text because `json_extract` needs a
        // literal path, so it is checked first; the value stays a parameter.
        for (key, val) in &parsed.property_filters {
            let Some(path) = crate::search::json_path_for(key) else {
                log::warn!("ignoring property filter on unusable key '{}'", key);
                continue;
            };
            let clause = format!(
                " AND vlower(CAST(json_extract(properties, '{}') AS TEXT)) = ?{}",
                path, param_idx
            );
            sql.push_str(&clause);
            count_sql.push_str(&clause);
            param_values.push(val.to_lowercase());
            param_idx += 1;
        }

        // Ordering
        if has_fts_terms {
            sql.push_str(" ORDER BY rank"); // BM25 returns negative values, lower = better
        } else {
            sql.push_str(" ORDER BY date DESC");
        }

        // LIMIT and OFFSET as parameters
        sql.push_str(&format!(" LIMIT ?{} OFFSET ?{}", param_idx, param_idx + 1));
        param_values.push(per_page.to_string());
        param_values.push(offset.to_string());

        // Execute count query (uses only the filter params, not LIMIT/OFFSET)
        let count_params: Vec<&str> = param_values
            .iter()
            .take(param_values.len() - 2) // exclude LIMIT and OFFSET
            .map(|s| s.as_str())
            .collect();
        let total_count: u32 = self
            .conn
            .query_row(
                &count_sql,
                rusqlite::params_from_iter(count_params.iter()),
                |row| row.get(0),
            )
            .unwrap_or(0);

        // Execute search query (all params including LIMIT/OFFSET)
        let all_params: Vec<&str> = param_values.iter().map(|s| s.as_str()).collect();
        let mut stmt = self
            .conn
            .prepare(&sql)
            .map_err(|e| AppError::General(format!("FTS Search Prepare Error: {}", e)))?;
        let rows = stmt
            .query_map(rusqlite::params_from_iter(all_params.iter()), |row| {
                let tags_str: String = row.get(4)?;
                let tags: Vec<String> = unpack_tags(&tags_str);
                let rank: f64 = row.get(7)?;
                Ok(crate::search::SearchResult {
                    id: row.get(0)?,
                    item_type: row.get(1)?,
                    title: row.get(2)?,
                    snippet: row.get(3)?,
                    tags,
                    date: row.get(5)?,
                    path: row.get(6)?,
                    score: -rank, // BM25 returns negative; negate for display
                    status: row.get(8)?,
                })
            })
            .map_err(|e| AppError::General(format!("FTS Search Map Error: {}", e)))?;

        let mut results = Vec::new();
        for row in rows.flatten() {
            results.push(row);
        }

        let elapsed = start.elapsed().as_millis() as u64;

        // Case-sensitive post-filter: FTS5 is case-insensitive, so we filter results here
        if parsed.case_sensitive && !parsed.fts_terms.is_empty() {
            let original_terms: Vec<&str> = parsed
                .fts_terms
                .iter()
                .map(|t| t.trim_matches('"'))
                .filter(|t| !t.is_empty())
                .collect();

            results.retain(|r| {
                let haystack = format!(
                    "{} {} {}",
                    r.title,
                    r.snippet.replace("<mark>", "").replace("</mark>", ""),
                    r.tags.join(" ")
                );
                original_terms.iter().all(|term| haystack.contains(term))
            });
            let filtered_count = results.len() as u32;
            return Ok(crate::search::SearchResponse {
                results,
                total_count: filtered_count,
                query_time_ms: elapsed,
            });
        }

        Ok(crate::search::SearchResponse {
            results,
            total_count,
            query_time_ms: elapsed,
        })
    }
}

/// Tests for the FTS5 index's write path.
///
/// FTS5 has no `ON CONFLICT` and no secondary indexes, so "update this entry"
/// has to be spelled out as delete-then-insert, and the delete can only be made
/// fast by knowing the row's rowid. Both halves of that are easy to get wrong in
/// ways nothing else notices: a delete that matches nothing leaves a duplicate,
/// and a duplicate shows up as the same note appearing twice in search rather
/// than as an error.
#[cfg(test)]
mod tests {
    use crate::db::DbBridge;

    fn db() -> DbBridge {
        DbBridge::new_in_memory_full().expect("full in-memory schema")
    }

    fn count_all(db: &DbBridge) -> i64 {
        db.conn()
            .query_row("SELECT COUNT(*) FROM search_index", [], |r| {
                r.get::<_, i64>(0)
            })
            .unwrap()
    }

    fn count_of(db: &DbBridge, item_id: &str) -> i64 {
        db.conn()
            .query_row(
                "SELECT COUNT(*) FROM search_index WHERE item_id = ?1",
                [item_id],
                |r| r.get::<_, i64>(0),
            )
            .unwrap()
    }

    fn upsert_with_props(db: &DbBridge, item_id: &str, title: &str, props: serde_json::Value) {
        db.upsert_search_entry(
            item_id,
            "task",
            title,
            "",
            "body",
            &props.to_string(),
            props.get("status").and_then(|s| s.as_str()),
            "2026-01-01",
            item_id,
        );
    }

    /// Search the way the app searches, so a test failure means a search
    /// somebody ran would have failed.
    fn find(db: &DbBridge, query: &str) -> Vec<String> {
        let parsed = crate::search::parse_query(query);
        db.search_fts(&parsed, 1, 50)
            .expect("search")
            .results
            .into_iter()
            .map(|r| r.id)
            .collect()
    }

    /// A property filter used to be a substring test against the raw JSON, so
    /// `priority:1` also matched `priority:10` and `status:do` matched
    /// `status:done`. A filter that quietly returns more than it was asked for
    /// is worse than one that returns nothing.
    #[test]
    fn a_property_filter_matches_the_value_not_a_piece_of_it() {
        let db = db();
        upsert_with_props(
            &db,
            "Tasks/one.md",
            "one",
            serde_json::json!({ "priority": "1" }),
        );
        upsert_with_props(
            &db,
            "Tasks/ten.md",
            "ten",
            serde_json::json!({ "priority": "10" }),
        );

        assert_eq!(find(&db, "priority:1"), vec!["Tasks/one.md"]);
        assert_eq!(find(&db, "priority:10"), vec!["Tasks/ten.md"]);
    }

    #[test]
    fn a_property_filter_matches_a_number_written_as_a_number() {
        // Frontmatter carries `priority: 2` as a JSON number, not a string.
        let db = db();
        upsert_with_props(
            &db,
            "Tasks/two.md",
            "two",
            serde_json::json!({ "priority": 2 }),
        );

        assert_eq!(find(&db, "priority:2"), vec!["Tasks/two.md"]);
    }

    /// The key reaches the SQL as text, because `json_extract` needs a literal
    /// path. Everything that is not a plain key is refused rather than
    /// escaped, and refusing means the filter is dropped, not that the search
    /// returns somebody else's notes.
    #[test]
    fn a_key_that_is_not_a_key_cannot_reach_the_query() {
        use crate::search::json_path_for;

        assert_eq!(json_path_for("priority"), Some("$.priority".to_string()));
        assert_eq!(json_path_for("due_date"), Some("$.due_date".to_string()));
        for bad in ["", "a'b", "a.b", "a[0]", "a b", "a\"b", &"x".repeat(65)] {
            assert_eq!(json_path_for(bad), None, "{bad:?} must not become a path");
        }
    }

    #[test]
    fn an_unusable_key_drops_its_filter_without_taking_the_search_down() {
        let db = db();
        upsert_with_props(
            &db,
            "Tasks/one.md",
            "one",
            serde_json::json!({ "priority": "1" }),
        );

        // The filter cannot be applied, so it is ignored; the search still runs.
        let hits = find(&db, "a'b:1");
        assert!(hits.is_empty() || hits == vec!["Tasks/one.md"], "{hits:?}");
    }

    /// The complaint this change answers: typing a Vietnamese word without its
    /// tone marks — which is how people type when they are moving — found
    /// nothing at all.
    #[test]
    fn a_word_typed_without_its_tone_marks_still_finds_the_note() {
        let db = db();
        upsert(&db, "Notes/company.md", "công ty cổ phần abc");
        upsert(&db, "Notes/invoice.md", "hoá đơn tháng này");

        assert_eq!(find(&db, "cong"), vec!["Notes/company.md"]);
        assert_eq!(find(&db, "hoa"), vec!["Notes/invoice.md"]);
        assert_eq!(find(&db, "thang"), vec!["Notes/invoice.md"]);
    }

    /// And the other direction still works: someone who does type the marks
    /// must not be punished for it.
    #[test]
    fn a_word_typed_with_its_tone_marks_finds_it_too() {
        let db = db();
        upsert(&db, "Notes/company.md", "công ty cổ phần abc");

        assert_eq!(find(&db, "công"), vec!["Notes/company.md"]);
        assert_eq!(find(&db, "cổ phần"), vec!["Notes/company.md"]);
    }

    /// Folding costs precision, and it is worth being explicit about how much:
    /// `hoa` now reaches `hóa` and `họa` alike. In a language where quick
    /// typing drops the marks, finding too much beats finding nothing.
    #[test]
    fn folding_widens_a_search_rather_than_narrowing_it() {
        let db = db();
        upsert(&db, "Notes/a.md", "hóa đơn");
        upsert(&db, "Notes/b.md", "hoa sen");

        let hits = find(&db, "hoa");
        assert_eq!(hits.len(), 2, "both should match: {hits:?}");
    }

    /// `đ` is a letter in its own right, so unicode61 never folds it and
    /// `dong` could not find `đông`. A shadow column carrying just the `đ`
    /// words, folded, closes that — see `crate::search_fold`.
    #[test]
    fn a_word_typed_with_a_plain_d_finds_one_written_with_a_stroked_d() {
        let db = db();
        upsert(&db, "Notes/east.md", "đông dương");
        upsert(&db, "Notes/order.md", "đơn hàng tháng ba");

        assert_eq!(find(&db, "dong"), vec!["Notes/east.md"]);
        assert_eq!(find(&db, "don"), vec!["Notes/order.md"]);
    }

    /// And typing the stroke still works, which is the half that would break
    /// if the term were only ever matched against the shadow column.
    #[test]
    fn a_word_typed_with_the_stroke_still_finds_it() {
        let db = db();
        upsert(&db, "Notes/east.md", "đông dương");

        assert_eq!(find(&db, "đông"), vec!["Notes/east.md"]);
    }

    /// The shadow column must not quietly rewrite the ranking of searches that
    /// have nothing to do with `đ`.
    ///
    /// Indexing a folded copy of the *whole* note would make every ordinary
    /// term match twice — once in the real columns, once in the copy — which
    /// doubles the term frequency BM25 ranks on. Carrying only the `đ` words
    /// is what avoids it, and this holds the index to that.
    #[test]
    fn only_the_stroked_words_reach_the_shadow_column() {
        let db = db();
        upsert(&db, "Notes/mixed.md", "báo cáo đơn hàng tháng này");

        let norm: String = db
            .conn()
            .query_row(
                "SELECT norm FROM search_index WHERE item_id = 'Notes/mixed.md'",
                [],
                |r| r.get(0),
            )
            .expect("read norm");

        // `dơn`, not `don`: this column folds the one letter the tokenizer
        // cannot, and the tokenizer strips the tone mark on the way in. The
        // search tests above prove the two meet in the middle.
        assert_eq!(norm, "dơn", "only the `đ` word belongs here, got {norm:?}");
    }

    /// A note with no `đ` in it adds nothing to the shadow column at all.
    #[test]
    fn a_note_without_a_stroked_d_carries_no_shadow_text() {
        let db = db();
        upsert(&db, "Notes/company.md", "công ty cổ phần abc");

        let norm: String = db
            .conn()
            .query_row(
                "SELECT norm FROM search_index WHERE item_id = 'Notes/company.md'",
                [],
                |r| r.get(0),
            )
            .expect("read norm");

        assert_eq!(norm, "");
    }

    /// A plain `d` word must not start matching `đ` words it never meant.
    /// `dương` and `đương` are different words, and both are real.
    #[test]
    fn the_shadow_column_widens_recall_without_losing_the_real_match() {
        let db = db();
        upsert(&db, "Notes/plain.md", "dương lịch");
        upsert(&db, "Notes/stroked.md", "đương nhiên");

        let hits = find(&db, "duong");
        assert!(hits.contains(&"Notes/plain.md".to_string()), "{hits:?}");
        assert!(hits.contains(&"Notes/stroked.md".to_string()), "{hits:?}");
    }

    /// Nothing about folding may reach the text the user sees. Search results
    /// quote the note, and quoting it back without its marks would look like
    /// the note itself had been damaged.
    #[test]
    fn results_still_carry_the_text_as_it_was_written() {
        let db = db();
        db.upsert_search_entry(
            "Notes/company.md",
            "note",
            "công ty cổ phần abc",
            "",
            "báo cáo tài chính",
            "{}",
            None,
            "2026-01-01",
            "Notes/company.md",
        );

        let parsed = crate::search::parse_query("cong");
        let hit = db
            .search_fts(&parsed, 1, 50)
            .expect("search")
            .results
            .remove(0);

        assert_eq!(hit.title, "công ty cổ phần abc");
    }

    fn upsert(db: &DbBridge, item_id: &str, title: &str) {
        db.upsert_search_entry(
            item_id,
            "note",
            title,
            "",
            "body",
            "{}",
            None,
            "2026-01-01",
            item_id,
        );
    }

    #[test]
    fn upserting_the_same_item_twice_leaves_exactly_one_entry() {
        let db = db();
        upsert(&db, "Notes/a.md", "First");
        upsert(&db, "Notes/a.md", "Second");

        assert_eq!(count_of(&db, "Notes/a.md"), 1);
        let title: String = db
            .conn()
            .query_row(
                "SELECT title FROM search_index WHERE item_id = ?1",
                ["Notes/a.md"],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(title, "Second", "the newer entry should have won");
    }

    #[test]
    fn deleting_an_entry_removes_it_and_leaves_its_neighbours_alone() {
        let db = db();
        upsert(&db, "Notes/a.md", "A");
        upsert(&db, "Notes/b.md", "B");

        db.delete_search_entry("Notes/a.md");

        assert_eq!(count_of(&db, "Notes/a.md"), 0);
        assert_eq!(count_of(&db, "Notes/b.md"), 1);
    }

    /// Finance nodes are deliberately excluded from search. Re-stated here
    /// because the check lives at the top of the upsert and is easy to drop.
    #[test]
    fn finance_nodes_never_enter_the_index() {
        let db = db();
        db.upsert_search_entry(
            "Finance/2026-08.json",
            "finance_month",
            "August",
            "",
            "",
            "{}",
            None,
            "2026-01-01",
            "Finance/2026-08.json",
        );

        assert_eq!(count_all(&db), 0);
    }

    /// Blocks are re-indexed every time their note is saved. Each save used to
    /// add another copy rather than replace the previous one, so a note edited
    /// fifty times contributed fifty copies of every block to the index — and
    /// the index is scanned linearly on every write, so the cost compounded.
    #[test]
    fn re_indexing_a_note_does_not_accumulate_duplicate_block_entries() {
        let db = db();
        let blocks = vec![
            ("blk001".to_string(), "first block".to_string()),
            ("blk002".to_string(), "second block".to_string()),
        ];

        db.upsert_node_blocks("Notes/a.md", blocks.clone()).unwrap();
        db.upsert_node_blocks("Notes/a.md", blocks.clone()).unwrap();
        db.upsert_node_blocks("Notes/a.md", blocks).unwrap();

        assert_eq!(count_of(&db, "Notes/a.md#blk001"), 1);
        assert_eq!(count_of(&db, "Notes/a.md#blk002"), 1);
    }

    #[test]
    fn dropping_a_notes_blocks_clears_them_from_the_index() {
        let db = db();
        db.upsert_node_blocks(
            "Notes/a.md",
            vec![("blk001".to_string(), "first".to_string())],
        )
        .unwrap();
        db.upsert_node_blocks(
            "Notes/b.md",
            vec![("blk002".to_string(), "other note".to_string())],
        )
        .unwrap();

        db.delete_node_blocks("Notes/a.md").unwrap();

        assert_eq!(count_of(&db, "Notes/a.md#blk001"), 0);
        assert_eq!(
            count_of(&db, "Notes/b.md#blk002"),
            1,
            "another note's blocks must survive"
        );
    }

    /// A full reindex must start from nothing. If it does not, every rebuild
    /// doubles the index.
    #[test]
    fn a_full_reindex_replaces_the_index_rather_than_adding_to_it() {
        let db = db();
        upsert(&db, "Notes/a.md", "A");

        db.reindex_search().unwrap();
        let after_first = count_all(&db);
        db.reindex_search().unwrap();

        assert_eq!(count_all(&db), after_first, "a second rebuild changed size");
    }
}

#[cfg(test)]
mod what_a_person_sees {
    use super::{pack_tags, unpack_tags};
    use crate::db::DbBridge;
    use crate::models::node::NodeMetadata;
    use crate::search::parse_query;

    fn seeded() -> DbBridge {
        let db = DbBridge::new_in_memory_full().unwrap();
        for (id, kind, title, content) in [
            ("Notes/a.md", "note", "2026-02-16", "Ngủ nhà bà nội"),
            (
                "Feeds/state/dev (conflict 03dd710d).json",
                "json",
                "dev (conflict 03dd710d)",
                r#"{"read": false, "t": "2026-09-10T10:54:41", "nhà": 1}"#,
            ),
        ] {
            db.upsert_node(&NodeMetadata {
                id: id.into(),
                node_type: kind.into(),
                title: title.into(),
                content: content.into(),
                properties: serde_json::json!({}),
                created_at: "2026-01-01T00:00:00.000Z".into(),
                updated_at: "2026-01-01T00:00:00.000Z".into(),
                timestamp: 0,
                blocks: None,
            })
            .unwrap();
        }
        db.reindex_search().unwrap();
        db
    }

    /// Measured on the real vault: 449 of 972 nodes were machine state, and a
    /// search for `nhà bà nội` answered with a line of an RSS feed's read
    /// positions.
    #[test]
    fn a_word_does_not_reach_the_apps_own_bookkeeping() {
        let db = seeded();
        let found = db.search_fts(&parse_query("nhà"), 1, 50).expect("runs");
        assert_eq!(found.total_count, 1, "{:?}", found.results);
        assert_eq!(found.results[0].id, "Notes/a.md");
    }

    /// Hiding is a default, not a refusal: naming the kind answers it.
    #[test]
    fn asking_for_the_kind_by_name_still_answers() {
        let db = seeded();
        let found = db.search_fts(&parse_query("type:json nhà"), 1, 50).expect("runs");
        assert_eq!(found.total_count, 1, "{:?}", found.results);
    }

    /// A tag with a space in it is one tag.
    ///
    /// The column joined on a space and split on whitespace, so `#mô hình`
    /// and `#tư duy` on one note came back as four tags nobody wrote. The
    /// grammar lets a vault hold a wrapped multi-word tag, so the index has
    /// to be able to hand one back.
    #[test]
    fn a_tag_with_a_space_in_it_survives_the_index() {
        let written = vec!["mô hình".to_string(), "tư duy".to_string()];
        assert_eq!(unpack_tags(&pack_tags(&written)), written);
    }

    /// And the ordinary case keeps working, including the empties that a
    /// hand-edited frontmatter leaves behind.
    #[test]
    fn single_word_tags_and_blanks_come_back_clean() {
        assert_eq!(unpack_tags(&pack_tags(&["daily".to_string(), "cam".to_string()])),
                   vec!["daily".to_string(), "cam".to_string()]);
        assert_eq!(pack_tags::<String>(&[]), "");
        assert!(unpack_tags("").is_empty());
        assert_eq!(unpack_tags("\n\ndaily\n\n"), vec!["daily".to_string()]);
    }

    /// Searching a multi-word tag still finds the note: FTS breaks on a
    /// newline exactly as it broke on a space, so nothing about matching
    /// changed — only what is handed back.
    #[test]
    fn a_multi_word_tag_is_still_searchable_word_by_word() {
        let db = seeded();
        db.upsert_search_entry(
            "Notes/map.md", "note", "The map is not the territory",
            &pack_tags(&["mô hình".to_string(), "tư duy".to_string()]),
            "body", "{}", None, "2026-06-28T00:00:00Z", "Notes/map.md",
        );
        let found = db.search_fts(&parse_query("#hình"), 1, 50).expect("runs");
        assert_eq!(found.total_count, 1, "{:?}", found.results);
        assert_eq!(
            found.results[0].tags,
            vec!["mô hình".to_string(), "tư duy".to_string()],
            "handed back whole, not in pieces",
        );
    }
}
