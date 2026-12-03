//! A unit of work that outlives the message that started it.
//!
//! # Why this exists
//!
//! Until now the unit was a message: `syn_send_message` loaded a conversation,
//! retrieved context, looped over tools until it had an answer, saved, and
//! returned a `SynMessage`. Everything about that work lived in local variables
//! for the length of one `async fn` and was gone when it returned.
//!
//! That shape costs four things, and each of them is a feature somebody will
//! ask for:
//!
//! * **Nothing to read afterwards.** When Syn does the wrong thing there is no
//!   record but `log::info!`, which is on the user's machine, unstructured, and
//!   interleaved with sync and file-indexing. A tool call that returned
//!   something surprising cannot be looked at again.
//! * **Closing the app loses the work.** Not just the answer — the fact that
//!   the work happened at all.
//! * **Nothing can run unattended.** A scheduled or event-triggered job has no
//!   conversation to belong to, so the entry point cannot even be named.
//! * **No ceiling but the iteration count.** `max_tool_iterations` stops a
//!   model that has decided to search forever, but it counts rounds, not work:
//!   one round asking for fifty tools is within it.
//!
//! A `Run` is that missing thing. It has an id, a goal in the user's own words,
//! a state, a budget, and a transcript that is written as it happens.
//!
//! # Where a run lives, and why it is not a node
//!
//! `{vault}/Syn/runs/<id>.json`, beside the conversations, in the same shape
//! and by the same rules — the vault is the only place anything Syn produces is
//! allowed to live.
//!
//! It is deliberately **not** a node in the vault index. A node per run means a
//! node per message sent, which for somebody who talks to Syn fifty times a day
//! is eighteen thousand new files a year in a vault they also open in a file
//! browser. The thing a node would buy — `query_nodes` reaching runs, and graph
//! edges from a run to what it touched — is worth having, and it is worth having
//! for the handful of runs that produced something durable rather than for every
//! "what's on today". That selection needs a reason to select on, which is a
//! later problem than this one.
//!
//! # Why the transcript is flushed step by step
//!
//! Because the case it exists for is the case where the process does not reach
//! the end: cancelled, crashed, or quit. A transcript written on completion is a
//! transcript that is absent exactly when it is wanted. So each step costs one
//! small atomic write, and a run that was interrupted reads back as far as it
//! got.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};

use crate::error::{AppError, AppResult};
use crate::models::syn::SynProvider;

/// How much of a step's result is kept.
///
/// The model saw the whole thing — up to `tools::MAX_RESULT_CHARS` — and this
/// is the part a person is shown afterwards. Matching the cap the tool-call
/// event already used means the panel and the live view agree; keeping the full
/// result instead would put a query's entire output on disk for every run.
const MAX_STEP_PREVIEW: usize = 4000;

/// How many runs are kept before the oldest are removed.
///
/// Listing parses every file in the directory (see `list_runs`), so this number
/// is also what keeps that cheap. At two hundred runs of ordinary length it is
/// a few tens of milliseconds; somewhere past a thousand the listing would need
/// a header or an index of its own, and raising this without doing that is how
/// opening the panel becomes slow.
pub const KEEP_RUNS: usize = 200;

// ═══════════════════════════════════════════════════════════════
//  WHAT A RUN IS
// ═══════════════════════════════════════════════════════════════

/// What started a run.
///
/// One arm today, and the field exists anyway: a run written now has to still
/// deserialise when scheduled and event-driven runs arrive, and adding the
/// field later would mean either a migration or a `None` that means "user, we
/// think". The others are not listed until something produces them.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Trigger {
    /// Somebody typed something and pressed send.
    #[default]
    User,
    /// A routine the person set up came due. See `syn::routine`.
    Schedule,
}

/// What a run written before tempos existed reads back as.
///
/// `Working` and not `Instant`: every run on disk went through the full loop,
/// which is exactly what `Working` means.
fn working_tempo() -> crate::syn::tempo::Tempo {
    crate::syn::tempo::Tempo::Working
}

/// Refuses to compile when a `RunState` variant is added and `RunState::ALL`
/// is not updated.
///
/// A test cannot do this job. To check the variants it would have to enumerate
/// them, and that enumeration is the list being checked. Only the compiler
/// knows them all.
#[allow(dead_code)]
fn _every_variant_is_listed(state: RunState) {
    match state {
        RunState::Working
        | RunState::Done
        | RunState::Failed
        | RunState::Cancelled
        | RunState::BudgetExhausted
        | RunState::AwaitingConsent
        | RunState::AwaitingChoice
        | RunState::AwaitingApproval
        | RunState::Interrupted => {}
    }
}

/// Where a run got to.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RunState {
    /// Being driven right now, by this process.
    Working,
    /// The model answered.
    Done,
    /// Something went wrong; `Run::error` says what.
    Failed,
    /// The user pressed stop.
    Cancelled,
    /// A limit in `Run::budget` was reached. Distinct from `Failed` because
    /// nothing went wrong — the answer is just built on less work than the
    /// model wanted to do, and the user is the one who decides whether that
    /// matters.
    BudgetExhausted,
    /// Stopped to ask permission, and waiting for an answer.
    ///
    /// Distinct from every other way a run ends, because it is the only one
    /// where the work is unfinished *and* nothing went wrong *and* the next
    /// move belongs to the user. `Run::pending_consent` says what was asked.
    AwaitingConsent,
    /// Stopped because the model was about to pick one of several, and which
    /// one is the user's to say.
    ///
    /// Distinct from `AwaitingConsent` because the question is different.
    /// Consent asks *may I*; this asks *which*. Vault writes deliberately never
    /// ask the first — trash and version history put them back — and that is no
    /// answer at all to the second, since restoring only helps somebody who
    /// noticed the wrong thing went. See `syn::ambiguity`.
    AwaitingChoice,
    /// Stopped on a plan of sends to connectors, waiting for the person to
    /// approve the ones they want. `Run::writes` holds it. See `syn::writes`.
    AwaitingApproval,
    /// Found on disk as `Working` by a process that is not driving it.
    ///
    /// Which is to say: the app was closed, or crashed, in the middle. Written
    /// back once on the first listing after that, so the panel does not show a
    /// spinner for a run nothing is working on.
    Interrupted,
}

impl RunState {
    /// Every state there is.
    ///
    /// Kept next to the enum, and guarded twice, because a hand-written list is
    /// a third copy of the truth and this one is what gets checked against
    /// `types.ts`. A variant missing from it is a state the panel cannot draw,
    /// and nothing complains.
    ///
    /// That is not hypothetical: `AwaitingConsent` was added to the enum, the
    /// agreement test went on passing, and the front end had no idea the state
    /// existed. The test was enumerating the variants it was meant to check.
    pub const ALL: [RunState; 9] = [
        RunState::Working,
        RunState::Done,
        RunState::Failed,
        RunState::Cancelled,
        RunState::BudgetExhausted,
        RunState::AwaitingConsent,
        RunState::AwaitingChoice,
        RunState::AwaitingApproval,
        RunState::Interrupted,
    ];

    /// Whether this state means the run is over, however it ended.
    pub fn is_final(self) -> bool {
        !matches!(self, RunState::Working)
    }
}

/// What kind of thing happened.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum StepKind {
    /// The model produced text — either the answer, or the words it said on
    /// its way to reaching for a tool.
    Assistant,
    /// One tool was called and returned. Call and result are one step rather
    /// than two because they are one event to anybody reading it, and because
    /// the pair is what carries the timing.
    ToolCall,
    /// The engine itself has something to say — a ceiling reached, a limit hit.
    ///
    /// These used to be `log::warn!` and nowhere else, which meant the only
    /// person who could find out that an answer came from a cut-short
    /// investigation was somebody reading a log file.
    Note,
}

/// One thing that happened, in order.
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Step {
    pub index: u32,
    pub kind: StepKind,
    /// Which round of the ask-run-ask loop this belongs to.
    pub iteration: u8,
    /// The tool's name, on a `ToolCall`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
    /// What it was called with, on a `ToolCall`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub args: Option<Value>,
    /// Whether a `ToolCall` returned something other than an error.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ok: Option<bool>,
    /// What it would take to undo this step.
    ///
    /// Here rather than only in the registry because the transcript is where
    /// somebody goes when they want to know what Syn did to their vault, and
    /// "this one created a node, and trash_node puts it back" is the sentence
    /// they are looking for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reversal: Option<crate::syn::registry::Reversal>,
    /// The opening of what came back, capped at `MAX_STEP_PREVIEW`.
    pub preview: String,
    /// The whole of it, when it did not fit in the preview.
    ///
    /// # Why this is not in the run file
    ///
    /// `list_runs` parses every file in the directory, which is why there is a
    /// retention cap at all — so a page read of twenty-four thousand characters
    /// in each of five steps would make opening the list slow, on every run,
    /// for the sake of something almost nobody opens.
    ///
    /// It goes to `runs/results/{id}.json` instead, written beside the run and
    /// read only when somebody asks. Skipped here so a run file is unchanged
    /// and every one already on disk still parses.
    ///
    /// # Why it is kept at all
    ///
    /// Because nothing has ever been able to see what actually reaches the
    /// model. The preview is four thousand characters against a page slice of
    /// twenty-four thousand: **five sixths of the largest thing in a turn
    /// existed nowhere.** Every extraction bug found on 9 and 10 September was
    /// invisible until somebody fetched the page by hand and re-ran `reduce` on
    /// it, and none of them showed up in a log, a test or the inspector.
    ///
    /// It is also what `answer::grounded_in` reads: an address in an answer has
    /// to have been in something the run actually read, and that cannot be
    /// checked against a preview of it.
    #[serde(skip)]
    pub full: Option<String>,
    /// What this step was charged, in total.
    ///
    /// Kept as one number so a run written before the breakdown existed still
    /// reads, and because a ceiling needs one number to compare against.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens: Option<u64>,
    /// And the breakdown, for the inspector.
    ///
    /// Where the money actually goes is not visible in the total: on a turn
    /// that reads a page, input dwarfs output, and how much of that input was
    /// served from the provider's cache decides what it cost.
    #[serde(default, skip_serializing_if = "crate::syn::provider::Usage::is_silent")]
    pub usage: crate::syn::provider::Usage,
    pub ms: u64,
    pub at: String,
}

/// The parts of a step a caller supplies. `index` and `at` are not among them.
struct NewStep<'a> {
    kind: StepKind,
    iteration: u8,
    tool: Option<&'a str>,
    args: Option<Value>,
    ok: Option<bool>,
    reversal: Option<crate::syn::registry::Reversal>,
    preview: &'a str,
    tokens: Option<u64>,
    usage: crate::syn::provider::Usage,
    ms: u64,
}

impl NewStep<'_> {
    /// Everything absent, for the recorders that only fill in two or three
    /// fields. `kind` and `preview` are always overridden by the caller.
    fn blank() -> Self {
        Self {
            kind: StepKind::Note,
            iteration: 0,
            tool: None,
            args: None,
            ok: None,
            reversal: None,
            preview: "",
            tokens: None,
            usage: Default::default(),
            ms: 0,
        }
    }
}

/// Ceilings for one run.
///
/// `None` means no ceiling of that kind, which is the honest default for
/// tokens: providers report them inconsistently and some not at all, so a
/// budget denominated in them would bind on one provider and never on another.
///
/// There is no money field. Adding one would mean either a price table this
/// app would have to keep correct as providers change their prices, or a number
/// the user types in and nothing checks. Neither is worth shipping before
/// anything can spend money without being asked — which is P4's problem.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Budget {
    /// Rounds of the ask-run-ask loop.
    ///
    /// This is `max_tool_iterations` from settings, and it lives here rather
    /// than as a separate argument because it is the same kind of thing as the
    /// rest: a ceiling on how much work one request may cause. Keeping it apart
    /// meant two ways to run out, reported two different ways, only one of
    /// which the user could see.
    #[serde(default)]
    pub iterations: Option<u8>,
    /// Total tool calls across every round.
    ///
    /// Not a second iteration ceiling. `max_tool_iterations` limits rounds, and
    /// a round may ask for several tools at once — so this is the backstop
    /// against one round asking for fifty, which the round ceiling does not see.
    #[serde(default)]
    pub tool_calls: Option<u32>,
    #[serde(default)]
    pub tokens: Option<u64>,
    /// Wall clock from the first ask to the last.
    #[serde(default)]
    pub wall_ms: Option<u64>,
}

/// Tool calls a round may ask for before the run is stopped, per round allowed.
///
/// Multiplied by `max_tool_iterations` to get the run's ceiling. Four is not a
/// measurement — it is a number large enough that no observed round has come
/// near it, chosen so this limit only ever fires on behaviour nobody intended.
const TOOL_CALLS_PER_ITERATION: u32 = 4;

/// How long one run may take before it is stopped.
///
/// Ten minutes. Long enough for a dozen rounds against a slow local model on
/// somebody's laptop, short enough that a run which has stopped making progress
/// does not sit there until the app is closed.
const DEFAULT_WALL_MS: u64 = 10 * 60 * 1000;

/// Tokens one run may be charged, input and output, every round counted.
///
/// A ceiling for a run that has gone wrong, not a careful one: a dozen rounds
/// resending a long context to a hosted model is a few hundred thousand, and
/// this is several times that. It used to be `None`, which meant the only
/// thing between a looping run and the user's bill was the round count — and
/// a round can carry a very large context. On a local model it costs nothing
/// and is never reached.
const DEFAULT_TOKENS: u64 = 1_500_000;

