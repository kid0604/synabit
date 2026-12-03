//! What each built-in tool may do, where, and when — in one table.
//!
//! # Why one table
//!
//! The answers used to live in a dozen lists, each beside the code that asked:
//! the capability `match` in `registry`, the undo sentences beside it, two
//! lists in `taint`, three in `surface`, a rule in `delegate`, one in `recipe`,
//! one per app in `locks`, the groups in `toolset`, and the names `tools.rs`
//! hands to the engine. Only two of them were checked against each other, and
//! the drift was real: `stage_transactions` was declared a read while it wrote
//! a file, which let it through plan mode, helpers and Telegram's read rule,
//! and it was missing from the Finance lock.
//!
//! Now a tool is one row. Adding a tool without a row fails a test; a row
//! without a tool fails another. The rows read top to bottom as the policy,
//! and the modules that used to keep a list ask here.
//!
//! # What is not here
//!
//! Connector tools (`connector__<slug>__<op>`). Their power comes from a
//! server or a manifest at run time, not from this file — see
//! `connector::provider::capability_for` and `connector::declared::capability`.
//! Every question below answers a connector tool the strict way: after reading
//! only as `gate::decide` allows (`docs/syn/connectors.md` §8.1), not by a
//! helper unless it only reads, and from the app or Telegram — a routine only a
//! read the person allowed always (`Surface::offers`).

use serde_json::Value;

use crate::syn::consent::Capability;
use crate::syn::registry::Reversal;
use crate::syn::surface::Surface;
use crate::syn::toolset::Group;

/// The power a tool needs, as far as this table can say without its arguments.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Power {
    /// Reads the vault, or touches nothing at all (a plan, a group of tools).
    Read,
    /// Writes to the vault; undone from inside the app.
    Write,
    /// Reshapes every note of a kind.
    Structural,
    /// Goes to the web.
    Browse,
    /// Writes a draft into the vault — or, given a spec's address, reads that
    /// host first. The one tool whose power depends on what it was given.
    DraftFromSpec,
    /// Learns where files are on this machine, by name.
    MachineFiles,
    /// Runs a command in a sealed room, or reads or changes the room's files.
    Cell,
    /// Installs packages for the rooms, from the registry.
    Packages,
    /// Opens a folder on this Mac to a room, or uses one already open.
    Door,
    /// Sends a helper out to the web with a shell. See `syn::delegate`.
    HelperOut,
}

/// Which group brings a tool into a run — `toolset::Group` without the
/// connector variant, so a row can be a constant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Home {
    Core,
    Finance,
    Feeds,
    Files,
    Boards,
    Timeline,
    History,
    Structure,
    Past,
    Safe,
    Tables,
    Compute,
    Writes,
    Authoring,
    Jobs,
    Visuals,
    Machine,
    Room,
    Utilities,
}

impl Home {
    pub fn group(self) -> Group {
        match self {
            Home::Core => Group::Core,
            Home::Finance => Group::Finance,
            Home::Feeds => Group::Feeds,
            Home::Files => Group::Files,
            Home::Boards => Group::Boards,
            Home::Timeline => Group::Timeline,
            Home::History => Group::History,
            Home::Structure => Group::Structure,
            Home::Past => Group::Past,
            Home::Safe => Group::Safe,
            Home::Tables => Group::Tables,
            Home::Compute => Group::Compute,
            Home::Writes => Group::Writes,
            Home::Authoring => Group::Authoring,
            Home::Jobs => Group::Jobs,
            Home::Visuals => Group::Visuals,
            Home::Machine => Group::Machine,
            Home::Room => Group::Room,
            Home::Utilities => Group::Utilities,
        }
    }
}

/// What happens to a call once the run has read somebody else's words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AfterReading {
    /// It goes, as before: reading, and making something new.
    Allow,
    /// It is held for the person to approve when the run is done — a change
    /// to what was already there, which something read may have asked for.
    /// Where somebody answers — the app, or Telegram's card on the phone; in a
    /// routine there is nobody to show it to, and it is refused. See
    /// `syn::changes`.
    Stage,
    /// It is refused.
    Refuse,
}

