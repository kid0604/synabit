//! Keeping the person's list true after they have talked: the part a human
//! assistant does with the notebook once the call is over.
//!
//! # What went wrong without this
//!
//! On 2026-12-01 Syn was asked over Telegram to remind the person at six to
//! buy a phone for their father, and made the task. It rang at 18:00. That
//! night the person sent "mua điện thoại cho bố 850k" with the day's
//! spending; Syn recorded 850,000 đ under shopping and left the task open. At
//! 18:00 the next day it rang again, for a phone already bought.
//!
//! Nothing was missing from the vault. What was missing was the habit of
//! anyone who keeps a list for somebody else: whatever they tell you, you
//! check it against the list afterwards. Not only when they talk about the
//! list — "mua điện thoại cho bố 850k" was a line of spending, "chưa, để cuối
//! tuần" is a reply, "thôi khỏi mua" is an aside in a question about something
//! else — and not while you are busy answering them, which is the job in front
//! of you.
//!
//! # What this does
//!
//! After every answered message from the app or the phone, while the person
//! already has their answer, one small completion is shown the exchange — what
//! they said, what Syn did, what it answered — and their open tasks, and asked
//! which of them that exchange finished, put off or called off. What comes
//! back is checked in code, applied through `update_node` like any other edit
//! of Syn's, and said in one line in the same conversation, so "mở lại" in the
//! next message has something to refer to.
//!
//! An earlier attempt put the open tasks into the main prompt and asked the
//! answering model to notice. It worked only when the message happened to be
//! about a task, and it made the model that is answering one question also
//! responsible for the list. This replaces it.
//!
//! # Why applied rather than proposed
//!
//! `reflect` proposes memories into a queue because a memory is a model's
//! inference about somebody. Ticking a task the person just said they did is
//! not an inference about them, and a queue of "shall I tick this?" is the
//! mechanical behaviour this exists to remove. Every change here is one step to
//! undo and is said out loud where it happened.
//!
//! # What keeps it honest
//!
//! The model's judgement is checked where it can be:
//!
//! * It names tasks by a short handle from the list it was shown, never by a
//!   path it could misspell or invent.
//! * Every change quotes the person's own words that justify it, and a quote
//!   that is not in what they wrote is refused. What the assistant said, and
//!   what the model thinks they meant, are not evidence.
//! * A task the answering run already changed in this exchange is left alone.
//! * A new date is a real date, and not in the past.
//! * At most `MOST_CHANGES` changes per exchange.
//!
//! # Not only tasks
//!
//! The same habit keeps two more books. **Debts**: "MDP trả tiền rồi" records
//! the repayment the Finance app's own button records (`record_debt_payment`),
//! and only when the person's name is in what they said or in what Syn had
//! just asked them. **People**: "trưa nay ăn với anh Huy" moves the day Huy was
//! last seen, which is what "lâu rồi chưa hỏi thăm" is counted from — a field
//! one person in a hundred and eleven had, because nobody writes it down.
//! People are shown only when their name is in the message: a hundred names
//! for a message about none of them is noise the model would have to ignore.
//!
//! # What it costs
//!
//! Nothing when nothing could change — no open task, no open debt, nobody
//! named: no request is made. Otherwise one completion per answered message,
//! with no tools and a prompt of the exchange plus the books, bounded — about
//! what `reflect` costs. It can be switched off with `task_upkeep` in Syn
//! settings.

use std::collections::HashMap;

use chrono::{NaiveDate, NaiveTime};
use serde::Deserialize;

use crate::models::syn::{SynMessage, SynToolCallEvent};
use crate::syn::provider::{ChatMessage, ChatProvider, ChatRequest};

/// How many open tasks the model is shown, at most.
const MOST_TASKS: usize = 60;

/// How many changes one exchange may make.
const MOST_CHANGES: usize = 3;

/// How much of each side of the exchange is shown.
const MAX_EXCHANGE_CHARS: usize = 4_000;

/// How many of Syn's messages from just before the person's are shown, and
/// how much of each.
const MOST_BEFORE: usize = 3;
const BEFORE_CHARS: usize = 1_500;

/// How many people a message may bring into the prompt, at most.
const MOST_PEOPLE: usize = 12;

/// One open task, as the model is shown it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Open {
    pub id: String,
    pub title: String,
    pub due_date: Option<NaiveDate>,
    pub due_time: String,
    pub recurrence: String,
}

/// The person's open tasks, the ones most likely to come up first.
///
/// Late and nearly due before far off, and those before tasks with no date,
/// which go most recently touched first. Not done, not canceled — a task that
/// never had a status counts as open, as it does everywhere a person would
/// look. A task behind a lock is not shown to the model here any more than
/// anywhere else.
pub fn open_tasks(db: &crate::db::DbBridge, today: NaiveDate) -> Vec<Open> {
    let rows = db
        .conn()
        .prepare(
            "SELECT id, title, properties, updated_at FROM nodes \
             WHERE node_type = 'task' \
               AND COALESCE(json_extract(properties, '$.status'), '') NOT IN ('done', 'canceled')",
        )
        .and_then(|mut stmt| {
            stmt.query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?.unwrap_or_default(),
                    row.get::<_, Option<String>>(3)?.unwrap_or_default(),
                ))
            })?
            .collect::<Result<Vec<_>, _>>()
        });
    let rows = match rows {
        Ok(rows) => rows,
        Err(e) => {
            log::warn!("[Syn Upkeep] Could not read open tasks: {e}");
            return Vec::new();
        }
    };
    let hidden = crate::syn::locks::Hidden::now(db);
    let tasks = rows
        .into_iter()
        .filter(|(id, ..)| !hidden.hides(None, id, Some("task")))
        .map(|(id, title, props, updated)| {
            let props: serde_json::Value = serde_json::from_str(&props).unwrap_or_default();
            let text = |k: &str| props.get(k).and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
            (
                Open {
                    id,
                    title: title.split_whitespace().collect::<Vec<_>>().join(" "),
                    due_date: NaiveDate::parse_from_str(&text("due_date"), "%Y-%m-%d").ok(),
                    due_time: text("due_time"),
                    recurrence: text("recurrence"),
                },
                updated,
            )
        })
        .collect();
    first_things_first(tasks, today)
}