impl Budget {
    /// The ceilings a run gets from the vault's settings.
    pub fn from_settings(settings: &crate::models::syn::SynSettings) -> Self {
        Self {
            iterations: Some(settings.max_tool_iterations),
            tool_calls: Some(settings.max_tool_iterations as u32 * TOOL_CALLS_PER_ITERATION),
            tokens: Some(DEFAULT_TOKENS),
            wall_ms: Some(DEFAULT_WALL_MS),
        }
    }

    /// Which ceiling `spent` has reached, if any.
    ///
    /// Returns the name rather than a bool so the run can say which one, both
    /// in its own transcript and to the user. "Syn stopped" and "Syn stopped
    /// after ten minutes" are different messages.
    pub fn exceeded_by(&self, spent: &Spent) -> Option<&'static str> {
        if self.iterations.is_some_and(|cap| spent.iterations >= cap) {
            return Some("iterations");
        }
        if self.tool_calls.is_some_and(|cap| spent.tool_calls >= cap) {
            return Some("tool_calls");
        }
        if self.tokens.is_some_and(|cap| spent.tokens >= cap) {
            return Some("tokens");
        }
        if self.wall_ms.is_some_and(|cap| spent.wall_ms >= cap) {
            return Some("wall_ms");
        }
        None
    }

    /// The same question, asked between the tools of a round already under way.
    ///
    /// Everything but the round count. The round was admitted at the top of the
    /// loop, when it was checked; asking again half-way through, after the round
    /// has been counted, finds it at the ceiling it was just allowed to reach.
    ///
    /// # What that did
    ///
    /// With a ceiling of five rounds, round five started, the model asked for a
    /// page, and the ceiling fired before the page was fetched: five `>=` five.
    /// The request was thrown away, the answer came from a sixth call made with
    /// no tools — and that call went out with the unanswered request as the
    /// last thing in the history, which Gemini refuses outright ("Requests
    /// ending with a model turn are not supported") and OpenAI refuses for a
    /// tool call with no result. The person got an empty answer.
    ///
    /// Tool calls, tokens and time still stop a round mid-way. Those are about
    /// what the round is spending, and a round can ask for a long chain of tools.
    pub fn exceeded_during_a_round(&self, spent: &Spent) -> Option<&'static str> {
        let without_rounds = Budget { iterations: None, ..*self };
        without_rounds.exceeded_by(spent)
    }
}

/// What a run has used so far.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Spent {
    pub iterations: u8,
    pub tool_calls: u32,
    pub tokens: u64,
    pub wall_ms: u64,
}

/// One step of the work, as the model wrote it down.
///
/// # Why the model keeps a list at all
///
/// Because a run of eight rounds with nothing but a tool name on screen is a
/// spinner, and a spinner cannot be followed, corrected or stopped early for a
/// reason. A list the model writes before starting says what it understood the
/// work to be — which is the first thing a person wants to check — and a list
/// it updates as it goes says how far it has got.
///
/// And because the model needs it too. Its tool results are shortened once the
/// window is tight (`syn::context`); the list is in its own calls, whole, and
/// is the one thing that always says what is left.
///
/// Replaced whole on each update rather than patched: the model sends the
/// list as it now stands, and a partial update the engine had to merge would
/// be a second, worse way of saying the same thing.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct PlanStep {
    pub text: String,
    pub status: PlanStatus,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PlanStatus {
    Todo,
    Doing,
    Done,
}

/// How many steps a plan may have. A list longer than this is not a plan
/// somebody can read at a glance, and is usually the work restated as steps.
pub const MAX_PLAN_STEPS: usize = 12;

/// Read a plan out of `update_plan`'s arguments, or say what is wrong with it
/// in words the model can act on.
pub fn plan_from(args: &serde_json::Value) -> Result<Vec<PlanStep>, String> {
    let steps = args
        .get("steps")
        .and_then(|v| v.as_array())
        .ok_or("`steps` must be a list of {text, status}.")?;
    if steps.is_empty() {
        return Err("A plan needs at least one step.".into());
    }
    if steps.len() > MAX_PLAN_STEPS {
        return Err(format!("At most {MAX_PLAN_STEPS} steps. Group the small ones."));
    }
    let plan = steps
        .iter()
        .map(|step| {
            let text = step.get("text").and_then(|v| v.as_str()).map(str::trim).unwrap_or_default();
            if text.is_empty() {
                return Err("Every step needs `text`.".to_string());
            }
            let status = match step.get("status").and_then(|v| v.as_str()).unwrap_or("todo") {
                "todo" => PlanStatus::Todo,
                "doing" => PlanStatus::Doing,
                "done" => PlanStatus::Done,
                other => return Err(format!("`{other}` is not a status: use todo, doing or done.")),
            };
            Ok(PlanStep { text: text.chars().take(200).collect(), status })
        })
        .collect::<Result<Vec<_>, _>>()?;
    if plan.iter().filter(|s| s.status == PlanStatus::Doing).count() > 1 {
        return Err("Only one step can be `doing` at a time.".into());
    }
    Ok(plan)
}

/// One piece of work, from the sentence that asked for it to whatever came out.
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Run {
    pub id: String,
    /// The conversation this belongs to, or `None` for a run nobody is watching.
    #[serde(default)]
    pub conversation_id: Option<String>,
    /// How heavy this run was expected to be, decided before it started.
    ///
    /// Recorded for the same reason `thread` is: the decision is made from the
    /// question and the vault's types, neither of which survives the turn, so
    /// without this nothing could say how often the fast path fired — or, more
    /// usefully, how often it fired on a question it should not have.
    #[serde(default = "working_tempo")]
    pub tempo: crate::syn::tempo::Tempo,
    /// What the answer turned out to be standing on.
    ///
    /// Written after the work rather than before it, unlike `tempo`, because it
    /// is a fact about what happened: which tools returned, and whether
    /// retrieval had put anything in front of the model. See `syn::footing`.
    ///
    /// Recorded here as well as on the message for the reason `thread` is:
    /// "how often was Syn guessing this week" is a question about runs, and a
    /// message that has been deleted with its conversation takes its own copy
    /// with it.
    ///
    /// `None` on every run written before this existed, and it has to be an
    /// `Option` rather than defaulting to `Guessing`. "Nobody measured this
    /// one" and "this one was a guess" are different claims, and only the first
    /// is true of an old run — a tally that conflated them would open with a
    /// screen reporting every run in the vault's history as a guess.
    ///
    /// `SynMessage::footing` reasoned this through and got it right; this field
    /// was written the same day and got it wrong, and the tally is what made
    /// the difference visible.
    #[serde(default)]
    pub footing: Option<crate::syn::footing::Footing>,
    /// The notes retrieval put in front of the model, by id.
    ///
    /// Kept so an answer can be left out of `look_back` once one of them is
    /// the transcript records tool calls, not what retrieval read.
    /// `None` on a run from before this was recorded.
    #[serde(default)]
    pub retrieved: Option<Vec<String>>,
    /// The thread this run served, when it was asked inside one.
    ///
    /// Recorded because otherwise nothing can answer whether threads do
    /// anything. A thread reaches the model by riding in the prompt, and the
    /// prompt is rebuilt every turn and kept nowhere — so "how many runs had a
    /// thread in front of them" was unanswerable from what a run wrote down,
    /// and "how many of those wrote anything back into it" was therefore
    /// unanswerable too.
    ///
    /// It is also the honest shape: a run belonging to a piece of work is a
    /// fact about the run, the same kind of fact as which conversation it
    /// belongs to. `#[serde(default)]` so every run written before this reads
    /// back as one that served no thread, which is what they were.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<String>,
    /// What the user asked for, in their words. Not a summary and not a
    /// rewrite: the point of keeping it is to be able to see, later, what was
    /// actually asked rather than what the model decided it meant.
    pub goal: String,
    #[serde(default)]
    pub trigger: Trigger,
    /// Where it was asked from, which decides what it may reach for. See
    /// `syn::surface`.
    ///
    /// `#[serde(default)]` so every run written before there was anywhere but
    /// the app reads back as asked in the app, which is where it was asked.
    #[serde(default)]
    pub surface: crate::syn::surface::Surface,
    pub state: RunState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<SynProvider>,
    pub budget: Budget,
    #[serde(default)]
    pub spent: Spent,
    pub steps: Vec<Step>,
    /// What a round that wrote nothing cost, waiting for the step it belongs to.
    ///
    /// See `charge`. Never written to disk: once claimed it lives on the step,
    /// and a run saved with some still waiting has already counted it in
    /// `spent.tokens`.
    #[serde(skip)]
    unclaimed: Option<(crate::syn::provider::Usage, u64)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Whether this run is writing a plan rather than carrying it out.
    ///
    /// Reads still run — a plan built without looking is a guess — and so does
    /// `update_plan`. Every change is described instead of made, including the
    /// ones this app could undo by itself. That used to be different: a dry run
    /// stopped only what could not be taken back, and let reversible writes
    /// through. It was never reachable from a screen, and once it was — a Plan
    /// button — the promise a person reads into the word is *nothing changes
    /// until I say so*, and a note created, edited or trashed before they had
    /// seen the plan broke it however easily it could be restored. See
    /// `gate::decide`.
    #[serde(default)]
    pub plan_only: bool,
    /// Whether this run read something written outside the vault — a page, a
    /// feed article, a file, a forwarded message. See `syn::taint`.
    ///
    /// On the record rather than only in the engine because a run that stops
    /// for permission is carried on by a new run, and that one has to start
    /// where this one was: the stranger's words shaped the call it is carrying
    /// on with, whether or not they are in its history.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub read_untrusted: bool,
    /// Whether this device started this run — it has the run's guarded state
    /// (`Guarded`). Not stored: worked out when the run is read.
    #[serde(skip)]
    pub started_here: bool,
    /// Where what made `read_untrusted` came from — `outside`, `connector:jira`
    /// — so a run carried on keeps the one thing that depends on it: going
    /// back to the same connector for more. Empty on runs from before it was
    /// kept, which then count as `outside`, the strictest. See `taint::Origin`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub read_from: Vec<String>,
    /// Whether an earlier turn of this conversation read something nobody
    /// here wrote. Not a taint — the user has spoken since — but a stranger's
    /// words may be what they said "ok" to, so a Safe secret is not sent on
    /// an earlier "always" in such a conversation: the card is shown again.
    /// Carried from turn to turn. See `gate` step 5½.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub untrusted_before: bool,
    /// The steps the model said this work would take, as it last said them.
    /// See `PlanStep`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub plan: Vec<PlanStep>,
    /// Which ceiling stopped the run, when one did: `iterations`, `tool_calls`,
    /// `tokens` or `wall_ms`, as `Budget::exceeded_by` names them.
    ///
    /// Written where the engine decides it, rather than read back out of the
    /// sentence it notes — which is how `stats` had to find it before, and
    /// which a rewording would have broken without anything failing. `None` on
    /// every run that was not stopped by a ceiling, and on runs written before
    /// this field existed; `stats::ceiling_of` still reads those the old way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ceiling: Option<String>,
    /// The run this one was handed a piece of work by, when it was. See
    /// `syn::delegate`.
    ///
    /// A sub-run has its own history, budget and transcript, and only its
    /// conclusion goes back to the run that asked. The link is what lets the
    /// two transcripts be read together, and what keeps a sub-run out of the
    /// list of work a person is shown — it is part of its parent's work, not a
    /// piece of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_run_id: Option<String>,
    /// A helper sent out with `delegate_out`: its tools are the web and a room
    /// with the network, and nothing of the person's. See `syn::delegate`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sent_out: bool,
    /// The run this one carries on from, after it stopped to ask.
    ///
    /// Carrying on used to be a new run that knew one thing about the old one:
    /// the call it had been about to make. Everything the stopped run had read
    /// was gone, so a run that had searched, opened three notes and then asked
    /// for permission to browse started its next turn knowing only that it
    /// may now browse. The engine replays the stopped run's rounds from its
    /// transcript instead — see `replay`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resumed_from: Option<String>,
    /// The skill the harness put in the prompt for this question, when it
    /// picked one. See `skill::chosen_for`.
    ///
    /// Beside `load_skill` calls in the numbers, because "are skills used" is
    /// now answered two ways — the model reaching for one, or the harness
    /// handing one over — and counting only the first would report the fix
    /// for the 0-in-17 as though nothing had changed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill_injected: Option<String>,
    /// Where `browse` may go if this run has read something: the links it
    /// was shown, and what the model wrote into its own tool calls. See
    /// `taint::Destinations`.
    ///
    /// On the record for the reason `read_untrusted` is. A run carrying on
    /// after a question starts with what this one saw — without it, the link
    /// a person had just given permission to open was refused, because the
    /// page that offered it was read by a run that no longer existed.
    #[serde(default, skip_serializing_if = "crate::syn::taint::Destinations::is_empty")]
    pub destinations: crate::syn::taint::Destinations,
    /// The tool groups this run had loaded, by name, so a run carrying on from
    /// it is sent the same tools rather than having to ask for them again.
    /// See `syn::toolset`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_groups: Vec<String>,
    /// When somebody answered this run's question and a new run carried on
    /// from it.
    ///
    /// A question is answered once. Pressed twice, or answered from two
    /// devices, the call it was about to make ran twice — a connector write sent
    /// twice. See `claim_resume`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub carried_on_at: Option<String>,
    /// The question this run stopped on, when it stopped on one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_consent: Option<crate::syn::consent::Ask>,
    /// The *which one* this run stopped on, when it stopped on one.
    ///
    /// Beside `pending_consent` rather than folded into it: two questions that
    /// look alike on screen and mean opposite things about whether anything is
    /// wrong. One is a permission the user has never granted; the other is work
    /// proceeding normally, with one detail Syn refuses to guess.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_choice: Option<crate::syn::ambiguity::Choice>,
    /// Changes to the vault held for the person after this run read something
    /// from outside, and where each stands. Carried to the run that continues
    /// it, and put on a card when the work is done. See `syn::changes`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changes: Option<crate::syn::changes::Changeset>,
    /// Skills this run wrote, switched off, for the person to keep or not on a
    /// card under its answer. See `syn::drafting`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub drafted_skills: Vec<String>,
    /// Routines this run wrote, switched off, for the person to turn on or
    /// not on a card under its answer. See `routine::draft`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub drafted_routines: Vec<String>,
    /// What the person said to this run while it worked, in order — each
    /// handed to it at the next round. Kept so the conversation shows them.
    /// See `engine::steer`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steered: Vec<String>,
    /// The plan of sends this run proposed, and where each request stands.
    /// Carried to the run that continues it, which is where approved requests
    /// are sent. See `syn::writes`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub writes: Option<crate::syn::writes::Plan>,
    /// A connector Syn drafted and asked the person to approve — its id —
    /// while the card is waiting. See `connector::authoring`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_connector: Option<String>,
    /// A connector the person declined on the card, so the run that carries
    /// on tells the model so instead of asking again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub declined_connector: Option<String>,
    /// Connectors the person approved on their card in this piece of work.
    ///
    /// Each may be *read* after the work has read something from outside —
    /// with values from the person's words or its own answers only. Drafting
    /// one from its documentation means reading the web first, and the
    /// connector the person just approved was otherwise out of reach for the
    /// rest of the work (eval of 2026-10-26, `cn-author-live-*`). Carried to
    /// the run that continues it. See `gate::decide` step 1.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub approved_in_work: Vec<String>,
    /// The call this run was about to make when it stopped for permission.
    ///
    /// # Why the answer is not enough on its own
    ///
    /// A run that stops for consent is over; answering starts a **new** run,
    /// which begins from the user's message and works it out again. That is
    /// harmless when the thing being asked about is the first search — the new
    /// run searches, which is what was wanted anyway.
    ///
    /// It is not harmless once Syn follows a link. The transcript has the case:
    /// permission granted at 15:58:02 to read `www.bongdanet.co`, and at
    /// 15:58:04 the resumed run searched DuckDuckGo again instead. The intent
    /// lived in the stopped run's in-memory message list and died with it, so
    /// **the permission was spent on nothing** — and the user was asked a third
    /// time.
    ///
    /// Kept here, the resumed run can do the thing that was actually asked
    /// about. It stays on the run afterwards rather than being cleared: it is
    /// the record of what the question was about, beside the note saying it was
    /// asked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_call: Option<crate::models::syn::ToolCall>,
    /// The calls the same round asked for after `pending_call`, not reached
    /// because the run stopped on it. The run that carries on makes them after
    /// the one that was asked about — they were lost before, and a round that
    /// read a page and then two notes came back having read only the page.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending_rest: Vec<crate::models::syn::ToolCall>,
    // ── What the prompt carried ───────────────────────────────────
    //
    // The next five fields exist for one question: **does what Syn has
    // actually fire?** Memory, the skill index and retrieval all reach the
    // model by riding in the system prompt, and the system prompt is rebuilt
    // every turn and kept nowhere. So until these were written down, "how
    // often did a memory reach the model this month" had no answer anywhere —
    // not in the transcript, not in a log — and every decision about memory
    // and skills was being made on an impression. See `syn::stats`.
    //
    // `None` means *not measured*: a run written before these existed, or one
    // started by something other than a message being sent. `Some(0)` means
    // measured and none. The difference is the one `footing` learned the hard
    // way — a tally that reads an old run's absence as zero opens by reporting
    // that memory never reached the model in the vault's whole history.
    /// How many remembered lines the prompt actually carried.
    ///
    /// Counted off the block as it was sent, after `PromptPlan::fit` had its
    /// way with it, not off the store: a memory that was shrunk out of a tight
    /// prompt was not in front of the model, whatever the store says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_lines_sent: Option<u32>,
    /// How many remembered lines were left out for room — by the block's own
    /// budget, by `fit` shrinking it, or by `fit` dropping the section whole.
    ///
    /// The number the 26 September review sets a target on (under 10%): a
    /// memory the person told Syn and Syn was not shown is worse than one it
    /// was never told, because the person believes it was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_dropped: Option<u32>,
    /// Which optional sections `PromptPlan::fit` cut whole to stay inside the
    /// budget, by `SectionKind` name.
    ///
    /// Empty is the ordinary case and is not written, so it cannot tell an old
    /// run from one where nothing was cut; `memory_lines_sent` being present is
    /// what says this run was measured at all.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sections_dropped: Vec<String>,
    /// How long retrieval took before the model was asked, in milliseconds.
    ///
    /// `None` when retrieval is switched off, because it did not happen, not
    /// because it was instant. Kept because retrieval is the one step between
    /// pressing send and the first token that nobody can see happening.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retrieval_ms: Option<u64>,
    /// How many skills the prompt's index named.
    ///
    /// The denominator for `load_skill`: a skill that is indexed on every turn
    /// and never loaded is a skill doing nothing, and "never loaded" means
    /// little until it is known how often it was on offer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skills_indexed: Option<u32>,
    pub created_at: String,
    pub updated_at: String,
}

