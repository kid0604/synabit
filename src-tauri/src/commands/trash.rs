//! Deleting a node without destroying it.
//!
//! `delete_node_file` removes the file. That is the right primitive and the
//! wrong default: a capture inbox is where half-formed thoughts live, and a
//! misplaced click on a small icon is the single fastest way to lose one.
//! Losing one is also the fastest way to lose the user — nobody returns to
//! a box that ate an idea.
//!
//! So a delete moves the file into `.trash/` instead. Two facts make that
//! cheap rather than clever:
//!
//! - the vault scanner already skips every directory whose name begins with
//!   a dot, so a file in `.trash/` disappears from the index by itself;
//! - a rename within one filesystem is atomic, so there is no window where
//!   the note exists in neither place.
//!
//! A delete that arrives from another device lands here too
//! (`sync::core::apply::apply_delete_payload`), so the Trash panel holds what
//! was deleted anywhere, not only what was deleted on this device.
//!
//! # Restoring, and why it is not a race with sync
//!
//! Sync detects a deletion by noticing that a tracked path no longer holds a
//! file (`sync::core::change::detect_deletions`), so once a sync has run, a
//! tombstone for the document is on its way to every other device.
//! `restore_from_trash` brings the file back under the identity it already
//! carries anyway, because a tombstone and a later upsert of the same document
//! are not competing: every device replays the mailbox in sequence order, so
//! the restore — pushed after the tombstone — is applied after it everywhere.
//! A restore before any sync ran never let the path look empty, and no
//! tombstone is sent at all. See `restore_from_trash` for the one case where
//! the identity cannot come back.
//!
//! The quick undo the user gets is upstream of here: the front end holds the
//! deletion for a few seconds and touches nothing at all until the window
//! closes. Undo is cancelling a timer. If the app quits inside that window the
//! deletion simply never happens, which is the safe direction to fail in.

use std::path::{Path, PathBuf};

use crate::db::DbState;
use crate::error::{logged, AppResult};
use crate::path_utils;

/// Where deleted files go. Leading dot, so the scanner ignores it.
const TRASH_DIR: &str = ".trash";

/// A free path inside the trash for something being deleted.
///
/// The original relative path is preserved underneath, so what is in there
/// stays legible to a person opening the vault in a file manager. A name
/// already taken gains a counter rather than overwriting: a trash that
/// destroys the thing it is holding would be worse than no trash.
fn free_trash_path(vault: &Path, rel_path: &str) -> PathBuf {
    let base = vault.join(TRASH_DIR).join(rel_path);
    if !base.exists() {
        return base;
    }

    let stem = base
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .to_string();
    let ext = base.extension().map(|e| e.to_string_lossy().to_string());
    let parent = base.parent().map(Path::to_path_buf).unwrap_or_default();

    for n in 1..1000 {
        let name = match &ext {
            Some(ext) => format!("{stem} ({n}).{ext}"),
            None => format!("{stem} ({n})"),
        };
        let candidate = parent.join(name);
        if !candidate.exists() {
            return candidate;
        }
    }
    base
}

/// Date a file in the trash by when it arrived there.
///
/// The trash has no record of its own: `list_trash` reports a file's
/// modification time as when it was deleted, and `purge_trash` ages files out
/// by it. A rename keeps the time of the last edit, so a note untouched for
/// two months arrived already past the 30-day purge and was destroyed at the
/// next launch — a trash that empties itself of exactly the old notes nobody
/// would notice going. Best effort: failing to stamp is no reason to fail the
/// delete, which has already happened.
fn stamp_deleted_now(path: &Path) {
    let stamped = std::fs::File::options()
        .write(true)
        .open(path)
        .and_then(|f| f.set_modified(std::time::SystemTime::now()));
    if let Err(e) = stamped {
        log::warn!("trash: could not date '{}': {}", path.display(), e);
    }
}

/// Move a node into the vault's trash and drop it from the index.
///
/// Returns the trash-relative path, so a caller can tell the user where the
/// thing went rather than just asserting it is safe.
#[tauri::command]
pub fn trash_node_file(
    state: tauri::State<'_, DbState>,
    vault_path: String,
    rel_path: String,
) -> AppResult<String> {
    let db = state.lock().unwrap_or_else(|e| e.into_inner());
    apply_trash(&db, &vault_path, &rel_path)
}

/// The move itself, over a plain connection.
///
/// Split from the command so the tests drive *this* — the code that runs —
/// rather than checking the path helper and the database deletes separately
/// and hoping the command joins them up correctly.
pub(crate) fn apply_trash(
    db: &crate::db::DbBridge,
    vault_path: &str,
    rel_path: &str,
) -> AppResult<String> {
    let abs_path = path_utils::resolve_safe_path(vault_path, rel_path)?;
    let vault = Path::new(vault_path);

    // Where it landed, not where it was headed: `free_trash_path` steps aside
    // for a name already taken, and an Undo that restores the path it was
    // given would bring back the copy trashed the time before.
    let mut landed = format!("{TRASH_DIR}/{rel_path}");
    if abs_path.exists() {
        let target = free_trash_path(vault, rel_path);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        // Same filesystem, so this is a rename rather than a copy: atomic,
        // and instant regardless of how large an attachment the cap carries.
        std::fs::rename(&abs_path, &target)?;
        stamp_deleted_now(&target);
        if let Ok(rel) = target.strip_prefix(vault) {
            landed = rel.to_string_lossy().replace('\\', "/");
        }
    }

    logged("trash node", rel_path, db.delete_node(rel_path));
    crate::commands::nodes::delete_node_edges_for(db, rel_path);
    db.delete_search_entry(rel_path);

    // `DELETE ... WHERE id = ?` reports success when it matches nothing, and a
    // file that reappears seconds after being deleted looks identical whether
    // the row was never dropped or something put it back. Say which, once, at
    // the only point where both facts are still in hand.
    let row_survived = db.get_node(rel_path).ok().flatten().is_some();
    let file_survived = abs_path.exists();
    if row_survived || file_survived {
        log::warn!(
            "trash '{}': row still present = {}, file still at its old path = {}",
            rel_path,
            row_survived,
            file_survived
        );
    } else {
        log::info!("trash '{}': moved and de-indexed", rel_path);
    }

    Ok(landed)
}