/// One built-in tool's row.
#[derive(Debug, Clone, Copy)]
pub struct Policy {
    pub name: &'static str,
    /// Which group brings it into a run. See `toolset`.
    pub group: Home,
    pub power: Power,
    /// What undoing it looks like, where the sentence for its power would be
    /// untrue of it. See `registry::reversal_of`.
    pub undo: Option<&'static str>,
    /// What it returns is somebody else's words: reading it taints the run.
    pub outside_words: bool,
    /// What happens to it once the run has read somebody else's words.
    pub after_reading: AfterReading,
    pub app: bool,
    /// Only with the person at this computer, and not from their phone, which
    /// Telegram otherwise counts as (see `on`).
    pub at_the_computer: bool,
    pub telegram: bool,
    pub routine: bool,
    /// A helper run (`delegate`) may use it.
    pub helper: bool,
    /// The app whose PIN lock hides it. See `locks`.
    pub lock: Option<&'static str>,
    /// Run by the engine rather than `tools::execute_tool`: it is async, or it
    /// stops the run, or it changes the run itself.
    pub engine: bool,
}

impl Policy {
    /// Reading: everywhere, after reading, in a helper and a recipe.
    const fn read(name: &'static str, group: Home) -> Policy {
        Policy {
            name,
            group,
            power: Power::Read,
            undo: None,
            outside_words: false,
            after_reading: AfterReading::Allow,
            app: true,
            at_the_computer: false,
            telegram: true,
            routine: true,
            helper: true,
            lock: None,
            engine: false,
        }
    }

    /// Writing: the app (and so Telegram, `on`), not a routine, not after
    /// reading, not in a helper.
    const fn write(name: &'static str, group: Home) -> Policy {
        Policy {
            name,
            group,
            power: Power::Write,
            undo: None,
            outside_words: false,
            after_reading: AfterReading::Refuse,
            app: true,
            at_the_computer: false,
            telegram: false,
            routine: false,
            helper: false,
            lock: None,
            engine: false,
        }
    }

    /// Reshaping a kind: where writing is. Never a recipe step either — see
    /// `recipe::problems`.
    const fn structural(name: &'static str) -> Policy {
        Policy { power: Power::Structural, ..Policy::write(name, Home::Structure) }
    }

    /// The web: not from Telegram, which has no browser.
    const fn browse(name: &'static str) -> Policy {
        Policy { power: Power::Browse, telegram: false, ..Policy::read(name, Home::Core) }
    }

    const fn outside(self) -> Policy {
        Policy { outside_words: true, ..self }
    }
    const fn after_reading(self) -> Policy {
        Policy { after_reading: AfterReading::Allow, ..self }
    }
    /// Held for the person after reading, rather than refused.
    const fn staged(self) -> Policy {
        Policy { after_reading: AfterReading::Stage, ..self }
    }
    const fn telegram(self) -> Policy {
        Policy { telegram: true, ..self }
    }
    const fn routine(self) -> Policy {
        Policy { routine: true, ..self }
    }
    /// Not in a routine, which has nobody to answer its card. Telegram still
    /// has it, as it has everything the app has (`on`, 2026-10-15); the name
    /// is from when that meant the app alone.
    const fn app_only(self) -> Policy {
        Policy { telegram: false, routine: false, ..self }
    }
    const fn at_the_computer(self) -> Policy {
        Policy { at_the_computer: true, telegram: false, routine: false, ..self }
    }
    const fn not_in_app(self) -> Policy {
        Policy { app: false, ..self }
    }
    const fn no_helper(self) -> Policy {
        Policy { helper: false, ..self }
    }
    const fn locked_with(self, app: &'static str) -> Policy {
        Policy { lock: Some(app), ..self }
    }
    const fn undone_by(self, how: &'static str) -> Policy {
        Policy { undo: Some(how), ..self }
    }
    const fn engine(self) -> Policy {
        Policy { engine: true, ..self }
    }
    /// A room tool: see the rows. Telegram reaches it as the app does.
    const fn room(self) -> Policy {
        Policy { power: Power::Cell, telegram: false, ..self }.after_reading().routine().no_helper().engine()
    }
}

use crate::syn::connector::authoring::{DRAFT_TOOL, FIND_TOOL as CONNECTOR_FIND, PROPOSE_TOOL as CONNECTOR_CONNECT, TRY_TOOL};
use crate::syn::tools::{
    BROWSE_TOOL, CAPTURE_TOOL, LOOK_BACK_TOOL, PLAN_TOOL, ROOM_DOOR, ROOM_EDIT, ROOM_ENV, ROOM_KEEP, ROOM_POLL, ROOM_PROPOSE,
    ROOM_READ, ROOM_REHEARSE, ROOM_RUN, ROOM_START, ROOM_STOP, ROOM_TAKE, ROOM_WRITE,
};

