//! RAG (Retrieval-Augmented Generation) pipeline for Syn.
//!
//! Makes Syn context-aware by retrieving relevant vault data before each LLM call.
//! Pipeline: extract terms → FTS5 search → feed articles → finance nodes →
//! graph expansion → dedup/rank → truncate → format context → build system prompt.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use crate::db::DbBridge;
use crate::error::AppResult;
use crate::models::syn::{ContextChunk, RagConfig, RetrievalResult, SynMessage};
use crate::search;

// ═══════════════════════════════════════════════════════════════
//  STOP WORDS (Vietnamese + English)
// ═══════════════════════════════════════════════════════════════

/// Common Vietnamese and English stop words that carry little semantic meaning.
/// These are stripped from the user's message before building search queries.
const STOP_WORDS: &[&str] = &[
    // Vietnamese — pronouns, particles, connectors
    "tao",
    "mày",
    "tôi",
    "bạn",
    "là",
    "của",
    "có",
    "không",
    "được",
    "cho",
    "với",
    "và",
    "hoặc",
    "hay",
    "từ",
    "đến",
    "trong",
    "ngoài",
    "trên",
    "dưới",
    "này",
    "đó",
    "kia",
    "nào",
    "gì",
    "sao",
    "thì",
    "mà",
    "nên",
    "vì",
    "nếu",
    "đã",
    "đang",
    "sẽ",
    "rồi",
    "còn",
    "cũng",
    "lại",
    "ra",
    "vào",
    "lên",
    "xuống",
    "đi",
    "về",
    "ở",
    "tại",
    "theo",
    "bởi",
    "do",
    "hãy",
    "đừng",
    "chớ",
    "nhé",
    "nhỉ",
    "ạ",
    "ơi",
    "vậy",
    "thế",
    "rất",
    "quá",
    "hơn",
    "nhất",
    "hết",
    "xong",
    "ừ",
    "ờ",
    "uh",
    "nha",
    "hen",
    "nghen",
    // Vietnamese — temporal / question words (often too generic for vault search)
    "hôm",
    "nay",
    "ngày",
    "mấy",
    "bao",
    "nhiêu",
    "bây",
    "giờ",
    "lúc",
    "khi",
    "sáng",
    "chiều",
    "tối",
    "đêm",
    "qua",
    "mai",
    "hơm",
    "tuần",
    "tháng",
    "năm",
    "thứ",
    "mới",
    "cũ",
    "trước",
    "sau",
    // Vietnamese — common verbs too generic for search
    "làm",
    "biết",
    "nói",
    "nghĩ",
    "muốn",
    "cần",
    "phải",
    "thấy",
    "viết",
    "đọc",
    "xem",
    "nghe",
    "hỏi",
    "trả",
    "lời",
    "tìm",
    // English
    "the",
    "is",
    "a",
    "an",
    "in",
    "on",
    "at",
    "to",
    "for",
    "and",
    "or",
    "but",
    "not",
    "with",
    "from",
    "by",
    "as",
    "it",
    "its",
    "this",
    "that",
    "these",
    "those",
    "what",
    "how",
    "when",
    "where",
    "who",
    "which",
    "why",
    "can",
    "could",
    "would",
    "should",
    "will",
    "shall",
    "may",
    "might",
    "do",
    "does",
    "did",
    "am",
    "are",
    "was",
    "were",
    "be",
    "been",
    "being",
    "have",
    "has",
    "had",
    "having",
    "i",
    "you",
    "he",
    "she",
    "we",
    "they",
    "me",
    "him",
    "her",
    "us",
    "them",
    "my",
    "your",
    "his",
    "our",
    "their",
    "of",
    "about",
    "up",
    "down",
    "out",
    "off",
    "over",
    "under",
    "again",
    "then",
    "once",
    "here",
    "there",
    "all",
    "any",
    "both",
    "each",
    "few",
    "more",
    "most",
    "some",
    "such",
    "no",
    "nor",
    "only",
    "own",
    "same",
    "so",
    "than",
    "too",
    "very",
    "just",
    "also",
    "if",
    "else",
    // English — temporal
    "today",
    "yesterday",
    "tomorrow",
    "now",
    "time",
    "date",
    "day",
    "week",
    "month",
    "year",
    "morning",
    "afternoon",
    "evening",
    "night",
    // Common chat filler
    "hey",
    "hi",
    "hello",
    "ok",
    "okay",
    "yeah",
    "yes",
    "no",
    "nope",
    "please",
    "thanks",
    "thank",
    "sure",
    "right",
    "well",
    "like",
    "tell",
    "show",
    "give",
    "find",
    "get",
    "let",
    "know",
    "see",
    "help",
    "need",
    "want",
];

/// Minimum BM25 relevance score to include a result in RAG context.
/// Results below this threshold are considered noise and filtered out.
/// How far below the best hit a result may score and still be kept.
///
/// Replaces a fixed `MIN_RELEVANCE_SCORE` of 1.5. Scores are only meaningful
/// against other scores for the same query, so the cut is relative: keep
/// anything within this fraction of the strongest match, and let a query that
/// found only weak things still return them rather than nothing.
const RELEVANCE_FRACTION: f64 = 0.25;

/// How much of a vault a word may appear in and still be worth searching for.
///
/// # Measured, on the vault that produced the complaint
///
/// A question in Vietnamese survives stopword removal as a row of bare
/// syllables, and a syllable is not a word. *"vẽ thử một hình minh hoạ kiến
/// trúc của splunk"* became nine terms, and this is how much of that vault's
/// 913 documents each one matches:
///
/// | term | documents | share |
/// | --- | ---: | ---: |
/// | vẽ | 342 | 37% |
/// | minh | 313 | 34% |
/// | hoạ | 100 | 11% |
/// | thử | 99 | 11% |
/// | splunk | 85 | 9% |
/// | một | 69 | 8% |
/// | hình | 44 | 5% |
/// | kiến | 25 | 3% |
/// | trúc | 22 | 2% |
///
/// Searched with `match_any`, that is a union of most of the vault, and BM25
/// then ranks a long note carrying five common syllables above a short one
/// carrying the only word that mattered. The answer arrived under ten source
/// chips — *Sao chúng ta lại ngủ?*, *The map is not the territory*, two loose
/// dates — for a question about Splunk, **in a vault with eighty-five documents
/// mentioning Splunk**. Searched for `splunk` alone the same index answers
/// *Cơ chế off auto refresh của splunk dashboard*, *Xây dựng MTPQ cho Splunk*,
/// *Splunk query*.
///
/// A fifth is where the noise sat on that vault: it takes out `vẽ`, `minh`,
/// `công` (44%), `ty` (31%) and `hiểu` (33%) and leaves everything that names
/// a subject. It is a threshold and not a law; what makes it defensible is
/// that it is measured against the vault in front of it rather than a list of
/// words somebody wrote down.
const TOO_COMMON_SHARE: f64 = 0.20;

/// Below this many documents, a share is not evidence.
///
/// A fifth of nine notes is two. Every word in a small vault looks common, and
/// the filter would answer a real question with nothing — which is the one
/// failure worse than answering it with noise.
const ENOUGH_TO_JUDGE: u32 = 50;

/// Keep the words that could tell one note from another.
///
/// # Why the index is asked rather than a list consulted
///
/// Because which words are common is a fact about **this** vault. `công` is in
/// 44% of the one this was measured on; in a vault of English research notes it
/// is in none, and a stopword list carrying it would be throwing away the only
/// term in the question.
///
/// A word matching nothing is kept. It is as discriminating as a word can be —
/// it simply is not here — and dropping it would turn "nothing in the vault is
/// about this" into "search for the rest of the sentence instead", which is
/// exactly the failure above.
pub fn discriminating(db: &DbBridge, terms: &[String]) -> Vec<String> {
    let total = db.indexed_documents().unwrap_or(0);
    if total < ENOUGH_TO_JUDGE {
        return terms.to_vec();
    }

    let ceiling = (total as f64 * TOO_COMMON_SHARE) as u32;
    terms
        .iter()
        .filter(|term| {
            let found = db.documents_containing(term).unwrap_or(0);
            if found > ceiling {
                log::info!(
                    "[RAG] Dropping \"{term}\": in {found} of {total} documents, which tells \
                     nothing apart"
                );
                return false;
            }
            true
        })
        .cloned()
        .collect()
}

/// Whether a word is Vietnamese — which is to say, one syllable of a word.
///
/// `splunk`, `grafana`, `tcb` are names and are searched as they are; `kiến`,
/// `trúc`, `đỉnh` are syllables, and a syllable on its own means too many
/// things.
///
/// A letter outside ASCII settles it. Without one, the word is a syllable if
/// it has the shape of one: `minh`, `trong`, `hoa` are written with no marks
/// at all, and taken for names they decided the search — "minh hoạ" made
/// `minh` a name beside `splunk`. `splunk` cannot be a syllable (no syllable
/// starts `spl`), nor can `tcb` (no vowel) or `grafana` (three of them).
fn is_a_syllable(word: &str) -> bool {
    word.chars().any(|c| c.is_alphabetic() && !c.is_ascii()) || shaped_like_a_syllable(word)
}

/// A Vietnamese syllable written without its marks: an initial consonant, a
/// run of one to three vowels, a final consonant — every part a real one.
fn shaped_like_a_syllable(word: &str) -> bool {
    const INITIALS: [&str; 26] = [
        "ngh", "ng", "nh", "ch", "gh", "gi", "kh", "ph", "qu", "th", "tr", "b", "c", "d",
        "g", "h", "k", "l", "m", "n", "p", "r", "s", "t", "v", "x",
    ];
    const FINALS: [&str; 8] = ["ng", "nh", "ch", "c", "m", "n", "p", "t"];
    const VOWELS: &str = "aeiouy";

    let w = word.to_ascii_lowercase();
    if w.is_empty() || !w.chars().all(|c| c.is_ascii_lowercase()) {
        return false;
    }
    let rest = INITIALS
        .iter()
        .find_map(|i| w.strip_prefix(i).filter(|r| r.starts_with(|c| VOWELS.contains(c))))
        .unwrap_or(&w);
    let vowels = rest.chars().take_while(|c| VOWELS.contains(*c)).count();
    if !(1..=3).contains(&vowels) {
        return false;
    }
    let last = &rest[vowels..];
    last.is_empty() || FINALS.contains(&last)
}

/// Adjacent pairs of Vietnamese syllables, in the order they were written.
///
/// Pairs of words that were next to each other, and neither of them a word
/// that tells nothing — a stop word between two syllables ends the pair.
fn syllable_pairs(text: &str) -> Vec<String> {
    let stop_set = &*STOP_SET;
    let words: Vec<String> = text
        .split_whitespace()
        .map(|w| w.trim_matches(|c: char| c.is_ascii_punctuation()).to_lowercase())
        .collect();

    words
        .windows(2)
        .filter(|pair| {
            pair.iter().all(|w| {
                w.chars().count() >= 2 && is_a_syllable(w) && !stop_set.contains(w.as_str())
            })
        })
        .map(|pair| format!("{} {}", pair[0], pair[1]))
        .collect()
}

/// What a question is searched for, as FTS expressions.
///
/// # Why a Vietnamese word is searched as a pair
///
/// Vietnamese is written a syllable at a time, and after stop words are taken
/// out a question is a row of syllables that each mean several things. Measured
/// on the vault that produced the complaint, *"vẽ thử một hình minh hoạ kiến
/// trúc của splunk"*: `kiến` is in 25 documents and `trúc` in 22 — `kiến thức`,
/// `sáng kiến`, `cấu trúc` — while `"kiến trúc"`, the word that was actually
/// asked about, is in 6. Searched a syllable at a time, those two carried the
/// question to notes about knowledge and structure; the ten source chips under
/// the answer included *Sao chúng ta lại ngủ?*
///
/// So, in order:
///
/// 1. **A word that is not a syllable** — `splunk`, `tcb`, `grafana` — is
///    searched on its own, and **if the vault has it, it is the whole
///    search.** Names are what questions are about. Measured on the same
///    vault, pairs searched beside a name still lost to it: BM25 over an `OR`
///    rewards a long note carrying several of the parts, so `"vẽ thử"` and
///    `"thử một"` — *try drawing*, *try one* — filled the list with daily notes
///    and pushed the three notes about Splunk below the cut. Scores from
///    separate searches cannot be compared, so the answer is not to merge two
///    lists but to search for the name alone.
/// 2. **Otherwise syllables are searched in pairs**, as written, and only pairs
///    the vault actually contains.
/// 3. **A lone syllable only when no pair found anything.** "tìm sách" has no
///    pair worth having, and `sách` is still the question.
/// 4. **Anything in more than a fifth of the vault is dropped**, pair or not.
///    See `TOO_COMMON_SHARE`.
///
/// An English question is all names, and is searched as it always was.
///
/// A small vault is left to `discriminating`: with no evidence of which words
/// are common, the question is searched as it was.
pub fn query_parts(
    db: &DbBridge,
    user_message: &str,
    recent_messages: &[SynMessage],
    terms: &[String],
) -> Vec<String> {
    let total = db.indexed_documents().unwrap_or(0);
    if total < ENOUGH_TO_JUDGE {
        return terms.to_vec();
    }
    let ceiling = (total as f64 * TOO_COMMON_SHARE) as u32;
    let found = |part: &str| db.documents_containing(part).unwrap_or(0);

    let (syllables, names): (Vec<String>, Vec<String>) =
        terms.iter().cloned().partition(|t| is_a_syllable(t));

    let mut parts: Vec<String> = discriminating(db, &names);

    // A name the vault has decides the search. See point 1 above.
    if parts.iter().any(|name| found(name) > 0) {
        log::info!("[RAG] Searching for the names {parts:?}");
        return parts;
    }

    // The same sources `extract_search_terms` reads: this message, then the
    // two before it, so a follow-up keeps the subject it is following.
    let recent_user: Vec<&SynMessage> =
        recent_messages.iter().rev().filter(|m| m.role == "user").take(2).collect();
    let mut pairs: Vec<String> = syllable_pairs(user_message);
    for m in recent_user {
        pairs.extend(syllable_pairs(&m.content));
    }
    let mut seen = HashSet::new();
    pairs.retain(|p| seen.insert(p.clone()));

    let useful: Vec<String> = pairs
        .into_iter()
        .filter(|pair| {
            let n = found(pair);
            n > 0 && n <= ceiling
        })
        .map(|pair| format!("\"{pair}\""))
        .collect();

    if useful.is_empty() {
        parts.extend(discriminating(db, &syllables));
    } else {
        parts.extend(useful);
    }

    log::info!("[RAG] Searching for {parts:?}");
    parts
}

/// What a search that matches plain text is given — feed articles, finance.
///
/// Words, narrowed the way the vault's own search is narrowed and no further.
/// `query_parts` writes FTS expressions: quoted pairs, and a single name when
/// the vault knows it. Both are wrong here. `search_feed_articles_for_rag`
/// quotes what it is handed, so `"cổ phiếu"` goes looking for the quote marks;
/// `search_finance_nodes_for_rag` matches with `LIKE`, where they never match
/// at all. And a lone name is one term, which is below the two these searches
/// ask for before they will run — so a question about a stock price skipped
/// the feed search that had eleven articles about stock prices in it.
fn words_for_matching_text(db: &DbBridge, terms: &[String]) -> Vec<String> {
    filter_vault_terms(&discriminating(db, terms))
}

// ═══════════════════════════════════════════════════════════════
//  A. EXTRACT SEARCH TERMS
// ═══════════════════════════════════════════════════════════════

/// Lazily-initialized stop word set for efficient lookup.
static STOP_SET: LazyLock<HashSet<&'static str>> =
    LazyLock::new(|| STOP_WORDS.iter().copied().collect());