/// Where the Files app puts what it deletes, under the same trash.
///
/// A subdirectory rather than the trash root because the two are holding
/// different kinds of thing. Everything else in `.trash/` is a node file, and
/// `list_trash` parses every file it finds as one to say what it was; asked to
/// describe a JPEG it would produce an entry with no title and no type. Keeping
/// assets in their own subtree lets that listing skip them while `purge_trash`,
/// which only reads modification times, still ages them out for free.
const ASSET_TRASH_SUBDIR: &str = "files";

/// Move a file the Files app is deleting into the vault trash.
///
/// Separate from `apply_trash` because the input is a different shape: that one
/// takes a vault-relative node path and de-indexes the row behind it, while a
/// file the user added as a source may sit anywhere on the disk and has no node
/// file to speak of. Only the bytes move here; the caller owns the index.
///
/// The absolute path is preserved underneath `.trash/files/` with its root
/// marker stripped, for the same reason node paths are preserved: somebody
/// opening the vault in a file manager should be able to see where a thing came
/// from without consulting the app.
pub(crate) fn trash_asset(vault_path: &str, abs_path: &Path) -> AppResult<String> {
    let vault = Path::new(vault_path);
    let rel = format!("{ASSET_TRASH_SUBDIR}/{}", trail_of(abs_path));
    let target = free_trash_path(vault, &rel);

    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)?;
    }

    // A rename is atomic and instant, and it is what happens whenever the file
    // is already inside the vault. It is also the one thing that cannot work
    // when a source folder lives on another volume — an external drive, a
    // network mount — because a rename cannot cross a filesystem boundary.
    // Copying then removing is slower and briefly leaves two copies, which is
    // the safe direction to fail in: an interrupted copy loses nothing.
    if std::fs::rename(abs_path, &target).is_err() {
        std::fs::copy(abs_path, &target)?;
        std::fs::remove_file(abs_path)?;
    }
    stamp_deleted_now(&target);

    // Where it landed, not where it was headed. `free_trash_path` steps aside
    // for a name already taken, so on the second delete of the same file these
    // two differ — and reporting the intended path would point the caller at
    // the copy trashed earlier.
    Ok(target
        .strip_prefix(vault)
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|_| format!("{TRASH_DIR}/{rel}")))
}

/// An absolute path rewritten as something that can hang below a directory.
///
/// `Path::join` throws away everything to its left when the argument is
/// absolute, so `/Users/a/photo.jpg` joined onto the trash *is* the original
/// path and the move would be a no-op onto itself. Dropping the root prefix —
/// the leading separator on Unix, the `C:\` on Windows — makes it a trail
/// instead, which is what keeps the original location readable.
fn trail_of(abs_path: &Path) -> String {
    let trail: Vec<String> = abs_path
        .components()
        .filter_map(|c| match c {
            std::path::Component::Normal(part) => Some(part.to_string_lossy().to_string()),
            // A drive letter arrives as `C:`, and a colon is not a legal
            // filename character on the platform it comes from.
            std::path::Component::Prefix(p) => {
                let raw = p.as_os_str().to_string_lossy().replace([':', '\\'], "");
                (!raw.is_empty()).then_some(raw)
            }
            _ => None,
        })
        .collect();

    if trail.is_empty() {
        "unnamed".to_string()
    } else {
        trail.join("/")
    }
}

// ─── Syn conversations ──────────────────────────────────────

// A conversation is not a node — it is JSON in `Syn/`, with no frontmatter
// and no row in the index — but it is the user's words all the same, and a
// delete of it should be what a delete is everywhere else: gone from the
// vault and from sync, and back with Restore for 30 days. Before this it was
// `remove_file`, so the conversation was the one thing in the app a stray
// click could lose for good.
//
// Its runs go with it, because they are what its turns did — the question as
// typed, every tool call, every page read in full — and leaving them in
// `Syn/runs` kept all of that syncing after the words were "deleted" (see
// `syn::run::delete_runs_of`). They travel in a folder beside it,
// `<name>.runs/`, keeping their paths under `Syn/runs`, so Restore can put
// them back and Delete forever can take them with it. The Trash lists the
// conversation once; its runs are not something to restore on their own.

/// The folder that holds a trashed conversation's runs.
fn runs_beside(conversation_in_trash: &Path) -> PathBuf {
    let stem = conversation_in_trash
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .to_string();
    conversation_in_trash.with_file_name(format!("{stem}.runs"))
}

/// Whether a path in the trash, relative to it, is where a conversation sits:
/// a `.json` straight inside `Syn/`.
fn is_conversation_slot(original_path: &str) -> bool {
    original_path
        .strip_prefix("Syn/")
        .is_some_and(|rest| !rest.contains('/') && rest.ends_with(".json"))
}

/// Run files in the trash: a conversation's, in the folder beside it, or one
/// a sync from another device trashed on its own. Neither is listed.
fn is_run_file(original_path: &str) -> bool {
    let Some(rest) = original_path.strip_prefix("Syn/") else {
        return false;
    };
    rest.starts_with("runs/")
        || rest
            .split('/')
            .next()
            .is_some_and(|first| first.ends_with(".runs") && rest.contains('/'))
}