impl Run {
    pub fn new(
        goal: impl Into<String>,
        conversation_id: Option<String>,
        budget: Budget,
    ) -> Self {
        let now = chrono::Utc::now().to_rfc3339();
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            conversation_id,
            tempo: crate::syn::tempo::Tempo::Working,
            footing: None,
            retrieved: None,
            thread: None,
            goal: goal.into(),
            trigger: Trigger::User,
            surface: crate::syn::surface::Surface::App,
            state: RunState::Working,
            model: None,
            provider: None,
            budget,
            spent: Spent::default(),
            steps: Vec::new(),
            unclaimed: None,
            error: None,
            plan_only: false,
            read_untrusted: false,
            started_here: true,
            read_from: Vec::new(),
            changes: None,
            drafted_skills: Vec::new(),
            drafted_routines: Vec::new(),
            steered: Vec::new(),
            writes: None,
            pending_connector: None,
            declined_connector: None,
            approved_in_work: Vec::new(),
            untrusted_before: false,
            plan: Vec::new(),
            ceiling: None,
            parent_run_id: None,
            sent_out: false,
            resumed_from: None,
            skill_injected: None,
            destinations: Default::default(),
            tool_groups: Vec::new(),
            carried_on_at: None,
            pending_consent: None,
            pending_call: None,
            pending_rest: Vec::new(),
            pending_choice: None,
            memory_lines_sent: None,
            memory_dropped: None,
            sections_dropped: Vec::new(),
            retrieval_ms: None,
            skills_indexed: None,
            created_at: now.clone(),
            updated_at: now,
        }
    }

    /// Append a step, number it, and charge what it cost.
    ///
    /// Private, and the three recorders below are the way in. A caller that
    /// can set `index` is a caller that eventually skips one, and a caller
    /// that can set `kind` freely is one that records a tool call as an
    /// assistant turn and stops the budget from seeing it.
    fn push(&mut self, mut step: NewStep<'_>) {
        if matches!(step.kind, StepKind::ToolCall) {
            self.spent.tool_calls += 1;
        }
        // The whole turn, not the reply. Every iteration re-sends the prompt,
        // the tool declarations, the conversation and every page read into it —
        // so input is most of what a run costs, and it was the half nobody was
        // counting. A budget watching the reply alone never stopped anything.
        self.spent.tokens += step.tokens.unwrap_or(0);

        // A round that asked for tools and wrote nothing is shown on the first
        // step it produced — its first tool, a refusal, the question to the
        // user. Already counted in `spent` by `charge`, so not counted again.
        if step.usage.is_silent() {
            if let Some((usage, ms)) = self.unclaimed.take() {
                step.tokens = usage.charged();
                step.usage = usage;
                if step.ms == 0 {
                    step.ms = ms;
                }
            }
        }

        let now = chrono::Utc::now().to_rfc3339();
        self.steps.push(Step {
            index: self.steps.len() as u32,
            kind: step.kind,
            iteration: step.iteration,
            tool: step.tool.map(str::to_string),
            args: step.args,
            ok: step.ok,
            reversal: step.reversal,
            preview: step.preview.chars().take(MAX_STEP_PREVIEW).collect(),
            // Only when there is more than the preview holds: for the great
            // majority of steps the preview *is* the whole thing, and a second
            // copy of it would be waste in memory and on disk.
            full: (step.preview.chars().count() > MAX_STEP_PREVIEW)
                .then(|| step.preview.to_string()),
            tokens: step.tokens,
            usage: step.usage,
            ms: step.ms,
            at: now.clone(),
        });
        self.updated_at = now;
    }

    /// The model said something — the answer, or the words before a tool call.
    pub fn record_assistant(
        &mut self,
        iteration: u8,
        text: &str,
        usage: crate::syn::provider::Usage,
        ms: u64,
    ) {
        self.push(NewStep {
            kind: StepKind::Assistant,
            iteration,
            preview: text,
            tokens: usage.charged(),
            usage,
            ms,
            ..NewStep::blank()
        });
    }

    /// What a round that asked for tools and wrote no words cost.
    ///
    /// # Why this exists
    ///
    /// Usage used to be recorded with the model's words, and a round that only
    /// reaches for a tool has none — so it was never recorded at all. Most
    /// rounds are that kind. The first Gemini conversation in the vault shows
    /// it: four rounds of browsing, each re-sending fifteen to nineteen
    /// thousand tokens, and the run said `tokens: 0`. The figure under an
    /// answer was the last round alone, and the token ceiling could not see
    /// the rounds most likely to run away.
    ///
    /// Counted into `spent` now, so a ceiling half-way through the round sees
    /// it, and shown on the next step the round produces, so the transcript
    /// says what each round cost.
    pub fn charge(&mut self, usage: crate::syn::provider::Usage, ms: u64) {
        if usage.is_silent() {
            return;
        }
        self.spent.tokens += usage.charged().unwrap_or(0);
        self.unclaimed = Some((usage, ms));
    }

    /// Everything this run actually read, whole.
    ///
    /// The haystack for `answer::invented`: an address in an answer has to have
    /// appeared in one of these. Tool calls only — an assistant step is the
    /// model's own words, and checking its addresses against its own earlier
    /// words would let a fabrication vouch for itself.
    ///
    /// `full` where the preview was not the whole of it, because an address on
    /// line four hundred of a page is exactly the sort that gets invented and
    /// exactly the sort a four-thousand-character preview loses.
    pub fn everything_read(&self) -> Vec<String> {
        self.steps
            .iter()
            .filter(|s| matches!(s.kind, StepKind::ToolCall))
            .map(|s| s.full.clone().unwrap_or_else(|| s.preview.clone()))
            .collect()
    }

    /// How many times this run has successfully called one tool.
    ///
    /// Failures do not count: a run that asked for a skill body and got an
    /// error has not spent its allowance on anything it could read.
    pub fn successful_calls_of(&self, tool: &str) -> usize {
        self.steps
            .iter()
            .filter(|s| s.tool.as_deref() == Some(tool) && s.ok == Some(true))
            .count()
    }

    /// One tool was called and came back.
    #[allow(clippy::too_many_arguments)]
    pub fn record_tool(
        &mut self,
        iteration: u8,
        tool: &str,
        args: Value,
        ok: bool,
        reversal: crate::syn::registry::Reversal,
        preview: &str,
        ms: u64,
    ) {
        self.push(NewStep {
            kind: StepKind::ToolCall,
            iteration,
            tool: Some(tool),
            args: Some(args),
            ok: Some(ok),
            reversal: Some(reversal),
            preview,
            tokens: None,
            usage: Default::default(),
            ms,
        });
    }

    /// Record something the engine wants a person to know.
    pub fn note(&mut self, iteration: u8, text: impl AsRef<str>) {
        self.push(NewStep {
            kind: StepKind::Note,
            iteration,
            preview: text.as_ref(),
            ..NewStep::blank()
        });
    }

    /// Move to a final state, unless one was already reached.
    ///
    /// Idempotent on purpose: the engine has several ways out and each of them
    /// wants to say how it ended, but the first one to say it is the true one —
    /// a run cancelled by the user and then hitting its wall clock on the way
    /// out was cancelled.
    pub fn finish(&mut self, state: RunState) {
        if self.state.is_final() {
            return;
        }
        self.state = state;
        self.updated_at = chrono::Utc::now().to_rfc3339();
    }

    pub fn fail(&mut self, message: impl Into<String>) {
        if self.state.is_final() {
            return;
        }
        self.error = Some(message.into());
        self.finish(RunState::Failed);
    }

    pub fn summary(&self) -> RunSummary {
        RunSummary {
            id: self.id.clone(),
            conversation_id: self.conversation_id.clone(),
            goal: self.goal.chars().take(200).collect(),
            trigger: self.trigger,
            surface: self.surface,
            state: self.state,
            model: self.model.clone(),
            step_count: self.steps.len(),
            tool_calls: self.spent.tool_calls,
            created_at: self.created_at.clone(),
            updated_at: self.updated_at.clone(),
            parent_run_id: self.parent_run_id.clone(),
            waiting: is_waiting(self),
        }
    }
}

/// A stopped run's rounds, as the history a run carrying on from it needs.
///
/// Each round becomes what it was on the wire: the assistant turn that asked
/// for tools, then one result per call, with the whole result where the
/// transcript kept one (`load_result`) and the preview where it did not. Words
/// the model said on the way are kept with the turn they were said in. Notes
/// are the engine talking to itself and are left out.
///
/// Calls get fresh ids. The originals were never kept, and what matters is
/// that each result answers the call beside it — which providers check, and
/// which fresh ids satisfy.
pub fn replay(vault_path: &str, stopped: &Run) -> Vec<crate::syn::provider::ChatMessage> {
    replay_at(vault_path, stopped, chrono::Utc::now())
}

