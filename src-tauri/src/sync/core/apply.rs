//! Provider-agnostic P2P sync engine for Synabit.
//!
//! Uses the `SyncAdapter` trait (not any specific API) to implement
//! the full sync flow: pull → push → ack.
//!
//! ## Sync model
//!
//! - **Sequence-based**: server assigns monotonic `seq` per vault.
//! - **Client cursor**: tracks last-processed seq in `sync_provider_state.cursor`.
//! - **CRDT merge** for Markdown (character-level, conflict-free).
//! - **LWW** for JSON/canvas (timestamp-based last-write-wins), except the
//!   list-shaped files `merge::is_merged` names, merged item by item.
//! - **E2EE**: all payloads encrypted with XChaCha20-Poly1305 before leaving
//!   the device. The transport never sees plaintext.
//!
//! ## Wire payload
//!
//! ```text
//! DocSyncPayload { doc_id, snapshot, is_json }
//!   → postcard serialize → encrypt(e2ee_key) → push_doc(doc_hash, ciphertext)
//! ```

use crate::sync::core::board_merge;
use std::fs;
use std::path::Path;

use log::{error, info, warn};
use tauri::{Emitter, Manager};

use crate::error::{AppError, AppResult};
use crate::sync::progress::SyncConflictInfo;
use crate::sync::utils::file_sha256;
use crate::sync::SyncResult;

// ---------------------------------------------------------------------------
// Payload types
// ---------------------------------------------------------------------------

/// Encrypted payload inner structure. Serialized with postcard, encrypted
/// with XChaCha20-Poly1305, then pushed to the transport.
///
/// `doc_id` is embedded inside the ciphertext so the receiver can map
/// `doc_hash → relative file path` without any server-side metadata.
// Using DocSyncPayload from types

// ---------------------------------------------------------------------------
// Helper functions
// ---------------------------------------------------------------------------

// collect_local_files and file_sha256 live in crate::sync::utils

/// Atomic file write: write to a sibling temp file, then rename.
///
/// This prevents half-written files if the process crashes mid-write.
///
/// The app's own: a temp name of its own per write, so two writes cannot
/// share one, and flushed to disk before the rename, so a power cut leaves the
/// old file or the new one and never an empty one.
fn atomic_write(path: &Path, content: &[u8]) -> std::io::Result<()> {
    crate::path_utils::write_atomic(path, content)
}

/// Extract `metadata.updated_at` from a JSON string for LWW conflict
/// resolution. Returns an empty string if the field is absent.
fn extract_json_updated_at(json_text: &str) -> String {
    serde_json::from_str::<serde_json::Value>(json_text)
        .ok()
        .and_then(|v| {
            v.get("metadata")
                .and_then(|m| m.get("updated_at"))
                .and_then(|u| u.as_str())
                .map(|s| s.to_string())
        })
        .unwrap_or_default()
}

/// Helper: Read text from file or return empty string if missing (NotFound).
/// All other I/O errors (permission denied, invalid data, etc.) return Err.
fn read_text_or_empty_if_missing(path: &Path) -> AppResult<String> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(AppError::Io(e)),
    }
}

/// Update the DB node + search index after writing a file.
fn update_db_for_file<R: tauri::Runtime>(
    app_handle: &tauri::AppHandle<R>,
    vault_path: &str,
    local_path: &Path,
    doc_id: &str,
) -> AppResult<()> {
    if let Some(node) = crate::utils::node_parser::parse_file_to_node(vault_path, local_path) {
        // Timeline results arrive by sync like any other file, and are not notes.
        if crate::timeline::is_timeline_path(&node.id) {
            return Ok(());
        }
        let db_state = app_handle.state::<crate::db::DbState>();
        let db = db_state.lock().unwrap_or_else(|e| e.into_inner());
        db.upsert_node(&node)?;

        let tags = node
            .properties
            .get("tags")
            .and_then(|t| t.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str())
                    .collect::<Vec<&str>>()
                    .join(" ")
            })
            .unwrap_or_default();
        let status = node.properties.get("status").and_then(|s| s.as_str());
        let props_str = serde_json::to_string(&node.properties)?;

        // Search indexing is derived/best-effort and can be rebuilt from durable node/file state.
        db.upsert_search_entry(
            &node.id,
            &node.node_type,
            &node.title,
            &tags,
            &node.content,
            &props_str,
            status,
            &node.updated_at,
            &node.id,
        );
        info!("PULL: updated DB for node: {} ({})", doc_id, node.title);
    }
    Ok(())
}