/// Move a conversation and its runs into the trash, and report where it landed.
pub(crate) fn trash_conversation(vault_path: &str, id: &str) -> AppResult<String> {
    use crate::syn::{conversation, run};

    let vault = Path::new(vault_path);
    let rel = conversation::conversation_rel_path(id);
    let source = path_utils::resolve_safe_path(vault_path, &rel)?;

    if !source.exists() {
        // Already gone — deleted by hand, or by a sync. There is nothing to
        // restore its runs beside, so they go the old way rather than linger.
        run::delete_runs_of(vault_path, id)?;
        conversation::drop_from_index(vault_path, id)?;
        return Ok(format!("{TRASH_DIR}/{rel}"));
    }

    // Read before anything moves: `runs_of` reads the runs folder.
    let runs = run::runs_of(vault_path, id)?;

    let target = free_trash_path(vault, &rel);
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::rename(&source, &target)?;
    stamp_deleted_now(&target);

    let runs_dir = vault.join("Syn").join("runs");
    let beside = runs_beside(&target);
    for run_id in &runs {
        for file in run::files_of(run_id) {
            let from = runs_dir.join(&file);
            if !from.is_file() {
                continue;
            }
            let to = beside.join(&file);
            if let Some(parent) = to.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::rename(&from, &to)?;
            stamp_deleted_now(&to);
        }
    }

    conversation::drop_from_index(vault_path, id)?;

    let landed = target
        .strip_prefix(vault)
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|_| format!("{TRASH_DIR}/{rel}"));
    log::info!("trash: conversation '{}' with {} run(s) to '{}'", id, runs.len(), landed);
    Ok(landed)
}

/// Put a trashed conversation back in `Syn/`, with its runs, if that is what
/// `trash_path` holds. `None` when it is something else, for the node restore.
///
/// Under its own id, read from the file: the trash may have named it
/// `<id> (1).json`. The index picks it up at the next listing, as it does a
/// conversation that arrives by sync. A conversation already back under that
/// id — sync brought it back from a device that kept it — is not overwritten.
fn restore_conversation(vault_path: &str, trash_path: &str) -> AppResult<Option<String>> {
    use crate::syn::conversation;

    let Some(original) = trash_path.strip_prefix(&format!("{TRASH_DIR}/")) else {
        return Ok(None);
    };
    if !is_conversation_slot(original) {
        return Ok(None);
    }
    let source = path_utils::resolve_safe_path(vault_path, trash_path)?;
    let Some((id, _)) = conversation::id_and_title_of(&source) else {
        return Ok(None);
    };

    let target_rel = conversation::conversation_rel_path(&id);
    let target = path_utils::resolve_safe_path(vault_path, &target_rel)?;
    if target.exists() {
        return Err(crate::error::AppError::General(
            "This conversation is already back in Syn".into(),
        ));
    }
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::rename(&source, &target)?;

    let beside = runs_beside(&source);
    if beside.is_dir() {
        let runs_dir = Path::new(vault_path).join("Syn").join("runs");
        for entry in walkdir::WalkDir::new(&beside)
            .into_iter()
            .filter_map(Result::ok)
            .filter(|e| e.file_type().is_file())
        {
            let Ok(rel) = entry.path().strip_prefix(&beside) else { continue };
            let to = runs_dir.join(rel);
            // A run already there is the same run, back by sync; keep it.
            if to.exists() {
                continue;
            }
            if let Some(parent) = to.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::rename(entry.path(), &to)?;
        }
        if let Err(e) = std::fs::remove_dir_all(&beside) {
            log::warn!("trash: could not clear '{}': {}", beside.display(), e);
        }
    }
    log::info!("trash: restored conversation '{}' from '{}'", id, trash_path);
    Ok(Some(target_rel))
}

/// Delete anything that has been sitting in the trash longer than
/// `max_age_days`, and report how many files went.
///
/// A trash nobody empties is just a slow disk leak, and on a phone the vault
/// lives in app storage where space is not the user's to spare.
#[tauri::command]
pub fn purge_trash(vault_path: String, max_age_days: u64) -> AppResult<usize> {
    let trash = Path::new(&vault_path).join(TRASH_DIR);
    if !trash.exists() {
        return Ok(0);
    }

    let max_age = std::time::Duration::from_secs(max_age_days * 24 * 60 * 60);
    let now = std::time::SystemTime::now();
    let mut removed = 0;

    for entry in walkdir::WalkDir::new(&trash)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_file())
    {
        let Ok(meta) = entry.metadata() else { continue };
        let Ok(modified) = meta.modified() else {
            continue;
        };
        let Ok(age) = now.duration_since(modified) else {
            continue;
        };

        if age > max_age && std::fs::remove_file(entry.path()).is_ok() {
            removed += 1;
        }
    }

    if removed > 0 {
        log::info!("trash: purged {removed} file(s) older than {max_age_days} days");
    }
    Ok(removed)
}

/// One thing sitting in the trash.
#[derive(serde::Serialize, Debug, Clone)]
pub struct TrashEntry {
    /// Path within the vault, `.trash/...`, which identifies it to the other commands.
    pub trash_path: String,
    /// Where it came from, so the list can say what it was rather than where it is.
    pub original_path: String,
    pub title: String,
    pub node_type: String,
    /// When it was moved here, as milliseconds since the epoch.
    pub deleted_at: i64,
    pub size: u64,
}