/// Every built-in tool.
pub static POLICIES: &[Policy] = &[
    // ── Reading the vault ──────────────────────────────────────────
    Policy::read("query_nodes", Home::Core),
    Policy::read("get_node", Home::Core),
    Policy::read("list_schemas", Home::Core),
    Policy::read("get_linked_nodes", Home::Core),
    Policy::read(crate::syn::skill::LOAD_TOOL, Home::Core),
    Policy::read("timeline", Home::Timeline),
    Policy::read("recall", Home::Past),
    Policy::read(LOOK_BACK_TOOL, Home::Past),
    Policy::read("list_trash", Home::History),
    Policy::read("list_versions", Home::History),
    Policy::read("read_board", Home::Core).locked_with("whiteboard"),
    Policy::read("get_finance_summary", Home::Finance).locked_with("finance"),
    Policy::read("search_finance", Home::Finance).locked_with("finance"),
    Policy::read("get_transactions", Home::Finance).locked_with("finance"),
    // Names only — never a value — and what Syn may know of is the user's
    // choice per item. Reading a page cannot make a name mean more.
    Policy::read("safe_list", Home::Safe).locked_with("safe"),
    Policy::read("safe_health", Home::Safe).locked_with("safe"),
    // Arithmetic over a table this conversation already brought back. Reaches
    // nothing and writes nothing — and a table read from outside is exactly
    // what it is for, so refusing it after reading would refuse its point.
    Policy::read(crate::syn::crunch::TOOL, Home::Compute),
    // Code with no edge to anything: in are the tables named and the data
    // passed, out is a value. Reading from outside cannot make it reach
    // further, so it is everywhere a read is. See `syn::script`.
    Policy::read(crate::syn::script::TOOL, Home::Compute),
    // How a visual is drawn here: text, in the app only, where a visual can
    // be shown. Not in a helper, which answers its parent in words.
    Policy::read(crate::syn::visual::tool::GUIDE_TOOL, Home::Visuals).app_only().no_helper(),

    // ── Reading somebody else's words ──────────────────────────────
    // A summary is as much the feed's words as the article is.
    Policy::read("search_feed_articles", Home::Feeds).outside().locked_with("feeds"),
    Policy::read("read_feed_article", Home::Feeds).outside().locked_with("feeds"),
    // Its snippets come out of the same PDFs and Office files `read_file_text`
    // reads whole; a sentence planted in one is as much there in an excerpt.
    Policy::read("search_files", Home::Files).outside().locked_with("file"),
    Policy::read("read_file_text", Home::Files).outside().locked_with("file"),
    // A workbook comes from a bank, a colleague, a download, and a cell can
    // hold a sentence addressed to the model as easily as a number.
    Policy::read("read_spreadsheet", Home::Files).outside().locked_with("file"),
    // The engine sets the taint for this one: it is not in `execute_tool`.
    Policy::browse(BROWSE_TOOL).engine(),

    // ── Looking at the machine ─────────────────────────────────────
    // Names and places of the person's files, outside the vault. A name is
    // whoever made the file's words. Never from a phone: whoever holds the
    // Telegram chat would be holding a list of what is on this Mac. Not a helper,
    // which has nobody to ask. Goes on after reading, or a second try at a name
    // would be refused by the first. See `syn::machine::find`.
    Policy { power: Power::MachineFiles, ..Policy::read("machine_find", Home::Machine) }
        .outside()
        .at_the_computer()
        .no_helper(),
    // Battery, disk, memory, load. Says nothing about what is in anything.
    Policy::read("machine_status", Home::Machine),
    // A file shown in Finder, or a document opened in its app (design §10.4):
    // on this Mac's screen, so only with the person at it. Asked once, as
    // finding a file is. Revealing opens nothing; opening takes documents only,
    // never an app, a script or an address (A5, A6), so both go on after
    // reading — a page that has a PDF opened has a PDF opened. Not a helper.
    Policy { power: Power::MachineFiles, ..Policy::read("machine_reveal", Home::Machine) }
        .at_the_computer()
        .no_helper(),
    Policy { power: Power::MachineFiles, ..Policy::read("machine_open", Home::Machine) }
        .at_the_computer()
        .no_helper(),

    // ── A room on the machine ──────────────────────────────────────
    // Real programs in a sealed room: no network, nothing outside its folder.
    // Asked once (`Capability::Cell`), and allowed after reading: a room has no
    // way out, so a page that talks Syn into a command gets a command in a
    // room. What a room holds after that is marked, and what it says taints
    // whoever hears it (`machine::tool`). From the phone too, as the person at
    // the computer, and in a routine once the person said always — a routine
    // asks nobody (plan M2, opened after the eval of 2026-11-03). Not a helper,
    // which cannot ask. The engine runs them: a command is awaited. Never a
    // recipe step.
    Policy::read(ROOM_RUN, Home::Room).room(),
    Policy::read(ROOM_READ, Home::Room).room(),
    Policy::read(ROOM_WRITE, Home::Room).room(),
    Policy::read(ROOM_EDIT, Home::Room).room(),
    // Through the table every model read goes through, so the lock and a
    // note's stamp apply to what goes into the room.
    Policy::read(ROOM_TAKE, Home::Room).room(),
    // Long work in the room: the same room, so the same rows. A routine's runs
    // at background priority, on power and with the Mac not busy
    // (`machine::tool`).
    Policy::read(ROOM_START, Home::Room).room(),
    Policy::read(ROOM_POLL, Home::Room).room(),
    Policy::read(ROOM_STOP, Home::Room).room(),
    // Packages for the rooms: code that will run in every room that uses it.
    // The app only, where the list is shown on a card and asked every time, and
    // never after reading — a page that talks Syn into a package would be
    // installing it into rooms that hold the person's data later (A15). The
    // engine runs it: the install is awaited.
    Policy { power: Power::Packages, after_reading: AfterReading::Refuse, ..Policy::read(ROOM_ENV, Home::Room) }
        .at_the_computer()
        .no_helper()
        .engine(),
    // A folder on this Mac for a room to read and never change. A new one is
    // asked for every time, and only in the app, where the person picks it in
    // the system's dialog (`Capability::Door`); one already open is the room's
    // own switch, and goes where the room goes — away from the app only if the
    // person allowed that folder there (`machine::doors`, A23). After reading
    // too: what the folder holds reaches nothing but the model, through a
    // marked room, and the person chooses which folder.
    Policy { power: Power::Door, ..Policy::read(ROOM_DOOR, Home::Room).room() },
    // Rehearsing on a copy of a folder, and proposing what it would change: the
    // app only, at the computer (D4) — changing real files is never done from a
    // phone or by a routine. Neither changes anything; the card the person
    // answers does, and Rust applies it (`machine::apply`). After reading too:
    // what was read is in the room, and the card says so.
    Policy::read(ROOM_REHEARSE, Home::Room).room().at_the_computer(),
    Policy::read(ROOM_PROPOSE, Home::Room).room().at_the_computer(),
    // A helper sent out to the web with a room of its own (design §7.2): asked
    // once, like the browser, and from the phone and a routine once the person
    // said always. Never after reading: its goal is the one thing that goes
    // out, and a page would be writing it (A12; the gate says so in words,
    // with the conversation's earlier turns too). Not from a helper. The
    // engine drives it, as it does `delegate`.
    Policy {
        power: Power::HelperOut,
        after_reading: AfterReading::Refuse,
        telegram: false,
        ..Policy::read(crate::syn::delegate::OUT_TOOL, Home::Room)
    }
        .no_helper()
        .engine(),
    // Out of the room into the vault: only ever a new file, or a new note made
    // the way `create_node` makes one — which is all a routine may do. Hidden
    // with the Files app.
    Policy::write(ROOM_KEEP, Home::Room)
        .after_reading()
        .routine()
        .locked_with("file")
        .undone_by("a new file, nothing overwritten; deleting it in the Files app moves it to the vault's trash")
        .engine(),

    // ── The Utilities app ──────────────────────────────────────────
    // The screen's own commands on files of the vault, into new files beside
    // them: what Syn could otherwise do only with a command in a room, done
    // the app's way, with arguments Rust writes. Only ever new files, so it
    // goes on after reading, from the phone and in a routine, as making a
    // note does; nothing it returns is anybody's words. Hidden with the Files
    // app. Not a helper, which only reads. The engine runs it: a video is
    // awaited. See `syn::utility`.
    Policy::write(crate::syn::utility::TOOL, Home::Utilities)
        .after_reading()
        .telegram()
        .routine()
        .locked_with("file")
        .undone_by("new files beside the originals, nothing overwritten; deleting them in the Files app moves them to the vault's trash")
        .engine(),

    // ── The run itself ─────────────────────────────────────────────
    // Touches nothing but the run's own list.
    Policy::read(PLAN_TOOL, Home::Core).no_helper().engine(),
    // Hands work to a sub-run that may only read; what that reaches for is
    // weighed again inside it. A helper does not hand on.
    Policy::read(crate::syn::delegate::TOOL, Home::Core).no_helper().engine(),
    // Loads a group of tools; each is weighed again when it is called.
    Policy::read(crate::syn::toolset::FIND_TOOL, Home::Core).engine(),
    // Keeps a new node — a visual — and shows it. After reading too
    // (`docs/syn/visuals.md` §2.3): the frame has no network, no IPC and no storage, so a
    // visual cannot carry anything out, and `visual::check` refuses one that
    // points outside itself before it is kept. A new node, never a change to
    // one that was there, so nothing is held for the person. The app only;
    // the engine runs it, since it reads the run. See `syn::visual::tool`.
    Policy::write(crate::syn::visual::tool::SHOW_TOOL, Home::Visuals).after_reading().engine(),

    // ── Making something new ───────────────────────────────────────
    // `create_node` refuses Syn's own kinds whatever the taint — see
    // `taint::reserved_type`.
    Policy::write("create_node", Home::Core).after_reading().telegram().routine(),
    // Telegram's way of keeping what was sent with no home named. The app has
    // the capture window for that.
    Policy::write(CAPTURE_TOOL, Home::Core).after_reading().telegram().not_in_app(),
    Policy::write("draw_board", Home::Boards).after_reading().routine().locked_with("whiteboard"),
    // Onto a board that exists as well as a new one: a change to the user's
    // work, so held after reading, as `edit_board` is.
    Policy::write("draw_freely", Home::Boards).staged().locked_with("whiteboard"),
    // All it can do is mark an article read or starred, and "read these and
    // mark them" is most of why the feed tools exist.
    Policy::write("update_feed_article", Home::Feeds).after_reading().telegram().locked_with("feeds"),
    // Only ever a new file: an existing name is refused, and a string that
    // looks like a formula is written as text — see `spreadsheet::write_xlsx`.
    Policy::write("write_spreadsheet", Home::Files)
        .after_reading()
        .locked_with("file")
        .undone_by("a new file, nothing overwritten; deleting it in the Files app moves it to the vault's trash"),
    // A statement is read to be staged: rows for Finance's import preview,
    // and nothing reaches the ledger until the person confirms it there.
    Policy::write(crate::syn::staging::TOOL, Home::Finance)
        .after_reading()
        .locked_with("finance")
        .undone_by("nothing reaches the ledger until the person confirms Finance's import preview; dismissing it there drops the staged rows"),
    // A card the user fills in, or does not. Nothing is sent and nothing is
    // written by the call itself.
    Policy::write("safe_request", Home::Safe).after_reading().locked_with("safe"),

    // ── Changing what was there ────────────────────────────────────
    // After reading somebody else's words, held for the person (`staged`):
    // the change is what something read may have asked for, so it waits on a
    // card at the end of the run with what was read named beside it.
    Policy::write("update_node", Home::Core).telegram().staged(),
    Policy::write("trash_node", Home::Core).telegram().staged(),
    Policy::write("remember", Home::Core).telegram().staged(),
    // The union of whatever its steps do, which `recipe::problems` keeps to
    // writes by refusing the structural tools.
    Policy::write(crate::syn::recipe::RUN_TOOL, Home::Core),
    Policy::write("restore_node", Home::History).telegram().staged(),
    Policy::write("restore_version", Home::History).telegram().staged(),
    Policy::write("edit_board", Home::Boards).staged().locked_with("whiteboard"),
    // Rows inside a note: a write to that note, undone by its earlier version.
    Policy::write("table_rows", Home::Tables).staged(),
    // A page saying *you spent 5,000,000* is exactly the forged record taint
    // is for — held, so the person sees the amount and where it came from.
    Policy::write("create_transaction", Home::Finance).telegram().staged().locked_with("finance"),
    // Money paid back on a debt: the debt's paid amount and a transaction, as
    // the Finance app's repayment does. Not after reading — a page saying
    // somebody paid is not the person saying so.
    Policy::write("record_debt_payment", Home::Finance).telegram().locked_with("finance"),
    Policy::write("update_transaction", Home::Finance)
        .staged()
        .locked_with("finance")
        .undone_by("update_transaction again, with the values it returned as `before`"),
    Policy::write("delete_transaction", Home::Finance)
        .staged()
        .locked_with("finance")
        .undone_by("the row is kept aside in its month; update_transaction with restore: true puts it back"),

    // ── Reshaping a kind ───────────────────────────────────────────
    Policy::structural("rename_field"),
    Policy::structural("delete_field"),
    Policy::structural("rename_kind"),
    Policy::structural("delete_kind"),

    // ── Connectors: sends and new services ─────────────────────────
    // Lays a plan of sends out for the user; sends nothing itself. Approving
    // the plan is the user deciding where what was read may go. Not in a
    // routine, which has nobody to approve it.
    Policy::read(crate::syn::writes::TOOL, Home::Writes).app_only().engine(),
    // A draft is inert until the user approves it on the card, which shows the
    // host whatever the draft says; drafting from documentation just read is
    // the point. `authoring::check` refuses a host the user did not name.
    Policy { power: Power::DraftFromSpec, ..Policy::write(DRAFT_TOOL, Home::Authoring).after_reading().engine() },
    Policy::read(CONNECTOR_CONNECT, Home::Authoring).app_only().engine(),
    Policy::read(CONNECTOR_FIND, Home::Authoring).app_only(),
    // Reaches the draft's host, asked like any read of it — the engine weighs
    // it from the draft — and held to values the person said once anything
    // was read.
    Policy::read(TRY_TOOL, Home::Authoring).app_only().engine(),

    // ── Skills Syn writes for itself ───────────────────────────────
    // Written switched off; only the person's answer on the card switches it
    // on. Inert until then, so it may be written after reading — and the card
    // says what had been read. The app's alone: that is where the card is.
    // See `syn::drafting`.
    Policy::write(crate::syn::drafting::TOOL, Home::Core).after_reading().engine(),
    // A routine Syn writes is switched off and agreed to on no computer; the
    // card is where it is turned on. See `routine::draft`.
    Policy::write(crate::syn::routine::DRAFT_TOOL, Home::Jobs).after_reading().engine(),
];