pub fn apply_doc_payload<R: tauri::Runtime>(
    app_handle: &tauri::AppHandle<R>,
    vault: &Path,
    vault_path: &str,
    payload: &crate::sync::core::types::DocSyncPayload,
    result: &mut SyncResult,
    vault_id: &str,
    provider_id: &str,
) -> AppResult<()> {
    let node_id = &payload.node_id;
    let local_path = vault.join(&payload.rel_path);

    // A device from before a file became local-only still publishes it.
    // Applying it would put back exactly the problem that made it local.
    if crate::sync::utils::is_local_only(&payload.rel_path) {
        info!("PULL skipped for local-only {}", payload.rel_path);
        return Ok(());
    }

    // Track path mapping
    let db_state = app_handle.state::<crate::db::DbState>();
    let db = db_state.lock().unwrap_or_else(|e| e.into_inner());

    // Asked before anything below can record one. A path this device has never
    // synced is where a history rebuilt from the file — after the cache was
    // deleted, or on a copied vault — can meet the vault's own.
    let first_contact = db
        .get_document_baseline(vault_id, provider_id, &payload.rel_path)?
        .is_none();

    // Check if file was moved/renamed locally
    let old_path_opt = db.get_path_by_node_id(vault_id, node_id)?;
    if let Some(old_path) = old_path_opt {
        if old_path != payload.rel_path {
            let old_local_path = vault.join(&old_path);
            if old_local_path.exists() {
                // File was renamed by remote. Move it locally to match.
                info!("PULL rename: {} -> {}", old_path, payload.rel_path);
                if let Some(parent) = local_path.parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::rename(&old_local_path, &local_path)?;
            }
        }
    }

    db.upsert_document_path(vault_id, node_id, &payload.rel_path)?;
    // Drop the lock before proceeding to avoid deadlocks with pull_markdown
    drop(db);

    // ── DOCUMENT UPDATE ─────────────────────────────────
    if let Some(parent) = local_path.parent() {
        fs::create_dir_all(parent)?;
    }

    // A Finance file is merged row by row when both sides know how; when the
    // other device does not, `pull_finance` says so and this falls through to
    // resolving the file whole, exactly as before.
    let merged_finance = if crate::sync::core::finance_document::is_structured(&payload.rel_path) {
        pull_finance(app_handle, &local_path, node_id, payload, vault_id)?
    } else {
        false
    };

    // Set when the file now holds something the remote copy does not — a merge
    // that kept local items — and then the baseline is the *remote* text, so
    // the next sync sees the file as changed and publishes the merge. Recording
    // the merged file as the baseline would leave the other device without
    // this one's items until something here happened to change again.
    let mut baseline_override: Option<String> = None;

    if merged_finance {
        // Already written by the merge.
    } else if payload.is_json {
        baseline_override = pull_json_impl(
            app_handle,
            vault_path,
            &local_path,
            node_id,
            payload,
            vault_id,
        )?;
    } else {
        baseline_override = pull_markdown(
            app_handle,
            vault_path,
            &local_path,
            node_id,
            payload,
            result,
            vault_id,
            first_contact,
        )?;
    }

    // Update node DB + search index
    update_db_for_file(app_handle, vault_path, &local_path, node_id)?;

    // Store SHA-256 baseline for the file we just wrote so we don't re-push it
    {
        let db_state = app_handle.state::<crate::db::DbState>();
        let db = db_state.lock().unwrap_or_else(|e| e.into_inner());
        let sha = baseline_override.unwrap_or_else(|| file_sha256(&local_path));
        db.upsert_document_baseline(vault_id, provider_id, &payload.rel_path, &sha)?;
    }

    result.pulled += 1;
    result.pulled_files.push(payload.rel_path.clone());
    Ok(())
}

// ---------------------------------------------------------------------------
// Deletes
// ---------------------------------------------------------------------------

/// What happened when a remote tombstone was applied locally.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeleteOutcome {
    /// The file matched its last synced state and was moved to the trash.
    Removed,
    /// The file carried edits this device never published, so the edit wins and
    /// the file stays. The next sync republishes it as an upsert.
    KeptLocalEdit,
    /// This device already published newer work for the document, so the
    /// tombstone is stale and was ignored.
    SupersededByNewerWork,
    /// Nothing to remove locally; only bookkeeping was cleaned up.
    AlreadyGone,
    /// A file of Safe's. Safe never deletes one — a deleted item becomes a
    /// tombstone with a higher revision — so a tombstone from sync is at best
    /// a file somebody removed by hand and at worst a way to erase an item on
    /// every device. Either way, it is not applied.
    RefusedForSafe,
}