/// What is currently in the trash, newest first.
#[tauri::command]
pub fn list_trash(vault_path: String) -> AppResult<Vec<TrashEntry>> {
    let trash = Path::new(&vault_path).join(TRASH_DIR);
    if !trash.exists() {
        return Ok(Vec::new());
    }

    let mut entries = Vec::new();
    for entry in walkdir::WalkDir::new(&trash)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_file())
    {
        let Ok(rel) = entry.path().strip_prefix(&trash) else {
            continue;
        };
        let original_path = rel.to_string_lossy().replace('\\', "/");

        // Assets deleted by the Files app live here too, and nothing below
        // parses them into anything a person would recognise. See
        // `ASSET_TRASH_SUBDIR`.
        if original_path.starts_with(&format!("{ASSET_TRASH_SUBDIR}/")) {
            continue;
        }
        // A conversation's runs are restored and removed with it; see
        // `trash_conversation`.
        if is_run_file(&original_path) {
            continue;
        }
        let meta = entry.metadata().ok();
        let deleted_at = meta
            .as_ref()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);

        // A conversation is JSON, not a node; its title is in the file.
        if is_conversation_slot(&original_path) {
            if let Some((_, title)) = crate::syn::conversation::id_and_title_of(entry.path()) {
                entries.push(TrashEntry {
                    trash_path: format!("{TRASH_DIR}/{original_path}"),
                    original_path,
                    title,
                    node_type: "conversation".into(),
                    deleted_at,
                    size: meta.map(|m| m.len()).unwrap_or(0),
                });
                continue;
            }
        }

        // Parsed rather than guessed from the filename: tasks and notes are
        // named with a UUID, so the filename says nothing a person can read.
        let parsed = crate::utils::node_parser::parse_file_to_node(
            &trash.to_string_lossy(),
            entry.path(),
        );

        entries.push(TrashEntry {
            trash_path: format!("{TRASH_DIR}/{original_path}"),
            original_path,
            title: parsed
                .as_ref()
                .map(|n| n.title.clone())
                .unwrap_or_else(|| {
                    entry.path().file_name().unwrap_or_default().to_string_lossy().to_string()
                }),
            node_type: parsed.map(|n| n.node_type).unwrap_or_default(),
            deleted_at,
            size: meta.map(|m| m.len()).unwrap_or(0),
        });
    }

    entries.sort_by(|a, b| b.deleted_at.cmp(&a.deleted_at));
    Ok(entries)
}

/// Where a trashed file would go back to, guaranteed not to overwrite anything.
fn restore_target(vault: &Path, trash_path: &str) -> AppResult<String> {
    let original = trash_path
        .strip_prefix(&format!("{TRASH_DIR}/"))
        .ok_or_else(|| crate::error::AppError::InvalidPath("not a trash path".into()))?;
    Ok(crate::commands::nodes::free_node_path(vault, original))
}

/// Put something back, as the node it was.
///
/// The file keeps the `node_id` it carried into the trash, which is what its
/// version history, its backlinks and its sync document are all keyed by. A
/// restore that dropped it — as this once did, to stay clear of the tombstone
/// — brought back the text and orphaned everything else: the history stayed
/// filed under an id nothing held, and every link to the note pointed at it.
/// The tombstone was never a threat; see the module comment.
///
/// The one exception is an identity something else now holds. Sync may have
/// brought the document back while this copy sat in the trash — another
/// device kept an edit the delete would have destroyed, and republished it —
/// so the note is already live under that id. Two files claiming one id are
/// one document to sync, overwriting each other's queued work, so this copy
/// comes back as a new document instead: the live one owns the history and
/// the links.
#[tauri::command]
pub fn restore_from_trash<R: tauri::Runtime>(
    app_handle: tauri::AppHandle<R>,
    state: tauri::State<'_, DbState>,
    vault_path: String,
    trash_path: String,
) -> AppResult<String> {
    let source = path_utils::resolve_safe_path(&vault_path, &trash_path)?;
    if !source.is_file() {
        return Err(crate::error::AppError::InvalidPath(
            "nothing at that path in the trash".into(),
        ));
    }
    if let Some(restored) = restore_conversation(&vault_path, &trash_path)? {
        return Ok(restored);
    }

    let vault = Path::new(&vault_path);
    let target_rel = restore_target(vault, &trash_path)?;
    let target = path_utils::resolve_safe_path(&vault_path, &target_rel)?;
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::rename(&source, &target)?;

    let parsed = crate::utils::node_parser::parse_file_to_node(&vault_path, &target);
    let title = parsed
        .as_ref()
        .map(|n| n.title.clone())
        .unwrap_or_else(|| "Untitled".to_string());
    let node_type = parsed
        .as_ref()
        .map(|n| n.node_type.clone())
        .unwrap_or_else(|| "note".to_string());
    let carried_id = parsed.as_ref().and_then(|n| {
        n.properties
            .get("node_id")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .map(str::to_string)
    });

    // Before the lock: this takes the same mutex itself.
    let vault_id =
        crate::sync::core::identity::load_or_register_vault_identity(&app_handle, &vault_path)?
            .vault_id
            .to_string();
    let taken = carried_id.as_deref().is_some_and(|id| {
        let db = state.lock().unwrap_or_else(|e| e.into_inner());
        identity_in_use(&db, &vault_id, vault, id, &target_rel)
    });
    if taken {
        log::warn!(
            "trash: '{}' carries an identity a live note now holds; restoring it as a new one",
            trash_path
        );
    }

    // Through the ordinary write, so the index, the search entry, the edges
    // and the CRDT document are all set up the way any other file's are. An
    // empty property set keeps what the file says, `node_id` included; `null`
    // removes it so a fresh one is minted. The body is left alone — `None`
    // means "keep what is there". `write_node_inner` rather than the command
    // it wraps: the command is fixed to one runtime, and this has to be
    // callable from the assistant's tools, which are generic so they can be
    // tested at all.
    let properties = if taken {
        serde_json::json!({ "node_id": null })
    } else {
        serde_json::json!({})
    };
    crate::commands::nodes::write_node_inner(
        &app_handle,
        &state,
        vault_path,
        target_rel.clone(),
        title,
        node_type,
        properties,
        None,
    )?;

    // Links to the note by its id need nothing: edges are recorded against
    // stable ids, and trashing removed only the note's own outgoing ones. But
    // a note re-indexed while this one was gone resolved its link to a
    // placeholder, and nothing re-reads it now that the target is back.
    {
        let db = state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(node) = db.get_node(&target_rel).ok().flatten() {
            logged(
                "re-link restored node",
                &target_rel,
                db.adopt_ghost_edges(&names_links_use(&node), node.stable_id())
                    .map(|_| ()),
            );
        }
    }

    log::info!("trash: restored '{}' as '{}'", trash_path, target_rel);
    Ok(target_rel)
}