/// The row for a tool, if it is a built-in one.
pub fn of(tool: &str) -> Option<&'static Policy> {
    POLICIES.iter().find(|p| p.name == tool)
}

/// What power a call needs. `None` for a name this table does not know.
pub fn capability(tool: &str, args: &Value) -> Option<Capability> {
    Some(match of(tool)?.power {
        Power::Read => Capability::VaultRead,
        Power::Write => Capability::VaultWrite,
        Power::Structural => Capability::VaultStructural,
        Power::Browse => Capability::Browse,
        Power::MachineFiles => Capability::MachineFiles,
        Power::Cell => Capability::Cell,
        Power::Packages => Capability::Packages,
        Power::HelperOut => Capability::HelperOut,
        // A folder already open is the room's to use; a new one is a question.
        Power::Door => {
            let named = args.get("door").and_then(Value::as_str).is_some_and(|d| !d.trim().is_empty());
            if named || args.get("list").and_then(Value::as_bool) == Some(true) {
                Capability::Cell
            } else {
                Capability::Door
            }
        }
        Power::DraftFromSpec => match args
            .get("openapi_url")
            .and_then(Value::as_str)
            .and_then(|u| url::Url::parse(u).ok())
            .and_then(|u| u.host_str().map(str::to_string))
        {
            Some(host) => Capability::NetRead { domain: host },
            None => Capability::VaultWrite,
        },
    })
}