/// The ordering and the cut, apart from the database so they can be tested.
fn first_things_first(mut tasks: Vec<(Open, String)>, today: NaiveDate) -> Vec<Open> {
    tasks.sort_by(|(a, a_touched), (b, b_touched)| match (a.due_date, b.due_date) {
        (Some(x), Some(y)) => (x - today).num_days().abs().cmp(&(y - today).num_days().abs()).then(x.cmp(&y)),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => b_touched.cmp(a_touched),
    });
    tasks.into_iter().take(MOST_TASKS).map(|(t, _)| t).collect()
}

/// One open debt, as the model is shown it.
#[derive(Debug, Clone, PartialEq)]
pub struct Debt {
    pub id: String,
    pub person: String,
    /// The person lent it: somebody owes them. Otherwise they owe.
    pub lent: bool,
    pub owed: f64,
    pub since: String,
}

/// The debts still open in Finance, unless Finance is locked.
pub fn open_debts(db: &crate::db::DbBridge) -> Vec<Debt> {
    if crate::syn::locks::Hidden::now(db).hides_type("finance_debts") {
        return Vec::new();
    }
    let Ok(Some(node)) = db.get_node("Finance/Debts.json") else {
        return Vec::new();
    };
    debts_in(&node.properties)
}

fn debts_in(properties: &serde_json::Value) -> Vec<Debt> {
    let num = |d: &serde_json::Value, k: &str| d.get(k).and_then(serde_json::Value::as_f64).unwrap_or(0.0);
    let text = |d: &serde_json::Value, k: &str| d.get(k).and_then(serde_json::Value::as_str).unwrap_or("").trim().to_string();
    properties
        .get("debts")
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter(|d| text(d, "status") != "completed")
        .map(|d| Debt {
            id: text(d, "id"),
            person: text(d, "person"),
            lent: text(d, "type") == "lend",
            owed: num(d, "totalAmount") - num(d, "paidAmount"),
            since: text(d, "startDate").chars().take(10).collect(),
        })
        .filter(|d| !d.id.is_empty() && d.owed > 0.0)
        .collect()
}

/// Somebody named in the message, from the People app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Person {
    pub id: String,
    pub name: String,
    pub relationship: String,
    pub last_contacted: String,
}

/// The words of a text, lowercased, for matching names.
fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_lowercase).collect()
}

/// Whether `name` is said in `text`: its last word — the given name, in a
/// Vietnamese name — as a word of its own, or the whole name.
fn names(text_words: &[String], name: &str) -> bool {
    let name_words = words(name);
    let Some(given) = name_words.last() else { return false };
    if name_words.len() > 1 && text_words.windows(name_words.len()).any(|w| w == name_words.as_slice()) {
        return true;
    }
    text_words.iter().any(|w| w == given)
}

/// The people the person's message names, at most `MOST_PEOPLE`. Not the
/// person themselves, nor anybody behind a lock.
pub fn people_named(db: &crate::db::DbBridge, text: &str) -> Vec<Person> {
    let said = words(text);
    if said.is_empty() {
        return Vec::new();
    }
    let hidden = crate::syn::locks::Hidden::now(db);
    let Ok(people) = db.get_nodes_by_type("person") else {
        return Vec::new();
    };
    people
        .into_iter()
        .filter(|p| p.properties.get("is_owner").and_then(serde_json::Value::as_bool) != Some(true))
        .filter(|p| !hidden.hides(None, &p.id, Some("person")))
        .filter_map(|p| {
            let field = |k: &str| p.properties.get(k).and_then(serde_json::Value::as_str).unwrap_or("").trim().to_string();
            let nickname = field("nickname");
            let hit = names(&said, &p.title) || (!nickname.is_empty() && names(&said, &nickname));
            hit.then(|| Person {
                id: p.id.clone(),
                name: p.title.split_whitespace().collect::<Vec<_>>().join(" "),
                relationship: match p.properties.get("relationship_type") {
                    Some(serde_json::Value::Array(a)) => a.iter().filter_map(serde_json::Value::as_str).collect::<Vec<_>>().join(", "),
                    Some(serde_json::Value::String(s)) => s.clone(),
                    _ => String::new(),
                },
                last_contacted: field("last_contacted"),
            })
        })
        .take(MOST_PEOPLE)
        .collect()
}

/// Everything one exchange might change.
#[derive(Debug, Clone, Default)]
pub struct Books {
    pub tasks: Vec<Open>,
    pub debts: Vec<Debt>,
    pub people: Vec<Person>,
}

impl Books {
    pub fn is_empty(&self) -> bool {
        self.tasks.is_empty() && self.debts.is_empty() && self.people.is_empty()
    }
}

/// What the model may say about one entry.
#[derive(Deserialize, Debug, Clone)]
struct Suggested {
    /// A handle from the books: `t3`, `d1`, `p2`. `task` is the name the
    /// first version asked for, still read.
    #[serde(alias = "task", alias = "item")]
    entry: String,
    #[serde(rename = "do")]
    act: String,
    #[serde(default)]
    due_date: Option<String>,
    #[serde(default)]
    due_time: Option<String>,
    #[serde(default)]
    amount: Option<f64>,
    #[serde(default)]
    on: Option<String>,
    #[serde(default)]
    said: String,
}