/// Whether a live file other than `rel_path` already holds identity `id`.
///
/// Asked of both places an identity is recorded — the sync path map and the
/// index — and believed only when the file named is still on disk, so a row
/// left over from something deleted outside the app cannot cost the restored
/// note its history.
fn identity_in_use(
    db: &crate::db::DbBridge,
    vault_id: &str,
    vault: &Path,
    id: &str,
    rel_path: &str,
) -> bool {
    let live = |path: &str| path != rel_path && vault.join(path).is_file();
    let mapped = db
        .get_path_by_node_id(vault_id, id)
        .ok()
        .flatten()
        .is_some_and(|p| live(&p));
    if mapped {
        return true;
    }
    let indexed: Vec<String> = db
        .conn()
        .prepare("SELECT id FROM nodes WHERE stable_id = ?1")
        .and_then(|mut stmt| {
            stmt.query_map([id], |row| row.get::<_, String>(0))
                .map(|rows| rows.flatten().collect())
        })
        .unwrap_or_default();
    indexed.iter().any(|p| live(p))
}

/// The names a link to `node` could have been written with, spelled the way
/// the resolver spells a placeholder for one it could not find: lowercased,
/// and `ghost:`-prefixed by `adopt_ghost_edges`. See
/// `graph_parser::NodeResolver::resolve`.
fn names_links_use(node: &crate::models::node::NodeMetadata) -> Vec<String> {
    let path = node.id.to_lowercase();
    let without_ext = path
        .rsplit_once('.')
        .map(|(stem, _)| stem.to_string())
        .unwrap_or_else(|| path.clone());
    let file_stem = without_ext
        .rsplit_once('/')
        .map(|(_, name)| name.to_string())
        .unwrap_or_else(|| without_ext.clone());
    let file_name = path.rsplit('/').next().unwrap_or_default().to_string();
    let mut names = vec![
        node.title.to_lowercase(),
        path,
        without_ext,
        file_stem,
        file_name,
    ];
    names.retain(|n| !n.trim().is_empty());
    names.sort();
    names.dedup();
    names
}