/// Apply a remote tombstone.
///
/// Deleting is the one operation that takes user data away on the strength of
/// a remote instruction, so it is deliberately conservative: a file whose
/// content no longer matches the baseline recorded at its last successful sync
/// is treated as unpublished local work and is kept, and one that does match
/// goes to the vault's trash rather than being unlinked.
pub fn apply_delete_payload<R: tauri::Runtime>(
    app_handle: &tauri::AppHandle<R>,
    vault: &Path,
    payload: &synabit_protocol::DeletePayload,
    remote_seq: Option<u64>,
    result: &mut SyncResult,
    vault_id: &str,
    provider_id: &str,
) -> AppResult<DeleteOutcome> {
    // `validate_delete_payload` already rejects traversal, absolute paths and
    // drive letters, but that check and this use sit far apart in the pipeline,
    // so confirm the resolved path is still inside the vault before unlinking.
    let local_path = vault.join(&payload.rel_path);
    if !local_path.starts_with(vault) {
        return Err(AppError::SyncError(format!(
            "refusing to delete outside the vault: {}",
            payload.rel_path
        )));
    }

    if crate::safe::sync::is_safe_path(&payload.rel_path) {
        log::info!("[Safe] sync: a delete for {} was not applied", payload.rel_path);
        return Ok(DeleteOutcome::RefusedForSafe);
    }

    let db_state = app_handle.state::<crate::db::DbState>();

    // The mailbox sequence is the one order every device agrees on. If we have
    // already published something for this document at a higher sequence, this
    // tombstone was overtaken: every other device will see our upsert after the
    // delete and keep the file, so deleting it here would leave this device as
    // the only one without it.
    if let Some(delete_seq) = remote_seq {
        let ours = {
            let db = db_state.lock().unwrap_or_else(|e| e.into_inner());
            db.latest_acked_outbox_seq_for_node(vault_id, provider_id, &payload.node_id)?
        };
        if let Some(our_seq) = ours {
            if our_seq > delete_seq {
                info!(
                    "DELETE ignored for {}: our seq {} supersedes tombstone seq {}",
                    payload.rel_path, our_seq, delete_seq
                );
                return Ok(DeleteOutcome::SupersededByNewerWork);
            }
        }
    }

    let mut outcome = DeleteOutcome::AlreadyGone;

    if local_path.exists() {
        let baseline = {
            let db = db_state.lock().unwrap_or_else(|e| e.into_inner());
            db.get_document_baseline(vault_id, provider_id, &payload.rel_path)?
        };
        let current = file_sha256(&local_path);

        if baseline.as_deref() != Some(current.as_str()) {
            warn!(
                "DELETE skipped for {}: local file has unpublished changes",
                payload.rel_path
            );
            return Ok(DeleteOutcome::KeptLocalEdit);
        }

        // Into the trash, exactly as a delete made here goes: a remote
        // instruction is the last thing that should be able to destroy a note
        // outright, and the other device's user may have deleted the wrong one.
        // `.trash/` is a dot directory, which neither the scan nor sync's
        // file walk enters, so the moved file is not a new document to push.
        //
        // An attachment goes where the Files app puts what it deletes: the
        // Trash panel parses everything else in there as a note, and restoring
        // a picture through the note writer would wrap it in frontmatter.
        let vault_str = vault.to_string_lossy();
        if crate::sync::utils::is_syncable_document(&payload.rel_path) {
            let db = db_state.lock().unwrap_or_else(|e| e.into_inner());
            crate::commands::trash::apply_trash(&db, &vault_str, &payload.rel_path)?;
        } else {
            crate::commands::trash::trash_asset(&vault_str, &local_path)?;
        }
        outcome = DeleteOutcome::Removed;
        result.deleted += 1;
        info!("DELETE applied: {} (moved to the trash)", payload.rel_path);
    }

    // Clean up bookkeeping in both cases. Note the `nodes` and search rows are
    // keyed by relative path (see `node_parser::parse_file_to_node`), not by the
    // sync `node_id`, so they need the path rather than the id.
    //
    // The CRDT document stays, as it does for a delete made here: it is the
    // note's version history, and a restore from the trash brings the note
    // back under the same id. Kept, it carries on the lineage every other
    // device shares rather than starting an unrelated one from the file.
    {
        let db = db_state.lock().unwrap_or_else(|e| e.into_inner());
        db.delete_document_path(vault_id, &payload.node_id)?;
        db.delete_document_baseline(vault_id, provider_id, &payload.rel_path)?;
        db.delete_node(&payload.rel_path)?;
        db.delete_search_entry(&payload.rel_path);
    }

    Ok(outcome)
}

// ---------------------------------------------------------------------------
// Pull helpers
// ---------------------------------------------------------------------------