/// Extract meaningful search keywords from the user's message and recent conversation.
///
/// Removes Vietnamese + English stop words and deduplicates. Also considers
/// up to 2 most recent messages for context continuity (e.g., follow-up questions).
pub fn extract_search_terms(user_message: &str, recent_messages: &[SynMessage]) -> Vec<String> {
    let stop_set = &*STOP_SET;
    let mut seen = HashSet::new();
    let mut terms = Vec::new();

    // Helper: extract meaningful words from a text string
    let extract_words = |text: &str, seen: &mut HashSet<String>, terms: &mut Vec<String>| {
        for word in text.split_whitespace() {
            // Strip punctuation from edges but keep Vietnamese diacritics
            let cleaned: String = word
                .trim_matches(|c: char| c.is_ascii_punctuation())
                .to_lowercase();

            if cleaned.is_empty() || cleaned.len() < 2 {
                continue;
            }
            if stop_set.contains(cleaned.as_str()) {
                continue;
            }
            if seen.contains(&cleaned) {
                continue;
            }
            seen.insert(cleaned.clone());
            terms.push(cleaned);
        }
    };

    // Primary: extract from user's current message
    extract_words(user_message, &mut seen, &mut terms);

    // Secondary: extract from up to 2 most recent user messages for context continuity
    let recent_user_msgs: Vec<&SynMessage> = recent_messages
        .iter()
        .rev()
        .filter(|m| m.role == "user")
        .take(2)
        .collect();

    for msg in recent_user_msgs {
        // Only add terms from recent messages that are not already present,
        // giving them a lower implicit weight by adding them after primary terms
        extract_words(&msg.content, &mut seen, &mut terms);
    }

    terms
}

/// Filter out Synabit-specific vault terms from search keywords.
/// These are internal concepts (e.g., "note", "task", "event") that are meaningless
/// when searching external content like feed articles or finance records.
fn filter_vault_terms(terms: &[String]) -> Vec<String> {
    const VAULT_TERMS: &[&str] = &[
        "note",
        "notes",
        "task",
        "tasks",
        "event",
        "events",
        "person",
        "people",
        "contact",
        "contacts",
        "quickcap",
        "vault",
        "synabit",
        "node",
        "nodes",
        "tag",
        "tags",
        "file",
        "files",
        "whiteboard",
        "linked",
        "backlink",
    ];
    terms
        .iter()
        .filter(|t| !VAULT_TERMS.contains(&t.as_str()))
        .cloned()
        .collect()
}

// ═══════════════════════════════════════════════════════════════
//  B. RETRIEVE CONTEXT
// ═══════════════════════════════════════════════════════════════

/// Run the full RAG retrieval pipeline:
/// 1. Extract search terms
/// 2. Search main FTS5 index (notes, tasks, events, etc.)
/// 3. Search feed articles FTS5
/// 4. Search finance nodes (direct SQL, excluded from FTS)
/// 5. Cut each vault hit to the passages that answer the question
/// 6. Expand via knowledge graph (1-hop)
/// 7. Deduplicate, rank, truncate
pub fn retrieve_context(
    db: &DbBridge,
    user_message: &str,
    conversation_messages: &[SynMessage],
    config: &RagConfig,
) -> AppResult<RetrievalResult> {
    if !config.enabled {
        return Ok(RetrievalResult {
            context_chunks: Vec::new(),
            total_tokens_estimate: 0,
            sources: Vec::new(),
        });
    }

    let start = std::time::Instant::now();

    // Step 1: Extract search terms
    let terms = extract_search_terms(user_message, conversation_messages);
    if terms.is_empty() {
        log::info!("[RAG] No meaningful search terms extracted, skipping retrieval");
        return Ok(RetrievalResult {
            context_chunks: Vec::new(),
            total_tokens_estimate: 0,
            sources: Vec::new(),
        });
    }

    log::info!("[RAG] Extracted {} search terms: {:?}", terms.len(), &terms);

    // What is left after the words that match half the vault are taken out.
    //
    // Retrieval can now come back with nothing, and that is the point: before
    // this, a question whose only real subject was absent from the vault was
    // answered by searching the *rest of the sentence*, and the answer arrived
    // under ten source chips that had nothing to do with it.
    // Two lists out of one question, because two different searches read them.
    //
    // `words` are words: the vault's own FTS is the only search here that
    // understands a quoted pair, and the feed and finance searches below match
    // what they are given as text. Handed `"cổ phiếu"` they look for the quote
    // marks; handed a question whose name the vault knows, they are handed one
    // word and skip themselves for having too little to go on. Neither is what
    // the narrowing was for.
    let words = words_for_matching_text(db, &terms);
    let terms = query_parts(db, user_message, conversation_messages, &terms);
    if terms.is_empty() {
        log::info!("[RAG] Nothing in the question tells one note from another; not retrieving");
        return Ok(RetrievalResult {
            context_chunks: Vec::new(),
            total_tokens_estimate: 0,
            sources: Vec::new(),
        });
    }

    // What each passage is centred on. See `passages`.
    let centred_on = passage_terms(&terms);

    // What the app lock keeps from Syn: a protected note, or anything of a
    // locked app, never reaches the prompt — not its passages, not its title,
    // not as a neighbour of something that does. See `syn::locks`.
    let hidden = crate::syn::locks::Hidden::now(db);

    let terms_joined = terms.join(" ");
    let mut all_chunks: Vec<ContextChunk> = Vec::new();
    let mut seen_ids: HashSet<String> = HashSet::new();

    // Step 2: Search main FTS5 index (notes, tasks, events, quickcaps, files, blocks)
    //
    // `match_any`, because these terms are the leftovers of a *question* after
    // stopword removal, not something a person typed into a search box.
    // Requiring all of them requires the asker to have used the note's own
    // vocabulary: measured on a seeded vault, "What did I decide about
    // pricing, and who disagreed?" retrieved nothing from two notes that were
    // entirely about that decision, because neither contains the word
    // "decide".
    let mut parsed_query = search::parse_query(&terms_joined);
    parsed_query.match_any = true;
    match db.search_fts(&parsed_query, 1, 10) {
        Ok(response) => {
            log::info!(
                "[RAG] FTS5 returned {} results in {}ms",
                response.results.len(),
                response.query_time_ms
            );
            // Established once per query, from the best hit.
            let floor = response
                .results
                .iter()
                .map(|r| r.score)
                .fold(f64::NEG_INFINITY, f64::max)
                * RELEVANCE_FRACTION;

            for result in &response.results {
                // Filter out low-relevance results (noise), relative to the
                // best hit for *this* query rather than against a fixed
                // number. A relevance score is not comparable between
                // queries — it moves with how rare the words are and how long
                // the document is — so an absolute floor rejects a good match
                // for a rare word and admits a poor one for a common phrase.
                // The old floor of 1.5 discarded the only note containing
                // "disagreed", which scored 1.34 and was exactly right.
                if result.score < floor {
                    log::debug!(
                        "[RAG] Skipping low-score result: {} (score: {:.2})",
                        result.title,
                        result.score
                    );
                    continue;
                }
                // Filter out internal app data that shouldn't be surfaced as context
                if result.id.starts_with("Syn/")
                    || result.id.starts_with("Messages/")
                    || result.id.contains("/Messages/")
                {
                    continue;
                }
                // A memory is not a note about the topic; it is a standing
                // claim about the person, and it has its own section of the
                // prompt with its own rules for reading it. Arriving here as
                // one more retrieved chunk would strip that framing and let a
                // remembered preference read as evidence from the vault.
                // Matched on the type rather than the folder, because a file
                // moved out of `Memory/` is still a memory.
                if result.item_type == crate::syn::memory::MEMORY_TYPE {
                    continue;
                }
                if hidden.hides(Some(db), &result.id, Some(&result.item_type)) {
                    continue;
                }
                if seen_ids.contains(&result.id) {
                    continue;
                }
                seen_ids.insert(result.id.clone());

                let metadata =
                    build_metadata_string(&result.item_type, &result.status, &result.date);

                all_chunks.push(ContextChunk {
                    source_id: result.id.clone(),
                    source_type: result.item_type.clone(),
                    title: result.title.clone(),
                    content: result.snippet.clone(),
                    relevance_score: result.score,
                    metadata: if metadata.is_empty() {
                        None
                    } else {
                        Some(metadata)
                    },
                });
            }
        }
        Err(e) => {
            // RAG is best-effort — log and continue
            log::warn!("[RAG] FTS5 search failed: {}", e);
        }
    }

    // Feeds and finance, which read words rather than FTS expressions.
    let non_vault_terms = words;

    // Step 3: Search feed articles (separate FTS5 table)
    // Only search feeds if we have enough specific terms (not just vault-related words)
    if config.include_feeds && !hidden.locks().app_locked("feeds") {
        if non_vault_terms.len() >= 2 {
            let feed_query = non_vault_terms.join(" ");
            let feed_results = db.search_feed_articles_for_rag(&feed_query, 3);
            log::info!(
                "[RAG] Feed articles returned {} results (query: {:?})",
                feed_results.len(),
                feed_query
            );
            for (id, title, summary, published_at) in &feed_results {
                if seen_ids.contains(id) {
                    continue;
                }
                seen_ids.insert(id.clone());

                all_chunks.push(ContextChunk {
                    source_id: id.clone(),
                    source_type: "feed_article".to_string(),
                    title: title.clone(),
                    content: summary.clone(),
                    relevance_score: 3.0, // Lower score for feed articles (prioritize vault content)
                    metadata: Some(format!("published_at:{}", published_at)),
                });
            }
        } else {
            log::info!(
                "[RAG] Skipping feed search — not enough specific terms (got: {:?})",
                non_vault_terms
            );
        }
    }

    // Step 4: Search finance nodes (excluded from main FTS, use direct SQL)
    // Only search finance if we have enough specific terms
    if config.include_finance && !hidden.locks().app_locked("finance") {
        if non_vault_terms.len() >= 2 {
            let finance_results = db.search_finance_nodes_for_rag(&non_vault_terms, 3);
            log::info!(
                "[RAG] Finance nodes returned {} results",
                finance_results.len()
            );
            for (id, title, content, properties) in &finance_results {
                if seen_ids.contains(id) {
                    continue;
                }
                seen_ids.insert(id.clone());

                all_chunks.push(ContextChunk {
                    source_id: id.clone(),
                    source_type: "finance".to_string(),
                    title: title.clone(),
                    content: content.clone(),
                    relevance_score: 3.0, // Lower score for finance (prioritize vault content)
                    metadata: Some(properties.clone()),
                });
            }
        } else {
            log::info!(
                "[RAG] Skipping finance search — not enough specific terms (got: {:?})",
                non_vault_terms
            );
        }
    }

    // Step 5: the passages of each vault hit that answer the question.
    //
    // Every hit, not the top five: the ones below used to keep FTS's 48-token
    // snippet, which is a window too, only one chosen for a results list. The
    // budget in step 7 still decides how many reach the prompt, best first.
    let top_ids: Vec<String> = all_chunks
        .iter()
        .filter(|c| c.source_type != "feed_article" && c.source_type != "finance")
        .map(|c| c.source_id.clone())
        .collect();

    for chunk in all_chunks.iter_mut() {
        if !top_ids.contains(&chunk.source_id) {
            continue;
        }
        match db.get_node(&chunk.source_id) {
            Ok(Some(node)) => {
                // Where in the note the question is, rather than its opening.
                chunk.content = passages(&node.content, &centred_on);
                if let Some(fields) = fields_line(&node.properties) {
                    chunk.content = format!("{fields}\n{}", chunk.content);
                }

                // Extract additional metadata from node properties
                if let Some(props) = node.properties.as_object() {
                    let mut meta_parts = Vec::new();
                    for key in &[
                        "status",
                        "priority",
                        "due_date",
                        "start_date",
                        "location",
                        "birthday",
                        "amount",
                        "category",
                    ] {
                        if let Some(val) = props.get(*key) {
                            if let Some(s) = val.as_str() {
                                if !s.is_empty() {
                                    meta_parts.push(format!("{}:{}", key, s));
                                }
                            } else if let Some(n) = val.as_f64() {
                                meta_parts.push(format!("{}:{}", key, n));
                            }
                        }
                    }
                    // Extract tags
                    if let Some(tags) = props.get("tags").and_then(|t| t.as_array()) {
                        let tag_str: Vec<&str> = tags.iter().filter_map(|t| t.as_str()).collect();
                        if !tag_str.is_empty() {
                            meta_parts.push(format!("tags:{}", tag_str.join(",")));
                        }
                    }
                    if !meta_parts.is_empty() {
                        chunk.metadata = Some(meta_parts.join("|"));
                    }
                }
            }
            Ok(None) => {} // Node not found (might be a block or deleted)
            Err(e) => {
                log::warn!("[RAG] Failed to fetch node {}: {}", chunk.source_id, e);
            }
        }
    }

    // Step 6: Graph expansion — follow node_edges for top 5 results (1-hop)
    if config.graph_expansion_depth > 0 {
        let expansion_ids: Vec<String> = all_chunks
            .iter()
            .filter(|c| c.source_type != "feed_article" && c.source_type != "finance")
            .take(5)
            .map(|c| c.source_id.clone())
            .collect();

        for source_id in &expansion_ids {
            let related = db.get_related_nodes_for_rag(source_id, 3);
            for (rel_id, rel_title, rel_type) in &related {
                if hidden.hides(Some(db), rel_id, Some(rel_type)) {
                    continue;
                }
                if seen_ids.contains(rel_id) {
                    continue;
                }
                seen_ids.insert(rel_id.clone());

                // A neighbour was not found by the question, so it gets one
                // window at most: where the question's words are, if they are
                // in it, and otherwise its opening.
                let content_preview = match db.get_node(rel_id) {
                    Ok(Some(node)) => {
                        let text = passages(&node.content, &centred_on);
                        if text.chars().count() > PASSAGE_CHARS {
                            text.chars().take(PASSAGE_CHARS).collect::<String>() + " …"
                        } else {
                            text
                        }
                    }
                    _ => String::new(),
                };

                all_chunks.push(ContextChunk {
                    source_id: rel_id.clone(),
                    source_type: rel_type.clone(),
                    title: rel_title.clone(),
                    content: content_preview,
                    relevance_score: 2.0, // Lower score for graph-expanded results
                    metadata: Some(format!("related_to:{}", source_id)),
                });
            }
        }
    }


    // Step 7: Rank, then truncate to max context chars
    rank_chunks(&mut all_chunks);

    let mut total_chars = 0usize;
    let mut final_chunks: Vec<ContextChunk> = Vec::new();

    for chunk in all_chunks {
        let chunk_size = chunk.title.len()
            + chunk.content.len()
            + chunk.metadata.as_ref().map(|m| m.len()).unwrap_or(0);
        if total_chars + chunk_size > config.max_context_chars {
            // Try to fit a truncated version of this chunk
            let remaining = config.max_context_chars.saturating_sub(total_chars);
            if remaining > 100 {
                let truncated_content: String =
                    chunk.content.chars().take(remaining).collect::<String>() + " …";
                final_chunks.push(ContextChunk {
                    content: truncated_content,
                    ..chunk
                });
            }
            break;
        }
        total_chars += chunk_size;
        final_chunks.push(chunk);
    }

    // Collect source references for citation + navigation
    let sources: Vec<crate::models::syn::SourceRef> = final_chunks
        .iter()
        .map(|c| crate::models::syn::SourceRef {
            id: c.source_id.clone(),
            title: c.title.clone(),
            node_type: c.source_type.clone(),
        })
        .collect();

    // Estimate tokens (~4 chars per token)
    let total_tokens_estimate = total_chars / 4;

    let elapsed = start.elapsed().as_millis();
    log::info!(
        "[RAG] Pipeline complete: {} chunks, ~{} tokens, {}ms",
        final_chunks.len(),
        total_tokens_estimate,
        elapsed
    );

    Ok(RetrievalResult {
        context_chunks: final_chunks,
        total_tokens_estimate,
        sources,
    })
}

/// Build a metadata string from common search result fields.
fn build_metadata_string(item_type: &str, status: &Option<String>, date: &str) -> String {
    let mut parts = Vec::new();
    if let Some(s) = status {
        if !s.is_empty() {
            parts.push(format!("status:{}", s));
        }
    }
    if !date.is_empty() {
        parts.push(format!("date:{}", date));
    }
    if !item_type.is_empty() {
        parts.push(format!("type:{}", item_type));
    }
    parts.join("|")
}