/// A change that passed every check, ready to apply.
#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    Done,
    Canceled,
    Moved { date: NaiveDate, time: Option<String> },
    /// Money paid back; `None` is all that is still owed.
    Paid { amount: Option<f64> },
    Met { on: NaiveDate },
}

/// What a change is about.
#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    Task(Open),
    Debt(Debt),
    Person(Person),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Decided {
    pub target: Target,
    pub change: Change,
    /// The person's words it rests on.
    pub said: String,
}

impl Decided {
    pub fn title(&self) -> &str {
        match &self.target {
            Target::Task(t) => &t.title,
            Target::Debt(d) => &d.person,
            Target::Person(p) => &p.name,
        }
    }

    /// The tool that applies it, and its arguments.
    pub fn call(&self) -> (&'static str, serde_json::Value) {
        match (&self.target, &self.change) {
            (Target::Debt(d), Change::Paid { amount }) => {
                let mut args = serde_json::json!({ "debt": d.id });
                if let Some(a) = amount {
                    args["amount"] = serde_json::json!(a);
                }
                ("record_debt_payment", args)
            }
            (Target::Person(p), Change::Met { on }) => {
                ("update_node", serde_json::json!({ "node_id": p.id, "properties": { "last_contacted": on.to_string() } }))
            }
            (Target::Task(t), change) => {
                let properties = match change {
                    Change::Canceled => serde_json::json!({ "status": "canceled" }),
                    Change::Moved { date, time } => {
                        let mut p = serde_json::json!({ "due_date": date.to_string() });
                        if let Some(t) = time {
                            p["due_time"] = serde_json::Value::String(t.clone());
                        }
                        p
                    }
                    _ => serde_json::json!({ "status": "done" }),
                };
                ("update_node", serde_json::json!({ "node_id": t.id, "properties": properties }))
            }
            // `decide` makes no other pairing.
            (_, _) => ("update_node", serde_json::Value::Null),
        }
    }
}

/// What the answering run did, in a line per call, for the model to read.
fn what_was_done(calls: &[SynToolCallEvent]) -> String {
    if calls.is_empty() {
        return "(nothing — it only answered)".into();
    }
    calls
        .iter()
        .map(|c| {
            let args: String = c.tool_args.to_string().chars().take(300).collect();
            format!("- {} {args}", c.tool_name)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// What Syn said just before the person's message — a reminder, a weekly
/// look back, an evening question — which a short reply like "rồi" or "để
/// mai" is answering.
///
/// The run of Syn's own messages immediately before the person's last
/// message ahead of `answer_id`, oldest first. Nothing when the person had
/// spoken last: then their message answers nothing of Syn's.
pub fn just_before(messages: &[SynMessage], answer_id: &str) -> Vec<String> {
    let end = messages.iter().position(|m| m.id == answer_id).unwrap_or(messages.len());
    let Some(asked) = messages[..end].iter().rposition(|m| m.role == "user") else {
        return Vec::new();
    };
    let mut said: Vec<String> = messages[..asked]
        .iter()
        .rev()
        .take_while(|m| m.role == "assistant")
        .take(MOST_BEFORE)
        .map(|m| m.content.chars().take(BEFORE_CHARS).collect())
        .collect();
    said.reverse();
    said
}

fn money(amount: f64) -> String {
    let whole = amount.round() as i64;
    let digits = whole.abs().to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push('.');
        }
        out.push(c);
    }
    if whole < 0 { format!("-{out}") } else { out }
}

/// The question put to the model.
fn prompt(
    before: &[String],
    user: &str,
    calls: &[SynToolCallEvent],
    assistant: &str,
    books: &Books,
    now: chrono::NaiveDateTime,
) -> String {
    let before = if before.is_empty() {
        String::new()
    } else {
        format!(
            "Just before, the assistant had said (their message may be replying to it):\n{}\n\n",
            before.iter().map(|b| format!("> {}", b.replace('\n', "\n> "))).collect::<Vec<_>>().join("\n")
        )
    };
    let mut lists = String::new();
    if !books.tasks.is_empty() {
        let list = books
            .tasks
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let mut line = format!("t{}: {}", i + 1, t.title);
                if let Some(d) = t.due_date {
                    line.push_str(&format!(" — due {d}"));
                    if !t.due_time.is_empty() {
                        line.push_str(&format!(" {}", t.due_time));
                    }
                    if d < now.date() {
                        line.push_str(", late");
                    }
                }
                if !t.recurrence.is_empty() && t.recurrence != "none" {
                    line.push_str(&format!(", repeats {}", t.recurrence));
                }
                line
            })
            .collect::<Vec<_>>()
            .join("\n");
        lists.push_str(&format!("Their open tasks:\n{list}\n\n"));
    }
    if !books.debts.is_empty() {
        let list = books
            .debts
            .iter()
            .enumerate()
            .map(|(i, d)| {
                let who = if d.lent { format!("{} owes them", d.person) } else { format!("they owe {}", d.person) };
                format!("d{}: {who} {} — since {}", i + 1, money(d.owed), d.since)
            })
            .collect::<Vec<_>>()
            .join("\n");
        lists.push_str(&format!("Open debts:\n{list}\n\n"));
    }
    if !books.people.is_empty() {
        let list = books
            .people
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let mut line = format!("p{}: {}", i + 1, p.name);
                if !p.relationship.is_empty() {
                    line.push_str(&format!(" ({})", p.relationship));
                }
                if !p.last_contacted.is_empty() {
                    line.push_str(&format!(", last seen {}", p.last_contacted));
                }
                line
            })
            .collect::<Vec<_>>()
            .join("\n");
        lists.push_str(&format!("People their message names (more than one may share a name):\n{list}\n\n"));
    }
    let user: String = user.chars().take(MAX_EXCHANGE_CHARS).collect();
    let assistant: String = assistant.chars().take(MAX_EXCHANGE_CHARS).collect();
    format!(
        "You keep a person's books for them, the way a good personal assistant does: after every exchange \
         they have with their assistant, you check what they said against the books and keep them true.\n\n\
         Now: {now}\n\n\
         {lists}\
         {before}\
         The exchange:\n\
         PERSON: {user}\n\
         ASSISTANT DID:\n{done}\n\
         ASSISTANT ANSWERED: {assistant}\n\n\
         Decide whether what the PERSON said changes any entry:\n\
         - a task (t…), \"done\": they say they did it, or report something that can only mean it is done — \
         \"mua điện thoại cho bố 850k\" in a list of today's spending means the phone was bought.\n\
         - a task, \"move\": they say they will do it at another time — \"chưa, để cuối tuần\", \"mai làm\". \
         Give the new due_date (YYYY-MM-DD) worked out from now, and due_time (HH:mm) only if they named one.\n\
         - a task, \"cancel\": they say it is no longer needed or will not happen.\n\
         - a debt (d…), \"paid\": they say the money was paid back — \"MDP trả tiền rồi\", \"trả Lan 300k\". \
         Give amount only if they said how much; leave it null for all of it.\n\
         - a person (p…), \"met\": they say they saw, ate with, called or met them. Give on (YYYY-MM-DD): today, \
         or the day they said — \"tối qua\" is yesterday.\n\
         A short reply — \"rồi\", \"xong\", \"chưa\", \"để mai 8h\", \"thôi khỏi\" — answers what the assistant said just \
         before: a reminder about a task is asking whether it is done, so \"rồi\" under it means that task is done and \
         \"chưa\" means nothing changes.\n\
         Not a change: a plan or intention (\"tối nay tao mua\", \"mai gặp Huy\"), a question, something the assistant \
         suggested, an entry the assistant already changed above, or a mention that might be about something or \
         somebody else — two people with the name, and you cannot tell which. When unsure, leave it: a wrong \
         change is worse than a missed one.\n\n\
         Most exchanges change nothing, and an empty array is the normal answer.\n\n\
         Reply with ONLY a JSON array, at most {MOST_CHANGES} entries. Each entry:\n\
         {{\"entry\": \"t3 or d1 or p2\", \"do\": \"done|move|cancel|paid|met\", \"due_date\": null, \"due_time\": null, \
         \"amount\": null, \"on\": null, \"said\": \"the PERSON's exact words that show it, copied from their message\"}}",
        now = now.format("%Y-%m-%d %H:%M (%A)"),
        done = what_was_done(calls),
    )
}