/// Merge a Finance file row by row, or report that it cannot be.
///
/// Returns `false` when the merged document carries no Finance containers,
/// which means the snapshot came from a device that has not been taught to
/// write them. The caller then falls back to resolving the file whole — the
/// behaviour every `.json` node had before this existed.
///
/// Unlike the whole-file path there is no timestamp comparison here and no
/// loser. Two devices that each added a transaction end up with both, because
/// they wrote different keys of the same map.
fn pull_finance<R: tauri::Runtime>(
    app_handle: &tauri::AppHandle<R>,
    local_path: &Path,
    node_id: &str,
    payload: &crate::sync::core::types::DocSyncPayload,
    vault_id: &str,
) -> AppResult<bool> {
    let db_state = app_handle.state::<crate::db::DbState>();
    let db = db_state.lock().unwrap_or_else(|e| e.into_inner());

    let doc = db.get_crdt_doc(vault_id, node_id)?;

    // The local file may hold edits this device made but has not pushed yet;
    // folding them in first is what stops the merge from resurrecting rows the
    // user deleted between the last push and now.
    if local_path.exists() {
        let local_text = read_text_or_empty_if_missing(local_path)?;
        if crate::sync::core::finance_document::split(&local_text).is_some() {
            if let Ok(delta) = crate::sync::core::crdt::apply_finance_update(&doc, &local_text) {
                if !delta.is_empty() {
                    db.save_crdt_delta(vault_id, node_id, delta)?;
                }
            }
        }
    }

    let (delta, merged) = crate::sync::core::crdt::merge_finance_snapshot(&doc, &payload.snapshot)
        .map_err(AppError::SyncError)?;

    let Some(merged) = merged else {
        return Ok(false);
    };

    if !delta.is_empty() {
        db.save_crdt_delta(vault_id, node_id, delta)?;
    }

    let current = read_text_or_empty_if_missing(local_path)?;
    if current != merged {
        atomic_write(local_path, merged.as_bytes())
            .map_err(|e| AppError::SyncError(format!("Write Finance {}: {}", node_id, e)))?;
    }

    info!("Finance merge for {}: rows from both devices kept", node_id);
    Ok(true)
}

/// Pull a JSON/canvas file using LWW (last-write-wins on `metadata.updated_at`),
/// or item by item for the few files `merge::is_merged` names.
///
/// Returns the baseline to record instead of the file's own hash, when the
/// file now holds something the remote copy lacks and so must be published.
fn pull_json_impl<R: tauri::Runtime>(
    app_handle: &tauri::AppHandle<R>,
    vault_path: &str,
    local_path: &Path,
    node_id: &str,
    payload: &crate::sync::core::types::DocSyncPayload,
    vault_id: &str,
) -> AppResult<Option<String>> {
    let db_state = app_handle.state::<crate::db::DbState>();
    let db = db_state.lock().unwrap_or_else(|e| e.into_inner());

    // Import remote snapshot into a fresh doc to extract text
    let fresh_doc = loro::LoroDoc::new();
    let peer_id = db.get_or_create_peer_id()?;
    fresh_doc
        .set_peer_id(peer_id)
        .map_err(|e| AppError::SyncError(format!("set_peer_id error: {:?}", e)))?;

    let remote_text = if fresh_doc.import(&payload.snapshot).is_ok() {
        fresh_doc.get_text("content").to_string()
    } else {
        // Fallback: treat snapshot as raw UTF-8
        String::from_utf8_lossy(&payload.snapshot).to_string()
    };

    let local_text = read_text_or_empty_if_missing(local_path)?;

    // A whiteboard is combined item by item — see `board_merge`.
    if local_path.exists() && board_merge::is_board(&payload.rel_path) {
        // No other writer between reading the board and writing it back, and
        // the copy combined with is the one on disk now, not the one read
        // above before the lock was held.
        let lock = crate::commands::whiteboards::board_lock(local_path);
        let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
        let local_text = read_text_or_empty_if_missing(local_path)?;
        let (final_text, baseline_override) =
            settle_board(vault_path, &payload.rel_path, node_id, &local_text, &remote_text)?;
        if final_text != local_text {
            // Once a sitting, as the app's own saves: a merge can drop what
            // another device deleted, and that should be recoverable here.
            crate::commands::whiteboards::keep_before_write(app_handle, vault_path, local_path, false);
            atomic_write(local_path, final_text.as_bytes())
                .map_err(|e| AppError::SyncError(format!("Write JSON {}: {}", node_id, e)))?;
        }
        let new_doc = loro::LoroDoc::new();
        let peer_id = db.get_or_create_peer_id()?;
        new_doc
            .set_peer_id(peer_id)
            .map_err(|e| AppError::SyncError(format!("set_peer_id error: {:?}", e)))?;
        new_doc
            .get_text("content")
            .insert(0, &final_text)
            .map_err(|e| AppError::SyncError(format!("CRDT insert error: {:?}", e)))?;
        new_doc.commit();
        db.replace_crdt_snapshot(vault_id, node_id, &new_doc.export_snapshot())?;
        return Ok(baseline_override);
    }

    let merged = if local_path.exists() && crate::sync::core::merge::is_merged(&payload.rel_path) {
        crate::sync::core::merge::merge(&payload.rel_path, &local_text, &remote_text)
    } else {
        None
    };
    let mut baseline_override = None;

    // Conflict resolution: compare timestamps if local file already exists
    let final_text = if let Some(merged) = merged {
        let remote_value = serde_json::from_str::<serde_json::Value>(&remote_text).ok();
        let local_value = serde_json::from_str::<serde_json::Value>(&local_text).ok();
        if remote_value.as_ref() == Some(&merged) {
            // Nothing here the remote lacks: take its bytes as they are.
            remote_text
        } else {
            info!("JSON merge for {}: kept items from both copies", node_id);
            baseline_override = Some(crate::sync::utils::sha256_hex(remote_text.as_bytes()));
            if local_value.as_ref() == Some(&merged) {
                local_text.clone()
            } else {
                serde_json::to_string_pretty(&merged)?
            }
        }
    } else if local_path.exists() {
        let local_ts = extract_json_updated_at(&local_text);
        let remote_ts = extract_json_updated_at(&remote_text);

        if remote_ts >= local_ts {
            info!(
                "JSON LWW for {}: remote wins (remote={} >= local={})",
                node_id, remote_ts, local_ts
            );
            remote_text
        } else {
            info!(
                "JSON LWW for {}: local wins (local={} > remote={})",
                node_id, local_ts, remote_ts
            );
            local_text.clone()
        }
    } else {
        remote_text
    };

    if final_text != local_text {
        // Atomic write
        atomic_write(local_path, final_text.as_bytes())
            .map_err(|e| AppError::SyncError(format!("Write JSON {}: {}", node_id, e)))?;
    }

    // Always save a fresh CRDT snapshot from the final winner using atomic replacement
    let new_doc = loro::LoroDoc::new();
    let peer_id = db.get_or_create_peer_id()?;
    new_doc
        .set_peer_id(peer_id)
        .map_err(|e| AppError::SyncError(format!("set_peer_id error: {:?}", e)))?;
    let text_handler = new_doc.get_text("content");
    text_handler
        .insert(0, &final_text)
        .map_err(|e| AppError::SyncError(format!("CRDT insert error: {:?}", e)))?;
    new_doc.commit();
    db.replace_crdt_snapshot(vault_id, node_id, &new_doc.export_snapshot())?;

    Ok(baseline_override)
}