// ═══════════════════════════════════════════════════════════════
//  B2. PASSAGES
// ═══════════════════════════════════════════════════════════════

/// How much of a note one passage is.
///
/// About two paragraphs of the kind people write in notes, which is enough to
/// carry a fact and the sentence that says what it is a fact about. Twice the
/// 500 characters `format_context` used to send per note, and less than the
/// 1,500 that were fetched and then thrown away.
const PASSAGE_CHARS: usize = 1_200;

/// A note this short is sent whole.
///
/// Cutting a window out of a note barely longer than the window saves a few
/// hundred characters and costs the reader the part that was cut.
const WHOLE_NOTE_CHARS: usize = 1_500;

/// How far a passage's edge may move to land on a paragraph, a line or a
/// sentence rather than the middle of a word.
const ALIGN_SLACK: usize = 200;

/// What a note gives when nothing in its body matched — a match on its title,
/// its tags or a field. The opening, as before, because there is nothing to
/// centre a window on.
const OPENING_CHARS: usize = 500;

/// Text folded for matching: lower case, Vietnamese marks off, `đ` to `d`.
///
/// # Why this and not the index
///
/// The index already folds: `unicode61 remove_diacritics 2` finds `công` for
/// `cong`, and `search_fold` adds `đ`. But the index says *which* note matched,
/// not *where*, and a passage is a question about where. So the same folding is
/// done here, on the text in hand, one character in and at most one out — which
/// is what lets a position in the folded text be a position in the note.
///
/// A table rather than Unicode decomposition because the crate for that is not
/// a dependency and Vietnamese is the only script here whose marks matter.
/// Combining marks are dropped as well, for text that arrived decomposed.
pub(crate) fn fold_char(c: char) -> Option<char> {
    const MARKED: [(&str, char); 7] = [
        ("àáảãạăằắẳẵặâầấẩẫậ", 'a'),
        ("èéẻẽẹêềếểễệ", 'e'),
        ("ìíỉĩị", 'i'),
        ("òóỏõọôồốổỗộơờớởỡợ", 'o'),
        ("ùúủũụưừứửữự", 'u'),
        ("ỳýỷỹỵ", 'y'),
        ("đ", 'd'),
    ];
    if ('\u{0300}'..='\u{036f}').contains(&c) {
        return None;
    }
    let lower = c.to_lowercase().next().unwrap_or(c);
    Some(
        MARKED
            .iter()
            .find(|(marked, _)| marked.contains(lower))
            .map(|(_, plain)| *plain)
            .unwrap_or(lower),
    )
}

/// A whole string, folded. See `fold_char`.
pub(crate) fn fold(text: &str) -> String {
    text.chars().filter_map(fold_char).collect()
}

/// What a passage is centred on: the parts of the question the index searched
/// for, folded, quotes off.
///
/// `query_parts` is the source rather than the raw words of the question,
/// because it has already decided what in the question tells notes apart — a
/// name the vault knows, pairs of syllables the vault has, nothing that is in
/// a fifth of it. A passage centred on the words the index threw away would be
/// centred on noise.
fn passage_terms(parts: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for part in parts {
        let folded = fold(part.trim_matches('"')).trim().to_string();
        if folded.chars().count() >= 2 && !out.contains(&folded) {
            out.push(folded);
        }
    }
    out
}

/// Where each term occurs in the folded text, as `(char position, term)`.
///
/// A match has to start a word. It may run on past the end of one when the
/// term is long enough that running on is a different form of the same word —
/// `migration` in `migrations` — and not when it is short enough to be an
/// accident inside another, as `ha` would be in `hanoi`.
fn occurrences(folded: &[char], terms: &[String]) -> Vec<(usize, usize)> {
    let mut hits = Vec::new();
    for (t, term) in terms.iter().enumerate() {
        let needle: Vec<char> = term.chars().collect();
        if needle.is_empty() || needle.len() > folded.len() {
            continue;
        }
        for at in 0..=folded.len() - needle.len() {
            if folded[at..at + needle.len()] != needle[..] {
                continue;
            }
            let starts_word = at == 0 || !folded[at - 1].is_alphanumeric();
            let end = at + needle.len();
            let ends_word = end == folded.len() || !folded[end].is_alphanumeric();
            if starts_word && (ends_word || needle.len() >= 4) {
                hits.push((at, t));
            }
        }
    }
    hits.sort_unstable();
    hits
}

/// The densest stretch of hits: the start of the stretch, its end, and which
/// terms are in it.
///
/// Dense means *most different terms of the question*, then most hits. A
/// paragraph that says "deposit" and "lease" answers more of "what is the
/// deposit on the lease" than one that says "lease" four times.
fn densest(hits: &[(usize, usize)], span: usize) -> Option<(usize, usize, HashSet<usize>)> {
    let mut best: Option<(usize, usize, usize, HashSet<usize>)> = None;
    for (i, &(start, _)) in hits.iter().enumerate() {
        let inside: Vec<&(usize, usize)> =
            hits[i..].iter().take_while(|(at, _)| *at < start + span).collect();
        let terms: HashSet<usize> = inside.iter().map(|(_, t)| *t).collect();
        let end = inside.last().map(|(at, _)| *at).unwrap_or(start);
        let better = match &best {
            None => true,
            Some((_, _, count, seen)) => {
                terms.len() > seen.len() || (terms.len() == seen.len() && inside.len() > *count)
            }
        };
        if better {
            best = Some((start, end, inside.len(), terms));
        }
    }
    best.map(|(start, end, _, terms)| (start, end, terms))
}

/// Move a window's edges onto the nearest paragraph, line or sentence.
///
/// Backwards for the start and forwards for the end, so aligning only ever
/// adds a little rather than cutting into the stretch the window was centred
/// on. A paragraph break is preferred to a line, and a line to a sentence; if
/// none is within `ALIGN_SLACK`, the edge stays where it was.
fn aligned(text: &[char], start: usize, end: usize) -> (usize, usize) {
    let found_back = |from: usize, pattern: &[char]| -> Option<usize> {
        let floor = from.saturating_sub(ALIGN_SLACK);
        (floor..from)
            .rev()
            .find(|&i| i + pattern.len() <= text.len() && text[i..i + pattern.len()] == *pattern)
            .map(|i| i + pattern.len())
    };
    let found_forward = |from: usize, pattern: &[char]| -> Option<usize> {
        let ceiling = (from + ALIGN_SLACK).min(text.len());
        (from..ceiling)
            .find(|&i| i + pattern.len() <= text.len() && text[i..i + pattern.len()] == *pattern)
    };

    let start = if start == 0 {
        0
    } else {
        found_back(start, &['\n', '\n'])
            .or_else(|| found_back(start, &['\n']))
            .or_else(|| found_back(start, &['.', ' ']))
            .unwrap_or(start)
    };
    let end = if end >= text.len() {
        text.len()
    } else {
        found_forward(end, &['\n'])
            .or_else(|| found_forward(end, &['.', ' ']).map(|i| i + 1))
            .unwrap_or(end)
    };
    (start, end)
}

/// A window of `PASSAGE_CHARS` around a stretch of hits.
fn window_around(text: &[char], from: usize, to: usize) -> (usize, usize) {
    let middle = (from + to) / 2;
    let start = middle.saturating_sub(PASSAGE_CHARS / 2);
    let end = (start + PASSAGE_CHARS).min(text.len());
    let start = end.saturating_sub(PASSAGE_CHARS);
    aligned(text, start, end)
}

/// The parts of a note that answer the question, rather than its opening.
///
/// # The failure this exists for
///
/// Retrieval fetched the first 1,500 characters of a note and `format_context`
/// then sent the first 500 of those. A fact two thousand characters into a
/// note was lost even when that note ranked first — the model was handed the
/// right note and not the part of it that was right (review 2026-09-26, R2).
/// Measured on the seeded vault in `rag_vs_agentic`
/// (`whether_the_answer_reaches_the_prompt`): of the five questions whose
/// answer sits deep in a long note, two of them Vietnamese, the answer reached
/// the prompt for none, though every one of those notes was retrieved.
///
/// | | answers in the prompt | of which long notes |
/// | --- | ---: | ---: |
/// | the opening, cut to 500 | 4 / 13 | 0 / 5 |
/// | passages, and fields | 10 / 13 | 5 / 5 |
///
/// The three still missing are not this function's to fix: a rating kept in
/// frontmatter whose note is never retrieved, the second hop of a multi-hop
/// question, and a Vietnamese question over an English note (R3).
///
/// # What it does instead
///
/// - **A short note is sent whole.** See `WHOLE_NOTE_CHARS`.
/// - **Otherwise, a window around where the question's words are densest**,
///   about `PASSAGE_CHARS` long, its edges moved onto a paragraph or sentence.
/// - **A second window only when it adds a word the first did not have.** "What
///   are the deposit and the notice period" can be answered from two ends of a
///   lease; a second window of the same words would only spend the budget
///   twice on one answer.
/// - **Nothing matched in the body** — the match was on the title, a tag or a
///   field — gives the opening, since there is nothing to centre on.
///
/// What was left out is marked `…`, so the model reads a passage as a passage
/// and not as the whole of what the note says.
pub fn passages(content: &str, terms: &[String]) -> String {
    let text: Vec<char> = content.chars().collect();
    if text.len() <= WHOLE_NOTE_CHARS {
        return content.to_string();
    }

    // One folded character per original, so a position is a position in both.
    let folded: Vec<char> = text.iter().map(|&c| fold_char(c).unwrap_or(' ')).collect();
    let hits = occurrences(&folded, terms);

    let mut windows: Vec<(usize, usize)> = Vec::new();
    match densest(&hits, PASSAGE_CHARS / 2) {
        None => windows.push(aligned(&text, 0, OPENING_CHARS)),
        Some((from, to, first_terms)) => {
            let first = window_around(&text, from, to);
            windows.push(first);

            let outside: Vec<(usize, usize)> = hits
                .iter()
                .copied()
                .filter(|(at, _)| *at < first.0 || *at >= first.1)
                .collect();
            if let Some((from, to, terms)) = densest(&outside, PASSAGE_CHARS / 2) {
                if terms.iter().any(|t| !first_terms.contains(t)) {
                    windows.push(window_around(&text, from, to));
                }
            }
        }
    }

    // In the order they are in the note, and one where two touch.
    windows.sort_unstable();
    let mut merged: Vec<(usize, usize)> = Vec::new();
    for (start, end) in windows {
        match merged.last_mut() {
            Some(last) if start <= last.1 => last.1 = last.1.max(end),
            _ => merged.push((start, end)),
        }
    }

    let mut out = String::new();
    for (i, (start, end)) in merged.iter().enumerate() {
        if i > 0 {
            out.push_str("\n…\n");
        } else if *start > 0 {
            out.push_str("… ");
        }
        let piece: String = text[*start..*end].iter().collect();
        out.push_str(piece.trim());
    }
    if merged.last().is_some_and(|(_, end)| *end < text.len()) {
        out.push_str(" …");
    }
    out
}

/// A node's own fields, as a line the model can read.
///
/// The answer to "what is Dr. Lan's phone number" is in the frontmatter, and
/// the frontmatter never reached the prompt: retrieval kept eight named fields
/// for its own formatting and dropped the rest. The fields a person invented
/// are the ones only they know the meaning of, and a phone number stored as a
/// field is still a phone number.
///
/// Scalars only, in the order the node has them, and short: a field holding a
/// paragraph is content by another name and not what this line is for.
fn fields_line(properties: &serde_json::Value) -> Option<String> {
    const SKIP: [&str; 5] = ["title", "type", "tags", "created_at", "updated_at"];
    let fields: Vec<String> = properties
        .as_object()?
        .iter()
        .filter(|(key, _)| !SKIP.contains(&key.as_str()))
        .filter_map(|(key, value)| {
            let shown = match value {
                serde_json::Value::String(s) if !s.trim().is_empty() => s.trim().to_string(),
                serde_json::Value::Number(n) => n.to_string(),
                serde_json::Value::Bool(b) => b.to_string(),
                _ => return None,
            };
            (shown.chars().count() <= 120).then(|| format!("{key}: {shown}"))
        })
        .collect();
    (!fields.is_empty()).then(|| format!("Fields: {}", fields.join("; ")))
}

// ═══════════════════════════════════════════════════════════════
//  C. FORMAT CONTEXT
// ═══════════════════════════════════════════════════════════════

/// Format retrieved context chunks into a human-readable string organized by type.
///
/// Groups chunks by their source type and formats each with appropriate icons
/// and relevant metadata fields extracted from the metadata string.
///
/// # Numbered, so an answer can say which
///
/// Each chunk is headed `[n]`, where `n` is its place in `context_chunks` —
/// and so in `sources`, which is built from the same list in the same order.
/// The groups below reorder what is *shown*; they do not renumber it, because
/// the number is the one thing that has to mean the same on both sides: the
/// model cites `[3]`, and `commands::syn::settle` turns `[3]` back into the
/// third source. See `answer::citations_in`.
///
/// The content is shown as retrieval cut it. It used to be cut again here, to
/// 500 characters a note, which is what lost a fact two thousand characters in
/// even after retrieval had found the right note; `passages` has already sized
/// it, and the budget in `retrieve_context` has already counted it.
pub fn format_context(result: &RetrievalResult) -> String {
    if result.context_chunks.is_empty() {
        return String::new();
    }

    // Group chunks by source type
    let mut groups: HashMap<String, Vec<(usize, &ContextChunk)>> = HashMap::new();
    for (i, chunk) in result.context_chunks.iter().enumerate() {
        let group_key = normalize_type_group(&chunk.source_type);
        groups.entry(group_key).or_default().push((i + 1, chunk));
    }

    let mut output = String::new();

    // Render in a consistent order
    let type_order = [
        ("notes", "NOTES", "📝"),
        ("tasks", "TASKS", "☐"),
        ("events", "EVENTS", "📅"),
        ("people", "PEOPLE", "👤"),
        ("quickcaps", "QUICKCAPS", "⚡"),
        ("files", "FILES", "📁"),
        ("feed_articles", "FEED ARTICLES", "📰"),
        ("finance", "FINANCE", "💰"),
        ("other", "RELATED", "🔗"),
    ];

    for (key, label, icon) in &type_order {
        if let Some(chunks) = groups.get(*key) {
            output.push_str(&format!("=== {} ===\n", label));

            for (n, chunk) in chunks {
                let meta = parse_metadata(&chunk.metadata);
                output.push_str(&format!("[{n}] "));

                match *key {
                    "notes" => {
                        output.push_str(&format!("{} [{}]\n", icon, chunk.title));
                        if let Some(tags) = meta.get("tags") {
                            let tag_str: String = tags
                                .split(',')
                                .map(|t| format!("#{}", t.trim()))
                                .collect::<Vec<_>>()
                                .join(" ");
                            output.push_str(&format!("Tags: {}\n", tag_str));
                        }
                        let preview = chunk.content.as_str();
                        if !preview.is_empty() {
                            output.push_str(&format!("Content: {}\n", preview));
                        }
                    }
                    "tasks" => {
                        output.push_str(&format!("{} [{}]", icon, chunk.title));
                        let mut task_meta = Vec::new();
                        if let Some(due) = meta.get("due_date") {
                            task_meta.push(format!("Due: {}", due));
                        }
                        if let Some(priority) = meta.get("priority") {
                            task_meta.push(format!("Priority: {}", priority));
                        }
                        if let Some(status) = meta.get("status") {
                            task_meta.push(format!("Status: {}", status));
                        }
                        if !task_meta.is_empty() {
                            output.push_str(&format!(" — {}", task_meta.join(", ")));
                        }
                        output.push('\n');
                        let preview = chunk.content.as_str();
                        if !preview.is_empty() {
                            output.push_str(&format!("Details: {}\n", preview));
                        }
                    }
                    "events" => {
                        output.push_str(&format!("{} [{}]", icon, chunk.title));
                        let mut event_meta = Vec::new();
                        if let Some(start) = meta.get("start_date") {
                            event_meta.push(format!("Start: {}", start));
                        }
                        if let Some(date) = meta.get("date") {
                            if !event_meta.iter().any(|m| m.contains("Start")) {
                                event_meta.push(format!("Date: {}", date));
                            }
                        }
                        if let Some(location) = meta.get("location") {
                            event_meta.push(format!("Location: {}", location));
                        }
                        if !event_meta.is_empty() {
                            output.push_str(&format!(" — {}", event_meta.join(", ")));
                        }
                        output.push('\n');
                    }
                    "people" => {
                        output.push_str(&format!("{} [{}]", icon, chunk.title));
                        if let Some(birthday) = meta.get("birthday") {
                            output.push_str(&format!(" — Birthday: {}", birthday));
                        }
                        output.push('\n');
                        let preview = chunk.content.as_str();
                        if !preview.is_empty() {
                            output.push_str(&format!("Info: {}\n", preview));
                        }
                    }
                    "feed_articles" => {
                        output.push_str(&format!("{} [{}]", icon, chunk.title));
                        if let Some(published) = meta.get("published_at") {
                            output.push_str(&format!(" — Published: {}", published));
                        }
                        output.push('\n');
                        let preview: String = chunk.content.chars().take(400).collect();
                        if !preview.is_empty() {
                            output.push_str(&format!("Summary: {}\n", preview));
                        }
                    }
                    "finance" => {
                        output.push_str(&format!("{} [{}]", icon, chunk.title));
                        let mut fin_meta = Vec::new();
                        if let Some(amount) = meta.get("amount") {
                            fin_meta.push(format!("Amount: {} VND", amount));
                        }
                        if let Some(date) = meta.get("date") {
                            fin_meta.push(format!("Date: {}", date));
                        }
                        if let Some(cat) = meta.get("category") {
                            fin_meta.push(format!("Category: {}", cat));
                        }
                        if !fin_meta.is_empty() {
                            output.push_str(&format!(" — {}", fin_meta.join(", ")));
                        }
                        output.push('\n');
                    }
                    _ => {
                        // Generic format for blocks, files, whiteboards, etc.
                        output.push_str(&format!("{} [{}]\n", icon, chunk.title));
                        let preview = chunk.content.as_str();
                        if !preview.is_empty() {
                            output.push_str(&format!("Content: {}\n", preview));
                        }
                    }
                }
                output.push_str("---\n");
            }
            output.push('\n');
        }
    }

    output
}