/// Remove one thing from the trash for good.
#[tauri::command]
pub fn delete_trash_entry(vault_path: String, trash_path: String) -> AppResult<()> {
    let target = path_utils::resolve_safe_path(&vault_path, &trash_path)?;
    if !target.is_file() {
        return Ok(());
    }
    std::fs::remove_file(&target)?;
    // A conversation's runs go with it, for good too.
    let in_trash = trash_path.strip_prefix(&format!("{TRASH_DIR}/")).unwrap_or_default();
    let beside = runs_beside(&target);
    if is_conversation_slot(in_trash) && beside.is_dir() {
        std::fs::remove_dir_all(&beside)?;
    }
    log::info!("trash: permanently removed '{}'", trash_path);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::DbBridge;
    use crate::models::node::NodeMetadata;

    fn seed_file(vault: &Path, rel: &str, body: &str) {
        let path = vault.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, body).unwrap();
    }

    fn seed_row(db: &DbBridge, rel: &str) {
        db.upsert_node(&NodeMetadata {
            id: rel.to_string(),
            node_type: "quickcap".into(),
            title: "a cap".into(),
            content: "nội dung".into(),
            properties: serde_json::json!({}),
            created_at: "2026-01-01 00:00:00".into(),
            updated_at: "2026-01-01 00:00:00".into(),
            timestamp: 0,
            blocks: None,
        })
        .unwrap();
    }

    /// The whole flow, through the code the command actually runs: the file
    /// leaves its path, the bytes survive, and the index forgets it.
    #[test]
    fn moves_the_file_and_drops_the_row() {
        let dir = tempfile::tempdir().unwrap();
        let db = DbBridge::new_in_memory_full().unwrap();
        let vault = dir.path().to_string_lossy().to_string();
        seed_file(dir.path(), "QuickCaps/a.md", "ý tưởng quan trọng");
        seed_row(&db, "QuickCaps/a.md");

        let landed = apply_trash(&db, &vault, "QuickCaps/a.md").unwrap();

        assert_eq!(landed, ".trash/QuickCaps/a.md");
        assert!(
            !dir.path().join("QuickCaps/a.md").exists(),
            "the file must leave the path sync watches"
        );
        assert_eq!(
            std::fs::read_to_string(dir.path().join(".trash/QuickCaps/a.md")).unwrap(),
            "ý tưởng quan trọng",
            "the bytes have to survive, or this is just a delete"
        );
        assert!(
            db.get_nodes_by_type("quickcap").unwrap().is_empty(),
            "a trashed cap must not come back on the next read"
        );
    }

    /// A note last edited long ago is deleted today. The trash ages things by
    /// when they arrived, or the 30-day purge takes it at the next launch.
    #[test]
    fn an_old_note_is_dated_by_when_it_was_trashed() {
        let dir = tempfile::tempdir().unwrap();
        let db = DbBridge::new_in_memory_full().unwrap();
        let vault = dir.path().to_string_lossy().to_string();
        seed_file(dir.path(), "Notes/old.md", "viết từ lâu");
        let ninety_days = std::time::Duration::from_secs(90 * 24 * 60 * 60);
        std::fs::File::options()
            .write(true)
            .open(dir.path().join("Notes/old.md"))
            .unwrap()
            .set_modified(std::time::SystemTime::now() - ninety_days)
            .unwrap();

        apply_trash(&db, &vault, "Notes/old.md").unwrap();

        assert_eq!(purge_trash(vault.clone(), 30).unwrap(), 0, "purged on arrival");
        let listed = list_trash(vault).unwrap();
        let age_ms = chrono::Utc::now().timestamp_millis() - listed[0].deleted_at;
        assert!(age_ms < 60_000, "dated {age_ms} ms ago");
    }

    /// A cap whose file is already gone still has to leave the index, or it
    /// reappears on every reload with nothing behind it.
    #[test]
    fn a_missing_file_still_clears_the_index() {
        let dir = tempfile::tempdir().unwrap();
        let db = DbBridge::new_in_memory_full().unwrap();
        seed_row(&db, "QuickCaps/gone.md");

        apply_trash(&db, &dir.path().to_string_lossy(), "QuickCaps/gone.md").unwrap();

        assert!(db.get_nodes_by_type("quickcap").unwrap().is_empty());
    }

    /// The original path is kept underneath, so the trash stays readable to
    /// a person rather than being a heap of unrelated filenames.
    #[test]
    fn keeps_the_original_path_inside_the_trash() {
        let dir = tempfile::tempdir().unwrap();
        let target = free_trash_path(dir.path(), "QuickCaps/a.md");
        assert_eq!(target, dir.path().join(".trash/QuickCaps/a.md"));
    }

    /// An absolute path has to become a trail before it can hang below the
    /// trash. `Path::join` discards everything to its left when the argument is
    /// absolute, so without this the "move" resolves to the file's own path and
    /// the delete silently does nothing.
    #[test]
    fn an_absolute_path_becomes_a_trail_rather_than_replacing_the_trash() {
        assert_eq!(trail_of(Path::new("/Users/anh/Ảnh/a.jpg")), "Users/anh/Ảnh/a.jpg");
        assert_eq!(trail_of(Path::new("/a.jpg")), "a.jpg");
        assert_eq!(trail_of(Path::new("/")), "unnamed");
    }

    /// The bytes of a file outside the vault have to survive the move, and the
    /// original location has to stay readable to a person opening `.trash/`.
    #[test]
    fn an_asset_keeps_its_bytes_and_its_original_location() {
        let vault_dir = tempfile::tempdir().unwrap();
        let source_dir = tempfile::tempdir().unwrap();
        let file = source_dir.path().join("ảnh.txt");
        std::fs::write(&file, "nội dung ảnh").unwrap();

        let landed = trash_asset(&vault_dir.path().to_string_lossy(), &file).unwrap();

        assert!(landed.starts_with(".trash/files/"), "got {landed}");
        assert!(landed.ends_with("ảnh.txt"), "got {landed}");
        assert!(!file.exists(), "the file must leave where it was");
        assert_eq!(
            std::fs::read_to_string(vault_dir.path().join(&landed)).unwrap(),
            "nội dung ảnh"
        );
    }

    /// Trashing the same name twice must not have the second copy destroy the
    /// first — the same rule the node trash follows.
    #[test]
    fn a_second_asset_of_the_same_name_does_not_overwrite_the_first() {
        let vault_dir = tempfile::tempdir().unwrap();
        let source_dir = tempfile::tempdir().unwrap();
        let file = source_dir.path().join("a.txt");

        std::fs::write(&file, "bản đầu").unwrap();
        let first = trash_asset(&vault_dir.path().to_string_lossy(), &file).unwrap();
        std::fs::write(&file, "bản sau").unwrap();
        let second = trash_asset(&vault_dir.path().to_string_lossy(), &file).unwrap();

        assert_ne!(first, second);
        assert_eq!(
            std::fs::read_to_string(vault_dir.path().join(&first)).unwrap(),
            "bản đầu",
            "the copy already in the trash must survive"
        );
    }

    /// `list_trash` parses everything it finds as a node to say what it was.
    /// A JPEG has no frontmatter, so left in the listing it would show up as an
    /// entry with no type — and restoring it would run it through the node
    /// writer. Assets stay out of that listing.
    #[test]
    fn trashed_assets_do_not_appear_in_the_node_trash_listing() {
        let vault_dir = tempfile::tempdir().unwrap();
        let source_dir = tempfile::tempdir().unwrap();
        let vault = vault_dir.path().to_string_lossy().to_string();
        let db = DbBridge::new_in_memory_full().unwrap();

        seed_file(vault_dir.path(), "QuickCaps/a.md", "một ghi chú");
        seed_row(&db, "QuickCaps/a.md");
        apply_trash(&db, &vault, "QuickCaps/a.md").unwrap();

        let asset = source_dir.path().join("ảnh.jpg");
        std::fs::write(&asset, "bytes").unwrap();
        trash_asset(&vault, &asset).unwrap();

        let listed = list_trash(vault).unwrap();
        assert_eq!(listed.len(), 1, "only the node belongs in this listing");
        assert_eq!(listed[0].original_path, "QuickCaps/a.md");
    }

    /// Deleting two caps that once had the same name must not have the
    /// second quietly destroy the first.
    #[test]
    fn never_overwrites_something_already_in_the_trash() {
        let dir = tempfile::tempdir().unwrap();
        seed_file(dir.path(), ".trash/QuickCaps/a.md", "bản đầu");

        let target = free_trash_path(dir.path(), "QuickCaps/a.md");

        assert_eq!(target, dir.path().join(".trash/QuickCaps/a (1).md"));
        assert_eq!(
            std::fs::read_to_string(dir.path().join(".trash/QuickCaps/a.md")).unwrap(),
            "bản đầu",
            "the file already in the trash must survive"
        );
    }

    #[test]
    fn keeps_counting_past_the_first_collision() {
        let dir = tempfile::tempdir().unwrap();
        seed_file(dir.path(), ".trash/QuickCaps/a.md", "một");
        seed_file(dir.path(), ".trash/QuickCaps/a (1).md", "hai");

        assert_eq!(
            free_trash_path(dir.path(), "QuickCaps/a.md"),
            dir.path().join(".trash/QuickCaps/a (2).md")
        );
    }

    /// The index has to forget it immediately, or the cap keeps appearing in
    /// lists and in search until the next full scan.
    #[test]
    fn drops_the_row_and_the_search_entry() {
        let db = DbBridge::new_in_memory_full().unwrap();
        seed_row(&db, "QuickCaps/a.md");
        db.upsert_search_entry(
            "QuickCaps/a.md",
            "quickcap",
            "a cap",
            "",
            "nội dung",
            "{}",
            None,
            "2026-01-01",
            "QuickCaps/a.md",
        );

        db.delete_node("QuickCaps/a.md").unwrap();
        db.delete_search_entry("QuickCaps/a.md");

        assert!(db.get_nodes_by_type("quickcap").unwrap().is_empty());
        let hits: i64 = db
            .conn()
            .query_row(
                "SELECT COUNT(*) FROM search_index WHERE item_id = ?1",
                ["QuickCaps/a.md"],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(hits, 0);
    }

    /// Both directions of the age test, without backdating a file: a
    /// just-deleted cap survives a 30-day purge, and the same cap does not
    /// survive one with no grace period at all.
    #[test]
    fn purge_spares_the_recent_and_takes_the_expired() {
        let dir = tempfile::tempdir().unwrap();
        let vault = dir.path().to_string_lossy().to_string();
        seed_file(dir.path(), ".trash/QuickCaps/fresh.md", "mới");

        assert_eq!(purge_trash(vault.clone(), 30).unwrap(), 0);
        assert!(dir.path().join(".trash/QuickCaps/fresh.md").exists());

        assert_eq!(purge_trash(vault, 0).unwrap(), 1);
        assert!(!dir.path().join(".trash/QuickCaps/fresh.md").exists());
    }

    #[test]
    fn purge_is_fine_with_no_trash_at_all() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            purge_trash(dir.path().to_string_lossy().to_string(), 30).unwrap(),
            0
        );
    }
}