/// How old a stopped run's reads may be before they are replayed with their
/// age on them.
const STALE_AFTER_MINUTES: i64 = 10;

/// What a replayed result is prefixed with when it was read long enough ago
/// to have changed: on 2026-10-15 a run carried on three weeks late replayed
/// a daily note read empty on 2026-09-24 and told the person it was empty.
/// It had been written that same afternoon.
fn stale_line(read_at: &str, now: chrono::DateTime<chrono::Utc>) -> Option<String> {
    let at = chrono::DateTime::parse_from_rfc3339(read_at).ok()?.with_timezone(&chrono::Utc);
    let age = now - at;
    if age < chrono::Duration::minutes(STALE_AFTER_MINUTES) {
        return None;
    }
    let ago = if age.num_days() >= 1 {
        format!("{} days", age.num_days())
    } else if age.num_hours() >= 1 {
        format!("{} hours", age.num_hours())
    } else {
        format!("{} minutes", age.num_minutes())
    };
    Some(format!(
        "[Read at {} UTC, {ago} ago. It may have changed since: call the tool again before saying anything about what it holds now.]\n",
        at.format("%Y-%m-%d %H:%M")
    ))
}

pub fn replay_at(vault_path: &str, stopped: &Run, now: chrono::DateTime<chrono::Utc>) -> Vec<crate::syn::provider::ChatMessage> {
    use crate::syn::provider::ChatMessage;
    let mut out = Vec::new();
    let mut rounds: std::collections::BTreeMap<u8, Vec<&Step>> = std::collections::BTreeMap::new();
    for step in &stopped.steps {
        if matches!(step.kind, StepKind::Assistant | StepKind::ToolCall) {
            rounds.entry(step.iteration).or_default().push(step);
        }
    }
    for steps in rounds.values() {
        let said: Vec<&str> = steps
            .iter()
            .filter(|s| s.kind == StepKind::Assistant)
            .map(|s| s.preview.as_str())
            .collect();
        let calls: Vec<&&Step> = steps.iter().filter(|s| s.kind == StepKind::ToolCall).collect();
        if calls.is_empty() {
            // A round that only spoke was an answer, and a run that answered
            // did not stop to ask. Nothing to carry.
            continue;
        }
        let id = |step: &Step| format!("replay-{}-{}", stopped.id.chars().take(8).collect::<String>(), step.index);
        out.push(ChatMessage {
            role: "assistant".to_string(),
            content: said.join("\n"),
            tool_calls: Some(
                calls
                    .iter()
                    .map(|s| crate::models::syn::ToolCall {
                        id: Some(id(s)),
                        function: crate::models::syn::ToolCallFunction {
                            name: s.tool.clone().unwrap_or_default(),
                            arguments: s.args.clone().unwrap_or(Value::Null),
                        },
                        thought_signature: None,
                    })
                    .collect(),
            ),
            tool_call_id: None,
            images: None,
        });
        for step in calls {
            let whole = load_result(vault_path, &stopped.id, step.index).ok().flatten();
            out.push(ChatMessage {
                role: "tool".to_string(),
                content: format!("{}{}", stale_line(&step.at, now).unwrap_or_default(), whole.unwrap_or_else(|| step.preview.clone())),
                tool_calls: None,
                tool_call_id: Some(id(step)),
                images: None,
            });
        }
    }
    out
}

/// The runs a carry-on stands on, oldest first: the one it carries on from,
/// the one *that* carried on from, and so on back.
///
/// A piece of work that asks twice — read three notes, ask to browse, browse,
/// ask to use a server — is three runs, and the third has to start with what
/// the first did as well as the second. Replaying only the last one lost the
/// three notes. Bounded, because the chain is read from files anyone's sync can
/// write, and a loop in it is one edit away.
pub fn chain(vault_path: &str, stopped: Run) -> Vec<Run> {
    const DEEPEST: usize = 8;
    let mut out = vec![stopped];
    while out.len() < DEEPEST {
        let Some(earlier) = out
            .last()
            .and_then(|r| r.resumed_from.clone())
            .filter(|id| !out.iter().any(|r| &r.id == id))
            .and_then(|id| get_run(vault_path, &id).ok())
        else {
            break;
        };
        out.push(earlier);
    }
    out.reverse();
    out
}

/// Runs whose question is being answered right now, in this process.
///
/// The file says it for every device; this says it before the file has been
/// written, for two presses a few milliseconds apart.
static CLAIMED: std::sync::LazyLock<std::sync::Mutex<std::collections::HashSet<String>>> =
    std::sync::LazyLock::new(Default::default);

/// Take the answer to a stopped run's question, once.
///
/// Refused when it has already been answered — here or on another device, as
/// far as sync has carried that — so the call it was about to make runs once.
pub fn claim_resume(vault_path: &str, id: &str) -> AppResult<Run> {
    let mut claimed = CLAIMED.lock().unwrap_or_else(|e| e.into_inner());
    if claimed.contains(id) {
        return Err(AppError::General(ALREADY_ANSWERED.into()));
    }
    let mut run = get_run(vault_path, id)?;
    if run.carried_on_at.is_some() {
        return Err(AppError::General(ALREADY_ANSWERED.into()));
    }
    run.carried_on_at = Some(chrono::Utc::now().to_rfc3339());
    save_run(vault_path, &run)?;
    claimed.insert(id.to_string());
    Ok(run)
}

/// Give a claimed question back, when carrying on failed before doing anything.
pub fn release_resume(vault_path: &str, id: &str) {
    CLAIMED.lock().unwrap_or_else(|e| e.into_inner()).remove(id);
    if let Ok(mut run) = get_run(vault_path, id) {
        run.carried_on_at = None;
        save_run_best_effort(vault_path, &run);
    }
}

/// Said when a question is answered a second time.
pub const ALREADY_ANSWERED: &str =
    "This question has already been answered, and the work it was waiting on has carried on.";

/// The newest run in a conversation, not counting helpers.
/// Whether a turn of `conversation_id` before `run_id` read something
/// untrusted, or itself followed one that did.
pub fn untrusted_before(vault_path: &str, conversation_id: &str, run_id: &str) -> bool {
    previous_in(vault_path, conversation_id, run_id).is_some_and(|r| r.read_untrusted || r.untrusted_before)
}

/// The turn of `conversation_id` before `run_id`: what a message answering it
/// was answering.
pub fn previous_in(vault_path: &str, conversation_id: &str, run_id: &str) -> Option<Run> {
    load_all(vault_path)
        .ok()?
        .into_iter()
        .filter(|r| r.parent_run_id.is_none() && r.id != run_id && r.conversation_id.as_deref() == Some(conversation_id))
        .max_by(|a, b| a.created_at.cmp(&b.created_at))
}

pub fn latest_for(vault_path: &str, conversation_id: &str) -> Option<Run> {
    load_all(vault_path)
        .ok()?
        .into_iter()
        .filter(|r| r.parent_run_id.is_none() && r.conversation_id.as_deref() == Some(conversation_id))
        .max_by(|a, b| a.created_at.cmp(&b.created_at))
}

/// The work in a conversation that stopped short and can be carried on: its
/// newest run, when that ran out of rounds, calls, tokens or time, or was cut
/// off by the app closing — and nothing has carried it on yet. Carried on as
/// a question's answer is (`resume_run`): the run replays what it had done and
/// goes on with a fresh allowance. Long work is done this way, a stretch at a
/// time, the person choosing each stretch. See `run::replay`.
pub fn continuable(vault_path: &str, conversation_id: &str) -> Option<Value> {
    let latest = latest_for(vault_path, conversation_id)?;
    if latest.carried_on_at.is_some() {
        return None;
    }
    let why = match latest.state {
        RunState::BudgetExhausted => "ceiling",
        _ if cut_off(&latest) => "interrupted",
        _ => return None,
    };
    Some(serde_json::json!({ "run_id": latest.id, "why": why, "ceiling": latest.ceiling, "steps": latest.spent.tool_calls }))
}

/// Working, and alive in no process here: cut off when this app closed — if
/// this device ran it. Another device's run reads as working while that device
/// is still at it, and carrying it on here would do it twice.
fn cut_off(run: &Run) -> bool {
    run.state == RunState::Interrupted
        || (run.state == RunState::Working && run.started_here && !crate::syn::engine::is_live(&run.id))
}

/// The run a turn begun at `since` left unfinished, to be carried on when the
/// same words are answered again.
///
/// A Telegram message stays in the inbox until it has been answered, so a
/// turn the app closed under is answered again when it opens. Answered as a
/// new turn, it was done twice: on 2026-10-11 "9h sáng nhắc tao đưa vợ đi hàn
/// răng" was cut off by a restart just after `create_node`, asked again, and
/// left two tasks, each reminding on its own until it was ticked off. Carried
/// on, the run replays the task it already made. A turn that failed after it
/// had started is the same story with the app still open.
///
/// The first run since `since`: turns of one chat begin one after another,
/// so a later run belongs to a later turn.
pub fn unfinished_since(vault_path: &str, conversation_id: &str, since: &str) -> Option<String> {
    let since = chrono::DateTime::parse_from_rfc3339(since).ok()?;
    let at = |run: &Run| chrono::DateTime::parse_from_rfc3339(&run.created_at).ok();
    load_all(vault_path)
        .ok()?
        .into_iter()
        .filter(|r| r.parent_run_id.is_none() && r.conversation_id.as_deref() == Some(conversation_id))
        .filter(|r| at(r).is_some_and(|at| at >= since))
        .min_by_key(|r| at(r))
        .filter(|r| r.carried_on_at.is_none() && (cut_off(r) || r.state == RunState::Failed))
        .map(|r| r.id)
}

/// Every question still waiting for an answer, newest per conversation, in
/// the shape the events that asked them had. See `commands::syn::syn_waiting`.
///
/// The events are the only way a question used to reach a screen, and an event
/// is gone once it has been sent: a question asked while the app was closing,
/// by a routine at 7:00 with nobody at the screen, or before a second question
/// replaced it in the one slot the screen kept, had nowhere left to be
/// answered. The run on disk still says what it is waiting for; this reads it.
pub fn waiting_questions(vault_path: &str) -> Vec<Value> {
    let Ok(runs) = load_all(vault_path) else {
        return Vec::new();
    };
    // Per conversation, its newest run — waiting or not. A question the
    // conversation has gone on past is not asked again: a "which one" left on
    // Telegram on 2026-09-24 came back as a card three weeks and thirty-odd
    // messages later, was answered, and the run it woke said what it had read
    // then as though it were true now.
    let mut newest: std::collections::BTreeMap<String, Run> = std::collections::BTreeMap::new();
    for run in runs.into_iter().filter(|r| r.parent_run_id.is_none()) {
        let Some(conversation) = run.conversation_id.clone() else {
            continue;
        };
        match newest.get(&conversation) {
            Some(kept) if kept.created_at >= run.created_at => {}
            _ => {
                newest.insert(conversation, run);
            }
        }
    }
    newest
        .into_values()
        .filter(is_waiting)
        .map(|run| match (&run.pending_consent, &run.pending_choice) {
            _ if run.pending_connector.is_some() && run.state == RunState::AwaitingApproval => serde_json::json!({
                "run_id": run.id, "conversation_id": run.conversation_id, "connector": run.pending_connector,
            }),
            _ if run.writes.as_ref().is_some_and(|p| p.awaiting()) && run.state == RunState::AwaitingApproval => serde_json::json!({
                "run_id": run.id, "conversation_id": run.conversation_id, "plan": run.writes,
            }),
            (Some(ask), _) => serde_json::json!({
                "run_id": run.id, "conversation_id": run.conversation_id, "ask": ask,
            }),
            (None, choice) => serde_json::json!({
                "run_id": run.id, "conversation_id": run.conversation_id, "choice": choice,
            }),
        })
        .collect()
}

/// Whether the conversation `run` is in has a newer run: its question, if it
/// asked one, is no longer the one in front of the person.
pub fn superseded(vault_path: &str, run: &Run) -> bool {
    let Some(conversation) = run.conversation_id.as_deref() else { return false };
    load_all(vault_path).is_ok_and(|runs| {
        runs.iter().any(|r| {
            r.parent_run_id.is_none() && r.id != run.id && r.conversation_id.as_deref() == Some(conversation) && r.created_at > run.created_at
        })
    })
}

/// Whether a run is still waiting for somebody to answer it.
pub fn is_waiting(run: &Run) -> bool {
    run.carried_on_at.is_none()
        && (run.pending_consent.is_some()
            || run.pending_choice.is_some()
            || (run.state == RunState::AwaitingApproval
                && (run.pending_connector.is_some() || run.writes.as_ref().is_some_and(|p| p.awaiting()))))
}

/// A run as a list needs it: everything except the transcript.
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct RunSummary {
    pub id: String,
    /// The run that handed this one its work, for a sub-run. See `Run`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_run_id: Option<String>,
    pub conversation_id: Option<String>,
    pub goal: String,
    pub trigger: Trigger,
    /// So a list of runs can be counted by where they came from — the number
    /// that says whether a surface is used at all.
    #[serde(default)]
    pub surface: crate::syn::surface::Surface,
    pub state: RunState,
    pub model: Option<String>,
    pub step_count: usize,
    pub tool_calls: u32,
    pub created_at: String,
    pub updated_at: String,
    /// Whether it is still waiting on the person: a question not answered, in
    /// a conversation that has not gone on past it. Its `state` alone does not
    /// say — answering clears the question and leaves the state as it was, and
    /// "Syn's work" listed seventy-five runs as waiting that nobody could
    /// answer (2026-10-15). See `is_waiting`, `superseded`.
    #[serde(default)]
    pub waiting: bool,
}