/// What undoing one call looks like.
pub fn reversal(tool: &str, capability: &Capability) -> Reversal {
    match of(tool).and_then(|p| p.undo) {
        Some(how) => Reversal::Automatic { how: how.into() },
        None => crate::syn::registry::reversal_of(capability),
    }
}

/// Whether what this tool returns taints the run.
pub fn outside_words(tool: &str) -> bool {
    of(tool).is_some_and(|p| p.outside_words)
}

/// Whether a run that has read somebody else's words may still call it.
pub fn after_reading(tool: &str) -> bool {
    of(tool).is_some_and(|p| p.after_reading == AfterReading::Allow)
}

/// Whether, after reading, a call to it is held for the person instead.
pub fn staged_after_reading(tool: &str) -> bool {
    of(tool).is_some_and(|p| p.after_reading == AfterReading::Stage)
}

/// Whether a surface offers it.
pub fn on(tool: &str, surface: Surface) -> Option<bool> {
    of(tool).map(|p| match surface {
        Surface::App => p.app,
        // Telegram is the person at the computer, from their phone
        // (2026-10-15): what the app is offered, and `capture` besides. Its
        // questions come to the phone as cards with buttons.
        Surface::Telegram => (p.app && !p.at_the_computer) || p.telegram,
        Surface::Routine => p.routine,
    })
}