#[cfg(test)]
mod trash_listing_tests {
    use super::*;
    use std::io::Write;

    fn vault_with(files: &[(&str, &str)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("temp dir");
        for (rel, contents) in files {
            let path = dir.path().join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).expect("mkdir");
            let mut f = std::fs::File::create(&path).expect("create");
            f.write_all(contents.as_bytes()).expect("write");
        }
        dir
    }

    #[test]
    fn an_empty_vault_has_an_empty_trash() {
        let dir = tempfile::tempdir().expect("temp dir");
        let listed = list_trash(dir.path().to_string_lossy().to_string()).expect("list");
        assert!(listed.is_empty());
    }

    /// A task's filename is a UUID, so the title has to come out of the file
    /// or the list is a column of hex nobody can act on.
    #[test]
    fn an_entry_reports_the_title_from_inside_the_file() {
        let dir = vault_with(&[(
            ".trash/Tasks/abc.md",
            "---\ntitle: Buy milk\ntype: task\n---\nbody\n",
        )]);
        let listed = list_trash(dir.path().to_string_lossy().to_string()).expect("list");
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].title, "Buy milk");
        assert_eq!(listed[0].node_type, "task");
    }

    #[test]
    fn an_entry_reports_where_it_came_from_and_where_it_is() {
        let dir = vault_with(&[(".trash/Tasks/abc.md", "---\ntitle: T\ntype: task\n---\n")]);
        let listed = list_trash(dir.path().to_string_lossy().to_string()).expect("list");
        assert_eq!(listed[0].original_path, "Tasks/abc.md");
        assert_eq!(listed[0].trash_path, ".trash/Tasks/abc.md");
    }

    #[test]
    fn a_file_that_does_not_parse_still_appears_named_after_itself() {
        let dir = vault_with(&[(".trash/Notes/broken.md", "\u{0}not really markdown")]);
        let listed = list_trash(dir.path().to_string_lossy().to_string()).expect("list");
        assert_eq!(listed.len(), 1);
        assert!(!listed[0].title.is_empty());
    }

    #[test]
    fn everything_in_the_trash_is_listed_however_deep() {
        let dir = vault_with(&[
            (".trash/Tasks/a.md", "---\ntitle: A\ntype: task\n---\n"),
            (".trash/Notes/work/q3/b.md", "---\ntitle: B\ntype: note\n---\n"),
        ]);
        let listed = list_trash(dir.path().to_string_lossy().to_string()).expect("list");
        assert_eq!(listed.len(), 2);
    }

    #[test]
    fn a_restore_target_is_the_original_path_when_it_is_free() {
        let dir = tempfile::tempdir().expect("temp dir");
        let target = restore_target(dir.path(), ".trash/Tasks/abc.md").expect("target");
        assert_eq!(target, "Tasks/abc.md");
    }

    /// Restoring must never overwrite a file that has taken the old name since.
    #[test]
    fn a_restore_target_steps_aside_for_a_file_already_there() {
        let dir = vault_with(&[("Tasks/abc.md", "something else")]);
        let target = restore_target(dir.path(), ".trash/Tasks/abc.md").expect("target");
        assert_ne!(target, "Tasks/abc.md");
        assert!(target.starts_with("Tasks/"));
    }

    #[test]
    fn a_path_outside_the_trash_is_not_restorable() {
        let dir = tempfile::tempdir().expect("temp dir");
        assert!(restore_target(dir.path(), "Tasks/abc.md").is_err());
    }

    #[test]
    fn removing_something_that_is_not_there_is_not_an_error() {
        let dir = tempfile::tempdir().expect("temp dir");
        let result = delete_trash_entry(
            dir.path().to_string_lossy().to_string(),
            ".trash/Tasks/gone.md".to_string(),
        );
        assert!(result.is_ok());
    }

    #[test]
    fn removing_an_entry_takes_the_file_with_it() {
        let dir = vault_with(&[(".trash/Tasks/a.md", "---\ntitle: A\ntype: task\n---\n")]);
        let vault = dir.path().to_string_lossy().to_string();
        delete_trash_entry(vault.clone(), ".trash/Tasks/a.md".to_string()).expect("delete");
        assert!(list_trash(vault).expect("list").is_empty());
    }
}

#[cfg(test)]
mod where_it_landed {
    use super::*;
    use crate::db::DbBridge;

    /// The second delete of the same path lands beside the first, and says
    /// so: an Undo restores what it is told, and must be told the right copy.
    #[test]
    fn a_second_delete_of_one_path_reports_its_own_copy() {
        let holder = tempfile::tempdir().unwrap();
        let vault = holder.path().join("vault");
        std::fs::create_dir_all(vault.join("Notes")).unwrap();
        let v = vault.to_string_lossy().to_string();
        let db = DbBridge::new_in_memory_full().unwrap();

        std::fs::write(vault.join("Notes/a.md"), "first").unwrap();
        assert_eq!(apply_trash(&db, &v, "Notes/a.md").unwrap(), ".trash/Notes/a.md");
        std::fs::write(vault.join("Notes/a.md"), "second").unwrap();
        let second = apply_trash(&db, &v, "Notes/a.md").unwrap();
        assert_eq!(second, ".trash/Notes/a (1).md");
        assert_eq!(std::fs::read_to_string(vault.join(&second)).unwrap(), "second");
    }
}