/// What a pulled board settles to, and the baseline to record when the result
/// holds something the remote copy lacks (so it is published back).
fn settle_board(
    vault_path: &str,
    rel_path: &str,
    node_id: &str,
    local_text: &str,
    remote_text: &str,
) -> AppResult<(String, Option<String>)> {
    use board_merge::BoardMerge;
    let republish = || Some(crate::sync::utils::sha256_hex(remote_text.as_bytes()));
    let now = chrono::Utc::now().timestamp_millis();
    Ok(match board_merge::merge_boards(local_text, remote_text, now) {
        BoardMerge::Merged(merged) => {
            let remote_value = serde_json::from_str::<serde_json::Value>(remote_text).ok();
            let local_value = serde_json::from_str::<serde_json::Value>(local_text).ok();
            if remote_value.as_ref() == Some(&merged) {
                (remote_text.to_string(), None)
            } else {
                info!("Board merge for {}: kept items from both copies", node_id);
                let text = if local_value.as_ref() == Some(&merged) {
                    local_text.to_string()
                } else {
                    serde_json::to_string_pretty(&merged)?
                };
                (text, republish())
            }
        }
        BoardMerge::KeepWithConflictCopy { keep, copy } => {
            // The copy goes beside the board, named so it is still a board;
            // the vault watcher picks it up and the next sync sends it on.
            let aside = board_merge::board_conflict_path(rel_path, &format!("{:x}", now));
            let aside_path = Path::new(vault_path).join(&aside);
            atomic_write(&aside_path, copy.as_bytes())
                .map_err(|e| AppError::SyncError(format!("Write conflict copy {}: {}", aside, e)))?;
            info!("Board {} from a different build: kept one copy, set the other aside as {}", node_id, aside);
            let keep_local = keep == local_text;
            (keep, if keep_local { republish() } else { None })
        }
        BoardMerge::Take(text) => {
            let keep_local = text == local_text && text != remote_text;
            (text, if keep_local { republish() } else { None })
        }
    })
}