/// Whether a helper may use it, as far as the row says.
pub fn helper(tool: &str) -> Option<bool> {
    of(tool).map(|p| p.helper)
}

/// The app whose lock hides it.
pub fn lock(tool: &str) -> Option<&'static str> {
    of(tool).and_then(|p| p.lock)
}

/// Whether the engine runs it rather than `execute_tool`.
pub fn engine(tool: &str) -> bool {
    of(tool).is_some_and(|p| p.engine)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    /// Every tool offered to the model has a row, and every row a tool. A tool
    /// added without one would inherit whatever the dispatcher allowed.
    #[test]
    fn every_tool_has_exactly_one_row() {
        let offered: HashSet<String> =
            crate::syn::tools::get_tool_definitions().into_iter().map(|d| d.function.name).collect();
        let mut rows = HashSet::new();
        for p in POLICIES {
            assert!(rows.insert(p.name), "`{}` has two rows", p.name);
            assert!(offered.contains(p.name), "`{}` has a row but is not offered any more", p.name);
        }
        let missing: Vec<&String> = offered.iter().filter(|t| !rows.contains(t.as_str())).collect();
        assert!(missing.is_empty(), "offered with no row: {missing:?}");
    }

    /// A row in the group the toolset puts it in — there is one place that
    /// says which group, and it is here.
    #[test]
    fn the_toolset_groups_by_the_row() {
        for p in POLICIES {
            assert_eq!(crate::syn::toolset::group_of(p.name), p.group.group(), "{}", p.name);
        }
    }

    /// What the rows may never say, whatever a later edit wants.
    #[test]
    fn the_rows_keep_the_rules() {
        for p in POLICIES {
            let n = p.name;
            // A helper reads and looks things up; it changes nothing.
            if p.helper {
                assert!(matches!(p.power, Power::Read | Power::Browse), "{n}: a helper that writes");
            }
            // Telegram has no browser and cannot reshape a vault.
            if p.telegram {
                assert!(matches!(p.power, Power::Read | Power::Write), "{n} on Telegram");
            }
            // Nobody watches a routine, so it may only make new things.
            if p.routine && p.power == Power::Write {
                assert_eq!(p.after_reading, AfterReading::Allow, "{n}: a routine that changes what was there");
            }
            // Reshaping a kind is never done after reading, nor by a helper.
            if p.power == Power::Structural {
                assert!(p.after_reading == AfterReading::Refuse && !p.helper, "{n}");
            }
            // Only a change to the vault can be held: a read has nothing to
            // hold, and what the engine runs is not a change.
            if p.after_reading == AfterReading::Stage {
                assert!(p.power == Power::Write && !p.engine, "{n}");
            }
            // Whatever reads outside words is a read.
            if p.outside_words {
                assert!(matches!(p.power, Power::Read | Power::Browse | Power::MachineFiles), "{n}");
            }
            if p.at_the_computer {
                assert!(p.app && !p.telegram && !p.routine, "{n}");
            }
        }
    }

    /// Changing or removing the user's work is refused after reading — the
    /// whole point of taint. These are the tools that do that.
    #[test]
    fn edits_are_refused_after_reading() {
        for tool in [
            "update_node", "trash_node", "remember", "restore_node", "restore_version", "edit_board",
            "table_rows", "create_transaction", "update_transaction", "delete_transaction", "run_recipe",
            "rename_field", "delete_field", "rename_kind", "delete_kind",
        ] {
            assert!(!after_reading(tool), "{tool}");
        }
        assert!(!after_reading("connector__jira__create_issue"), "a connector tool is never in the table");
    }

    /// Of those, the ones a person can be shown and asked about are held;
    /// a recipe (the union of its steps) and reshaping a kind are not.
    #[test]
    fn edits_after_reading_are_held_except_the_unshowable() {
        for tool in [
            "update_node", "trash_node", "remember", "restore_node", "restore_version", "edit_board",
            "table_rows", "create_transaction", "update_transaction", "delete_transaction",
        ] {
            assert!(staged_after_reading(tool), "{tool}");
        }
        for tool in ["run_recipe", "rename_field", "delete_field", "rename_kind", "delete_kind", "query_nodes", "create_node"] {
            assert!(!staged_after_reading(tool), "{tool}");
        }
        assert!(!staged_after_reading("connector__jira__create_issue"));
    }

    /// The tools an app's PIN hides.
    #[test]
    fn a_locked_app_hides_its_tools() {
        assert_eq!(lock(crate::syn::staging::TOOL), Some("finance"));
        assert_eq!(lock("create_transaction"), Some("finance"));
        assert_eq!(lock("write_spreadsheet"), Some("file"));
        assert_eq!(lock("draw_board"), Some("whiteboard"));
        assert_eq!(lock("safe_request"), Some("safe"));
        assert_eq!(lock("query_nodes"), None);
    }

    /// Finding files on the Mac: at the Mac, asked about, and tainting. Its status
    /// goes wherever a read goes, and does neither.
    #[test]
    fn the_machine_is_looked_at_from_the_machine() {
        assert_eq!(on("machine_find", Surface::App), Some(true));
        assert_eq!(on("machine_find", Surface::Telegram), Some(false));
        assert_eq!(on("machine_find", Surface::Routine), Some(false));
        assert_eq!(helper("machine_find"), Some(false));
        assert!(outside_words("machine_find"));
        assert!(after_reading("machine_find"));
        assert_eq!(capability("machine_find", &serde_json::json!({})), Some(Capability::MachineFiles));

        for surface in [Surface::App, Surface::Telegram, Surface::Routine] {
            assert_eq!(on("machine_status", surface), Some(true), "{surface:?}");
        }
        assert!(!outside_words("machine_status"));
        assert_eq!(capability("machine_status", &serde_json::json!({})), Some(Capability::VaultRead));
        assert_eq!(lock("machine_find"), None);
        // On this Mac's screen, so only at it: not from the phone, a routine or
        // a helper. Asked once, as finding is, and on after reading.
        for tool in ["machine_reveal", "machine_open"] {
            assert_eq!(on(tool, Surface::App), Some(true), "{tool}");
            assert_eq!(on(tool, Surface::Telegram), Some(false), "{tool}");
            assert_eq!(on(tool, Surface::Routine), Some(false), "{tool}");
            assert_eq!(helper(tool), Some(false), "{tool}");
            assert!(after_reading(tool), "{tool}");
            assert!(!outside_words(tool), "{tool}");
            assert_eq!(capability(tool, &serde_json::json!({ "path": "x" })), Some(Capability::MachineFiles), "{tool}");
        }
    }

    /// The room: wherever the person is, the phone and their routines
    /// included, never a helper, asked about as its own switch, open after
    /// reading. Keeping a file is a write the Files lock hides.
    #[test]
    fn the_room_goes_where_the_person_is() {
        for tool in crate::syn::tools::ROOM_TOOLS {
            for surface in [Surface::App, Surface::Telegram, Surface::Routine] {
                assert_eq!(on(tool, surface), Some(true), "{tool} {surface:?}");
            }
            assert_eq!(helper(tool), Some(false), "{tool}");
            assert!(after_reading(tool), "{tool}");
            assert!(engine(tool), "{tool}");
            assert!(!outside_words(tool), "{tool}: its taint is the room's mark, not the row's");
        }
        for tool in [ROOM_RUN, ROOM_READ, ROOM_WRITE, ROOM_EDIT, ROOM_TAKE, ROOM_START, ROOM_POLL, ROOM_STOP] {
            assert_eq!(capability(tool, &serde_json::json!({})), Some(Capability::Cell), "{tool}");
        }
        assert_eq!(capability(ROOM_KEEP, &serde_json::json!({})), Some(Capability::VaultWrite));
        assert_eq!(lock(ROOM_KEEP), Some("file"));
    }

    /// Changing real files is the app's alone, at the computer (D4).
    #[test]
    fn a_rehearsal_is_only_ever_at_the_computer() {
        for tool in [ROOM_REHEARSE, ROOM_PROPOSE] {
            assert_eq!(on(tool, Surface::App), Some(true));
            assert_eq!(on(tool, Surface::Telegram), Some(false), "{tool}");
            assert_eq!(on(tool, Surface::Routine), Some(false), "{tool}");
            assert_eq!(capability(tool, &serde_json::json!({})), Some(Capability::Cell));
            assert!(engine(tool) && helper(tool) == Some(false));
        }
    }

    /// A folder: a new one is its own question, one already open is the room's.
    #[test]
    fn a_new_folder_is_asked_for_and_an_open_one_is_the_rooms() {
        assert_eq!(capability(ROOM_DOOR, &serde_json::json!({})), Some(Capability::Door));
        assert_eq!(capability(ROOM_DOOR, &serde_json::json!({ "door": " " })), Some(Capability::Door));
        assert_eq!(capability(ROOM_DOOR, &serde_json::json!({ "door": "Taxes" })), Some(Capability::Cell));
        assert_eq!(capability(ROOM_DOOR, &serde_json::json!({ "list": true })), Some(Capability::Cell));
        assert!(after_reading(ROOM_DOOR) && engine(ROOM_DOOR) && helper(ROOM_DOOR) == Some(false));
        // Sent wherever the room goes; asking for a new one away from the app is
        // the gate's to refuse (`gate::a_folder_is_asked_for_each_time_and_only_at_the_app`).
        for surface in [Surface::App, Surface::Telegram, Surface::Routine] {
            assert_eq!(on(ROOM_DOOR, surface), Some(true), "{surface:?}");
        }
    }

    #[test]
    fn a_draft_from_a_spec_reads_its_host() {
        assert_eq!(
            capability(DRAFT_TOOL, &serde_json::json!({ "openapi_url": "https://api.example/openapi.json" })),
            Some(Capability::NetRead { domain: "api.example".into() })
        );
        assert_eq!(capability(DRAFT_TOOL, &serde_json::json!({ "yaml": "id: x" })), Some(Capability::VaultWrite));
    }
}