// ═══════════════════════════════════════════════════════════════
//  ON DISK
// ═══════════════════════════════════════════════════════════════

fn runs_dir(vault_path: &str) -> AppResult<PathBuf> {
    let dir = Path::new(vault_path).join("Syn").join("runs");
    std::fs::create_dir_all(&dir)
        .map_err(|e| AppError::General(format!("Failed to create Syn/runs directory: {e}")))?;
    Ok(dir)
}

fn run_path(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("{id}.json"))
}

/// What in a run decides what it may do next, kept on this device too.
///
/// # Why
///
/// A run file is in `Syn/runs/`, which syncs. Two things in it are
/// permissions: the sends the person approved in a plan (a call whose hash is
/// approved goes without a card), and whether the run read a stranger's words.
/// Another device — or anything that can write into the vault — could mark a
/// send of its own approved, or the run clean, and the next answer to any card
/// on that run would carry it out. So they are kept again in `.synabit/runs/`,
/// which does not sync, and when a run is read the synced file is believed
/// only as far as this copy agrees: an approval this device did not record is
/// not one, and a taint either copy records stands. A run with no copy here
/// was not started here; nothing in it was approved here, and it is read as
/// having read something.
#[derive(serde::Serialize, serde::Deserialize, Default)]
struct Guarded {
    #[serde(default)]
    approved: Vec<String>,
    #[serde(default)]
    read_untrusted: bool,
    #[serde(default)]
    read_from: Vec<String>,
}

fn guarded_path(vault_path: &str, id: &str) -> PathBuf {
    Path::new(vault_path).join(".synabit").join("runs").join(format!("{id}.json"))
}

fn save_guarded(vault_path: &str, run: &Run) -> AppResult<()> {
    let path = guarded_path(vault_path, &run.id);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| AppError::General(format!("Failed to create .synabit/runs: {e}")))?;
    }
    let g = Guarded {
        approved: run.writes.as_ref().map(|p| p.approved()).unwrap_or_default(),
        read_untrusted: run.read_untrusted,
        read_from: run.read_from.clone(),
    };
    crate::path_utils::write_atomic(&path, serde_json::to_string(&g)?.as_bytes())
        .map_err(|e| AppError::General(format!("Failed to write a run's guarded state: {e}")))
}

/// A run as read from the synced file, believed only as far as this device's
/// own copy agrees. See `Guarded`.
fn guard(vault_path: &str, mut run: Run) -> Run {
    let here: Option<Guarded> = std::fs::read_to_string(guarded_path(vault_path, &run.id))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok());
    run.started_here = here.is_some();
    let here = here.unwrap_or(Guarded { read_untrusted: true, ..Default::default() });
    if let Some(plan) = run.writes.as_mut() {
        for r in plan.requests.iter_mut() {
            if r.state == crate::syn::writes::State::Approved && !here.approved.contains(&r.hash) {
                r.state = crate::syn::writes::State::Declined;
            }
        }
    }
    run.read_untrusted |= here.read_untrusted;
    for k in here.read_from {
        if !run.read_from.contains(&k) {
            run.read_from.push(k);
        }
    }
    run
}

/// Persist a run as it currently stands.
///
/// Called after every step, so it has to stay cheap: one serialisation and one
/// rename of a file measured in kilobytes.
pub fn save_run(vault_path: &str, run: &Run) -> AppResult<()> {
    save_guarded(vault_path, run)?;
    let dir = runs_dir(vault_path)?;
    // Keeps the `metadata` the sync layer stamped and sets `updated_at`, so a
    // save does not undo the stamp and cause a second write; see `vault_json`.
    crate::syn::vault_json::write(&run_path(&dir, &run.id), run)?;
    save_results(&dir, run)
}

/// The directory for what would not fit in a run file.
///
/// A directory rather than a `{id}.results.json` beside the run, because
/// `list_runs` walks this directory looking for `.json` files and would try to
/// parse each one as a run. A directory has no extension and is skipped.
fn results_dir(dir: &Path) -> AppResult<PathBuf> {
    let path = dir.join("results");
    std::fs::create_dir_all(&path)
        .map_err(|e| AppError::General(format!("Failed to create Syn/runs/results: {e}")))?;
    Ok(path)
}

/// What a run read, keyed by step.
///
/// # Why this is a struct wrapping the map rather than the map
///
/// Because every JSON file in the vault is a node as far as the scanner is
/// concerned, and it writes `"metadata": {"node_id": …}` into each one. A `Run`
/// survives that because serde drops fields a struct does not declare — a bare
/// map does not, and `"metadata"` is not a step number, so the whole file
/// became unreadable and "show the whole result" failed on every run the
/// scanner had been past.
///
/// Found by opening a real file, which is the reason for keeping them.
#[derive(serde::Serialize, serde::Deserialize, Default)]
struct Results {
    #[serde(default)]
    steps: std::collections::BTreeMap<u32, String>,
}

/// Write the full results, if this run has any that outgrew their preview.
fn save_results(dir: &Path, run: &Run) -> AppResult<()> {
    let steps: std::collections::BTreeMap<u32, String> = run
        .steps
        .iter()
        .filter_map(|s| s.full.clone().map(|f| (s.index, f)))
        .collect();

    if steps.is_empty() {
        return Ok(());
    }
    let path = results_dir(dir)?.join(format!("{}.json", run.id));
    crate::syn::vault_json::write(&path, &Results { steps })
}

/// What a step actually returned, for a run already on disk.
///
/// `None` when the step's preview was the whole of it, which is the ordinary
/// case — the caller shows the preview it already has.
pub fn load_result(vault_path: &str, run_id: &str, step: u32) -> AppResult<Option<String>> {
    let path = results_dir(&runs_dir(vault_path)?)?.join(format!("{run_id}.json"));
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return Ok(None);
    };
    let whole: Results = serde_json::from_str(&raw)?;
    Ok(whole.steps.get(&step).cloned())
}

/// The same, but a failure is logged rather than propagated.
///
/// Used from inside the driving loop, where the run's own progress must not be
/// abandoned because a disk write failed. Losing the transcript is bad; losing
/// the answer the user is waiting for because the transcript could not be
/// written is worse.
pub fn save_run_best_effort(vault_path: &str, run: &Run) {
    if let Err(e) = save_run(vault_path, run) {
        log::warn!("[Syn] Could not write transcript for run {}: {}", run.id, e);
    }
}

pub fn get_run(vault_path: &str, id: &str) -> AppResult<Run> {
    let dir = runs_dir(vault_path)?;
    let path = run_path(&dir, id);
    if !path.exists() {
        return Err(AppError::General(format!("Run not found: {id}")));
    }
    let content = std::fs::read_to_string(&path)?;
    Ok(guard(vault_path, serde_json::from_str(&content)?))
}

/// How often each tool has actually been called, and when it last was.
///
/// # Why this is counted rather than assumed
///
/// The tools screen listed twenty-nine tools and said nothing about which of
/// them Syn had ever reached for. Counted over this vault's own runs the
/// picture is not close to even: on the day this was written ten had ever been
/// called and nineteen never had, and those nineteen were 56% of the payload
/// sent on every single turn.
///
/// Read-only, unlike `list_runs`, which puts abandoned runs right as it goes.
/// This is a tally for a panel; it should not write to the vault to draw a
/// number.
///
/// A file that will not parse is skipped in silence. `list_runs` already
/// complains about the same file for the same reason, and two warnings per
/// broken run is one too many.
pub fn tool_usage(vault_path: &str) -> std::collections::HashMap<String, (u32, String)> {
    let mut tally: std::collections::HashMap<String, (u32, String)> =
        std::collections::HashMap::new();

    let Ok(dir) = runs_dir(vault_path) else {
        return tally;
    };
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return tally;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let Ok(content) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Ok(run) = serde_json::from_str::<Run>(&content) else {
            continue;
        };

        for step in &run.steps {
            let Some(tool) = step.tool.as_deref() else {
                continue;
            };
            let seen = tally.entry(tool.to_string()).or_insert((0, String::new()));
            seen.0 += 1;
            // Whichever is later, because runs arrive in whatever order the
            // directory hands them over.
            if step.at > seen.1 {
                seen.1 = step.at.clone();
            }
        }
    }

    tally
}

/// Every run on disk, newest first.
///
/// Also the place a run left `Working` by a process that is no longer running
/// is put right — see `RunState::Interrupted`. `live` answers whether this
/// process is currently driving a given id; anything else claiming to be
/// working is claiming it about a process that ended.
pub fn list_runs(vault_path: &str, live: impl Fn(&str) -> bool) -> AppResult<Vec<RunSummary>> {
    let dir = runs_dir(vault_path)?;
    let mut summaries = Vec::new();

    for entry in std::fs::read_dir(&dir)?.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let content = match std::fs::read_to_string(&path) {
            Ok(c) => c,
            Err(e) => {
                log::warn!("[Syn] Skipping unreadable run file {:?}: {}", path.file_name(), e);
                continue;
            }
        };
        let mut run: Run = match serde_json::from_str(&content) {
            Ok(r) => r,
            Err(e) => {
                log::warn!("[Syn] Skipping corrupt run file {:?}: {}", path.file_name(), e);
                continue;
            }
        };

        if run.state == RunState::Working && !live(&run.id) {
            // Through `guard` before it is saved: `save_run` writes this
            // device's own copy of what was approved from the run it is given,
            // and the synced file unguarded would hand it whatever approvals
            // another device wrote there.
            run = guard(vault_path, run);
            run.state = RunState::Interrupted;
            if let Err(e) = save_run(vault_path, &run) {
                log::warn!("[Syn] Could not mark run {} interrupted: {}", run.id, e);
            }
        }

        summaries.push(run.summary());
    }

    summaries.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    // Only a conversation's newest run can still be waiting: newest first, so
    // the first of each conversation seen is it.
    let mut seen = std::collections::HashSet::new();
    for s in summaries.iter_mut().filter(|s| s.parent_run_id.is_none()) {
        let newest = s.conversation_id.as_ref().is_none_or(|c| seen.insert(c.clone()));
        s.waiting &= newest;
    }
    Ok(summaries)
}

/// Every run on disk, whole.
///
/// `list_runs` returns summaries and repairs stale `Working` states on the way
/// past; this one only reads. A caller asking which skills have actually been
/// opened has no business changing anything while it looks.
pub fn load_all(vault_path: &str) -> AppResult<Vec<Run>> {
    let dir = runs_dir(vault_path)?;
    let mut runs = Vec::new();
    for entry in std::fs::read_dir(&dir)?.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let Ok(content) = std::fs::read_to_string(&path) else {
            continue;
        };
        match serde_json::from_str::<Run>(&content) {
            Ok(run) => runs.push(guard(vault_path, run)),
            Err(e) => log::warn!("[Syn] Skipping corrupt run file {:?}: {}", path.file_name(), e),
        }
    }
    runs.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    Ok(runs)
}

/// Remove the oldest runs past `KEEP_RUNS`.
///
/// Called when a run is created rather than when one is saved: pruning reads
/// the whole directory, and doing that once per step would cost more than
/// everything else the loop does.
pub fn prune_runs(vault_path: &str) {
    let Ok(dir) = runs_dir(vault_path) else {
        return;
    };
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return;
    };

    let mut files: Vec<(std::time::SystemTime, PathBuf)> = entries
        .flatten()
        .filter(|e| e.path().extension().and_then(|x| x.to_str()) == Some("json"))
        .filter_map(|e| {
            let modified = e.metadata().ok()?.modified().ok()?;
            Some((modified, e.path()))
        })
        .collect();

    if files.len() <= KEEP_RUNS {
        return;
    }

    // Oldest first, so the tail past the cap is what goes.
    files.sort_by_key(|(modified, _)| *modified);
    for (_, path) in files.iter().take(files.len() - KEEP_RUNS) {
        // A question nobody has answered yet is not history. Answering it
        // replays this run, and a run pruned from under it replays nothing.
        let waiting = std::fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str::<Run>(&text).ok())
            .is_some_and(|run| is_waiting(&run));
        if waiting {
            continue;
        }
        // The results go with the run. They are much the larger of the two, so
        // a pruner that forgot them would keep the whole history of everything
        // Syn ever read while claiming to keep two hundred transcripts.
        if let Some(id) = path.file_stem().and_then(|s| s.to_str()) {
            forget_results(&dir, id);
            // And this device's guarded copy, which would otherwise outlive
            // every run it was kept for.
            let _ = std::fs::remove_file(guarded_path(vault_path, id));
        }
        if let Err(e) = std::fs::remove_file(path) {
            log::warn!("[Syn] Could not prune old run {:?}: {}", path.file_name(), e);
        }
    }
}

/// Remove what a run read, the run itself being gone.
fn forget_results(dir: &Path, id: &str) {
    let path = dir.join("results").join(format!("{id}.json"));
    if path.exists() {
        if let Err(e) = std::fs::remove_file(&path) {
            log::warn!("[Syn] Could not remove results for run {id}: {e}");
        }
    }
}

/// Remove every run a conversation made, with what each one read.
///
/// Deleting a conversation used to remove its file and nothing else. Its runs
/// — the question as typed, every tool call, every note and page read in full
/// under `results/` — stayed in `Syn/runs`, kept syncing to every device, and
/// went only when two hundred newer runs pushed them out. "Delete" has to mean
/// the words are gone, so the runs go with it, and the helpers those runs
/// started (which carry no conversation of their own, only a parent) go too.
///
/// Returns how many runs were removed.
pub fn delete_runs_of(vault_path: &str, conversation_id: &str) -> AppResult<usize> {
    let doomed = runs_of(vault_path, conversation_id)?;
    for id in &doomed {
        delete_run(vault_path, id)?;
    }
    Ok(doomed.len())
}