/// Pull a Markdown file using CRDT merge (conflict-free character-level).
///
/// Returns the baseline to record instead of the file's own hash, when the
/// file now holds something the remote copy does not.
#[allow(clippy::too_many_arguments)]
fn pull_markdown<R: tauri::Runtime>(
    app_handle: &tauri::AppHandle<R>,
    vault_path: &str,
    local_path: &Path,
    node_id: &str,
    payload: &crate::sync::core::types::DocSyncPayload,
    result: &mut SyncResult,
    vault_id: &str,
    first_contact: bool,
) -> AppResult<Option<String>> {
    let db_state = app_handle.state::<crate::db::DbState>();
    let db = db_state.lock().unwrap_or_else(|e| e.into_inner());

    let doc = db.get_crdt_doc(vault_id, node_id)?;

    // A document this device has never synced, holding a history that shares
    // no author with the one arriving, is a history rebuilt from the file's
    // bytes: the cache was deleted, an archive was restored, or the vault was
    // copied here. Importing it would merge two independent inserts of the same
    // text — the note, twice, on every device. The vault's history is adopted
    // instead and the file reconciled against it; see `adopt`.
    //
    // Only on first contact. A path with a baseline has synced this document
    // before, so its history is already one the vault holds, and adopting an
    // unrelated arrival there could have two devices trading histories back
    // and forth. That the rebuilt history is never published before this point
    // is the coordinator's part: see `SyncCoordinator::sync`.
    if first_contact {
        let local_text = if local_path.exists() {
            Some(read_text_or_empty_if_missing(local_path)?)
        } else {
            None
        };
        let peer = db.get_or_create_peer_id()?;
        let doc_ref = &doc;
        let adopted = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            crate::sync::core::adopt::adopt_unrelated_history(
                doc_ref,
                &payload.snapshot,
                local_text.as_deref(),
                peer,
            )
        }));
        match adopted {
            Ok(Ok(None)) => {}
            Ok(Ok(Some(adopted))) => {
                drop(db);
                return settle_adopted(
                    app_handle, vault_path, local_path, node_id, payload, result, vault_id,
                    adopted, local_text,
                );
            }
            Ok(Err(e)) => {
                warn!("Adopting the vault's history for {} failed: {}", node_id, e);
            }
            Err(_panic) => {
                warn!("Adopting the vault's history for {} panicked", node_id);
            }
        }
    }

    // Local CRDT exists or fresh empty doc → merge
    let merge_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if let Err(e) = doc.import(&payload.snapshot) {
            return Err(format!("CRDT import error: {:?}", e));
        }
        // The file, not the body: the frontmatter now lives in its own
        // container and is put back on the front here.
        let text = crate::sync::core::crdt::node_text(&doc);
        let delta = doc.export_snapshot();
        Ok((delta, text))
    }));

    match merge_result {
        Ok(Ok((delta, merged_text))) => {
            if !delta.is_empty() {
                db.save_crdt_delta(vault_id, node_id, delta)?;
            }

            drop(db);

            let local_text = read_text_or_empty_if_missing(local_path)?;
            if merged_text != local_text {
                atomic_write(local_path, merged_text.as_bytes())
                    .map_err(|e| AppError::SyncError(format!("Write merged {}: {}", node_id, e)))?;
                // A merge is not a conflict. Both sides survived, in one document,
                // which is the whole point of carrying text as a CRDT — reporting
                // it as a conflict would put a warning in front of the user on
                // every ordinary concurrent edit, and drown the reports that mean
                // something was actually set aside.
                let _ = app_handle.emit(
                    "sync-merged",
                    SyncConflictInfo {
                        file_name: payload.rel_path.clone(),
                        resolution: "crdt_merge".to_string(),
                    },
                );
            }
        }
        Ok(Err(e)) => {
            warn!(
                "CRDT merge failed for {}: {}, falling back to remote",
                node_id, e
            );
            drop(db);
            pull_markdown_reset(app_handle, local_path, node_id, payload, result, vault_id)?;
        }
        Err(_panic) => {
            error!(
                "CRDT merge panicked for {}, resetting to remote snapshot",
                node_id
            );
            drop(db);
            pull_markdown_reset(app_handle, local_path, node_id, payload, result, vault_id)?;
        }
    }

    Ok(None)
}

/// Put an adopted history in place and bring the file in line with it.
#[allow(clippy::too_many_arguments)]
fn settle_adopted<R: tauri::Runtime>(
    app_handle: &tauri::AppHandle<R>,
    vault_path: &str,
    local_path: &Path,
    node_id: &str,
    payload: &crate::sync::core::types::DocSyncPayload,
    result: &mut SyncResult,
    vault_id: &str,
    adopted: crate::sync::core::adopt::Adopted,
    local_text: Option<String>,
) -> AppResult<Option<String>> {
    use crate::sync::core::adopt::Adoption;

    {
        let db_state = app_handle.state::<crate::db::DbState>();
        let db = db_state.lock().unwrap_or_else(|e| e.into_inner());
        db.replace_crdt_snapshot(vault_id, node_id, &adopted.doc.export_snapshot())?;
    }
    info!(
        "PULL {}: adopted the vault's history in place of one rebuilt here ({:?})",
        payload.rel_path, adopted.outcome
    );

    let text = crate::sync::core::crdt::node_text(&adopted.doc);
    let write = |text: &str| -> AppResult<()> {
        if read_text_or_empty_if_missing(local_path)? != text {
            atomic_write(local_path, text.as_bytes())
                .map_err(|e| AppError::SyncError(format!("Write adopted {}: {}", node_id, e)))?;
        }
        Ok(())
    };

    match adopted.outcome {
        // The file stays byte for byte as it is: it already says this, perhaps
        // with its frontmatter laid out its own way.
        Adoption::Same => Ok(None),
        Adoption::Stale => {
            write(&text)?;
            Ok(None)
        }
        // The file now holds this device's edits, which the vault does not have
        // yet. Recording the vault's text as the baseline is what makes them
        // look like a change, and so get published.
        Adoption::Merged => {
            write(&text)?;
            Ok(Some(crate::sync::utils::sha256_hex(adopted.remote_text.as_bytes())))
        }
        // Nothing to merge from. The vault's text takes the path and this
        // device's goes beside it, without the note's identity — otherwise the
        // scan would fold the copy back into the note it came from.
        Adoption::Diverged => {
            if let Some(ours) = local_text.filter(|t| !t.trim().is_empty()) {
                let tag = format!("{:x}", chrono::Utc::now().timestamp_millis());
                let kept = crate::sync::core::asset::conflict_path(&payload.rel_path, &tag);
                atomic_write(
                    &Path::new(vault_path).join(&kept),
                    crate::sync::core::adopt::without_identity(&ours).as_bytes(),
                )
                .map_err(|e| AppError::SyncError(format!("Write conflict copy {}: {}", kept, e)))?;
                result.conflicts.push(crate::sync::core::types::SyncConflict {
                    rel_path: payload.rel_path.clone(),
                    kept_as: kept,
                });
            }
            write(&text)?;
            Ok(None)
        }
    }
}