/// Pull the array out of whatever the model said. Anything unreadable is
/// nothing: this runs after the person has their answer, and no change at all
/// is better than a guessed one.
fn extract(reply: &str) -> Vec<Suggested> {
    let text = reply.trim();
    let (Some(start), Some(end)) = (text.find('['), text.rfind(']')) else {
        return Vec::new();
    };
    if end <= start {
        return Vec::new();
    }
    serde_json::from_str::<Vec<Suggested>>(&text[start..=end]).unwrap_or_else(|e| {
        log::warn!("[Syn Upkeep] Unusable reply: {e}");
        Vec::new()
    })
}

/// Lowercase, one space between words: how a quote is compared with what the
/// person wrote, so a model that dropped a line break is not refused for it.
fn plain(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// The entries the answering run already changed. Matched on any argument
/// that is an entry's id — or, for a debt, its person — so the argument's
/// name does not matter.
fn touched(calls: &[SynToolCallEvent], books: &Books) -> Vec<String> {
    const CHANGERS: &[&str] = &["update_node", "trash_node", "restore_node", "restore_version", "record_debt_payment"];
    let mut out = Vec::new();
    for call in calls.iter().filter(|c| CHANGERS.contains(&c.tool_name.as_str())) {
        let args = call.tool_args.to_string();
        let quoted = |s: &str| serde_json::Value::String(s.to_string()).to_string();
        let ids = books.tasks.iter().map(|t| &t.id).chain(books.people.iter().map(|p| &p.id));
        for id in ids {
            if args.contains(&quoted(id)) {
                out.push(id.clone());
            }
        }
        if call.tool_name == "record_debt_payment" {
            let low = args.to_lowercase();
            for d in &books.debts {
                if args.contains(&quoted(&d.id)) || low.contains(&quoted(&d.person.to_lowercase())) {
                    out.push(d.id.clone());
                }
            }
        }
    }
    out
}

/// What the model said, kept to what survives the checks in the module comment.
fn decide(
    suggested: Vec<Suggested>,
    user: &str,
    before: &[String],
    calls: &[SynToolCallEvent],
    books: &Books,
    today: NaiveDate,
) -> Vec<Decided> {
    let mut by_handle: HashMap<String, Target> = HashMap::new();
    for (i, t) in books.tasks.iter().enumerate() {
        by_handle.insert(format!("t{}", i + 1), Target::Task(t.clone()));
    }
    for (i, d) in books.debts.iter().enumerate() {
        by_handle.insert(format!("d{}", i + 1), Target::Debt(d.clone()));
    }
    for (i, p) in books.people.iter().enumerate() {
        by_handle.insert(format!("p{}", i + 1), Target::Person(p.clone()));
    }
    let already = touched(calls, books);
    let wrote = plain(user);
    let heard = plain(&format!("{user}\n{}", before.join("\n")));
    let mut out: Vec<Decided> = Vec::new();
    for s in suggested {
        let Some(target) = by_handle.get(s.entry.trim()).cloned() else {
            log::info!("[Syn Upkeep] Refused: no entry {:?} in the books", s.entry);
            continue;
        };
        let said = s.said.trim();
        if said.chars().count() < 2 || !wrote.contains(&plain(said)) {
            log::info!("[Syn Upkeep] Refused a change: the quote is not in what the person wrote");
            continue;
        }
        let id = match &target {
            Target::Task(t) => t.id.clone(),
            Target::Debt(d) => d.id.clone(),
            Target::Person(p) => p.id.clone(),
        };
        let same = |d: &Decided| match (&d.target, &target) {
            (Target::Task(a), Target::Task(b)) => a.id == b.id,
            (Target::Debt(a), Target::Debt(b)) => a.id == b.id,
            (Target::Person(a), Target::Person(b)) => a.id == b.id,
            _ => false,
        };
        if already.contains(&id) || out.iter().any(same) {
            continue;
        }
        let date = |d: &Option<String>| d.as_deref().and_then(|d| NaiveDate::parse_from_str(d.trim(), "%Y-%m-%d").ok());
        let change = match (&target, s.act.trim()) {
            (Target::Task(_), "done") => Change::Done,
            (Target::Task(_), "cancel") => Change::Canceled,
            (Target::Task(_), "move") => {
                let Some(date) = date(&s.due_date).filter(|d| *d >= today) else { continue };
                let time = s
                    .due_time
                    .as_deref()
                    .map(str::trim)
                    .filter(|t| NaiveTime::parse_from_str(t, "%H:%M").is_ok())
                    .map(str::to_string);
                Change::Moved { date, time }
            }
            // Money: only for somebody the person named, now or in what they
            // were just asked about.
            (Target::Debt(d), "paid") => {
                if !names(&words(&heard), &d.person) && !heard.contains(&d.person.to_lowercase()) {
                    log::info!("[Syn Upkeep] Refused a repayment: {} was not named", d.person);
                    continue;
                }
                let amount = s.amount.filter(|a| *a > 0.0);
                if amount.is_some_and(|a| a > d.owed) {
                    continue;
                }
                Change::Paid { amount }
            }
            (Target::Person(p), "met") => {
                let on = date(&s.on).unwrap_or(today);
                // A week back at most, never ahead, and never older than what
                // is already written.
                if on > today || (today - on).num_days() > 7 || on.to_string() <= p.last_contacted {
                    continue;
                }
                Change::Met { on }
            }
            _ => continue,
        };
        out.push(Decided { target, change, said: said.to_string() });
        if out.len() == MOST_CHANGES {
            break;
        }
    }
    out
}

/// Ask what this exchange changed. Never fails: any trouble is no change.
#[allow(clippy::too_many_arguments)]
pub async fn look_back(
    provider: &dyn ChatProvider,
    model: &str,
    num_ctx: u32,
    before: &[String],
    user: &str,
    calls: &[SynToolCallEvent],
    assistant: &str,
    books: &Books,
    now: chrono::NaiveDateTime,
) -> Vec<Decided> {
    if books.is_empty() || user.trim().is_empty() {
        return Vec::new();
    }
    let messages = vec![ChatMessage::new("user", prompt(before, user, calls, assistant, books, now))];
    let reply = provider
        .chat(ChatRequest { model, messages: &messages, temperature: Some(0.1), num_ctx, tools: None, json_schema: None })
        .await;
    match reply {
        Ok(reply) => decide(extract(&reply.content), user, before, calls, books, now.date()),
        Err(e) => {
            log::warn!("[Syn Upkeep] Could not ask: {e}");
            Vec::new()
        }
    }
}

/// Whether a tool wrote. `update_node` reports a node it could not find in
/// what it returns rather than as an error.
pub fn written(said: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(said).map_or(true, |v| v.get("error").is_none() && v.get("success") != Some(&serde_json::Value::Bool(false)))
}

/// Whether this computer is set to Vietnamese — the same test the Telegram
/// bot's own lines use, since Rust cannot ask the front end.
pub fn vietnamese_here() -> bool {
    tauri_plugin_os::locale().is_some_and(|l| l.to_lowercase().starts_with("vi"))
}

/// What the person is told, in the computer's language: `(heading, lines)`.
///
/// `link` wraps a title — `[[…]]` in the app, where it opens the entry, and
/// nothing on the phone, where it would show as brackets.
pub fn told(done: &[Decided], vietnamese: bool, link: impl Fn(&str) -> String) -> (String, Vec<String>) {
    let heading = if vietnamese { "Cập nhật sổ" } else { "Kept up to date" };
    let day = |d: &NaiveDate| d.format("%d/%m").to_string();
    let mut lines: Vec<String> = done
        .iter()
        .map(|d| {
            // A debt's person is a name on the debt, not a note to open.
            let title = match d.target {
                Target::Debt(_) => d.title().to_string(),
                _ => link(d.title()),
            };
            let vi = vietnamese;
            match (&d.target, &d.change) {
                (_, Change::Done) => if vi { format!("✅ Đã xong: {title}") } else { format!("✅ Done: {title}") },
                (_, Change::Canceled) => if vi { format!("✖️ Đã huỷ: {title}") } else { format!("✖️ Canceled: {title}") },
                (_, Change::Moved { date, time }) => {
                    let when = match time {
                        Some(t) => format!("{} {t}", day(date)),
                        None => day(date),
                    };
                    if vi { format!("↪️ Dời {title} sang {when}") } else { format!("↪️ Moved {title} to {when}") }
                }
                (Target::Debt(debt), Change::Paid { amount }) => {
                    let paid = money(amount.unwrap_or(debt.owed));
                    let left = money(debt.owed - amount.unwrap_or(debt.owed));
                    let closed = amount.is_none_or(|a| a >= debt.owed);
                    match (debt.lent, vi, closed) {
                        (true, true, true) => format!("💰 {title} đã trả đủ {paid} — đã ghi thu nợ, khoản nợ đã đóng"),
                        (true, true, false) => format!("💰 {title} trả {paid}, còn nợ {left} — đã ghi thu nợ"),
                        (false, true, true) => format!("💸 Đã trả đủ {title} {paid} — khoản nợ đã đóng"),
                        (false, true, false) => format!("💸 Đã trả {title} {paid}, còn {left}"),
                        (true, false, true) => format!("💰 {title} paid back all {paid} — recorded, debt closed"),
                        (true, false, false) => format!("💰 {title} paid {paid}, {left} still owed — recorded"),
                        (false, false, true) => format!("💸 Paid {title} all {paid} — debt closed"),
                        (false, false, false) => format!("💸 Paid {title} {paid}, {left} left"),
                    }
                }
                (_, Change::Met { on }) => {
                    if vi { format!("👋 Lần gặp {title}: {}", day(on)) } else { format!("👋 Last saw {title}: {}", day(on)) }
                }
                (_, Change::Paid { .. }) => String::new(),
            }
        })
        .filter(|l| !l.is_empty())
        .collect();
    lines.push(
        if vietnamese { "Nhầm thì nhắn lại để sửa." } else { "If that was wrong, say so and it will be put back." }.to_string(),
    );
    (heading.to_string(), lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(id: &str, title: &str, due: Option<&str>) -> Open {
        Open {
            id: id.into(),
            title: title.into(),
            due_date: due.map(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").unwrap()),
            due_time: String::new(),
            recurrence: String::new(),
        }
    }

    fn day(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    fn at(s: &str) -> chrono::NaiveDateTime {
        chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap()
    }

    fn call(tool: &str, args: serde_json::Value) -> SynToolCallEvent {
        SynToolCallEvent { conversation_id: "c".into(), tool_name: tool.into(), tool_args: args, result_preview: "{}".into(), iteration: 0 }
    }

    fn msg(id: &str, role: &str, content: &str) -> SynMessage {
        SynMessage {
            id: id.into(),
            role: role.into(),
            content: content.into(),
            model: None,
            timestamp: String::new(),
            tokens: None,
            duration_ms: None,
            sources: None,
            footing: None,
            tool_calls_log: None,
            images: None,
            plan: None,
        }
    }

    fn mdp() -> Debt {
        Debt { id: "debt-1".into(), person: "MDP".into(), lent: true, owed: 808000.0, since: "2026-06-05".into() }
    }

    fn huy() -> Person {
        Person { id: "People/Nguyễn Văn Huy.md".into(), name: "Nguyễn Văn Huy".into(), relationship: "Đồng Nghiệp".into(), last_contacted: String::new() }
    }

    fn books() -> Books {
        Books {
            tasks: vec![open("Tasks/Mua điện thoại cho bố.md", "Mua điện thoại cho bố", Some("2026-12-01")), open("Tasks/Gọi anh Huy.md", "Gọi anh Huy", None)],
            debts: vec![mdp()],
            people: vec![huy()],
        }
    }

    fn decided(reply: &str, user: &str) -> Vec<Decided> {
        decide(extract(reply), user, &[], &[], &books(), day("2026-12-02"))
    }

    const SPENT: &str = "Ngày 01/12:\nTaxi 24k, ăn trưa 95k, mua điện thoại cho bố 850k";

    #[test]
    fn the_phone_bought_in_a_line_of_spending_closes_its_task() {
        let reply = "```json\n[{\"task\": \"t1\", \"do\": \"done\", \"said\": \"mua điện thoại cho bố 850k\"}]\n```";
        let d = decided(reply, SPENT);
        assert_eq!(d.len(), 1, "the first version's `task` key is still read");
        assert_eq!(d[0].change, Change::Done);
        assert_eq!(d[0].call(), ("update_node", serde_json::json!({ "node_id": "Tasks/Mua điện thoại cho bố.md", "properties": { "status": "done" } })));
    }

    #[test]
    fn a_quote_the_person_did_not_write_is_refused() {
        assert!(decided(r#"[{"entry": "t2", "do": "done", "said": "đã gọi anh Huy"}]"#, SPENT).is_empty());
    }

    #[test]
    fn an_entry_not_in_the_books_is_refused() {
        let reply = r#"[{"entry": "Tasks/Mua điện thoại cho bố.md", "do": "done", "said": "mua điện thoại cho bố"}, {"entry": "t9", "do": "done", "said": "taxi"}]"#;
        assert!(decided(reply, SPENT).is_empty());
    }

    #[test]
    fn a_change_that_does_not_fit_the_entry_is_refused() {
        assert!(decided(r#"[{"entry": "p1", "do": "done", "said": "taxi"}]"#, SPENT).is_empty());
        assert!(decided(r#"[{"entry": "t1", "do": "paid", "said": "taxi"}]"#, SPENT).is_empty());
    }

    #[test]
    fn what_the_answering_run_already_changed_is_left_alone() {
        let reply = r#"[{"entry": "t1", "do": "done", "said": "mua điện thoại cho bố"}, {"entry": "d1", "do": "paid", "said": "MDP trả"}]"#;
        let calls = [
            call("update_node", serde_json::json!({ "node_id": "Tasks/Mua điện thoại cho bố.md", "properties": { "status": "done" } })),
            call("record_debt_payment", serde_json::json!({ "debt": "MDP" })),
        ];
        let user = "mua điện thoại cho bố rồi, MDP trả tiền rồi";
        assert!(decide(extract(reply), user, &[], &calls, &books(), day("2026-12-02")).is_empty());
    }

    #[test]
    fn put_off_to_the_weekend_moves_it_and_never_into_the_past() {
        let d = decided(r#"[{"entry": "t1", "do": "move", "due_date": "2026-12-05", "due_time": "nine", "said": "để cuối tuần"}]"#, "Chưa, để cuối tuần");
        assert_eq!(d[0].change, Change::Moved { date: day("2026-12-05"), time: None });
        assert!(decided(r#"[{"entry": "t1", "do": "move", "due_date": "2026-11-05", "said": "để cuối tuần"}]"#, "Chưa, để cuối tuần").is_empty());
    }

    #[test]
    fn a_debt_paid_back_by_somebody_named() {
        let d = decided(r#"[{"entry": "d1", "do": "paid", "amount": null, "said": "MDP trả tiền rồi"}]"#, "À MDP trả tiền rồi nhé");
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].change, Change::Paid { amount: None });
        assert_eq!(d[0].call(), ("record_debt_payment", serde_json::json!({ "debt": "debt-1" })));

        let part = decided(r#"[{"entry": "d1", "do": "paid", "amount": 300000, "said": "MDP trả 300k"}]"#, "MDP trả 300k");
        assert_eq!(part[0].call().1["amount"], 300000.0);

        let too_much = decided(r#"[{"entry": "d1", "do": "paid", "amount": 900000, "said": "MDP trả 900k"}]"#, "MDP trả 900k");
        assert!(too_much.is_empty(), "never more than is owed");
    }

    /// "trả rồi" under a weekly look back that asked about MDP: the name is in
    /// what was asked. Without it anywhere, no money is recorded.
    #[test]
    fn money_only_for_a_name_said_or_asked_about() {
        let reply = r#"[{"entry": "d1", "do": "paid", "said": "trả rồi"}]"#;
        assert!(decided(reply, "trả rồi").is_empty(), "nobody was named");
        let asked = vec!["MDP còn nợ 808.000 từ 05/06. Đã trả chưa?".to_string()];
        let d = decide(extract(reply), "trả rồi", &asked, &[], &books(), day("2026-12-02"));
        assert_eq!(d.len(), 1);
    }

    #[test]
    fn having_lunch_with_huy_moves_when_he_was_last_seen() {
        let d = decided(r#"[{"entry": "p1", "do": "met", "on": "2026-12-01", "said": "tối qua ăn với anh Huy"}]"#, "tối qua ăn với anh Huy");
        assert_eq!(d[0].call(), ("update_node", serde_json::json!({ "node_id": "People/Nguyễn Văn Huy.md", "properties": { "last_contacted": "2026-12-01" } })));
        let ahead = decided(r#"[{"entry": "p1", "do": "met", "on": "2026-12-03", "said": "ăn với anh Huy"}]"#, "mai ăn với anh Huy");
        assert!(ahead.is_empty(), "not a day ahead");
        let mut seen = books();
        seen.people[0].last_contacted = "2026-12-02".into();
        let older = decide(extract(r#"[{"entry": "p1", "do": "met", "on": "2026-12-01", "said": "ăn với anh Huy"}]"#), "tối qua ăn với anh Huy", &[], &[], &seen, day("2026-12-02"));
        assert!(older.is_empty(), "never back past what is written");
    }

    #[test]
    fn a_name_is_its_given_name_as_a_word() {
        let said = words("Trưa nay ăn với anh Huy, rồi gặp Huyền");
        assert!(names(&said, "Nguyễn Văn Huy"));
        assert!(names(&said, "Trần Thị Huyền"));
        assert!(!names(&said, "Lê Hoàng"), "{said:?}");
        assert!(!names(&words("Huyền"), "Nguyễn Văn Huy"), "a word, not a prefix");
    }

    #[test]
    fn unreadable_or_unknown_is_nothing() {
        assert!(extract("không có gì").is_empty());
        assert!(extract("[{\"oops\": 1}]").is_empty());
        assert!(decided(r#"[{"entry": "t1", "do": "archive", "said": "mua điện thoại cho bố"}]"#, SPENT).is_empty());
    }

    #[test]
    fn no_more_than_most_changes_and_one_per_entry() {
        let b = Books { tasks: (1..=6).map(|i| open(&format!("{i}.md"), &format!("việc {i}"), None)).collect(), ..Books::default() };
        let user = "việc 1 xong, việc 2 xong, việc 3 xong, việc 4 xong";
        let reply = r#"[{"entry":"t1","do":"done","said":"việc 1 xong"},{"entry":"t1","do":"done","said":"việc 1 xong"},
            {"entry":"t2","do":"done","said":"việc 2 xong"},{"entry":"t3","do":"done","said":"việc 3 xong"},{"entry":"t4","do":"done","said":"việc 4 xong"}]"#;
        let titles: Vec<String> = decide(extract(reply), user, &[], &[], &b, day("2026-12-02")).iter().map(|d| d.title().to_string()).collect();
        assert_eq!(titles, ["việc 1", "việc 2", "việc 3"]);
    }

    #[test]
    fn late_and_near_come_first_then_undated_by_last_touched() {
        let t = |id: &str, due: Option<&str>, touched: &str| (open(id, id, due), touched.to_string());
        let order: Vec<String> = first_things_first(
            vec![
                t("far", Some("2027-03-01"), ""),
                t("undated-old", None, "2026-10-01"),
                t("yesterday", Some("2026-12-01"), ""),
                t("undated-new", None, "2026-11-30"),
                t("today", Some("2026-12-02"), ""),
            ],
            day("2026-12-02"),
        )
        .into_iter()
        .map(|o| o.id)
        .collect();
        assert_eq!(order, ["today", "yesterday", "far", "undated-new", "undated-old"]);
    }

    #[test]
    fn the_prompt_shows_handles_not_paths_and_every_book() {
        let calls = [call("create_transaction", serde_json::json!({ "amount": 850000, "note": "Mua điện thoại cho bố" }))];
        let p = prompt(&[], SPENT, &calls, "Đã ghi 3 khoản", &books(), at("2026-12-02 00:03"));
        assert!(p.contains("t1: Mua điện thoại cho bố — due 2026-12-01, late"), "{p}");
        assert!(p.contains("d1: MDP owes them 808.000 — since 2026-06-05"), "{p}");
        assert!(p.contains("p1: Nguyễn Văn Huy (Đồng Nghiệp)"), "{p}");
        assert!(!p.contains("Tasks/") && !p.contains("People/"), "paths are not shown: {p}");
        assert!(p.contains("- create_transaction"), "{p}");

        let only_people = Books { people: vec![huy()], ..Books::default() };
        let p = prompt(&[], "ăn với Huy", &[], "ok", &only_people, at("2026-12-02 12:00"));
        assert!(!p.contains("Their open tasks") && !p.contains("Open debts"), "an empty book is not shown: {p}");
    }

    #[test]
    fn a_bare_yes_under_a_reminder_is_read_with_the_reminder() {
        let reminded = "⏰ Quá hạn: Mua điện thoại cho bố\nXong chưa? Bấm Xong, hoặc nhắn lại — kiểu “để mai 8h”, “thôi khỏi”.";
        let messages = vec![
            msg("1", "user", "Tối 6h nhắc tao mua điện thoại cho bố"),
            msg("2", "assistant", "Tối nay lúc 18:00 tao sẽ nhắc mày."),
            msg("3", "assistant", reminded),
            msg("4", "user", "rồi"),
            msg("5", "assistant", "Ok."),
        ];
        let before = just_before(&messages, "5");
        assert_eq!(before.len(), 2, "both of Syn's messages since the person last spoke: {before:?}");
        let p = prompt(&before, "rồi", &[], "Ok.", &books(), at("2026-12-02 18:01"));
        assert!(p.contains("> ⏰ Quá hạn: Mua điện thoại cho bố\n> Xong chưa?"), "{p}");
        assert!(p.find("Just before").unwrap() < p.find("PERSON: rồi").unwrap(), "{p}");
        let d = decide(extract(r#"[{"entry": "t1", "do": "done", "said": "rồi"}]"#), "rồi", &before, &[], &books(), day("2026-12-02"));
        assert_eq!(d[0].change, Change::Done);
    }

    #[test]
    fn nothing_before_when_the_person_spoke_last() {
        let messages = vec![msg("1", "assistant", "⏰"), msg("2", "user", "a"), msg("3", "user", "b"), msg("4", "assistant", "ok")];
        assert!(just_before(&messages, "4").is_empty());
        let p = prompt(&[], "chào", &[], "chào", &books(), at("2026-12-02 09:00"));
        assert!(!p.contains("Just before"), "{p}");
    }

    #[test]
    fn open_debts_are_the_unpaid_ones() {
        let props = serde_json::json!({ "debts": [
            { "id": "a", "type": "lend", "person": "MDP", "totalAmount": 808000, "paidAmount": 0, "startDate": "2026-06-05T16:17:56.000Z", "status": "active" },
            { "id": "b", "type": "borrow", "person": "Lan", "totalAmount": 500000, "paidAmount": 500000, "status": "completed" },
        ]});
        assert_eq!(debts_in(&props), vec![mdp_as("a")]);
    }

    fn mdp_as(id: &str) -> Debt {
        Debt { id: id.into(), ..mdp() }
    }

    #[test]
    fn the_person_is_told_in_one_place() {
        let done = vec![
            Decided { target: Target::Task(books().tasks[0].clone()), change: Change::Done, said: "mua điện thoại cho bố".into() },
            Decided { target: Target::Debt(mdp()), change: Change::Paid { amount: Some(300000.0) }, said: "MDP trả 300k".into() },
            Decided { target: Target::Person(huy()), change: Change::Met { on: day("2026-12-01") }, said: "ăn với anh Huy".into() },
        ];
        let (heading, lines) = told(&done, true, |t| format!("[[{t}]]"));
        assert_eq!(heading, "Cập nhật sổ");
        assert_eq!(lines[0], "✅ Đã xong: [[Mua điện thoại cho bố]]");
        assert_eq!(lines[1], "💰 MDP trả 300.000, còn nợ 508.000 — đã ghi thu nợ");
        assert_eq!(lines[2], "👋 Lần gặp [[Nguyễn Văn Huy]]: 01/12");
        assert!(lines.last().unwrap().contains("Nhầm"));
    }

    #[test]
    fn a_failed_write_is_not_taken_for_one() {
        assert!(written(r#"{"success": true}"#));
        assert!(!written(r#"{"error": "not found"}"#));
        assert!(!written(r#"{"success": false}"#));
    }
}