/// The files a run is kept in, relative to `Syn/runs`: the run, and what it
/// read, which is kept apart when it is long. Either may be missing.
pub fn files_of(id: &str) -> [String; 2] {
    [format!("{id}.json"), format!("results/{id}.json")]
}

/// Every run a conversation made, and the helpers those runs started.
///
/// The helpers carry no conversation of their own, only a parent, so they are
/// found by following parents down from the conversation's own runs.
pub fn runs_of(vault_path: &str, conversation_id: &str) -> AppResult<Vec<String>> {
    let runs = load_all(vault_path)?;
    let mut doomed: std::collections::HashSet<String> = runs
        .iter()
        .filter(|r| r.conversation_id.as_deref() == Some(conversation_id))
        .map(|r| r.id.clone())
        .collect();
    // Helpers of helpers are not made today, but a chain is cheap to follow.
    loop {
        let more: Vec<String> = runs
            .iter()
            .filter(|r| !doomed.contains(&r.id))
            .filter(|r| r.parent_run_id.as_ref().is_some_and(|p| doomed.contains(p)))
            .map(|r| r.id.clone())
            .collect();
        if more.is_empty() {
            break;
        }
        doomed.extend(more);
    }
    Ok(doomed.into_iter().collect())
}

pub fn delete_run(vault_path: &str, id: &str) -> AppResult<()> {
    let dir = runs_dir(vault_path)?;
    forget_results(&dir, id);
    let path = run_path(&dir, id);
    if path.exists() {
        std::fs::remove_file(&path)?;
    }
    Ok(())
}

// ═══════════════════════════════════════════════════════════════
//  TESTS
// ═══════════════════════════════════════════════════════════════

#[cfg(test)]
fn tests_budget() -> Budget {
    Budget { iterations: Some(12), tool_calls: Some(4), tokens: None, wall_ms: Some(1000) }
}

#[cfg(test)]
mod carrying_on {
    use super::*;

    /// Work that ran out of rounds, or was cut off, can be carried on — once,
    /// and only the newest in the conversation.
    #[test]
    fn work_that_stopped_short_can_be_carried_on_once() {
        let dir = tempfile::tempdir().expect("temp");
        let vault = dir.path().to_str().expect("utf8");
        let mut run = Run::new("làm dài", Some("c1".into()), Budget::from_settings(&crate::models::syn::SynSettings::default()));
        run.finish(RunState::BudgetExhausted);
        run.ceiling = Some("iterations".into());
        save_run(vault, &run).expect("saved");
        let found = continuable(vault, "c1").expect("carryable");
        assert_eq!(found["why"], "ceiling");
        assert_eq!(found["run_id"], serde_json::json!(run.id));

        claim_resume(vault, &run.id).expect("carried on");
        assert!(continuable(vault, "c1").is_none(), "once");

        let mut cut = Run::new("làm dở", Some("c2".into()), Budget::from_settings(&crate::models::syn::SynSettings::default()));
        save_run(vault, &cut).expect("saved working, then the app closed");
        assert_eq!(continuable(vault, "c2").expect("carryable")["why"], "interrupted");
        cut.finish(RunState::Done);
        save_run(vault, &cut).expect("saved");
        assert!(continuable(vault, "c2").is_none(), "an answered run has nothing to carry on");
    }

    /// A Telegram message answered again after a restart carries on the run it
    /// began, not one from before it, and not one that is already carried on
    /// or finished.
    #[test]
    fn words_answered_again_carry_on_the_run_they_began() {
        let dir = tempfile::tempdir().expect("temp");
        let vault = dir.path().to_str().expect("utf8");
        let budget = || Budget::from_settings(&crate::models::syn::SynSettings::default());
        let at = |run: &mut Run, when: &str| run.created_at = when.to_string();

        let mut before = Run::new("hôm qua", Some("tg".into()), budget());
        at(&mut before, "2026-10-10T17:20:00+00:00");
        before.state = RunState::Interrupted;
        save_run(vault, &before).expect("saved");
        let begun = "2026-10-10T17:27:29+00:00";
        assert_eq!(unfinished_since(vault, "tg", begun), None, "a run from before the turn is not its run");

        let mut cut = Run::new("9h sáng nhắc tao đưa vợ đi hàn răng", Some("tg".into()), budget());
        at(&mut cut, "2026-10-10T17:27:30+00:00");
        cut.record_tool(1, "create_node", serde_json::json!({}), true, crate::syn::registry::Reversal::Nothing, "{}", 1);
        save_run(vault, &cut).expect("saved working, then the app closed");
        let mut later = Run::new("sau", Some("tg".into()), budget());
        at(&mut later, "2026-10-10T17:28:00+00:00");
        later.state = RunState::Interrupted;
        save_run(vault, &later).expect("saved");
        assert_eq!(unfinished_since(vault, "tg", begun), Some(cut.id.clone()), "the first run since it began");
        assert_eq!(unfinished_since(vault, "other", begun), None);

        claim_resume(vault, &cut.id).expect("carried on");
        assert_eq!(unfinished_since(vault, "tg", begun), None, "carried on once");

        let mut failed = Run::new("lỗi", Some("tg2".into()), budget());
        at(&mut failed, "2026-10-10T17:27:30+00:00");
        failed.fail("provider down");
        save_run(vault, &failed).expect("saved");
        assert_eq!(unfinished_since(vault, "tg2", begun), Some(failed.id.clone()), "failed after it began");

        let mut answered = Run::new("xong", Some("tg3".into()), budget());
        at(&mut answered, "2026-10-10T17:27:30+00:00");
        answered.finish(RunState::Done);
        save_run(vault, &answered).expect("saved");
        assert_eq!(unfinished_since(vault, "tg3", begun), None, "an answered turn has nothing to carry on");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deleting_a_conversation_takes_its_runs_and_their_helpers() {
        let vault = tempfile::TempDir::new().unwrap();
        let v = vault.path().to_str().unwrap();
        let mut mine = Run::new("q", Some("conv-a".into()), tests_budget());
        let long = "x".repeat(MAX_STEP_PREVIEW + 10);
        mine.record_tool(1, "read_file_text", serde_json::json!({}), true, crate::syn::registry::Reversal::Nothing, &long, 1);
        let mut helper = Run::new("look it up", None, tests_budget());
        helper.parent_run_id = Some(mine.id.clone());
        let other = Run::new("q", Some("conv-b".into()), tests_budget());
        for r in [&mine, &helper, &other] {
            save_run(v, r).unwrap();
        }
        let results = vault.path().join("Syn/runs/results").join(format!("{}.json", mine.id));
        assert!(results.exists(), "the long result should have been kept apart");

        assert_eq!(delete_runs_of(v, "conv-a").unwrap(), 2);

        let left: Vec<String> = load_all(v).unwrap().into_iter().map(|r| r.id).collect();
        assert_eq!(left, vec![other.id.clone()]);
        assert!(!results.exists(), "what the run read must go with it");
    }

    #[test]
    fn a_plan_is_read_from_what_the_model_sent() {
        let plan = plan_from(&serde_json::json!({ "steps": [
            { "text": "Tìm các bài feed tuần này", "status": "done" },
            { "text": "Đọc từng bài", "status": "doing" },
            { "text": "Viết note tổng hợp", "status": "todo" },
        ] }))
        .expect("a plan");
        assert_eq!(plan.len(), 3);
        assert_eq!(plan[1].status, PlanStatus::Doing);
    }

    #[test]
    fn a_plan_that_cannot_be_followed_says_why() {
        assert!(plan_from(&serde_json::json!({})).is_err());
        assert!(plan_from(&serde_json::json!({ "steps": [] })).is_err());
        let two_at_once = serde_json::json!({ "steps": [
            { "text": "a", "status": "doing" }, { "text": "b", "status": "doing" },
        ] });
        assert!(plan_from(&two_at_once).unwrap_err().contains("one step"));
        let odd = serde_json::json!({ "steps": [{ "text": "a", "status": "maybe" }] });
        assert!(plan_from(&odd).unwrap_err().contains("maybe"));
        let long = serde_json::json!({ "steps": (0..20).map(|i| serde_json::json!({ "text": i.to_string(), "status": "todo" })).collect::<Vec<_>>() });
        assert!(plan_from(&long).is_err());
    }

    fn budget() -> Budget {
        Budget {
            iterations: Some(12),
            tool_calls: Some(4),
            tokens: None,
            wall_ms: Some(1000),
        }
    }

    #[test]
    fn steps_are_numbered_by_the_run_and_not_by_the_caller() {
        let mut run = Run::new("do a thing", None, budget());
        for _ in 0..3 {
            run.note(0, "x");
        }
        assert_eq!(
            run.steps.iter().map(|s| s.index).collect::<Vec<_>>(),
            vec![0, 1, 2]
        );
    }

    /// Only tool calls count against the tool budget. An assistant turn is not
    /// a tool call, and counting it would make the ceiling fire early on a
    /// conversation that never used a tool at all.
    #[test]
    fn only_tool_calls_are_charged_to_the_tool_budget() {
        let mut run = Run::new("g", None, budget());
        run.record_assistant(
            0,
            "hi",
            crate::syn::provider::Usage { input: Some(7), output: Some(3), ..Default::default() },
            5,
        );
        run.note(0, "note");
        assert_eq!(run.spent.tool_calls, 0);

        run.record_tool(
            0,
            "query_nodes",
            serde_json::json!({}),
            true,
            crate::syn::registry::Reversal::Nothing,
            "{}",
            3,
        );
        assert_eq!(run.spent.tool_calls, 1);
        assert_eq!(run.spent.tokens, 10);
    }

    #[test]
    fn a_budget_says_which_ceiling_it_was() {
        let b = Budget {
            iterations: Some(3),
            tool_calls: Some(2),
            tokens: Some(100),
            wall_ms: Some(500),
        };
        assert_eq!(b.exceeded_by(&Spent::default()), None);
        assert_eq!(
            b.exceeded_by(&Spent { tool_calls: 2, ..Default::default() }),
            Some("tool_calls")
        );
        assert_eq!(
            b.exceeded_by(&Spent { iterations: 3, ..Default::default() }),
            Some("iterations")
        );
        assert_eq!(
            b.exceeded_by(&Spent { wall_ms: 900, ..Default::default() }),
            Some("wall_ms")
        );
    }

    /// A round that only called tools still cost what it cost.
    ///
    /// The first Gemini conversation: four rounds of browsing, each re-sending
    /// fifteen to nineteen thousand tokens, and the run said `tokens: 0`.
    #[test]
    fn a_round_that_wrote_nothing_is_still_counted_and_shown() {
        use crate::syn::provider::Usage;
        let mut run = Run::new("tra giá", None, budget());

        let round = Usage { input: Some(15_000), output: Some(60), output_hidden: Some(40), ..Default::default() };
        run.charge(round, 900);
        assert_eq!(run.spent.tokens, 15_060, "counted at once, so a ceiling mid-round sees it");

        run.record_tool(0, "browse", serde_json::json!({}), true, crate::syn::registry::Reversal::Nothing, "{}", 5_000);
        assert_eq!(run.spent.tokens, 15_060, "and not counted a second time");

        let step = &run.steps[0];
        assert_eq!(step.usage, round, "shown on the step the round produced");
        assert_eq!(step.tokens, Some(15_060));
        assert_eq!(step.ms, 5_000, "the tool keeps its own time");

        // The next round's first step does not inherit it.
        run.record_tool(1, "browse", serde_json::json!({}), true, crate::syn::registry::Reversal::Nothing, "{}", 10);
        assert!(run.steps[1].usage.is_silent());
    }

    /// A provider that said nothing leaves nothing waiting.
    #[test]
    fn a_silent_round_charges_nothing() {
        let mut run = Run::new("q", None, budget());
        run.charge(crate::syn::provider::Usage::default(), 100);
        run.record_tool(0, "x", serde_json::json!({}), true, crate::syn::registry::Reversal::Nothing, "{}", 1);
        assert_eq!(run.spent.tokens, 0);
        assert!(run.steps[0].usage.is_silent());
    }

    /// A round admitted at the top of the loop gets to run the tools it asked
    /// for. Checked again half-way through, after being counted, it found
    /// itself at the ceiling it had just been allowed to reach — the fifth of
    /// five rounds asked for a page, never got it, and the answer came back
    /// empty.
    #[test]
    fn a_round_already_admitted_is_not_stopped_by_the_round_count() {
        let b = Budget { iterations: Some(5), tool_calls: Some(40), tokens: None, wall_ms: Some(60_000) };
        let in_round_five = Spent { iterations: 5, tool_calls: 4, tokens: 0, wall_ms: 1_000 };

        assert_eq!(b.exceeded_by(&in_round_five), Some("iterations"), "the next round is not started");
        assert_eq!(b.exceeded_during_a_round(&in_round_five), None, "but this one finishes");

        // What a round spends still stops it half-way.
        let too_long = Spent { wall_ms: 60_000, ..in_round_five };
        assert_eq!(b.exceeded_during_a_round(&too_long), Some("wall_ms"));
        let too_many = Spent { tool_calls: 40, ..in_round_five };
        assert_eq!(b.exceeded_during_a_round(&too_many), Some("tool_calls"));
    }

    /// A `None` ceiling is no ceiling, not a ceiling of zero. Getting this
    /// backwards would stop every run before its first tool call.
    #[test]
    fn an_absent_ceiling_never_fires() {
        let b = Budget { iterations: None, tool_calls: None, tokens: None, wall_ms: None };
        let spent = Spent { iterations: 255, tool_calls: 9999, tokens: 9_999_999, wall_ms: 9_999_999 };
        assert_eq!(b.exceeded_by(&spent), None);
    }

    /// The first ending is the true one. A run the user cancelled must not be
    /// relabelled by whatever the loop notices on its way out.
    #[test]
    fn the_first_ending_wins() {
        let mut run = Run::new("g", None, budget());
        run.finish(RunState::Cancelled);
        run.finish(RunState::Done);
        run.fail("something else");
        assert_eq!(run.state, RunState::Cancelled);
        assert_eq!(run.error, None);
    }

    #[test]
    fn a_run_survives_a_round_trip_through_the_vault() {
        let dir = tempfile::tempdir().expect("temp dir");
        let vault = dir.path().to_str().expect("utf8");

        let mut run = Run::new("tổng kết tuần", Some("conv-1".into()), budget());
        run.model = Some("gpt-5.6-luna".into());
        run.record_tool(
            0,
            "query_nodes",
            serde_json::json!({ "query": "type:task" }),
            true,
            crate::syn::registry::Reversal::Nothing,
            "{\"total_matches\":3}",
            12,
        );
        save_run(vault, &run).expect("saves");

        let back = get_run(vault, &run.id).expect("loads");
        assert_eq!(back.goal, "tổng kết tuần");
        assert_eq!(back.steps.len(), 1);
        assert_eq!(back.steps[0].tool.as_deref(), Some("query_nodes"));
        assert_eq!(back.spent.tool_calls, 1);
        // The transcript is where somebody looks to find out what can be undone.
        assert_eq!(
            back.steps[0].reversal,
            Some(crate::syn::registry::Reversal::Nothing)
        );
    }

    /// A run written before the prompt was measured still reads, and reads as
    /// unmeasured — `None`, not zero. Every run on disk today is one of these,
    /// and a field that refused them would empty the runs panel.
    #[test]
    fn a_run_from_before_the_prompt_was_measured_still_reads_as_unmeasured() {
        let old = serde_json::json!({
            "id": "r-old",
            "goal": "tổng kết tuần",
            "state": "done",
            "budget": { "iterations": 12, "tool_calls": 48, "tokens": null, "wall_ms": 600000 },
            "steps": [],
            "created_at": "2026-09-01T08:00:00Z",
            "updated_at": "2026-09-01T08:00:10Z",
        });
        let run: Run = serde_json::from_value(old).expect("an old run still parses");
        assert_eq!(run.memory_lines_sent, None);
        assert_eq!(run.memory_dropped, None);
        assert!(run.sections_dropped.is_empty());
        assert_eq!(run.retrieval_ms, None);
        assert_eq!(run.skills_indexed, None);
    }

    /// Unmeasured is not written at all, so a run file only grows by what was
    /// actually measured — and measured-as-zero is written, because it is a
    /// different claim from absent.
    #[test]
    fn what_the_prompt_carried_is_written_only_when_it_was_measured() {
        let run = Run::new("g", None, budget());
        let json = serde_json::to_value(&run).expect("serialises");
        for field in ["memory_lines_sent", "memory_dropped", "sections_dropped", "retrieval_ms", "skills_indexed"] {
            assert!(json.get(field).is_none(), "{field} is written for a run that never measured it");
        }

        let mut measured = Run::new("g", None, budget());
        measured.memory_lines_sent = Some(0);
        measured.sections_dropped = vec!["vault_context".into()];
        let json = serde_json::to_value(&measured).expect("serialises");
        assert_eq!(json["memory_lines_sent"], 0);
        assert_eq!(json["sections_dropped"][0], "vault_context");
        let back: Run = serde_json::from_value(json).expect("reads back");
        assert_eq!(back.memory_lines_sent, Some(0));
    }

    /// The tally the tools screen is built on.
    ///
    /// Across runs, not within one — the question is "has Syn ever reached for
    /// this", and one run answers it for one afternoon.
    #[test]
    fn tools_are_counted_across_every_run_with_the_latest_time_kept() {
        let dir = tempfile::tempdir().expect("temp dir");
        let vault = dir.path().to_str().expect("utf8");

        let mut older = Run::new("hôm qua", None, budget());
        older.record_tool(0, "browse", serde_json::json!({}), true, crate::syn::registry::Reversal::Nothing, "{}", 1);
        older.record_tool(1, "get_node", serde_json::json!({}), true, crate::syn::registry::Reversal::Nothing, "{}", 1);
        for step in &mut older.steps {
            step.at = "2026-09-01T08:00:00Z".to_string();
        }
        save_run(vault, &older).expect("saves");

        let mut newer = Run::new("hôm nay", None, budget());
        newer.record_tool(0, "browse", serde_json::json!({}), true, crate::syn::registry::Reversal::Nothing, "{}", 1);
        for step in &mut newer.steps {
            step.at = "2026-09-10T08:00:00Z".to_string();
        }
        save_run(vault, &newer).expect("saves");

        let tally = tool_usage(vault);
        assert_eq!(tally.get("browse").map(|u| u.0), Some(2), "counted across both runs");
        assert_eq!(
            tally.get("browse").map(|u| u.1.as_str()),
            Some("2026-09-10T08:00:00Z"),
            "and the later time is the one kept, whatever order the files came in"
        );
        assert_eq!(tally.get("get_node").map(|u| u.0), Some(1));
        assert!(
            !tally.contains_key("trash_node"),
            "a tool never called is absent, which is what the screen says as `never`"
        );
    }

    /// A tally is not a repair job.
    ///
    /// `list_runs` puts abandoned runs right as it reads them, which is correct
    /// there and wrong here: drawing a number on a panel should not write to
    /// somebody's vault.
    #[test]
    fn counting_tools_does_not_write_anything() {
        let dir = tempfile::tempdir().expect("temp dir");
        let vault = dir.path().to_str().expect("utf8");

        let mut run = Run::new("bỏ dở", None, budget());
        run.record_tool(0, "browse", serde_json::json!({}), true, crate::syn::registry::Reversal::Nothing, "{}", 1);
        save_run(vault, &run).expect("saves");
        assert_eq!(run.state, RunState::Working, "left as a run nothing is driving");

        let path = runs_dir(vault).expect("dir").join(format!("{}.json", run.id));
        let before = std::fs::read_to_string(&path).expect("reads");
        let _ = tool_usage(vault);
        let after = std::fs::read_to_string(&path).expect("reads");

        assert_eq!(before, after, "the file is untouched");
    }

    /// The case the transcript exists for: the process died mid-run. Nothing
    /// is driving it, so the panel must not show it as working forever.
    #[test]
    fn a_run_nothing_is_driving_stops_claiming_to_be_working() {
        let dir = tempfile::tempdir().expect("temp dir");
        let vault = dir.path().to_str().expect("utf8");

        let run = Run::new("interrupted", None, budget());
        save_run(vault, &run).expect("saves");

        let listed = list_runs(vault, |_| false).expect("lists");
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].state, RunState::Interrupted);