/// Fallback: reset CRDT doc and write remote content directly.
fn pull_markdown_reset<R: tauri::Runtime>(
    app_handle: &tauri::AppHandle<R>,
    local_path: &Path,
    node_id: &str,
    payload: &crate::sync::core::types::DocSyncPayload,
    _result: &mut SyncResult,
    vault_id: &str,
) -> AppResult<()> {
    let text = {
        let db_state = app_handle.state::<crate::db::DbState>();
        let db = db_state.lock().unwrap_or_else(|e| e.into_inner());
        db.replace_crdt_snapshot(vault_id, node_id, &payload.snapshot)?;
        let doc = db.get_crdt_doc(vault_id, node_id)?;
        crate::sync::core::crdt::node_text(&doc)
    };

    let local_text = read_text_or_empty_if_missing(local_path)?;
    if text != local_text {
        atomic_write(local_path, text.as_bytes())
            .map_err(|e| AppError::SyncError(format!("Write reset {}: {}", node_id, e)))?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_extract_json_updated_at_present() {
        let json = r#"{"title":"Test","metadata":{"updated_at":"2026-06-24T12:00:00Z"}}"#;
        assert_eq!(extract_json_updated_at(json), "2026-06-24T12:00:00Z");
    }

    #[test]
    fn test_extract_json_updated_at_missing() {
        let json = r#"{"title":"Test"}"#;
        assert_eq!(extract_json_updated_at(json), "");
    }

    #[test]
    fn test_payload_roundtrip() {
        let payload = crate::sync::core::types::DocSyncPayload {
            node_id: "5da91532-a7f0-4990-86de-dc43f084bd08".to_string(),
            rel_path: "Notes/test.md".to_string(),
            snapshot: vec![1, 2, 3],
            is_json: false,
        };
        let bytes = postcard::to_stdvec(&payload).unwrap();
        let decoded: crate::sync::core::types::DocSyncPayload =
            postcard::from_bytes(&bytes).unwrap();
        assert_eq!(decoded.node_id, payload.node_id);
        assert_eq!(decoded.rel_path, "Notes/test.md");
        assert_eq!(decoded.snapshot, vec![1, 2, 3]);
        assert!(!decoded.is_json);
    }

    /// Phase 0 baseline for the direct-v1 data-loss report.
    ///
    /// The model mirrors the production ordering in this engine and handler:
    /// A pushes its edited snapshot, B stages without applying it, then A pulls
    /// B's still-stale local snapshot. Phase 1 must make this test pass before
    /// the ignore marker is removed.
    #[test]
    #[ignore = "known direct-P2P v1 rollback; enable after Phase 1 reorders durable apply/pull/push"]
    fn direct_v1_new_note_edit_must_not_roll_back() {
        #[derive(Clone)]
        struct LegacyPeer {
            local: String,
            staged: Option<String>,
        }

        fn legacy_push_then_pull(initiator: &mut LegacyPeer, responder: &mut LegacyPeer) {
            responder.staged = Some(initiator.local.clone());
            initiator.local = responder.local.clone();
        }

        let placeholder = "---\ntitle: Untitled 1784051721342\n---\n\n";
        let edited = "---\ntitle: Maintainer plan\n---\n\nP2P content must survive.\n";
        let mut device_a = LegacyPeer {
            local: edited.to_string(),
            staged: None,
        };
        let mut device_b = LegacyPeer {
            local: placeholder.to_string(),
            staged: None,
        };

        legacy_push_then_pull(&mut device_a, &mut device_b);

        assert_eq!(
            device_a.local, edited,
            "device A pulled B's stale placeholder after pushing the edited note"
        );
    }

    #[test]
    fn test_read_text_or_empty_if_missing_nonexistent() {
        let unique_name = format!("synabit_missing_file_{}", std::process::id());
        let path = std::env::temp_dir().join(unique_name);
        let res = read_text_or_empty_if_missing(&path);
        assert_eq!(res.unwrap(), "");
    }

    #[test]
    fn test_read_text_or_empty_if_missing_existing() {
        let unique_name = format!("synabit_test_read_existing_{}", std::process::id());
        let dir = std::env::temp_dir().join(unique_name);
        fs::create_dir_all(&dir).unwrap();
        let file_path = dir.join("test.txt");
        fs::write(&file_path, "hello world").unwrap();

        let res = read_text_or_empty_if_missing(&file_path);
        assert_eq!(res.unwrap(), "hello world");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_read_text_or_empty_if_missing_directory_returns_err() {
        let unique_name = format!("synabit_test_read_dir_err_{}", std::process::id());
        let dir = std::env::temp_dir().join(unique_name);
        fs::create_dir_all(&dir).unwrap();

        let res = read_text_or_empty_if_missing(&dir);
        assert!(res.is_err());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn json_pull_persists_winner_when_file_bytes_already_match() {
        use tauri::Manager;
        let temp_dir = tempfile::tempdir().unwrap();
        let local_path = temp_dir.path().join("test.json");
        let winner_json = r#"{"metadata":{"updated_at":100,"node_id":"doc1"},"text":"hello"}"#;
        fs::write(&local_path, winner_json).unwrap();

        let app = tauri::test::mock_builder()
            .build(tauri::test::mock_context(tauri::test::noop_assets()))
            .unwrap();
        let db = crate::db::DbBridge::new_in_memory().unwrap();
        db.insert_sync_vault_mapping(&crate::db::sync_vault::SyncVaultRecord {
            vault_id: "vault_a".into(),
            canonical_root: "/tmp/v_a".into(),
            metadata_version: 1,
            created_at: 100,
            updated_at: 100,
        })
        .unwrap();
        app.manage(crate::db::DbState::new(db));

        let doc = loro::LoroDoc::new();
        let text = doc.get_text("content");
        text.insert(0, winner_json).unwrap();
        doc.commit();
        let payload = crate::sync::core::types::DocSyncPayload {
            rel_path: "test.json".into(),
            node_id: "doc1".into(),
            is_json: true,
            snapshot: doc.export_snapshot(),
        };

        pull_json_impl(
            app.handle(),
            temp_dir.path().to_str().unwrap(),
            &local_path,
            "doc1",
            &payload,
            "vault_a",
        )
        .unwrap();

        assert_eq!(fs::read_to_string(&local_path).unwrap(), winner_json);

        // Verify replace_crdt_snapshot persisted the winner CRDT
        let db_state = app.state::<crate::db::DbState>();
        let db_guard = db_state.lock().unwrap();
        let doc_read = db_guard.get_crdt_doc("vault_a", "doc1").unwrap();
        assert_eq!(doc_read.get_text("content").to_string(), winner_json);
    }

    /// `routines.json` is merged rather than resolved whole, and the merge is
    /// left looking changed so this device publishes what the remote lacked.
    #[test]
    fn a_routine_book_is_merged_on_pull_and_queued_to_publish() {
        use tauri::Manager;
        let temp_dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(temp_dir.path().join("Syn")).unwrap();
        let local_path = temp_dir.path().join("Syn/routines.json");
        let local = r#"{"routines":[{"id":"a","updated_at":"1"}],"last_slot":{"a":"2026-09-28T07:30"}}"#;
        let remote = r#"{"routines":[{"id":"a","updated_at":"1"},{"id":"b","updated_at":"2"}],"last_slot":{"a":"2026-09-27T07:30"}}"#;
        fs::write(&local_path, local).unwrap();

        let app = tauri::test::mock_builder()
            .build(tauri::test::mock_context(tauri::test::noop_assets()))
            .unwrap();
        let db = crate::db::DbBridge::new_in_memory().unwrap();
        db.insert_sync_vault_mapping(&crate::db::sync_vault::SyncVaultRecord {
            vault_id: "vault_a".into(),
            canonical_root: "/tmp/v_a".into(),
            metadata_version: 1,
            created_at: 100,
            updated_at: 100,
        })
        .unwrap();
        app.manage(crate::db::DbState::new(db));

        let doc = loro::LoroDoc::new();
        doc.get_text("content").insert(0, remote).unwrap();
        doc.commit();
        let payload = crate::sync::core::types::DocSyncPayload {
            rel_path: "Syn/routines.json".into(),
            node_id: "Syn/routines.json".into(),
            is_json: true,
            snapshot: doc.export_snapshot(),
        };

        let baseline = pull_json_impl(
            app.handle(),
            temp_dir.path().to_str().unwrap(),
            &local_path,
            "Syn/routines.json",
            &payload,
            "vault_a",
        )
        .unwrap();

        let book: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&local_path).unwrap()).unwrap();
        assert_eq!(book["routines"].as_array().unwrap().len(), 2);
        assert_eq!(book["last_slot"]["a"], "2026-09-28T07:30");
        assert_eq!(
            baseline,
            Some(crate::sync::utils::sha256_hex(remote.as_bytes())),
            "the baseline is the remote copy, so the merge is published"
        );
    }
}