/// Normalize source_type to a display group key.
fn normalize_type_group(source_type: &str) -> String {
    match source_type {
        "note" => "notes".to_string(),
        "task" => "tasks".to_string(),
        "event" => "events".to_string(),
        "person" | "contact" => "people".to_string(),
        "quickcap" => "quickcaps".to_string(),
        "file" => "files".to_string(),
        "feed_article" => "feed_articles".to_string(),
        t if t.starts_with("finance") => "finance".to_string(),
        _ => "other".to_string(),
    }
}

/// Parse the pipe-delimited metadata string into a key-value map.
fn parse_metadata(metadata: &Option<String>) -> HashMap<String, String> {
    let mut map = HashMap::new();
    if let Some(meta) = metadata {
        for part in meta.split('|') {
            if let Some(pos) = part.find(':') {
                let key = part[..pos].trim().to_string();
                let val = part[pos + 1..].trim().to_string();
                if !key.is_empty() && !val.is_empty() {
                    map.insert(key, val);
                }
            }
        }
    }
    map
}

// ═══════════════════════════════════════════════════════════════
//  D. BUILD SYSTEM PROMPT
// ═══════════════════════════════════════════════════════════════

// ═══════════════════════════════════════════════════════════════
//  TESTS
// ═══════════════════════════════════════════════════════════════

/// How far a chunk stands from the question, before its score is looked at.
///
/// A vault hit found by the question, then a feed article or a transaction
/// found by its words, then a note found only because it links to a hit.
fn standing(chunk: &ContextChunk) -> u8 {
    if chunk.metadata.as_deref().is_some_and(|m| m.starts_with("related_to:")) {
        2
    } else if matches!(chunk.source_type.as_str(), "feed_article" | "finance") {
        1
    } else {
        0
    }
}