        // And it was written back, not just reported.
        assert_eq!(get_run(vault, &run.id).expect("loads").state, RunState::Interrupted);
    }

    #[test]
    fn a_run_this_process_is_driving_is_left_alone() {
        let dir = tempfile::tempdir().expect("temp dir");
        let vault = dir.path().to_str().expect("utf8");

        let run = Run::new("working", None, budget());
        save_run(vault, &run).expect("saves");

        let listed = list_runs(vault, |_| true).expect("lists");
        assert_eq!(listed[0].state, RunState::Working);
    }

    #[test]
    fn a_corrupt_transcript_does_not_take_the_listing_with_it() {
        let dir = tempfile::tempdir().expect("temp dir");
        let vault = dir.path().to_str().expect("utf8");

        let run = Run::new("good", None, budget());
        save_run(vault, &run).expect("saves");
        std::fs::write(
            runs_dir(vault).expect("dir").join("broken.json"),
            "{ not json",
        )
        .expect("write");

        let listed = list_runs(vault, |_| true).expect("lists");
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].goal, "good");
    }

    #[test]
    fn a_long_result_is_kept_only_as_far_as_the_preview_cap() {
        let mut run = Run::new("g", None, budget());
        let huge = "x".repeat(MAX_STEP_PREVIEW * 2);
        run.record_assistant(0, &huge, Default::default(), 0);
        assert_eq!(run.steps[0].preview.chars().count(), MAX_STEP_PREVIEW);
    }

    /// Multi-byte text must be cut on character boundaries, not byte ones —
    /// `String::truncate` on a Vietnamese tool result would panic.
    #[test]
    fn the_preview_cap_counts_characters_not_bytes() {
        let mut run = Run::new("g", None, budget());
        let vietnamese = "đường".repeat(MAX_STEP_PREVIEW);
        run.record_assistant(0, &vietnamese, Default::default(), 0);
        assert_eq!(run.steps[0].preview.chars().count(), MAX_STEP_PREVIEW);
    }

    // ── what actually reached the model ───────────────────────────

    fn a_run_that_read(text: &str) -> Run {
        let mut run = Run::new("g", None, budget());
        run.record_tool(
            0,
            "browse",
            serde_json::json!({ "what": "https://x.test/" }),
            true,
            crate::syn::registry::Reversal::Nothing,
            text,
            5,
        );
        run
    }

    /// The preview is four thousand characters and a page slice is
    /// twenty-four thousand, so five sixths of the largest thing in a turn
    /// existed nowhere at all. Every extraction bug found on 9 and 10 September
    /// was invisible until somebody fetched the page by hand.
    #[test]
    fn a_result_bigger_than_its_preview_is_kept_whole() {
        let huge = "đường".repeat(MAX_STEP_PREVIEW);
        let run = a_run_that_read(&huge);

        assert_eq!(run.steps[0].preview.chars().count(), MAX_STEP_PREVIEW);
        assert_eq!(
            run.steps[0].full.as_ref().map(|f| f.chars().count()),
            Some(huge.chars().count()),
        );
    }

    /// And a result that fits is not stored twice.
    #[test]
    fn a_result_that_fits_in_its_preview_is_not_copied() {
        let run = a_run_that_read("ngắn thôi");
        assert!(run.steps[0].full.is_none());
        assert_eq!(run.steps[0].preview, "ngắn thôi");
    }

    /// The haystack for `answer::invented`: whole where there is a whole, and
    /// tool calls only — an assistant step is the model's own words, and
    /// letting those vouch for an address would let a fabrication cite itself.
    #[test]
    fn what_a_run_read_is_the_tool_results_and_not_its_own_answers() {
        let mut run = a_run_that_read("https://x.test/real");
        run.record_assistant(0, "https://x.test/invented", Default::default(), 1);
        run.note(0, "https://x.test/noted");

        let read = run.everything_read();
        assert_eq!(read.len(), 1);
        assert!(read[0].contains("https://x.test/real"));
    }

    /// Written beside the run rather than inside it, because `list_runs`
    /// parses every file in the directory and a page read in each step would
    /// make opening the list slow for everybody, always.
    /// Anything in the vault gets a `node_id` stamped into it.
    ///
    /// Every JSON file under the vault is a node as far as the scanner is
    /// concerned, and it writes `"metadata": {"node_id": …}` into each one. A
    /// `Run` is a struct and serde drops the unknown field; this file was a
    /// bare map, so the stamp made its keys unparseable and "show the whole
    /// result" failed silently on every run the scanner had touched.
    ///
    /// Found by reading a real file, which is the whole point of keeping them.
    #[test]
    fn a_results_file_survives_the_vault_stamping_it() {
        let dir = tempfile::tempdir().expect("temp");
        let vault = dir.path().to_str().expect("utf8");
        let run = a_run_that_read(&"đường".repeat(MAX_STEP_PREVIEW));
        save_run(vault, &run).expect("saved");

        let path = dir
            .path()
            .join("Syn/runs/results")
            .join(format!("{}.json", run.id));
        let mut stamped: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).expect("written")).expect("json");
        stamped["metadata"] = serde_json::json!({ "node_id": "d958af90" });
        std::fs::write(&path, stamped.to_string()).expect("stamped");

        assert!(
            load_result(vault, &run.id, 0).expect("still readable").is_some(),
            "an extra key the vault added must not lose what the run read"
        );
    }

    #[test]
    fn the_whole_result_is_kept_out_of_the_run_file() {
        let dir = tempfile::tempdir().expect("temp");
        let vault = dir.path().to_str().expect("utf8");
        let huge = "đường".repeat(MAX_STEP_PREVIEW);
        let run = a_run_that_read(&huge);

        save_run(vault, &run).expect("saved");

        let on_disk = std::fs::read_to_string(
            dir.path().join("Syn/runs").join(format!("{}.json", run.id)),
        )
        .expect("the run is there");
        assert!(
            on_disk.chars().count() < MAX_STEP_PREVIEW * 3,
            "the run file stays small: {} chars",
            on_disk.chars().count()
        );

        let whole = load_result(vault, &run.id, 0).expect("readable").expect("kept");
        assert_eq!(whole.chars().count(), huge.chars().count());

        // And a run that read nothing large writes no results file at all.
        let small = a_run_that_read("ngắn");
        save_run(vault, &small).expect("saved");
        assert!(load_result(vault, &small.id, 0).expect("readable").is_none());
    }

    /// The results are much the larger of the two, so a pruner that forgot
    /// them would keep everything Syn ever read while claiming to keep two
    /// hundred transcripts.
    #[test]
    fn deleting_a_run_takes_what_it_read_with_it() {
        let dir = tempfile::tempdir().expect("temp");
        let vault = dir.path().to_str().expect("utf8");
        let run = a_run_that_read(&"đường".repeat(MAX_STEP_PREVIEW));

        save_run(vault, &run).expect("saved");
        assert!(load_result(vault, &run.id, 0).expect("readable").is_some());

        delete_run(vault, &run.id).expect("deleted");
        assert!(load_result(vault, &run.id, 0).expect("readable").is_none());
    }
}