#[cfg(test)]
mod conversations_in_the_trash {
    use super::*;
    use crate::syn::{conversation, run};

    /// A vault under a plain name: `tempdir()` is dot-prefixed, and walks
    /// that skip dot directories would skip the vault itself.
    fn vault() -> (tempfile::TempDir, String) {
        let holder = tempfile::tempdir().expect("tempdir");
        let path = holder.path().join("vault");
        std::fs::create_dir_all(&path).expect("vault");
        (holder, path.to_string_lossy().to_string())
    }

    fn budget() -> run::Budget {
        run::Budget::from_settings(&crate::models::syn::SynSettings::default())
    }

    /// A conversation with one run of its own, and a run of somebody else's.
    fn seed(v: &str) -> (String, String, String) {
        let conv = conversation::create_conversation(v, Some("Tuần qua thế nào".into())).unwrap();
        let mine = run::Run::new("tuần qua", Some(conv.id.clone()), budget());
        let other = run::Run::new("khác", Some("someone-else".into()), budget());
        run::save_run(v, &mine).unwrap();
        run::save_run(v, &other).unwrap();
        // What a long run read is kept apart; it has to travel too.
        let results = Path::new(v).join("Syn/runs/results");
        std::fs::create_dir_all(&results).unwrap();
        std::fs::write(results.join(format!("{}.json", mine.id)), "{}").unwrap();
        (conv.id, mine.id, other.id)
    }

    #[test]
    fn a_deleted_conversation_is_in_the_trash_once_with_its_title() {
        let (_h, v) = vault();
        let (id, mine, other) = seed(&v);

        let landed = trash_conversation(&v, &id).unwrap();
        assert_eq!(landed, format!(".trash/Syn/{id}.json"));

        let syn = Path::new(&v).join("Syn");
        assert!(!syn.join(format!("{id}.json")).exists(), "out of Syn, so out of sync");
        assert!(!syn.join(format!("runs/{mine}.json")).exists(), "its run went with it");
        assert!(!syn.join(format!("runs/results/{mine}.json")).exists(), "and what the run read");
        assert!(syn.join(format!("runs/{other}.json")).exists(), "another conversation's run stays");
        assert!(
            conversation::list_conversations(&v).unwrap().iter().all(|c| c.id != id),
            "and off the list at once"
        );

        let listed = list_trash(v.clone()).unwrap();
        assert_eq!(listed.len(), 1, "one entry, not one per run: {listed:?}");
        assert_eq!(listed[0].title, "Tuần qua thế nào");
        assert_eq!(listed[0].node_type, "conversation");
    }

    #[test]
    fn restore_brings_the_conversation_back_with_its_runs() {
        let (_h, v) = vault();
        let (id, mine, _) = seed(&v);
        let landed = trash_conversation(&v, &id).unwrap();

        let back = restore_conversation(&v, &landed).unwrap();
        assert_eq!(back.as_deref(), Some(format!("Syn/{id}.json").as_str()));

        let syn = Path::new(&v).join("Syn");
        assert!(syn.join(format!("runs/{mine}.json")).exists());
        assert!(syn.join(format!("runs/results/{mine}.json")).exists());
        assert!(!Path::new(&v).join(format!(".trash/Syn/{id}.runs")).exists(), "nothing left behind");
        assert!(
            conversation::list_conversations(&v).unwrap().iter().any(|c| c.id == id),
            "the index picks it up again"
        );
        assert!(list_trash(v.clone()).unwrap().is_empty());
    }

    /// The same conversation deleted twice lands as `<id> (1).json`; restore
    /// reads the id from the file, not the name, and takes the right runs.
    #[test]
    fn a_second_copy_in_the_trash_still_restores_under_its_own_id() {
        let (_h, v) = vault();
        let (id, _, _) = seed(&v);
        let first = trash_conversation(&v, &id).unwrap();
        // Back by sync, then deleted again.
        std::fs::copy(Path::new(&v).join(&first), Path::new(&v).join(format!("Syn/{id}.json"))).unwrap();
        let second = trash_conversation(&v, &id).unwrap();
        assert_eq!(second, format!(".trash/Syn/{id} (1).json"));

        assert_eq!(restore_conversation(&v, &second).unwrap(), Some(format!("Syn/{id}.json")));
        let err = restore_conversation(&v, &first).unwrap_err();
        assert!(err.to_string().contains("already back"), "never overwritten: {err}");
    }

    #[test]
    fn delete_forever_takes_the_runs_too() {
        let (_h, v) = vault();
        let (id, _, _) = seed(&v);
        let landed = trash_conversation(&v, &id).unwrap();

        delete_trash_entry(v.clone(), landed).unwrap();
        let trash_syn = Path::new(&v).join(".trash/Syn");
        assert!(!trash_syn.join(format!("{id}.json")).exists());
        assert!(!trash_syn.join(format!("{id}.runs")).exists());
    }

    /// Everything else in `Syn/` is not a conversation, and the node restore
    /// still handles what it always did.
    #[test]
    fn only_a_conversation_takes_the_conversation_path() {
        assert!(is_conversation_slot("Syn/abc.json"));
        assert!(!is_conversation_slot("Syn/runs/abc.json"));
        assert!(!is_conversation_slot("Notes/abc.md"));
        assert!(is_run_file("Syn/runs/abc.json"));
        assert!(is_run_file("Syn/abc.runs/results/x.json"));
        assert!(!is_run_file("Syn/abc.json"));
        assert!(!is_run_file("Syn/abc.runs"));
    }
}