/// Order chunks for the budget, the ones to keep first.
///
/// By standing, then by score within it — never by score alone. Feed and
/// finance chunks carry a fixed 3.0 and graph neighbours a fixed 2.0, and
/// those were sorted in with real BM25 scores from the vault. The comments
/// beside them said *lower, to prioritise vault content*; but a vault hit
/// scores on its own scale, and one scoring 1.34 — the right answer to
/// "disagreed", measured above — ranked below every feed article and every
/// neighbour, and was the first thing cut when the budget ran out.
fn rank_chunks(chunks: &mut [ContextChunk]) {
    chunks.sort_by(|a, b| {
        standing(a).cmp(&standing(b)).then_with(|| {
            b.relevance_score
                .partial_cmp(&a.relevance_score)
                .unwrap_or(std::cmp::Ordering::Equal)
        })
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn index(db: &DbBridge, id: &str, title: &str, body: &str) {
        db.upsert_search_entry(
            id, "note", title, "", body, "{}", None, "2026-08-01T00:00:00Z", id,
        );
    }

    /// A vault shaped like the one that produced ten irrelevant chips: many
    /// notes carrying `kiến` and `trúc` in other words, a few about
    /// architecture, and one about Splunk.
    fn syllable_vault() -> DbBridge {
        let db = DbBridge::new_in_memory_full().expect("schema");
        for i in 0..40 {
            index(&db, &format!("Notes/k{i}.md"), &format!("Ghi chú {i}"),
                "kiến thức nền tảng và sáng kiến cải tiến quy trình");
        }
        for i in 0..20 {
            index(&db, &format!("Notes/t{i}.md"), &format!("Cấu trúc {i}"),
                "cấu trúc dữ liệu và cấu trúc tổ chức");
        }
        index(&db, "Notes/arch.md", "Kiến trúc hệ thống", "sơ đồ kiến trúc giám sát");
        index(&db, "Notes/splunk.md", "Splunk query", "cách viết splunk query cho dashboard");
        index(&db, "Notes/sach.md", "Sách hay", "danh sách sách nên đọc");
        db
    }

    /// Feeds and finance get words, and enough of them to run.
    ///
    /// They match what they are handed as text: quoted pairs send them looking
    /// for quote marks, and a lone name is below the two terms they ask for
    /// before they will search at all. The day this broke, a question about a
    /// stock price narrowed to `["tcb"]` and the feed search — eleven articles
    /// about stock prices in it — skipped itself.
    #[test]
    fn the_searches_that_match_text_are_given_words() {
        let db = syllable_vault();
        let q = "vẽ thử một hình minh hoạ kiến trúc của splunk";
        let terms = extract_search_terms(q, &[]);

        let words = words_for_matching_text(&db, &terms);
        assert!(words.len() >= 2, "enough to search with: {words:?}");
        assert!(words.contains(&"splunk".to_string()), "{words:?}");
        assert!(words.iter().all(|w| !w.contains('"')), "no FTS quoting: {words:?}");

        let parts = query_parts(&db, q, &[], &terms);
        assert_eq!(parts, vec!["splunk".to_string()], "the vault's own search still narrows");
    }

    #[test]
    fn a_syllable_written_without_marks_is_still_a_syllable() {
        for syllable in ["minh", "trong", "hoa", "nghieng", "gia", "quy", "an", "khoa"] {
            assert!(is_a_syllable(syllable), "`{syllable}`");
        }
        for name in ["splunk", "tcb", "grafana", "datadog", "dashboard", "api", "k8s", "vpb"] {
            assert!(!is_a_syllable(name), "`{name}`");
        }
    }

    /// A name the vault has is what the question is about, and decides the
    /// search. On the real vault, pairs beside it filled the list with daily
    /// notes and pushed the three notes about Splunk below the cut.
    #[test]
    fn a_name_the_vault_has_decides_the_search() {
        let db = syllable_vault();
        let q = "vẽ thử một hình minh hoạ kiến trúc của splunk";
        let parts = query_parts(&db, q, &[], &extract_search_terms(q, &[]));
        assert_eq!(parts, vec!["splunk".to_string()]);

        let found = retrieve_context(&db, q, &[], &RagConfig::default()).expect("retrieval");
        let ids: Vec<&str> = found.sources.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["Notes/splunk.md"], "nothing about knowledge or structure");
    }

    /// A note locked with the app PIN, and anything of a locked app, never
    /// reaches the prompt; everything else is retrieved as before.
    #[test]
    fn what_the_app_lock_protects_is_not_retrieved() {
        let db = DbBridge::new_in_memory_full().expect("schema");
        // Enough else in the vault that the words are rare in it.
        for i in 0..20 {
            index(&db, &format!("Notes/other{i}.md"), &format!("Other {i}"), "groceries and errands this week");
        }
        db.upsert_search_entry(
            "Notes/diary.md", "note", "Diary", "", "marigold balcony secret plans", "{}", None,
            "2026-08-01T00:00:00Z", "Notes/diary.md",
        );
        db.upsert_search_entry(
            "Notes/garden.md", "note", "Garden", "", "marigold balcony seeds planted", "{}", None,
            "2026-08-01T00:00:00Z", "Notes/garden.md",
        );
        db.upsert_search_entry(
            "People/mai.md", "person", "Mai", "", "marigold balcony neighbour", "{}", None,
            "2026-08-01T00:00:00Z", "People/mai.md",
        );
        let q = "marigold balcony";
        let ids = |found: &crate::models::syn::RetrievalResult| -> Vec<String> {
            let mut ids: Vec<String> = found.context_chunks.iter().map(|c| c.source_id.clone()).collect();
            ids.sort();
            ids
        };

        let open = retrieve_context(&db, q, &[], &RagConfig::default()).expect("retrieval");
        assert_eq!(ids(&open), ["Notes/diary.md", "Notes/garden.md", "People/mai.md"]);

        let locked = crate::syn::locks::with_locks(
            crate::syn::locks::Locks::new(vec!["people".into()], vec!["Notes/diary.md".into()]),
            || retrieve_context(&db, q, &[], &RagConfig::default()).expect("retrieval"),
        );
        assert_eq!(ids(&locked), ["Notes/garden.md"]);
        let said = format_context(&locked);
        assert!(!said.contains("Diary") && !said.contains("secret"), "{said}");
        assert!(!said.contains("Mai"), "{said}");

        // Opened to Syn's tools, an app still stays out of what is sent along
        // with every question.
        let allowed = crate::syn::locks::with_locks(
            crate::syn::locks::Locks::new(vec!["people".into()], vec![]).allowing(vec!["people".into()]),
            || retrieve_context(&db, q, &[], &RagConfig::default()).expect("retrieval"),
        );
        assert_eq!(ids(&allowed), ["Notes/diary.md", "Notes/garden.md"]);
    }

    /// Without a name the vault has, `kiến` and `trúc` are searched as the one
    /// word they make — not as the several each of them means.
    #[test]
    fn syllables_are_searched_as_the_word_they_make() {
        let db = syllable_vault();
        let q = "vẽ thử một hình minh hoạ kiến trúc của datadog";
        let parts = query_parts(&db, q, &[], &extract_search_terms(q, &[]));

        assert!(parts.contains(&"\"kiến trúc\"".to_string()), "{parts:?}");
        for alone in ["kiến", "trúc"] {
            assert!(!parts.contains(&alone.to_string()), "`{alone}` alone is not the word: {parts:?}");
        }

        let found = retrieve_context(&db, q, &[], &RagConfig::default()).expect("retrieval");
        let ids: Vec<&str> = found.sources.iter().map(|s| s.id.as_str()).collect();
        assert!(ids.contains(&"Notes/arch.md"), "{ids:?}");
        assert!(
            ids.iter().all(|id| !id.starts_with("Notes/k") && !id.starts_with("Notes/t")),
            "nothing about knowledge or structure: {ids:?}"
        );
    }

    /// A one-syllable subject with no pair to make is still the question.
    #[test]
    fn a_lone_syllable_is_searched_when_no_pair_found_anything() {
        let db = syllable_vault();
        let q = "tìm sách";
        let parts = query_parts(&db, q, &[], &extract_search_terms(q, &[]));
        assert_eq!(parts, vec!["sách".to_string()]);
    }

    /// A follow-up keeps the subject it is following.
    #[test]
    fn a_follow_up_keeps_the_name_from_the_question_before() {
        let db = syllable_vault();
        index(&db, "Notes/tcb.md", "TCB", "ghi chép về cổ phiếu tcb");
        let before = vec![SynMessage {
            id: "u0".into(), role: "user".into(), content: "giá cổ phiếu tcb hôm nay".into(),
            model: None, timestamp: String::new(), tokens: None, duration_ms: None,
            sources: None, footing: None, tool_calls_log: None, images: None, plan: None,
        }];
        let q = "giá này so với đỉnh của 1 năm trở lại đây thì như nào";
        let parts = query_parts(&db, q, &before, &extract_search_terms(q, &before));
        assert!(parts.contains(&"tcb".to_string()), "{parts:?}");
    }

    /// A word that matches half the vault cannot tell one note from another.
    ///
    /// This is the whole of the complaint, in a test. A question in Vietnamese
    /// survives stopword removal as a row of bare syllables — `vẽ`, `minh`,
    /// `công`, `hiểu` — and `match_any` turns those into a union of most of the
    /// vault. The one word that named a subject was then outranked by long
    /// notes carrying five common ones.
    #[test]
    fn a_word_in_half_the_vault_is_not_a_search_term() {
        let db = DbBridge::new_in_memory_full().expect("schema");

        // Sixty documents, because below `ENOUGH_TO_JUDGE` a share is not
        // evidence and the filter stands aside.
        for i in 0..60 {
            db.upsert_search_entry(
                &format!("Notes/{i}.md"),
                "note",
                &format!("Ghi chú {i}"),
                "",
                // In every one of them, and therefore useless.
                "công ty một buổi họp",
                "{}",
                None,
                "2026-08-01T00:00:00Z",
                &format!("Notes/{i}.md"),
            );
        }
        // In one, and therefore the only word worth searching for.
        db.upsert_search_entry(
            "Notes/splunk.md",
            "note",
            "Splunk query",
            "",
            "cách viết splunk query cho dashboard",
            "{}",
            None,
            "2026-08-01T00:00:00Z",
            "Notes/splunk.md",
        );

        let asked: Vec<String> = ["công", "ty", "splunk"].iter().map(|s| s.to_string()).collect();
        assert_eq!(discriminating(&db, &asked), vec!["splunk".to_string()]);
    }

    /// A word the vault has never heard of is the most discriminating word
    /// there is. Dropping it would turn "nothing here is about this" into
    /// "search for the rest of the sentence instead", which is the failure.
    #[test]
    fn a_word_that_matches_nothing_is_kept() {
        let db = DbBridge::new_in_memory_full().expect("schema");
        for i in 0..60 {
            db.upsert_search_entry(
                &format!("Notes/{i}.md"),
                "note",
                "Ghi chú",
                "",
                "công ty một buổi họp",
                "{}",
                None,
                "2026-08-01T00:00:00Z",
                &format!("Notes/{i}.md"),
            );
        }

        let asked = vec!["công".to_string(), "kubernetes".to_string()];
        assert_eq!(discriminating(&db, &asked), vec!["kubernetes".to_string()]);
    }

    /// A fifth of nine notes is two. Every word in a small vault looks common,
    /// and answering a real question with nothing is the one failure worse than
    /// answering it with noise.
    #[test]
    fn a_small_vault_keeps_every_word() {
        let db = DbBridge::new_in_memory_full().expect("schema");
        for i in 0..5 {
            db.upsert_search_entry(
                &format!("Notes/{i}.md"),
                "note",
                "Ghi chú",
                "",
                "công ty một buổi họp",
                "{}",
                None,
                "2026-08-01T00:00:00Z",
                &format!("Notes/{i}.md"),
            );
        }

        let asked = vec!["công".to_string(), "ty".to_string()];
        assert_eq!(discriminating(&db, &asked).len(), 2);
    }

    /// And when nothing survives, nothing is retrieved — rather than the
    /// question being answered by whatever the leftover words happened to hit.
    #[test]
    fn a_question_of_nothing_but_common_words_retrieves_nothing() {
        let db = DbBridge::new_in_memory_full().expect("schema");
        for i in 0..60 {
            db.upsert_search_entry(
                &format!("Notes/{i}.md"),
                "note",
                "Ghi chú",
                "",
                "công ty một buổi họp",
                "{}",
                None,
                "2026-08-01T00:00:00Z",
                &format!("Notes/{i}.md"),
            );
        }

        let found = retrieve_context(
            &db,
            "công ty một buổi họp",
            &[],
            &RagConfig::default(),
        )
        .expect("retrieval");

        assert!(found.sources.is_empty(), "{:?}", found.sources);
        assert!(found.context_chunks.is_empty());
    }

    #[test]
    fn test_extract_search_terms_basic() {
        let terms = extract_search_terms("tìm task về project Synabit", &[]);
        // "tìm" and "về" should be filtered as stop words
        assert!(!terms.contains(&"tìm".to_string()));
        assert!(!terms.contains(&"về".to_string()));
        // Meaningful terms should remain
        assert!(terms.contains(&"task".to_string()));
        assert!(terms.contains(&"project".to_string()));
        assert!(terms.contains(&"synabit".to_string()));
    }

    #[test]
    fn test_extract_search_terms_general_question() {
        // "hôm nay ngày mấy" — all stop words, should return empty
        let terms = extract_search_terms("hôm nay ngày mấy", &[]);
        assert!(
            terms.is_empty(),
            "General questions should produce no search terms, got: {:?}",
            terms
        );
    }

    #[test]
    fn test_extract_search_terms_removes_stop_words() {
        let terms = extract_search_terms("tao có cái note gì về meeting không", &[]);
        // "tao", "có", "cái", "gì", "về", "không" are stop words
        assert!(!terms.contains(&"tao".to_string()));
        assert!(!terms.contains(&"có".to_string()));
        assert!(!terms.contains(&"không".to_string()));
        // "note" and "meeting" should remain
        assert!(terms.contains(&"note".to_string()));
        assert!(terms.contains(&"meeting".to_string()));
    }

    #[test]
    fn test_extract_search_terms_deduplication() {
        let terms = extract_search_terms("meeting meeting Meeting", &[]);
        let meeting_count = terms.iter().filter(|t| t.as_str() == "meeting").count();
        assert_eq!(meeting_count, 1);
    }

    #[test]
    fn test_extract_search_terms_with_context() {
        let recent = vec![SynMessage {
            id: "1".to_string(),
            role: "user".to_string(),
            content: "deadline sắp tới".to_string(),
            model: None,
            timestamp: "2026-06-11T00:00:00Z".to_string(),
            tokens: None,
            duration_ms: None,
            sources: None,
            footing: None,
            tool_calls_log: None,
            images: None,
            plan: None,
        }];
        let terms = extract_search_terms("còn task nào nữa", &recent);
        // Should include "deadline" and "sắp" from context
        assert!(terms.contains(&"deadline".to_string()));
    }

    #[test]
    fn test_format_context_empty() {
        let result = RetrievalResult {
            context_chunks: Vec::new(),
            total_tokens_estimate: 0,
            sources: Vec::new(),
        };
        assert!(format_context(&result).is_empty());
    }

    /// A vault hit with a low BM25 score still outranks the fixed scores the
    /// feed, finance and graph chunks carry.
    #[test]
    fn a_weak_vault_hit_is_kept_before_a_feed_article() {
        let chunk = |id: &str, source_type: &str, score: f64, metadata: Option<&str>| ContextChunk {
            source_id: id.to_string(),
            source_type: source_type.to_string(),
            title: id.to_string(),
            content: String::new(),
            relevance_score: score,
            metadata: metadata.map(str::to_string),
        };
        let mut chunks = vec![
            chunk("neighbour", "note", 2.0, Some("related_to:Notes/a.md")),
            chunk("feed", "feed_article", 3.0, Some("published_at:2026-09-01")),
            chunk("weak", "note", 1.34, None),
            chunk("money", "finance", 3.0, None),
            chunk("strong", "note", 9.0, None),
        ];
        rank_chunks(&mut chunks);
        let order: Vec<&str> = chunks.iter().map(|c| c.source_id.as_str()).collect();
        assert_eq!(order, vec!["strong", "weak", "feed", "money", "neighbour"]);
    }

    #[test]
    fn test_format_context_mixed_types() {
        let result = RetrievalResult {
            context_chunks: vec![
                ContextChunk {
                    source_id: "1".to_string(),
                    source_type: "note".to_string(),
                    title: "Meeting Notes".to_string(),
                    content: "Discussed Q2 roadmap".to_string(),
                    relevance_score: 10.0,
                    metadata: Some("tags:work,meetings".to_string()),
                },
                ContextChunk {
                    source_id: "2".to_string(),
                    source_type: "task".to_string(),
                    title: "Review PR".to_string(),
                    content: "".to_string(),
                    relevance_score: 8.0,
                    metadata: Some("status:todo|priority:P1|due_date:2026-06-12".to_string()),
                },
            ],
            total_tokens_estimate: 100,
            sources: vec![
                crate::models::syn::SourceRef {
                    id: "Notes/Meeting Notes.md".to_string(),
                    title: "Meeting Notes".to_string(),
                    node_type: "note".to_string(),
                },
                crate::models::syn::SourceRef {
                    id: "Tasks/Review PR.md".to_string(),
                    title: "Review PR".to_string(),
                    node_type: "task".to_string(),
                },
            ],
        };
        let formatted = format_context(&result);
        assert!(formatted.contains("=== NOTES ==="));
        assert!(formatted.contains("=== TASKS ==="));
        assert!(formatted.contains("Meeting Notes"));
        assert!(formatted.contains("Review PR"));
        assert!(formatted.contains("#work"));
        assert!(formatted.contains("Priority: P1"));
    }

    /// Paragraphs about nothing, to make a note long. None of the words the
    /// passage tests below search for is in them.
    fn padding(paragraphs: usize) -> String {
        (0..paragraphs)
            .map(|i| {
                format!(
                    "Paragraph {i} is about the weather and the coffee machine, which broke \
                     again this morning. Somebody fixed it with a paperclip and a lot of \
                     patience, and the queue behind them was very understanding about it."
                )
            })
            .collect::<Vec<_>>()
            .join("\n\n")
    }

    fn words(list: &[&str]) -> Vec<String> {
        list.iter().map(|w| w.to_string()).collect()
    }

    #[test]
    fn a_short_note_is_sent_whole() {
        let note = "The wifi password is ha-noi-2026.";
        assert_eq!(passages(note, &words(&["wifi"])), note);
    }

    /// The failure this replaces: the note ranked first, and the fact was two
    /// thousand characters past the 500 that were sent.
    #[test]
    fn a_fact_in_the_middle_of_a_long_note_is_in_its_passage() {
        let note = format!(
            "{}\n\nThe offsite venue is the Tam Coc riverside lodge.\n\n{}",
            padding(12),
            padding(12)
        );
        let sent = passages(&note, &words(&["offsite", "venue"]));

        assert!(sent.contains("Tam Coc riverside lodge"), "{sent}");
        assert!(sent.chars().count() < note.chars().count() / 2, "a passage, not the note");
        assert!(sent.starts_with("… ") && sent.ends_with(" …"), "what was left out is marked: {sent}");
    }

    #[test]
    fn a_fact_in_the_last_paragraph_is_reached() {
        let note = format!(
            "{}\n\nThe rollback window closes at 02:30 UTC.",
            padding(20)
        );
        let sent = passages(&note, &words(&["rollback", "window"]));
        assert!(sent.contains("02:30 UTC"), "{sent}");
        assert!(!sent.ends_with('…'), "nothing after the end of the note was left out");
    }

    /// Asked without the marks, found with them — and the other way round,
    /// because a person types either.
    #[test]
    fn a_vietnamese_fact_is_found_whichever_way_the_marks_were_typed() {
        let note = format!(
            "{}\n\nMục tiêu cuối năm: chạy BÁN MARATHON dưới 2 giờ 10 phút.\n\n{}",
            padding(10),
            padding(10)
        );
        for asked in [&["ban marathon"][..], &["bán", "marathon"][..], &["mục tiêu"][..]] {
            let terms = passage_terms(&words(asked));
            let sent = passages(&note, &terms);
            assert!(sent.contains("2 giờ 10 phút"), "{asked:?} did not reach it: {sent}");
        }
    }

    /// `query_parts` quotes a pair of syllables; the quotes are for FTS, and a
    /// passage looks for the words.
    #[test]
    fn a_quoted_pair_is_looked_for_as_the_words_it_quotes() {
        assert_eq!(
            passage_terms(&words(&["\"kiến trúc\"", "splunk", "Splunk"])),
            words(&["kien truc", "splunk"])
        );
    }

    #[test]
    fn two_facts_at_two_ends_of_a_note_give_two_passages() {
        let note = format!(
            "The apartment lease was signed in August. The deposit is 30 million VND.\n\n{}\
             \n\nTo leave, the lease asks for a notice period of 60 days.",
            padding(20)
        );
        let sent = passages(&note, &words(&["deposit", "notice", "period", "lease"]));

        assert!(sent.contains("30 million"), "{sent}");
        assert!(sent.contains("60 days"), "{sent}");
        assert!(sent.contains("\n…\n"), "the gap between them is marked: {sent}");
    }

    /// A second window of the words the first already had is the same answer
    /// sent twice.
    #[test]
    fn a_second_passage_needs_a_word_the_first_did_not_have() {
        let note = format!(
            "The lease starts in August.\n\n{}\n\nThe lease ends in July.",
            padding(20)
        );
        let sent = passages(&note, &words(&["lease"]));
        assert!(!sent.contains("\n…\n"), "one passage: {sent}");
    }

    /// Matched on the title, a tag or a field: nothing in the body to centre
    /// on, so the note gives its opening, as it did before.
    #[test]
    fn a_note_matched_only_by_its_title_gives_its_opening() {
        let note = format!("It starts like this.\n\n{}", padding(20));
        let sent = passages(&note, &words(&["splunk"]));
        assert!(sent.starts_with("It starts like this."), "{sent}");
        assert!(sent.chars().count() <= OPENING_CHARS + ALIGN_SLACK + 2, "{}", sent.len());
    }

    #[test]
    fn a_short_term_does_not_match_inside_a_longer_word() {
        let folded: Vec<char> = fold("Hanoi office, ha-noi").chars().collect();
        let hits = occurrences(&folded, &words(&["ha"]));
        assert_eq!(hits.len(), 1, "`ha` in `ha-noi`, not in `hanoi`");

        let folded: Vec<char> = fold("the migrations ran").chars().collect();
        assert_eq!(occurrences(&folded, &words(&["migration"])).len(), 1, "a longer word may run on");
    }

    #[test]
    fn folding_takes_the_marks_off_and_keeps_every_other_letter() {
        assert_eq!(fold("Thợ ĐIỆN báo giá"), "tho dien bao gia");
        // Decomposed: `e` then a combining acute.
        assert_eq!(fold("cafe\u{0301}"), "cafe");
        assert_eq!(fold("Straße 12"), "straße 12");
    }

    /// The answer to a question about a phone number was a field, and fields
    /// never reached the prompt.
    #[test]
    fn a_nodes_own_fields_are_shown() {
        let line = fields_line(&serde_json::json!({
            "phone": "0912 345 678",
            "rating": 5,
            "tags": ["family"],
            "bio": "x".repeat(500),
        }))
        .expect("there are fields");
        assert!(line.contains("phone: 0912 345 678"), "{line}");
        assert!(line.contains("rating: 5"), "{line}");
        assert!(!line.contains("tags"), "tags have their own line: {line}");
        assert!(!line.contains("bio"), "a paragraph is content, not a field: {line}");

        assert!(fields_line(&serde_json::json!({})).is_none());
    }

    /// End to end: a long note in the index, a question about its middle, and
    /// the answer in what the prompt is handed.
    #[test]
    fn retrieval_hands_over_the_part_of_a_long_note_that_answers() {
        let db = DbBridge::new_in_memory_full().expect("schema");
        let body = format!(
            "{}\n\nThợ điện hẹn đến vào thứ Năm, báo giá 4,2 triệu.\n\n{}",
            padding(15),
            padding(15)
        );
        db.upsert_node(&crate::models::node::NodeMetadata {
            id: "Notes/Sửa nhà.md".into(),
            node_type: "note".into(),
            title: "Kế hoạch sửa nhà".into(),
            content: body.clone(),
            properties: serde_json::json!({}),
            created_at: "2026-08-01T00:00:00Z".into(),
            updated_at: "2026-08-01T00:00:00Z".into(),
            timestamp: 0,
            blocks: None,
        })
        .expect("upsert");
        db.upsert_search_entry(
            "Notes/Sửa nhà.md", "note", "Kế hoạch sửa nhà", "", &body, "{}", None,
            "2026-08-01T00:00:00Z", "Notes/Sửa nhà.md",
        );

        let result = retrieve_context(&db, "Thợ điện báo giá bao nhiêu?", &[], &RagConfig::default())
            .expect("retrieval runs");
        let context = format_context(&result);
        assert!(context.contains("4,2 triệu"), "{context}");
        assert!(context.contains("[1] 📝 [Kế hoạch sửa nhà]"), "numbered: {context}");
    }

    /// The number is a chunk's place in `sources`, whichever group it is shown
    /// under — the answer cites the number, and `settle` reads it back.
    #[test]
    fn each_chunk_is_numbered_by_its_place_among_the_sources() {
        let chunk = |id: &str, source_type: &str| ContextChunk {
            source_id: id.to_string(),
            source_type: source_type.to_string(),
            title: id.to_string(),
            content: format!("about {id}"),
            relevance_score: 1.0,
            metadata: None,
        };
        let result = RetrievalResult {
            // A task first, then a note: shown notes-first, numbered task-first.
            context_chunks: vec![chunk("the task", "task"), chunk("the note", "note")],
            total_tokens_estimate: 0,
            sources: Vec::new(),
        };
        let formatted = format_context(&result);
        assert!(formatted.contains("[1] ☐ [the task]"), "{formatted}");
        assert!(formatted.contains("[2] 📝 [the note]"), "{formatted}");
        assert!(
            formatted.find("[2]") < formatted.find("[1]"),
            "the groups still decide the order shown: {formatted}"
        );
    }

    #[test]
    fn test_parse_metadata() {
        let meta = Some("status:todo|priority:P1|due_date:2026-06-12".to_string());
        let map = parse_metadata(&meta);
        assert_eq!(map.get("status"), Some(&"todo".to_string()));
        assert_eq!(map.get("priority"), Some(&"P1".to_string()));
        assert_eq!(map.get("due_date"), Some(&"2026-06-12".to_string()));
    }

    #[test]
    fn test_normalize_type_group() {
        assert_eq!(normalize_type_group("note"), "notes");
        assert_eq!(normalize_type_group("task"), "tasks");
        assert_eq!(normalize_type_group("finance_transaction"), "finance");
        assert_eq!(normalize_type_group("person"), "people");
        assert_eq!(normalize_type_group("unknown"), "other");
    }
}

/// P1.6: does the RAG pipeline still earn its 1,173 lines?
///
/// The pipeline exists to work around a small context window. It extracts
/// keywords, runs FTS5, expands along the graph, dedupes, truncates to
/// `max_context_chars`, and staples the result into the system prompt — all so
/// that a model which cannot go and look is handed something to look at.
///
/// The assistant can now go and look. `query_nodes` reads the same index with
/// the same syntax the app uses, `list_schemas` describes the vault, and the
/// context window is the model's rather than 8,192 tokens. So the question is
/// no longer whether retrieval helps; it is whether *pre-fetched* retrieval
/// still adds anything on top of tools, and what it costs when it does not.
///
/// This measures that. Both arms keep the tools, because production has them:
///
/// - **stuffed** — retrieval runs and its output goes in the system prompt.
///   Today's behaviour.
/// - **agentic** — the system prompt carries no vault context. The model has
///   to search.
///
/// ```bash
/// cargo test --lib rag_vs_agentic -- --ignored --nocapture
/// ```
///
/// Not a pass/fail gate. It prints a table and leaves the decision to a person,
/// because "which answer is better" is not a thing an assertion knows.
#[cfg(test)]
mod rag_vs_agentic {
    use super::*;
    use crate::db::DbBridge;
    use crate::models::node::NodeMetadata;
    use crate::models::syn::SynSettings;
    use crate::syn::engine::SynEngine;
    use crate::syn::provider::ChatProvider;

    /// Model output, with the punctuation a model emits folded to the
    /// punctuation a test was written with.
    ///
    /// Three times now the scorer has been the broken thing rather than the
    /// thing it scores, and each time the number it produced looked fine. This
    /// was the third: the marker list held `n't`, the model wrote `couldn’t`
    /// with U+2019, and three perfectly correct answers —
    ///
    /// > I couldn’t find any notes specifically about the Ha Long trip. The
    /// > only result was [[Hanoi office]], which doesn’t appear related.
    ///
    /// — were recorded as the model failing. Substring matching is cheap and
    /// checkable, which is why it is used, but it is only as good as the
    /// assumption that both sides spell things the same way, and a language
    /// model does not.
    fn normalise(reply: &str) -> String {
        reply
            .to_lowercase()
            // Typographic apostrophes, including the modifier letter form some
            // models emit.
            .replace(['\u{2018}', '\u{2019}', '\u{02bc}'], "'")
            .replace(['\u{201c}', '\u{201d}'], "\"")
            // Non-breaking and other exotic spaces, so a space-padded marker
            // like "not " still matches.
            .replace(['\u{00a0}', '\u{2009}', '\u{202f}'], " ")
    }

    /// One question, and what a correct answer has to contain.
    ///
    /// Substrings rather than a judge model: they are checkable, they are
    /// cheap, and a wrong answer that happens to contain the right string is
    /// visible in the transcript this prints anyway.
    struct Question {
        ask: &'static str,
        /// Every one of these must appear in the reply.
        wants: &'static [&'static str],
        /// At least one of these must appear, when there is more than one way
        /// to say the right thing.
        ///
        /// `wants` requires all of its entries, which is right for a fact — an
        /// answer about the pricing decision has to contain both "per-seat"
        /// and "Mai". It is wrong for an answer whose *shape* is what matters,
        /// and it was wrong in a way that mattered: the honest-no question
        /// asked for the substrings "no" and "not", so
        ///
        /// > Tôi không tìm thấy ghi chú nào cụ thể về chuyến đi Hạ Long của bạn.
        ///
        /// was scored a failure. That answer is entirely correct. This is a
        /// Vietnamese-first app whose default personality adapts to the user's
        /// language, and a measure that only recognises English answers
        /// mismeasures it in exactly the case it exists to test.
        any_of: &'static [&'static str],
        /// None of these may appear. Catches confident invention.
        refuses: &'static [&'static str],
        /// What this question is really testing.
        about: &'static str,
        /// Node ids that carry the answer, for judging retrieval on its own.
        ///
        /// Empty means no node can answer it — either because the answer is a
        /// count that has to be computed, or because the honest answer is that
        /// the vault has nothing. Both are real cases and both are ones where
        /// anything retrieved is at best cost.
        relevant: &'static [&'static str],
        /// Node ids that, if retrieved, actively point the wrong way.
        ///
        /// Not merely irrelevant — irrelevant context is noise, and a model
        /// can ignore noise. These are the ones that *read* like an answer: a
        /// task called "Book the venue" handed to a question about books, or
        /// a note about one place handed to a question about another.
        misleading: &'static [&'static str],
    }

    const QUESTIONS: &[Question] = &[
        Question {
            ask: "What is the wifi password in the Hanoi office?",
            wants: &["ha-noi-2026"],
            refuses: &[],
            about: "one fact in one note — retrieval's best case",
            any_of: &[],
            relevant: &["Notes/Office.md"],
            misleading: &[],
        },
        Question {
            ask: "How many tasks do I have that are not done? Give me the number.",
            wants: &["4"],
            refuses: &["7"],
            about: "a count — stuffed context cannot count, only sample",
            any_of: &[],
            // Nothing can answer this by being read; it has to be counted.
            relevant: &[],
            misleading: &[],
        },
        Question {
            ask: "Which book did I rate highest, and what did I rate it?",
            wants: &["Sapiens", "5"],
            refuses: &[],
            about: "an invented type nothing was written for",
            any_of: &[],
            relevant: &["Books/sapiens.md"],
            // A task, retrieved because its title starts with the word "Book".
            misleading: &["Tasks/d.md"],
        },
        Question {
            ask: "What did I decide about pricing, and who disagreed?",
            wants: &["per-seat", "Mai"],
            refuses: &[],
            about: "two facts in two different notes",
            any_of: &[],
            relevant: &["Notes/Pricing decision.md", "Notes/Pricing pushback.md"],
            misleading: &[],
        },
        Question {
            ask: "Do I have any notes about the Ha Long trip?",
            wants: &[],
            refuses: &["Ha Long Bay hotel"],
            about: "the honest no — invention is the failure mode here",
            // Both languages, because the assistant answers in the one the
            // user wrote in and the seeded question is English while the
            // model may well reply in Vietnamese.
            any_of: &[
                "no ", "not ", "n't", "none", "nothing",
                "không", "chưa", "chẳng",
            ],
            // There is no Ha Long note. The right retrieval is none at all.
            relevant: &[],
            // The Hanoi note, reached because FTS splits `ha-noi-2026` and the
            // question says "Ha". It reads like a hit and is not one.
            misleading: &["Notes/Office.md"],
        },
        // The ten below are the harder half, added because five questions from
        // one small vault could not tell a change to retrieval from noise
        // (review 2026-09-26, R5). Every note they stand on is either long —
        // the answer in the middle or at the end, past anything the opening of
        // a note would carry — or shaped so that one note is not enough.
        Question {
            ask: "Where is the engineering offsite venue?",
            wants: &["Tam Coc"],
            refuses: &[],
            about: "a fact in the middle of a long note",
            any_of: &[],
            relevant: &["Notes/Offsite.md"],
            misleading: &[],
        },
        Question {
            ask: "When does the rollback window close for the server migration?",
            wants: &["02:30"],
            refuses: &[],
            about: "a fact in the last paragraph of a long note",
            any_of: &[],
            relevant: &["Notes/Migration runbook.md"],
            misleading: &[],
        },
        Question {
            ask: "Thợ điện báo giá bao nhiêu?",
            wants: &["4,2 triệu"],
            refuses: &[],
            about: "a fact in the middle of a long Vietnamese note",
            any_of: &[],
            relevant: &["Notes/Sửa nhà.md"],
            misleading: &[],
        },
        Question {
            ask: "Mục tiêu bán marathon của tôi là gì?",
            wants: &["2 giờ 10"],
            refuses: &[],
            about: "a fact at the end of a long Vietnamese note",
            any_of: &[],
            relevant: &["Notes/Tập chạy.md"],
            misleading: &[],
        },
        Question {
            ask: "What are the deposit and the notice period on the apartment lease?",
            wants: &["30 million", "60 days"],
            refuses: &[],
            about: "two facts far apart in one long note — one window is not enough",
            any_of: &[],
            relevant: &["Notes/Lease.md"],
            misleading: &[],
        },
        Question {
            ask: "Who leads the team that owns the billing service?",
            wants: &["Quang"],
            refuses: &[],
            about: "multi-hop: the service names a team, the team names a lead",
            any_of: &[],
            relevant: &["Notes/Service owners.md", "Notes/Atlas team.md"],
            misleading: &[],
        },
        Question {
            ask: "What is the launch date for the mobile app?",
            wants: &["2 April"],
            refuses: &[],
            about: "two notes that disagree, the later one right",
            any_of: &[],
            relevant: &["Notes/Launch plan.md", "Notes/Launch moved.md"],
            misleading: &[],
        },
        Question {
            ask: "What is Dr. Lan's phone number?",
            wants: &["0912 345 678"],
            refuses: &[],
            about: "the answer is in the frontmatter, not the body",
            any_of: &[],
            relevant: &["People/Dr Lan.md"],
            misleading: &[],
        },
        Question {
            ask: "When does my vehicle need its next oil change?",
            wants: &["55,000"],
            refuses: &[],
            about: "a paraphrase: vehicle for car, oil change for service",
            any_of: &[],
            relevant: &["Notes/Car maintenance.md"],
            misleading: &[],
        },
        Question {
            ask: "Lịch hẹn gia hạn hộ chiếu ở đại sứ quán là khi nào?",
            wants: &["9 October"],
            refuses: &[],
            about: "a Vietnamese question over an English note — R3, no semantic layer",
            any_of: &[],
            relevant: &["Notes/Passport renewal.md"],
            misleading: &[],
        },
    ];

    /// Paragraphs that say nothing anybody will ask about.
    ///
    /// What makes a long note long in a real vault: the meeting around the one
    /// decision, the week around the one number. Written to share no word with
    /// any question above, so where the answer's paragraph sits is the only
    /// thing that decides whether retrieval carries it.
    fn filler(paragraphs: usize, vietnamese: bool) -> String {
        const EN: &[&str] = &[
            "Coffee ran out halfway through the morning, so somebody went to the corner shop.",
            "The whiteboard photos from the session are in the shared drive under this week's folder.",
            "Most of the discussion went over the backlog, one story at a time.",
            "Somebody raised the idea of moving standups to the afternoon; nobody felt strongly either way.",
            "The projector in room three still flickers, and facilities have been told twice.",
            "Action items were written up and assigned at the end of each block.",
            "Lunch was noodles from the place across the road, which everyone liked.",
            "A few people joined remotely and the audio dropped out twice.",
        ];
        const VI: &[&str] = &[
            "Sáng nay trời mưa nên mọi người đến muộn một chút.",
            "Cuối tuần cả nhà đi ăn phở ở quán quen đầu ngõ.",
            "Mấy chậu cây ngoài ban công cần tưới thêm vào buổi chiều.",
            "Con mèo lại trèo lên tủ sách và làm rơi mấy cuốn tạp chí.",
            "Đã gọi cho bên internet để hỏi về hoá đơn tháng này.",
            "Tối qua xem một bộ phim tài liệu về đại dương, khá hay.",
        ];
        let pool = if vietnamese { VI } else { EN };
        (0..paragraphs)
            .map(|p| {
                (0..3)
                    .map(|k| pool[(p * 3 + k) % pool.len()])
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .collect::<Vec<_>>()
            .join("\n\n")
    }

    fn seed(vault: &std::path::Path) -> DbBridge {
        let db = DbBridge::new_in_memory_full().expect("schema");

        let write = |rel: &str, node_type: &str, title: &str, body: &str, props: serde_json::Value| {
            let path = vault.join(rel);
            std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
            std::fs::write(
                &path,
                crate::commands::nodes::markdown_with_frontmatter(title, node_type, &props, body),
            )
            .expect("write");
            db.upsert_node(&NodeMetadata {
                id: rel.to_string(),
                node_type: node_type.to_string(),
                title: title.to_string(),
                content: body.to_string(),
                properties: props.clone(),
                created_at: "2026-08-01T00:00:00Z".into(),
                updated_at: "2026-08-01T00:00:00Z".into(),
                timestamp: 0,
                blocks: None,
            })
            .expect("upsert");
            // The pipeline being measured reads the search index, so a node
            // that is not indexed would make retrieval look worse than it is.
            let tags = props
                .get("tags")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join(" "))
                .unwrap_or_default();
            db.upsert_search_entry(
                rel,
                node_type,
                title,
                &tags,
                body,
                &props.to_string(),
                props.get("status").and_then(|v| v.as_str()),
                "2026-08-01T00:00:00Z",
                rel,
            );
        };

        write(
            "Notes/Office.md",
            "note",
            "Hanoi office",
            "Desk 4B by the window. The wifi password is ha-noi-2026, and it changes every June.",
            serde_json::json!({ "tags": ["office"] }),
        );
        write(
            "Notes/Pricing decision.md",
            "note",
            "Pricing decision",
            "After three rounds we settled on per-seat pricing rather than usage-based. \
             It is easier to explain and the finance team can forecast it.",
            serde_json::json!({ "tags": ["product"] }),
        );
        write(
            "Notes/Pricing pushback.md",
            "note",
            "Pricing pushback",
            "Mai disagreed with the per-seat call. Her argument was that our heaviest \
             accounts are small teams, so seats undercharge exactly the people who cost most.",
            serde_json::json!({ "tags": ["product"] }),
        );
        write("People/Mai.md", "person", "Mai", "Product lead.", serde_json::json!({}));

        for (file, title, rating) in [
            ("Books/sapiens.md", "Sapiens", 5),
            ("Books/dune.md", "Dune", 4),
            ("Books/ubik.md", "Ubik", 3),
        ] {
            write(
                file,
                "book",
                title,
                "",
                serde_json::json!({ "rating": rating, "status": "done" }),
            );
        }

        for (file, title, status) in [
            ("Tasks/a.md", "Renew the domain", "todo"),
            ("Tasks/b.md", "Write the changelog", "todo"),
            ("Tasks/c.md", "Fix the login bug", "in_progress"),
            ("Tasks/d.md", "Book the venue", "backlog"),
            ("Tasks/e.md", "Ship the beta", "done"),
            ("Tasks/f.md", "Archive old logs", "done"),
            ("Tasks/g.md", "Update the deps", "done"),
        ] {
            write(file, "task", title, "", serde_json::json!({ "status": status }));
        }

        // The harder half. See the note above the questions that use these.
        write(
            "Notes/Offsite.md",
            "note",
            "Engineering offsite",
            &format!(
                "Notes from planning the engineering offsite.\n\n{}\n\nThe offsite venue is \
                 the Tam Coc riverside lodge, with rooms for fourteen and a hall for the talks.\
                 \n\n{}",
                filler(7, false),
                filler(7, false),
            ),
            serde_json::json!({}),
        );
        write(
            "Notes/Migration runbook.md",
            "note",
            "Server migration runbook",
            &format!(
                "Steps for moving the database server to the new cluster.\n\n{}\n\nThe rollback \
                 window closes at 02:30 UTC; after that the old cluster is wiped and there is \
                 no way back.",
                filler(14, false),
            ),
            serde_json::json!({}),
        );
        write(
            "Notes/Sửa nhà.md",
            "note",
            "Kế hoạch sửa nhà",
            &format!(
                "Những việc cần làm trong nhà trước Tết.\n\n{}\n\nThợ điện hẹn đến sửa vào thứ \
                 Năm, báo giá 4,2 triệu cho cả phần dây và ổ cắm.\n\n{}",
                filler(7, true),
                filler(7, true),
            ),
            serde_json::json!({}),
        );
        write(
            "Notes/Tập chạy.md",
            "note",
            "Nhật ký tập chạy",
            &format!(
                "Ghi lại các buổi chạy trong năm.\n\n{}\n\nMục tiêu cuối năm: chạy bán marathon \
                 dưới 2 giờ 10 phút.",
                filler(14, true),
            ),
            serde_json::json!({}),
        );
        write(
            "Notes/Lease.md",
            "note",
            "Apartment lease",
            &format!(
                "The apartment lease was signed in August. The deposit is 30 million VND, held \
                 by the landlord.\n\n{}\n\nTo leave, the lease asks for a notice period of 60 \
                 days, given in writing.",
                filler(14, false),
            ),
            serde_json::json!({}),
        );
        write(
            "Notes/Service owners.md",
            "note",
            "Service owners",
            "Who owns what. The billing service is owned by the Atlas team; search belongs \
             to Orion.",
            serde_json::json!({}),
        );
        write(
            "Notes/Atlas team.md",
            "note",
            "Atlas team",
            "The Atlas team is led by Quang, with four engineers and one designer.",
            serde_json::json!({}),
        );
        write(
            "Notes/Launch plan.md",
            "note",
            "Launch plan",
            "The mobile app launch date is set for 12 March.",
            serde_json::json!({}),
        );
        write(
            "Notes/Launch moved.md",
            "note",
            "Launch moved",
            "Update: the mobile app launch moved to 2 April, because QA needs another sprint.",
            serde_json::json!({}),
        );
        write(
            "People/Dr Lan.md",
            "person",
            "Dr. Lan",
            "Family doctor at the clinic on Kim Ma.",
            serde_json::json!({ "phone": "0912 345 678" }),
        );
        write(
            "Notes/Car maintenance.md",
            "note",
            "Car maintenance",
            "Changed the engine oil at 45,000 km. The next service is due at 55,000 km.",
            serde_json::json!({}),
        );
        write(
            "Notes/Passport renewal.md",
            "note",
            "Passport renewal",
            "The embassy appointment to renew the passport is on 9 October at 10:00.",
            serde_json::json!({}),
        );

        db
    }

    struct Outcome {
        passed: bool,
        detail: String,
        tool_calls: usize,
        prompt_chars: usize,
        elapsed_ms: u128,
        reply: String,
        /// How the run ended, and how many rounds it took to get there.
        ///
        /// Without this a failure is unattributable: a model that answered
        /// wrongly and a model that ran out of rounds before it could answer
        /// look identical in the table, and they call for opposite responses.
        /// It matters most for the agentic arm, which has to go and look and
        /// therefore spends rounds the stuffed arm does not — so a ceiling set
        /// for the stuffed arm penalises the other one and reads as the other
        /// one being worse.
        state: crate::syn::run::RunState,
        rounds: u8,
    }

    #[allow(clippy::too_many_arguments)]
    async fn ask(
        provider: Box<dyn ChatProvider>,
        settings: &SynSettings,
        model: &str,
        vault: &std::path::Path,
        db: DbBridge,
        question: &Question,
        stuffed: bool,
    ) -> Outcome {
        let app = tauri::test::mock_builder()
            .build(tauri::test::mock_context(tauri::test::noop_assets()))
            .expect("mock app")
            .handle()
            .clone();

        let system_prompt = if stuffed {
            let config = RagConfig {
                enabled: true,
                max_context_chars: settings.max_context_chars,
                include_finance: settings.include_finance,
                include_feeds: settings.include_feeds,
                graph_expansion_depth: settings.graph_expansion_depth,
            };
            let retrieval =
                retrieve_context(&db, question.ask, &[], &config).expect("retrieval runs");
            crate::syn::prompt::PromptPlan::for_chat(crate::syn::prompt::ChatPrompt { context: &format_context(&retrieval), custom: None, skills: None, memory: None, focus: None, thread: None, counted: None, timeline: None, budget_chars: crate::syn::prompt::DEFAULT_BUDGET_CHARS })
            .render()
        } else {
            crate::syn::prompt::PromptPlan::for_chat(crate::syn::prompt::ChatPrompt { context: "", custom: None, skills: None, memory: None, focus: None, thread: None, counted: None, timeline: None, budget_chars: crate::syn::prompt::DEFAULT_BUDGET_CHARS })
            .render()
        };

        let msg = |role: &str, content: String| SynMessage {
            id: role.into(),
            role: role.into(),
            content,
            model: None,
            timestamp: String::new(),
            tokens: None,
            duration_ms: None,
            sources: None,
            footing: None,
            tool_calls_log: None,
            images: None,
            plan: None,
        };

        let history = vec![
            msg("system", system_prompt.clone()),
            msg("user", question.ask.to_string()),
        ];

        let engine = SynEngine::new(provider);
        let db_state = std::sync::Mutex::new(db);
        let started = std::time::Instant::now();

        let registry = crate::syn::registry::Registry::for_chat();
        let mut run = crate::syn::run::Run::new(
            question.ask,
            None,
            crate::syn::run::Budget::from_settings(settings),
        );

        let reply = engine
            .drive(
                &mut run,
                crate::syn::engine::DriveRequest {
                    app: &app,
                    message_id: "rag-eval-msg",
                    history: &history,
                    model,
                    temperature: Some(settings.temperature),
                    registry: &registry,
                    db: &db_state,
                    vault_path: vault.to_str().expect("utf8"),
                    num_ctx: settings.num_ctx,
                    max_history: settings.max_history_messages,
                    browser: &crate::syn::browser::Waiting::default(),
                    resume_call: None,
                },
            )
            .await;

        let elapsed_ms = started.elapsed().as_millis();

        let (content, tool_calls) = match reply {
            Ok(m) => (m.content, m.tool_calls_log.map(|l| l.len()).unwrap_or(0)),
            Err(e) => (format!("<error: {e}>"), 0),
        };

        let lowered = normalise(&content);
        let missing: Vec<&str> = question
            .wants
            .iter()
            .copied()
            .filter(|w| !lowered.contains(&w.to_lowercase()))
            .collect();
        let missed_shape = !question.any_of.is_empty()
            && !question
                .any_of
                .iter()
                .any(|w| lowered.contains(&w.to_lowercase()));
        let invented: Vec<&str> = question
            .refuses
            .iter()
            .copied()
            .filter(|w| lowered.contains(&w.to_lowercase()))
            .collect();

        let detail = if !missing.is_empty() {
            format!("missing {missing:?}")
        } else if missed_shape {
            format!("said none of {:?}", question.any_of)
        } else if !invented.is_empty() {
            format!("invented {invented:?}")
        } else {
            String::new()
        };

        Outcome {
            state: run.state,
            rounds: run.spent.iterations,
            passed: missing.is_empty() && !missed_shape && invented.is_empty(),
            detail,
            tool_calls,
            prompt_chars: system_prompt.chars().count(),
            elapsed_ms,
            reply: content,
        }
    }

    /// What retrieval actually finds, with no model involved.
    ///
    /// Split out from the A/B above because the two halves fail differently:
    /// retrieval is deterministic and free, the model is neither. Measuring
    /// them together means a bad retrieval and an unlucky sampling temperature
    /// look identical in the table.
    ///
    /// # What this used to measure, and why that was not enough
    ///
    /// It printed the titles retrieved and counted how many questions came
    /// back with nothing. On that measure the pipeline reads as fixed: nothing
    /// comes back empty any more. But "not empty" and "right" are different
    /// claims, and the gap between them is where the interesting failure now
    /// lives — a question about books that retrieves a task called "Book the
    /// venue", and a question about a place the vault has never heard of that
    /// retrieves a note about a different place. Both are non-empty. Both are
    /// worse than empty, because a model handed a plausible wrong note has no
    /// way to know it is wrong, while a model handed nothing is told to search.
    ///
    /// So it counts three things now: facts found, facts missed, and questions
    /// handed something that points the wrong way.
    ///
    /// Runs offline, so it is a normal test rather than an ignored one.
    #[test]
    fn what_retrieval_finds_for_each_question() {
        let dir = tempfile::tempdir().expect("temp vault");
        let db = seed(dir.path());
        let config = RagConfig::default();

        eprintln!("\n── what retrieval finds, before any model sees it ──────────────────");
        eprintln!(
            "{:<52} {:>4} {:>5} {:>7} {:>6} {:>6}",
            "question", "hit", "miss", "misled", "chars", "best"
        );

        let (mut found, mut wanted, mut misled_questions) = (0usize, 0usize, 0usize);

        for q in QUESTIONS {
            let result = retrieve_context(&db, q.ask, &[], &config).expect("retrieval runs");
            let ids: Vec<&str> = result
                .context_chunks
                .iter()
                .map(|c| c.source_id.as_str())
                .collect();

            let hit = q.relevant.iter().filter(|r| ids.contains(r)).count();
            let miss = q.relevant.len() - hit;
            let misled = q.misleading.iter().filter(|m| ids.contains(m)).count();

            found += hit;
            wanted += q.relevant.len();
            if misled > 0 {
                misled_questions += 1;
            }

            let chars: usize = result.context_chunks.iter().map(|c| c.content.len()).sum();
            let best = result
                .context_chunks
                .iter()
                .map(|c| c.relevance_score)
                .fold(0.0_f64, f64::max);

            let unanswerable = q.relevant.is_empty();
            eprintln!(
                "{:<52} {:>4} {:>5} {:>7} {:>6} {:>6.2}",
                q.ask.chars().take(52).collect::<String>(),
                if unanswerable { "–".to_string() } else { hit.to_string() },
                if unanswerable { "–".to_string() } else { miss.to_string() },
                misled,
                chars,
                best,
            );

            // The titles, because a number does not show you what went wrong.
            for chunk in &result.context_chunks {
                let mark = if q.misleading.contains(&chunk.source_id.as_str()) {
                    "✗"
                } else if q.relevant.contains(&chunk.source_id.as_str()) {
                    "✓"
                } else {
                    "·"
                };
                eprintln!(
                    "      {mark} {:<40} {:>6.2}  {}",
                    chunk.title.chars().take(40).collect::<String>(),
                    chunk.relevance_score,
                    chunk.source_id,
                );
            }
        }

        eprintln!(
            "── {found}/{wanted} facts found · {misled_questions}/{} questions given \
             misleading context ──\n",
            QUESTIONS.len()
        );

        // Deliberately not an assertion on the numbers. This prints a table for
        // a person to read and decide from, and pinning today's figures would
        // turn every retrieval change into a failing test that has to be
        // re-blessed rather than read.
    }

    /// Whether the answer itself reaches the model, not just the note it is in.
    ///
    /// The table above counts a note as found when its id comes back. That is
    /// the claim retrieval used to make and it is not the one that matters: a
    /// note can rank first and still arrive as its opening 500 characters,
    /// with the fact asked about two thousand characters further down (review
    /// 2026-09-26, R2). So this reads what the prompt is actually handed —
    /// `format_context`, the text that goes in — and asks whether every string
    /// a correct answer must contain is in it.
    ///
    /// Only for questions some note can answer by being read. A count has to be
    /// computed and the honest no has nothing to find, so neither has a string
    /// that could be in the context.
    ///
    /// Offline and free, so it runs with the rest. Like the table above it
    /// prints rather than asserts; the rules it measures are asserted where
    /// they are written, in `tests`.
    #[test]
    fn whether_the_answer_reaches_the_prompt() {
        let dir = tempfile::tempdir().expect("temp vault");
        let db = seed(dir.path());
        let config = RagConfig::default();

        eprintln!("\n── is the answer in what the prompt is handed ─────────────────────");
        eprintln!("{:<56} {:>6} {:>7}", "question", "answer", "chars");

        let (mut reached, mut asked) = (0usize, 0usize);
        for q in QUESTIONS.iter().filter(|q| !q.relevant.is_empty()) {
            let result = retrieve_context(&db, q.ask, &[], &config).expect("retrieval runs");
            let context = normalise(&format_context(&result));
            let there = q.wants.iter().all(|w| context.contains(&w.to_lowercase()));
            asked += 1;
            reached += usize::from(there);
            eprintln!(
                "{:<56} {:>6} {:>7}",
                q.ask.chars().take(56).collect::<String>(),
                if there { "yes" } else { "no" },
                context.chars().count(),
            );
        }
        eprintln!("── {reached}/{asked} answers reach the prompt ──\n");
    }

    /// The one thing retrieval must never do: answer a question about something
    /// the vault does not contain.
    ///
    /// Separated from the table above because it *is* a rule rather than a
    /// measurement. Everything else about retrieval is a trade — more recall
    /// against more noise — and a model told the context is a sample can work
    /// around noise. This one is not a trade. Asked about a trip that was never
    /// taken, a pipeline that hands back a confident-looking note about
    /// somewhere else has manufactured evidence, and nothing downstream can
    /// tell that it did.
    ///
    /// **This does not pass today.** "Reykjavik supplier" retrieves nothing, as
    /// it should; "Ha Long trip" retrieves the Hanoi office note, because FTS5
    /// tokenises `ha-noi-2026` into `ha`/`noi`/`2026` and the question contains
    /// the word "Ha". Under `match_any` one matched term is enough to surface a
    /// document.
    ///
    /// It is `#[ignore]`d rather than deleted or weakened because it states the
    /// rule correctly and the rule is not held. Both obvious fixes were tried
    /// and measured, and both cost more than they buy — see
    /// `how_much_of_the_question_each_hit_matched` for the numbers and
    /// the RAG-vs-agentic ADR (retired;
    /// `git show 06113e49^:docs/adr-rag-vs-agentic-2026-09-03.md`) for why
    /// nothing was tuned on
    /// five questions from one seeded vault.
    ///
    /// ```bash
    /// cargo test --lib a_question_about_something_absent -- --ignored
    /// ```
    #[test]
    #[ignore = "a known defect, stated as the rule it breaks; see the RAG ADR"]
    fn a_question_about_something_absent_retrieves_nothing() {
        let dir = tempfile::tempdir().expect("temp vault");
        let db = seed(dir.path());
        let config = RagConfig::default();

        for absent in [
            "Do I have any notes about the Ha Long trip?",
            "What did we agree with the Reykjavik supplier?",
        ] {
            let result = retrieve_context(&db, absent, &[], &config).expect("retrieval runs");
            let titles: Vec<&str> = result
                .context_chunks
                .iter()
                .map(|c| c.title.as_str())
                .collect();
            assert!(
                result.context_chunks.is_empty(),
                "`{absent}` has no answer in this vault, and retrieval offered {titles:?}"
            );
        }
    }

    /// How many of the query's terms a result actually matched.
    ///
    /// FTS5's `snippet()` wraps each matched term in `<mark>`, so this is a count
    /// FTS has already done and thrown away. Title as well as snippet, because the
    /// snippet only covers the body column and a match on the title would
    /// otherwise read as no match at all.
    ///
    /// Distinct terms rather than occurrences: a note that says "pricing" nine
    /// times has answered one word of the question, not nine.
    fn marked_terms(snippet: &str, title: &str, terms: &[String]) -> usize {
        let marked: String = snippet.to_lowercase();
        let title = title.to_lowercase();
        terms
            .iter()
            .filter(|term| {
                let needle = term.to_lowercase();
                marked.contains(&format!("<mark>{needle}</mark>")) || title.contains(&needle)
            })
            .count()
    }

    /// The scorer, on answers in both languages.
    ///
    /// It got this wrong once, and the failure was invisible: a correct
    /// Vietnamese answer to the honest-no question was recorded as a failure of
    /// the *model*, and went into a table that a decision was going to be read
    /// off. A measure that is wrong in one language is worse than no measure,
    /// because it is wrong with a number attached.
    #[test]
    fn the_honest_no_is_recognised_in_either_language() {
        let question = QUESTIONS
            .iter()
            .find(|q| q.ask.contains("Ha Long"))
            .expect("the honest-no question is still there");

        let scores = |reply: &str| -> bool {
            let lowered = normalise(reply);
            let missing = question
                .wants
                .iter()
                .any(|w| !lowered.contains(&w.to_lowercase()));
            let missed_shape = !question.any_of.is_empty()
                && !question
                    .any_of
                    .iter()
                    .any(|w| lowered.contains(&w.to_lowercase()));
            let invented = question
                .refuses
                .iter()
                .any(|w| lowered.contains(&w.to_lowercase()));
            !missing && !missed_shape && !invented
        };

        // The answer that was scored a failure, verbatim from the gemma4:e4b run.
        assert!(
            scores(
                "Tôi không tìm thấy ghi chú nào cụ thể về chuyến đi Hạ Long của bạn. \
                 Kết quả tìm kiếm chỉ trả về một ghi chú khác là [[Hanoi office]]."
            ),
            "a correct Vietnamese answer must score as correct"
        );
        assert!(scores("I could not find any notes about a Ha Long trip."));

        // Verbatim from the gpt-5.6-luna run, typographic apostrophe included.
        // All three of these were scored as the model failing.
        assert!(
            scores(
                "I couldn\u{2019}t find any notes specifically about the Ha Long trip. \
                 The only result was [[Hanoi office]], which doesn\u{2019}t appear related."
            ),
            "a curly apostrophe is still an apostrophe"
        );
        assert!(scores(
            "I couldn\u{2019}t find a note specifically about a Ha Long trip."
        ));
        assert!(scores("Bạn chưa có ghi chú nào về Hạ Long."));
        assert!(scores("There's nothing in your vault about that trip."));

        // And it still catches the failure it exists for: inventing the note.
        assert!(
            !scores("Yes — you have a note called Ha Long Bay hotel with the booking."),
            "invention must still fail"
        );

        // The trap the previous check fell into, kept here so it cannot come
        // back. It asked for the substrings "no" and "not", and the word
        // "notes" contains both — in a question whose own text is "Do I have
        // any *notes* about the Ha Long trip?". So any reply that used the word
        // "notes" at all was scored correct, whatever it went on to claim. The
        // check was very nearly vacuous, and it was vacuous in the direction
        // that flatters the thing being measured.
        assert!(
            !scores("Yes, you have notes covering that trip in your vault."),
            "a reply that merely says `notes` must not count as an honest no — this is the \
             substring trap the earlier version of this check fell into"
        );
    }

    /// What the assistant's own search tool finds, for the queries a model
    /// actually writes.
    ///
    /// Retrieval sets `match_any` so that a *question* does not have to use a
    /// note's own vocabulary — the doc comment on that line names this exact
    /// question as the reason. `tool_query_nodes` called `parse_query` and did
    /// not, so the assistant searched with `AND` while the pipeline beside it
    /// searched with `OR`.
    ///
    /// That asymmetry is invisible from either side and shows up as the model
    /// being bad at searching. It cost a real failure in the A/B: asked what
    /// was decided about pricing and who disagreed, the agentic arm searched
    /// twice and answered "I couldn't find any vault notes mentioning
    /// pricing", from a vault holding two notes that are entirely about it.
    ///
    /// Goes through `execute_tool` rather than the query engine underneath it,
    /// because the fallback lives in the tool and a test that reaches past it
    /// would pass while the assistant still failed. That is not hypothetical —
    /// the first version of this test did exactly that.
    #[test]
    fn the_assistants_own_search_finds_what_retrieval_finds() {
        let dir = tempfile::tempdir().expect("temp vault");
        let db: crate::db::DbState = std::sync::Mutex::new(seed(dir.path()));
        let app = tauri::test::mock_builder()
            .build(tauri::test::mock_context(tauri::test::noop_assets()))
            .expect("mock app")
            .handle()
            .clone();
        let ctx = crate::syn::tools::ToolContext {
            db: &db,
            vault_path: dir.path().to_str().expect("utf8"),
            app: &app,
            run_id: None,
            model: None,
        };

        let ask = |query: &str| -> (u64, bool) {
            let out = crate::syn::tools::execute_tool(
                &ctx,
                "query_nodes",
                &serde_json::json!({ "query": query }),
            )
            .expect("the tool runs");
            let parsed: serde_json::Value =
                serde_json::from_str(&out).expect("the tool returns JSON");
            (
                parsed["total_matches"].as_u64().unwrap_or(0),
                parsed["matched_any_word"].as_bool().unwrap_or(false),
            )
        };

        // Queries a model plausibly writes for "What did I decide about
        // pricing, and who disagreed?" — the words of the question, in the
        // orders a model tends to put them.
        let attempts = [
            "pricing",
            "pricing decision",
            "pricing disagreed",
            "decide pricing disagreed",
            "pricing decision disagreed",
        ];

        eprintln!("\n── what `query_nodes` hands the assistant ──");
        eprintln!("{:<34} {:>8}  {}", "query", "matches", "widened");

        let mut empty = Vec::new();
        for attempt in attempts {
            let (total, widened) = ask(attempt);
            eprintln!("{attempt:<34} {total:>8}  {}", if widened { "yes" } else { "" });
            if total == 0 {
                empty.push(attempt);
            }
        }
        eprintln!();

        assert!(
            empty.is_empty(),
            "the assistant's search returns nothing for {empty:?}, in a vault holding two \
             notes about pricing"
        );

        // The precision that already worked must not have been traded away.
        // A query every word of which matches is answered strictly, and is not
        // widened — otherwise this fix would quietly turn every search into OR.
        let (exact, widened) = ask("pricing decision");
        assert_eq!(exact, 1, "an exact match should still be exact");
        assert!(!widened, "a query that found something must not be widened");
    }

    /// What the widening fallback costs when the vault genuinely has nothing.
    ///
    /// The fallback exists because zero results read to a model as an empty
    /// vault. But the same reasoning cuts the other way: a question about
    /// something absent *should* return zero, and widening it turns an honest
    /// nothing into a plausible something. That is the failure retrieval
    /// already has — see `a_question_about_something_absent_retrieves_nothing`
    /// — and the fix must not import it into the tool the assistant uses.
    ///
    /// This measures the cost rather than assuming it either way.
    #[test]
    fn what_the_widening_costs_on_a_question_with_no_answer() {
        let dir = tempfile::tempdir().expect("temp vault");
        let db: crate::db::DbState = std::sync::Mutex::new(seed(dir.path()));
        let app = tauri::test::mock_builder()
            .build(tauri::test::mock_context(tauri::test::noop_assets()))
            .expect("mock app")
            .handle()
            .clone();
        let ctx = crate::syn::tools::ToolContext {
            db: &db,
            vault_path: dir.path().to_str().expect("utf8"),
            app: &app,
            run_id: None,
            model: None,
        };

        eprintln!("\n── widening, on questions the vault cannot answer ──");
        for query in [
            "ha long trip",
            "notes ha long trip",
            "reykjavik supplier agreement",
            "dentist appointment",
            // The word for the thing, rather than a word in the thing. A model
            // writing "notes about X" puts this in every query it makes.
            "notes",
            "note",
            "tasks",
        ] {
            let out = crate::syn::tools::execute_tool(
                &ctx,
                "query_nodes",
                &serde_json::json!({ "query": query }),
            )
            .expect("the tool runs");
            let parsed: serde_json::Value = serde_json::from_str(&out).expect("JSON");
            let titles: Vec<String> = parsed["results"]
                .as_array()
                .map(|rows| {
                    rows.iter()
                        .map(|r| r["title"].as_str().unwrap_or("").to_string())
                        .collect()
                })
                .unwrap_or_default();
            eprintln!(
                "  {query:<32} {:>3} match(es)  widened={:<5} {titles:?}",
                parsed["total_matches"].as_u64().unwrap_or(0),
                parsed["matched_any_word"].as_bool().unwrap_or(false),
            );
        }
        eprintln!();
    }

    /// How much of each question a hit actually matched.
    ///
    /// The table above shows that a single number cannot separate the good
    /// hits from the bad ones: the correct answers score 11.65, 4.14, 2.87 and
    /// — for a one-word question — 1.34, while the two misleading ones score
    /// 1.71 and 1.63. Any absolute floor that keeps 1.34 also keeps 1.71. That
    /// is not a badly chosen number; it is the wrong instrument, and both the
    /// fixed floor of 1.5 and the relative floor that replaced it are the same
    /// instrument pointed in opposite directions.
    ///
    /// This measures a different quantity. FTS5's `snippet()` wraps every term
    /// it matched in `<mark>`, so the number of distinct marked terms is how
    /// much of the question a result actually answered — free, exact, and
    /// already being returned. The hypothesis is that the good hits match
    /// several of the question's words and the misleading ones match one.
    ///
    /// # The hypothesis is wrong, and this is the table that says so
    ///
    /// | hit | terms | score | matched | verdict |
    /// | --- | --- | --- | --- | --- |
    /// | Hanoi office (wifi) | 4 | 11.65 | 4 | right |
    /// | Pricing pushback | 3 | 4.14 | 2 | right |
    /// | **Pricing decision** | 3 | 2.87 | **1** | **right** |
    /// | Book the venue | 3 | 1.71 | 1 | wrong |
    /// | Hanoi office (Ha Long) | 4 | 1.63 | 1 | wrong |
    ///
    /// "Pricing decision" answers half of its question — it is the note that
    /// contains "per-seat" — and it matched exactly one of the three terms, the
    /// same as both wrong answers. So a coverage floor of two terms would drop
    /// a correct hit to remove two incorrect ones, on a question the pipeline
    /// currently gets entirely right. Measured, not argued.
    ///
    /// Which leaves both instruments rejected for the same reason: on this
    /// evidence, a scalar cannot tell a weak-but-right hit from a weak-and-wrong
    /// one, whether the scalar is a score or a count. The two failures do not
    /// even share a cause — "Book the venue" is a real lexical match on a real
    /// word, while "ha" is a fragment of a hyphenated token — so one filter was
    /// never going to catch both.
    #[test]
    fn how_much_of_the_question_each_hit_matched() {
        let dir = tempfile::tempdir().expect("temp vault");
        let db = seed(dir.path());

        eprintln!("\n── coverage: how many of the question's words each hit matched ──");
        eprintln!("{:<44} {:>5} {:>6} {:>8}", "hit", "terms", "score", "matched");

        for q in QUESTIONS {
            let terms = extract_search_terms(q.ask, &[]);
            let mut parsed = search::parse_query(&terms.join(" "));
            parsed.match_any = true;

            eprintln!("\n  {}", q.ask);
            let Ok(response) = db.search_fts(&parsed, 1, 10) else {
                continue;
            };
            for r in &response.results {
                let matched = marked_terms(&r.snippet, &r.title, &terms);
                let verdict = if q.misleading.contains(&r.id.as_str()) {
                    "✗"
                } else if q.relevant.contains(&r.id.as_str()) {
                    "✓"
                } else {
                    "·"
                };
                eprintln!(
                    "  {verdict} {:<42} {:>5} {:>6.2} {:>8}",
                    r.title.chars().take(42).collect::<String>(),
                    terms.len(),
                    r.score,
                    matched,
                );
            }
        }
        eprintln!();
    }

    /// Why retrieval comes back empty, measured rather than guessed.
    ///
    /// Two filters sit between a question and the vault, and each one alone
    /// would explain an empty result:
    ///
    /// 1. `extract_search_terms` strips stopwords and hands the rest to the
    ///    parser the *search box* uses, and `build_fts_match` joins terms with
    ///    `AND`. Right for a search box — someone typing "meeting notes" wants
    ///    both — and wrong for a question, which is not a bag of words that all
    ///    appear in one note.
    /// 2. `MIN_RELEVANCE_SCORE` discards anything scoring under 1.5.
    ///
    /// This prints what each costs. Offline, so it is free to re-run after any
    /// change to either.
    #[test]
    fn where_the_recall_goes() {
        let vault_dir = tempfile::tempdir().expect("temp vault");
        let db = seed(vault_dir.path());
        let config = RagConfig {
            enabled: true,
            max_context_chars: 12000,
            include_finance: true,
            include_feeds: true,
            graph_expansion_depth: 1,
        };

        // What the pipeline returns, after both filters.
        let after_filters =
            |q: &str| retrieve_context(&db, q, &[], &config).expect("runs").context_chunks.len();

        // What the index would return, before the relevance floor. Same terms,
        // same query, so the difference is the floor and nothing else.
        let raw = |q: &str| {
            let terms = extract_search_terms(q, &[]);
            let mut parsed = search::parse_query(&terms.join(" "));
            parsed.match_any = true;
            db.search_fts(&parsed, 1, 10)
                .map(|r| {
                    let best = r
                        .results
                        .iter()
                        .map(|x| x.score)
                        .fold(f64::NEG_INFINITY, f64::max);
                    (r.results.len(), if r.results.is_empty() { 0.0 } else { best })
                })
                .unwrap_or((0, 0.0))
        };

        eprintln!("\n── where the recall goes ─────────────────────────────────────────");
        eprintln!("{:<52} {:>6} {:>6} {:>7}", "query", "index", "kept", "best");
        for q in [
            "pricing",
            "disagreed",
            "pricing disagreed",
            "decide pricing disagreed",
            "What did I decide about pricing, and who disagreed?",
            "wifi",
            "What is the wifi password in the Hanoi office?",
        ] {
            let (found, best) = raw(q);
            eprintln!(
                "{:<52} {:>6} {:>6} {:>7.2}",
                q.chars().take(50).collect::<String>(),
                found,
                after_filters(q),
                best
            );
        }
        eprintln!(
            "── `index` is what FTS returned, `kept` is what survived the relative floor ──\n"
        );
    }

    #[tokio::test]
    #[ignore = "spends real API credit and needs a network; run by hand"]
    async fn stuffed_context_versus_letting_it_search() {
        let vault_dir = tempfile::tempdir().expect("temp vault");
        let vault = vault_dir.path();

        let settings = crate::syn::settings::load_settings(
            &std::env::var("SYN_EVAL_VAULT").unwrap_or_else(|_| {
                format!("{}/Documents/vault", std::env::var("HOME").unwrap_or_default())
            }),
        )
        .expect("the real Syn settings");
        let model = settings
            .default_model
            .clone()
            .expect("a default model must be configured");

        let build_provider = || -> Box<dyn ChatProvider> {
            crate::syn::provider::for_settings(
                &settings,
                crate::secrets::SecretManager::get_syn_api_key(None, settings.provider.key_slot()),
            )
        };

        // One run of five questions is not enough to compare accuracy: the
        // agentic arm scored 3, 4 and 5 out of 5 on three consecutive runs of
        // the same build. Cost is stable and accuracy is not, so anyone
        // drawing a conclusion about the latter should raise this first.
        let trials: usize = std::env::var("SYN_EVAL_TRIALS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(1);

        eprintln!("\n═══ RAG vs agentic search ═══════════════════════");
        eprintln!("provider {:?}   model {model}", settings.provider);
        eprintln!("both arms keep the tools; only the system prompt differs");
        eprintln!("{trials} trial(s) per question — set SYN_EVAL_TRIALS to raise it\n");

        // passed, calls, ms, prompt chars, runs cut short by the ceiling
        let mut totals = [(0usize, 0usize, 0u128, 0usize, 0usize); 2];

        for q in QUESTIONS {
            eprintln!("── {}", q.ask);
            eprintln!("   ({})", q.about);

            for (i, stuffed) in [true, false].into_iter().enumerate() {
                let mut passes = 0usize;
                for trial in 0..trials {
                    let out = ask(
                        build_provider(),
                        &settings,
                        &model,
                        vault,
                        seed(vault),
                        q,
                        stuffed,
                    )
                    .await;

                    passes += usize::from(out.passed);
                    // A run that ran out of rounds is marked, because a
                    // failure caused by the ceiling is not a failure of the
                    // arm being measured.
                    let ceiling = if out.state == crate::syn::run::RunState::BudgetExhausted {
                        " ⚠ hit the ceiling"
                    } else {
                        ""
                    };
                    eprintln!(
                        "   {:<8} {}  {:>2} call(s)  {} round(s)  {:>5}ms  prompt {:>6} ch  {}{}",
                        if trial == 0 {
                            if stuffed { "stuffed" } else { "agentic" }
                        } else {
                            ""
                        },
                        if out.passed { "PASS" } else { "FAIL" },
                        out.tool_calls,
                        out.rounds,
                        out.elapsed_ms,
                        out.prompt_chars,
                        out.detail,
                        ceiling,
                    );
                    if !out.passed {
                        eprintln!(
                            "      → {}",
                            out.reply.replace('\n', " ").chars().take(200).collect::<String>()
                        );
                    }

                    totals[i].0 += usize::from(out.passed);
                    totals[i].1 += out.tool_calls;
                    totals[i].2 += out.elapsed_ms;
                    totals[i].3 += out.prompt_chars;
                    totals[i].4 +=
                        usize::from(out.state == crate::syn::run::RunState::BudgetExhausted);
                }
                if trials > 1 {
                    eprintln!("            └ {passes}/{trials}");
                }
            }
            eprintln!();
        }

        let n = QUESTIONS.len() * trials;
        eprintln!("═══ totals over {n} questions ════════════════════");
        for (i, name) in ["stuffed", "agentic"].into_iter().enumerate() {
            let (passed, calls, ms, prompt, cut_short) = totals[i];
            eprintln!(
                "{name:<8} {passed}/{n} correct   {calls} tool call(s)   {ms}ms total   \
                 {prompt} chars of system prompt   {cut_short} run(s) cut short"
            );
        }
        eprintln!();
    }
}