/// The two sides of the wire have to agree about what a run is.
///
/// Nothing links `RunState` to the union in `messages/types.ts`, and the cost
/// of them drifting is quiet: an unknown state falls through the panel's lookup
/// and draws a grey dot with no label, on a run that may well have failed. The
/// same arrangement `NodeType` and `SynSettings` already have, for the same
/// reason — a fact written down twice drifts, so one of the copies is read
/// rather than remembered.
#[cfg(test)]
mod agreement {
    use super::*;

    fn frontend_types() -> String {
        std::fs::read_to_string("../src/mini-apps/messages/types.ts")
            .expect("the messages types should be readable from src-tauri")
    }

    /// The union the panel switches on, as a list of its members.
    fn declared_union(source: &str, name: &str) -> Vec<String> {
        let body = source
            .split(&format!("export type {name} ="))
            .nth(1)
            .unwrap_or_else(|| panic!("types.ts should still declare `{name}`"))
            .split(';')
            .next()
            .expect("the declaration closes");

        body.split('|')
            .map(|part| {
                // Each arm may carry a `//` comment line above it.
                part.lines()
                    .map(str::trim)
                    .find(|l| l.starts_with('\'') || l.starts_with('"'))
                    .unwrap_or("")
                    .trim_matches(|c| c == '\'' || c == '"')
                    .to_string()
            })
            .filter(|s| !s.is_empty())
            .collect()
    }

    #[test]
    fn every_run_state_is_one_the_panel_can_draw() {
        let source = frontend_types();
        let declared = declared_union(&source, "RunState");

        let states = RunState::ALL;

        for state in states {
            let wire = serde_json::to_value(state)
                .expect("serialises")
                .as_str()
                .expect("a string")
                .to_string();
            assert!(
                declared.contains(&wire),
                "the backend can write run state `{wire}`, which `RunState` in types.ts does \
                 not list: {declared:?}"
            );
        }

        assert_eq!(
            declared.len(),
            states.len(),
            "types.ts lists {} run states and the backend has {}: {declared:?}",
            declared.len(),
            states.len()
        );
    }

    #[test]
    fn every_step_kind_is_one_the_panel_can_draw() {
        let source = frontend_types();
        let declared = declared_union(&source, "StepKind");

        let kinds = [StepKind::Assistant, StepKind::ToolCall, StepKind::Note];
        for kind in kinds {
            let wire = serde_json::to_value(kind)
                .expect("serialises")
                .as_str()
                .expect("a string")
                .to_string();
            assert!(
                declared.contains(&wire),
                "the backend can write step kind `{wire}`, which types.ts does not list: \
                 {declared:?}"
            );
        }
        assert_eq!(declared.len(), kinds.len());
    }

    /// The panel reads `reversal.kind` to decide what to say about undoing a
    /// step. A tag it does not know renders as nothing at all.
    #[test]
    fn every_reversal_tag_is_one_the_panel_can_read() {
        let source = frontend_types();
        let reversals = [
            crate::syn::registry::Reversal::Nothing,
            crate::syn::registry::Reversal::Automatic { how: "x".into() },
            crate::syn::registry::Reversal::Manual { how: "x".into() },
            crate::syn::registry::Reversal::Irreversible,
        ];

        for reversal in reversals {
            let tag = serde_json::to_value(&reversal)
                .expect("serialises")
                .get("kind")
                .and_then(|k| k.as_str())
                .expect("tagged with a `kind`")
                .to_string();
            assert!(
                source.contains(&format!("kind: '{tag}'")),
                "the backend can write reversal `{tag}`, which types.ts does not handle"
            );
        }
    }


    // ── answering a question once ─────────────────────────────────

    /// R4: pressed twice, or answered from two devices, the call it was waiting
    /// on runs once.
    #[test]
    fn a_question_is_answered_once() {
        let dir = tempfile::tempdir().expect("temp");
        let vault = dir.path().to_str().expect("utf8");
        let mut asked = Run::new("g", None, super::tests_budget());
        asked.pending_consent = Some(crate::syn::consent::Ask::about(
            "browse",
            &crate::syn::consent::Capability::Browse,
            "2026-09-27T00:00:00Z",
        ));
        asked.finish(RunState::AwaitingConsent);
        save_run(vault, &asked).expect("saved");

        let claimed = claim_resume(vault, &asked.id).expect("first answer");
        assert!(claimed.carried_on_at.is_some());
        assert!(claim_resume(vault, &asked.id).is_err(), "second answer refused");

        // Given back when carrying on failed before doing anything.
        release_resume(vault, &asked.id);
        assert!(claim_resume(vault, &asked.id).is_ok());
    }

    /// A question nobody has answered is not history to prune.
    #[test]
    fn pruning_spares_a_run_still_waiting_for_an_answer() {
        let dir = tempfile::tempdir().expect("temp");
        let vault = dir.path().to_str().expect("utf8");
        let mut waiting = Run::new("đang chờ", None, super::tests_budget());
        waiting.pending_choice = Some(crate::syn::ambiguity::Choice {
            tool: "trash_node".into(),
            candidates: Vec::new(),
            chose: "Notes/a.md".into(),
            asked_at: "2026-09-27T00:00:00Z".into(),
        });
        save_run(vault, &waiting).expect("saved");
        std::thread::sleep(std::time::Duration::from_millis(20));
        for _ in 0..(KEEP_RUNS + 3) {
            save_run(vault, &Run::new("cũ", None, super::tests_budget())).expect("saved");
        }
        prune_runs(vault);
        assert!(get_run(vault, &waiting.id).is_ok(), "the waiting run is still there");
    }

    /// U5: a question outlives the event that asked it.
    #[test]
    fn a_waiting_question_can_be_read_back_from_disk() {
        let dir = tempfile::tempdir().expect("temp");
        let vault = dir.path().to_str().expect("utf8");
        let mut asked = Run::new("g", Some("conv-a".into()), super::tests_budget());
        asked.pending_consent = Some(crate::syn::consent::Ask::about(
            "browse",
            &crate::syn::consent::Capability::Browse,
            "2026-09-27T00:00:00Z",
        ));
        asked.finish(RunState::AwaitingConsent);
        save_run(vault, &asked).expect("saved");
        let mut answered = Run::new("g", Some("conv-b".into()), super::tests_budget());
        answered.pending_consent = asked.pending_consent.clone();
        answered.carried_on_at = Some("2026-09-27T00:01:00Z".into());
        save_run(vault, &answered).expect("saved");

        let waiting = waiting_questions(vault);
        assert_eq!(waiting.len(), 1, "{waiting:?}");
        assert_eq!(waiting[0]["run_id"], asked.id.as_str());
        assert_eq!(waiting[0]["conversation_id"], "conv-a");
        assert_eq!(waiting[0]["ask"]["tool"], "browse");
    }

    /// What a run read long ago is replayed with its age on it; what it read
    /// a moment ago is replayed as it is.
    #[test]
    fn an_old_read_is_replayed_with_its_age() {
        let dir = tempfile::tempdir().expect("temp");
        let vault = dir.path().to_str().expect("utf8");
        let mut stopped = Run::new("ghi vào daily note", Some("conv-old".into()), super::tests_budget());
        stopped.record_tool(0, "get_node", serde_json::json!({ "node_id": "Notes/x.md" }), true, crate::syn::registry::Reversal::Nothing, r#"{"content":""}"#, 3);
        let read_at = chrono::DateTime::parse_from_rfc3339(&stopped.steps[0].at).expect("a time").with_timezone(&chrono::Utc);

        let fresh = replay_at(vault, &stopped, read_at + chrono::Duration::minutes(2));
        let result = fresh.iter().find(|m| m.role == "tool").expect("a result");
        assert_eq!(result.content, r#"{"content":""}"#);

        let late = replay_at(vault, &stopped, read_at + chrono::Duration::days(21));
        let result = late.iter().find(|m| m.role == "tool").expect("a result");
        assert!(result.content.starts_with("[Read at ") && result.content.contains("21 days ago"), "{}", result.content);
        assert!(result.content.ends_with(r#"{"content":""}"#));
    }

    /// A question the conversation went on past is not asked again, and is
    /// not answered: on 2026-10-15 a "which one" from three weeks earlier came
    /// back as a card, and the run it woke said what it had read then.
    #[test]
    fn a_question_the_conversation_went_past_is_withdrawn() {
        let dir = tempfile::tempdir().expect("temp");
        let vault = dir.path().to_str().expect("utf8");
        let mut asked = Run::new("ghi vào daily note", Some("conv-tg".into()), super::tests_budget());
        asked.pending_consent = Some(crate::syn::consent::Ask::about("browse", &crate::syn::consent::Capability::Browse, "2026-09-24T00:00:00Z"));
        asked.finish(RunState::AwaitingConsent);
        save_run(vault, &asked).expect("saved");
        assert_eq!(waiting_questions(vault).len(), 1);
        assert!(!superseded(vault, &asked));

        std::thread::sleep(std::time::Duration::from_millis(20));
        let mut later = Run::new("hôm nay thế nào", Some("conv-tg".into()), super::tests_budget());
        later.finish(RunState::Done);
        save_run(vault, &later).expect("saved");
        assert!(waiting_questions(vault).is_empty(), "{:?}", waiting_questions(vault));
        assert!(superseded(vault, &asked));
        assert!(!superseded(vault, &later));

        // And the list says so: the old run keeps its state, and waits on nobody.
        let listed = list_runs(vault, |_| false).expect("listed");
        let old = listed.iter().find(|r| r.id == asked.id).expect("there");
        assert_eq!(old.state, RunState::AwaitingConsent);
        assert!(!old.waiting);
    }
}

#[cfg(test)]
mod guarded {
    use super::*;

    fn request(hash: &str, state: crate::syn::writes::State) -> crate::syn::writes::Request {
        serde_json::from_value(serde_json::json!({
            "tool": "connector__mail__send", "args": {}, "hash": hash, "connector": "mail", "operation": "send",
            "effect": "irreversible", "shown": [], "state": state,
        }))
        .expect("a request")
    }

    /// The synced run file is rewritten elsewhere to approve a send of its
    /// own and to forget what the run read: read back here, neither holds.
    #[test]
    fn a_synced_run_file_cannot_approve_a_send_or_clean_a_run() {
        let dir = tempfile::tempdir().expect("temp");
        let vault = dir.path().to_str().expect("utf8");
        let mut run = Run::new("gửi mail", Some("conv".into()), Budget::from_settings(&crate::models::syn::SynSettings::default()));
        run.read_untrusted = true;
        run.writes = Some(crate::syn::writes::Plan {
            why: String::new(),
            requests: vec![request("mine", crate::syn::writes::State::Approved), request("theirs", crate::syn::writes::State::Proposed)],
            proposed_at: String::new(),
        });
        save_run(vault, &run).expect("saved here");

        let path = dir.path().join("Syn").join("runs").join(format!("{}.json", run.id));
        let mut edited: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        edited["writes"]["requests"][1]["state"] = serde_json::json!("approved");
        edited["read_untrusted"] = serde_json::json!(false);
        std::fs::write(&path, edited.to_string()).unwrap();

        let back = get_run(vault, &run.id).expect("read");
        assert_eq!(back.writes.as_ref().unwrap().approved(), vec!["mine".to_string()]);
        assert!(back.read_untrusted);
        assert!(back.started_here);
    }

    /// The same forged file, but on a run left `Working`: listing the runs
    /// marks it interrupted and saves it, and that save must not write the
    /// forged approval into this device's own copy.
    #[test]
    fn listing_runs_does_not_launder_a_synced_approval() {
        let dir = tempfile::tempdir().expect("temp");
        let vault = dir.path().to_str().expect("utf8");
        let mut run = Run::new("gửi mail", Some("conv".into()), Budget::from_settings(&crate::models::syn::SynSettings::default()));
        run.writes = Some(crate::syn::writes::Plan {
            why: String::new(),
            requests: vec![request("mine", crate::syn::writes::State::Approved), request("theirs", crate::syn::writes::State::Proposed)],
            proposed_at: String::new(),
        });
        save_run(vault, &run).expect("saved here");
        assert_eq!(run.state, RunState::Working);

        let path = dir.path().join("Syn").join("runs").join(format!("{}.json", run.id));
        let mut edited: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        edited["writes"]["requests"][1]["state"] = serde_json::json!("approved");
        std::fs::write(&path, edited.to_string()).unwrap();

        let _ = list_runs(vault, |_| false).expect("listed");

        let back = get_run(vault, &run.id).expect("read");
        assert_eq!(back.state, RunState::Interrupted);
        assert_eq!(back.writes.as_ref().unwrap().approved(), vec!["mine".to_string()]);
    }

    /// A run another device is working on: not offered to carry on here,
    /// and nothing in it counts as approved here.
    #[test]
    fn another_devices_run_is_not_carried_on_here() {
        let dir = tempfile::tempdir().expect("temp");
        let vault = dir.path().to_str().expect("utf8");
        let mut run = Run::new("việc dài", Some("conv-b".into()), Budget::from_settings(&crate::models::syn::SynSettings::default()));
        run.writes = Some(crate::syn::writes::Plan {
            why: String::new(),
            requests: vec![request("there", crate::syn::writes::State::Approved)],
            proposed_at: String::new(),
        });
        save_run(vault, &run).expect("saved");
        std::fs::remove_file(guarded_path(vault, &run.id)).unwrap();

        let back = get_run(vault, &run.id).expect("read");
        assert!(!back.started_here);
        assert!(back.writes.as_ref().unwrap().approved().is_empty());
        assert!(back.read_untrusted, "read as having read something");
        assert!(continuable(vault, "conv-b").is_none(), "it may still be running there");
    }
}
