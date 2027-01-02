//! Tauri commands called by the UI (see apps/desktop/src/lib/api.ts).
//! Errors are plain strings and never contain clip content.
//!
//! Commands marked `#[cfg(desktop)]` touch the desktop clipboard, windows,
//! tray or login item; Android has its own versions in `mobile::commands`.

use std::sync::Arc;

#[cfg(desktop)]
use clipd_capture::WriteContent;
use clipd_core::{
    ClearScope, Clip, ClipSummary, Collection, CollectionFields, DayCount, Kind, ListQuery, Millis,
    Pipeline, Stats, Transform,
};
use serde::Serialize;
#[cfg(desktop)]
use tauri::Window;
use tauri::{AppHandle, Emitter, Manager};
#[cfg(desktop)]
use tauri_plugin_autostart::ManagerExt as _;
use tauri_plugin_opener::OpenerExt;

use crate::settings::Settings;
use crate::state::{AppState, CaptureState, Pause, guard, lock};
use crate::tray;
#[cfg(desktop)]
use crate::{shortcuts, windows};

type CmdResult<T> = Result<T, String>;

/// Run blocking store / OS work off the main thread.
pub(crate) async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> CmdResult<T> + Send + 'static,
) -> CmdResult<T> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|_| "internal error".to_string())?
}

pub(crate) fn pipeline(app: &AppHandle) -> CmdResult<Arc<Pipeline>> {
    app.state::<AppState>().pipeline()
}

/// Tell every window that clip rows changed (pin/delete/prune), so lists refresh.
pub fn notify_updated(app: &AppHandle) {
    let _ = app.emit("clips-updated", ());
    tray::refresh(app);
}

#[tauri::command]
pub async fn list_clips(
    app: AppHandle,
    window: tauri::WebviewWindow,
    query: ListQuery,
    favorite_choices: Option<bool>,
) -> CmdResult<Vec<ClipSummary>> {
    use std::sync::atomic::Ordering;
    let p = pipeline(&app)?;
    // Settings and the dashboard share a window. Their refreshes must
    // never cancel one another's queries.
    let mut scope = window.label().to_owned();
    if favorite_choices == Some(true) {
        scope.push_str(":favorites");
    }
    let generation = lock(&app.state::<AppState>().searches)
        .entry(scope)
        .or_default()
        .clone();
    let ticket = if query.before.is_none() {
        generation.fetch_add(1, Ordering::SeqCst) + 1
    } else {
        generation.load(Ordering::SeqCst)
    };
    blocking(move || {
        guard("listing clips", || {
            p.store()
                .list_cancellable(&query, move || generation.load(Ordering::SeqCst) != ticket)
        })
    })
    .await
}

#[cfg(desktop)]
#[tauri::command]
pub fn local_deadline(
    app: AppHandle,
    id: String,
    seen: i64,
    deadline: Option<i64>,
) -> CmdResult<()> {
    let p = pipeline(&app)?;
    plain(p.store().set_local_deadline(&id, seen, deadline))?;
    notify_updated(&app);
    Ok(())
}

#[cfg(desktop)]
#[tauri::command]
pub fn copy_dates(app: AppHandle, id: String) -> CmdResult<Vec<i64>> {
    let p = pipeline(&app)?;
    guard("copy dates", || p.store().copy_dates(&id))
}

#[cfg(desktop)]
#[tauri::command]
pub async fn local_labels(
    app: AppHandle,
    id: String,
    seen: i64,
    edit: Option<(String, bool)>,
) -> CmdResult<Vec<String>> {
    let p = pipeline(&app)?;
    let changed = edit.is_some();
    let labels = blocking(move || {
        plain(p.store().labels(
            &id,
            seen,
            edit.as_ref().map(|(label, add)| (label.as_str(), *add)),
        ))
    })
    .await?;
    if changed {
        notify_updated(&app);
    }
    Ok(labels)
}

#[cfg(desktop)]
#[tauri::command]
pub fn saved_searches(
    app: AppHandle,
    name: Option<String>,
    expression: Option<String>,
) -> CmdResult<Vec<(String, String)>> {
    let p = pipeline(&app)?;
    guard("saved searches", || {
        p.store()
            .saved_searches(name.as_deref().map(|n| (n, expression.as_deref())))
    })
}

#[cfg(mobile)]
#[tauri::command]
pub async fn phone_inbox(
    app: AppHandle,
    enabled: Option<bool>,
    expanded: bool,
    action: Option<(String, bool)>,
) -> CmdResult<(bool, Vec<(String, String)>)> {
    let p = pipeline(&app)?;
    let saved = action.as_ref().is_some_and(|(_, save)| *save);
    let view = blocking(move || {
        guard("inbox", || {
            if let Some((id, save)) = action {
                p.finish_inbox(&id, save)?;
            }
            Ok((
                p.store().inbox_mode(enabled)?,
                if expanded {
                    p.store().inbox_items()?
                } else {
                    Vec::new()
                },
            ))
        })
    })
    .await?;
    if saved {
        notify_updated(&app);
    }
    Ok(view)
}

#[tauri::command]
pub async fn get_clip(app: AppHandle, id: String) -> CmdResult<Option<Clip>> {
    let p = pipeline(&app)?;
    // A clip in the trash still previews (desktop Trash view).
    blocking(move || {
        guard("reading clip", || match p.store().get(&id)? {
            Some(c) => Ok(Some(c)),
            None => p.store().get_trashed(&id),
        })
    })
    .await
}

#[tauri::command]
pub async fn stats(app: AppHandle) -> CmdResult<Stats> {
    let p = pipeline(&app)?;
    blocking(move || guard("stats", || p.store().stats())).await
}

#[tauri::command]
pub async fn day_counts(app: AppHandle, from: Millis, to: Millis) -> CmdResult<Vec<DayCount>> {
    let p = pipeline(&app)?;
    blocking(move || guard("day counts", || p.store().day_counts(from, to))).await
}

#[tauri::command]
pub async fn source_apps(app: AppHandle) -> CmdResult<Vec<String>> {
    let p = pipeline(&app)?;
    blocking(move || guard("source apps", || p.store().source_apps())).await
}

#[tauri::command]
pub async fn set_alias(app: AppHandle, id: String, alias: Option<String>) -> CmdResult<()> {
    let p = pipeline(&app)?;
    blocking(move || plain(p.store().set_alias(&id, alias.as_deref()))).await?;
    notify_updated(&app);
    Ok(())
}

#[tauri::command]
pub async fn set_pinned(app: AppHandle, id: String, pinned: bool) -> CmdResult<()> {
    let p = pipeline(&app)?;
    blocking(move || guard("pinning", || p.store().set_pinned(&id, pinned))).await?;
    notify_updated(&app);
    Ok(())
}

// ---- collections ---------------------------------------------------------

/// Errors here are for the user ("You already have a collection called …").
fn plain<T>(r: anyhow::Result<T>) -> CmdResult<T> {
    r.map_err(|e| format!("{e:#}"))
}

#[tauri::command]
pub async fn list_collections(app: AppHandle) -> CmdResult<Vec<Collection>> {
    let p = pipeline(&app)?;
    blocking(move || guard("listing collections", || p.store().collections())).await
}

#[tauri::command]
pub async fn create_collection(
    app: AppHandle,
    name: String,
    icon: Option<String>,
    color: Option<String>,
) -> CmdResult<Collection> {
    let p = pipeline(&app)?;
    let c = blocking(move || plain(p.create_collection(CollectionFields { name, icon, color })))
        .await?;
    notify_updated(&app);
    Ok(c)
}

#[tauri::command]
pub async fn update_collection(
    app: AppHandle,
    id: String,
    name: String,
    icon: Option<String>,
    color: Option<String>,
) -> CmdResult<Collection> {
    let p = pipeline(&app)?;
    let c =
        blocking(move || plain(p.update_collection(&id, CollectionFields { name, icon, color })))
            .await?;
    notify_updated(&app);
    Ok(c)
}

#[tauri::command]
pub async fn reorder_collections(app: AppHandle, ids: Vec<String>) -> CmdResult<()> {
    let p = pipeline(&app)?;
    blocking(move || plain(p.reorder_collections(&ids))).await?;
    notify_updated(&app);
    Ok(())
}

/// Delete a collection; its clips stay in the history. Returns how many
/// clips were in it.
#[tauri::command]
pub async fn delete_collection(app: AppHandle, id: String) -> CmdResult<usize> {
    let p = pipeline(&app)?;
    let n = blocking(move || plain(p.delete_collection(&id))).await?;
    notify_updated(&app);
    Ok(n)
}

/// Save a clip to a collection, or take it out (`collection_id` null).
#[tauri::command]
pub async fn set_clip_collection(
    app: AppHandle,
    id: String,
    collection_id: Option<String>,
) -> CmdResult<()> {
    let p = pipeline(&app)?;
    blocking(move || plain(p.store().set_collection(&id, collection_id.as_deref()))).await?;
    notify_updated(&app);
    Ok(())
}

#[cfg(desktop)]
#[tauri::command]
pub async fn review_filing(app: AppHandle, ids: Vec<String>) -> CmdResult<Vec<ClipSummary>> {
    let p = pipeline(&app)?;
    blocking(move || plain(p.store().review_filing(&ids))).await
}

#[cfg(desktop)]
#[tauri::command]
pub async fn file_queue(
    app: AppHandle,
    items: Vec<(String, i64, i64)>,
    collection: String,
) -> CmdResult<Vec<String>> {
    let p = pipeline(&app)?;
    let filed = blocking(move || plain(p.store().file_queue(&items, &collection))).await?;
    notify_updated(&app);
    Ok(filed)
}

#[tauri::command]
pub async fn delete_clip(app: AppHandle, id: String) -> CmdResult<clipd_core::TrashOutcome> {
    let p = pipeline(&app)?;
    #[cfg(desktop)]
    let outcome = blocking(move || guard("deleting", || p.trash(&id))).await?;
    #[cfg(mobile)]
    let outcome = blocking(move || {
        guard("deleting", || {
            if p.store().get(&id)?.is_none() {
                return Ok(clipd_core::TrashOutcome::Missing);
            }
            p.delete(&id)?;
            crate::mobile::reconcile_imports(&p)?;
            Ok(clipd_core::TrashOutcome::Deleted)
        })
    })
    .await?;
    notify_updated(&app);
    Ok(outcome)
}

/// Clips in the trash, most recently deleted first.
#[cfg(desktop)]
#[tauri::command]
pub async fn list_trash(
    app: AppHandle,
    limit: u32,
    before: Option<Millis>,
    before_id: Option<String>,
) -> CmdResult<Vec<clipd_core::TrashedClip>> {
    let p = pipeline(&app)?;
    blocking(move || {
        guard("listing trash", || {
            p.store()
                .list_trash_page(limit, before, before_id.as_deref())
        })
    })
    .await
}

#[cfg(desktop)]
#[tauri::command]
pub async fn restore_clip(app: AppHandle, id: String) -> CmdResult<bool> {
    let p = pipeline(&app)?;
    let ok = blocking(move || guard("restoring", || p.restore(&id))).await?;
    notify_updated(&app);
    Ok(ok)
}

/// Delete a trashed clip for good.
#[cfg(desktop)]
#[tauri::command]
pub async fn purge_clip(app: AppHandle, id: String) -> CmdResult<()> {
    let p = pipeline(&app)?;
    blocking(move || guard("deleting", || p.purge(&id))).await?;
    notify_updated(&app);
    Ok(())
}

#[cfg(desktop)]
#[tauri::command]
pub async fn empty_trash(app: AppHandle) -> CmdResult<usize> {
    let p = pipeline(&app)?;
    let n = blocking(move || guard("emptying trash", || p.empty_trash())).await?;
    notify_updated(&app);
    Ok(n)
}

/// "Save as…" for an image clip: ask where (Downloads by default), then
/// write the decrypted PNG there. Returns the path, or None if cancelled.
#[cfg(desktop)]
#[tauri::command]
pub async fn save_image(app: AppHandle, id: String) -> CmdResult<Option<String>> {
    use tauri_plugin_dialog::DialogExt;
    let p = pipeline(&app)?;
    let png = blocking(move || {
        guard("saving image", || {
            let clip = match p.store().get(&id)? {
                Some(c) => c,
                None => p
                    .store()
                    .get_trashed(&id)?
                    .ok_or_else(|| anyhow::anyhow!("clip not found"))?,
            };
            let src = clip
                .image_path
                .or(clip.summary.thumb_path)
                .ok_or_else(|| anyhow::anyhow!("no image on this device"))?;
            clipd_core::read_image(&src)
        })
    })
    .await?;
    let stamp = chrono::Local::now().format("%Y-%m-%d %H.%M.%S");
    let mut dialog = app
        .dialog()
        .file()
        .set_title("Save image")
        .set_file_name(format!("ClipTrail {stamp}.png"))
        .add_filter("PNG image", &["png"]);
    if let Ok(dir) = app.path().download_dir() {
        dialog = dialog.set_directory(dir);
    }
    let (tx, rx) = tokio::sync::oneshot::channel();
    dialog.save_file(move |picked| {
        let _ = tx.send(picked);
    });
    let Some(picked) = rx.await.ok().flatten() else {
        return Ok(None);
    };
    let out = picked
        .into_path()
        .map_err(|_| "Couldn't save there".to_string())?;
    let target = out.clone();
    blocking(move || guard("saving image", || Ok(std::fs::write(&target, png)?))).await?;
    Ok(Some(out.to_string_lossy().into_owned()))
}

/// Preview exactly the selection and scope the user will confirm.
#[tauri::command]
pub async fn clear_count(
    app: AppHandle,
    keep_pinned: bool,
    everywhere: bool,
) -> CmdResult<clipd_core::ClearPreview> {
    let p = pipeline(&app)?;
    let scope = if everywhere {
        ClearScope::AllDevices
    } else {
        ClearScope::LocalOnly
    };
    blocking(move || guard("counting clips", || p.preview_clear(keep_pinned, scope))).await
}

#[tauri::command]
pub async fn clear_history(app: AppHandle, preview: clipd_core::ClearPreview) -> CmdResult<usize> {
    let p = pipeline(&app)?;
    let everywhere = preview.scope == ClearScope::AllDevices;
    let keep_pinned = preview.keep_pinned;
    let removed = blocking(move || {
        guard("clearing history", || {
            let removed = p.clear_confirmed(&preview)?;
            #[cfg(mobile)]
            crate::mobile::reconcile_imports(&p)?;
            Ok(removed)
        })
    })
    .await?;
    tracing::info!(removed, keep_pinned, everywhere, "history cleared");
    notify_updated(&app);
    if everywhere && removed > 0 {
        // Publish the tombstones now instead of on the next poll.
        #[cfg(desktop)]
        crate::sync::local_change(&app);
        #[cfg(mobile)]
        crate::mobile::sync::notify_local();
    }
    Ok(removed)
}

/// Put a stored clip back on the OS clipboard.
#[cfg(desktop)]
pub fn write_back(p: &Pipeline, id: &str, plain: bool) -> CmdResult<Kind> {
    write_format(p, id, plain, false)
}

#[cfg(desktop)]
fn write_format(p: &Pipeline, id: &str, plain: bool, strip_html: bool) -> CmdResult<Kind> {
    let clip = guard("reading clip", || p.store().get(id))?
        .ok_or_else(|| "That clip no longer exists".to_string())?;
    let kind = clip.summary.kind;
    // "Plain" for a file clip = paste its paths as text.
    let joined_paths = clip.summary.files.join("\n");
    guard("writing to clipboard", || {
        if clip.summary.masked || kind == Kind::Sensitive {
            return clipd_capture::write_sensitive_text(
                clip.text
                    .as_deref()
                    .ok_or_else(|| anyhow::anyhow!("Sensitive text unavailable"))?,
            );
        }
        let has_files = !clip.summary.files.is_empty();
        if plain && has_files {
            p.protect_derived_text([id], &joined_paths)?;
        }
        let png;
        let content = match kind {
            Kind::Image => match clip.image_path.as_deref() {
                Some(path) => {
                    png = clipd_core::read_image(path)?;
                    WriteContent::ImagePng(&png)
                }
                None => anyhow::bail!("image file is missing"),
            },
            Kind::File if has_files && !plain => WriteContent::Files(&clip.summary.files),
            Kind::File if has_files => WriteContent::Text {
                text: &joined_paths,
                html: None,
            },
            _ => WriteContent::Text {
                text: clip.text.as_deref().unwrap_or_default(),
                html: if plain || strip_html {
                    None
                } else {
                    clip.html.as_deref()
                },
            },
        };
        use crate::reuse::Fingerprint;
        let fingerprint = match &content {
            WriteContent::Text { .. } if has_files => return clipd_capture::write_clip(content),
            WriteContent::Text { text, .. } => Fingerprint::text(text),
            WriteContent::Files(paths) => Fingerprint::files(paths),
            WriteContent::ImagePng(_) => Fingerprint::Image(
                p.store()
                    .content_hash(id)?
                    .ok_or_else(|| anyhow::anyhow!("Image unavailable"))?,
            ),
        };
        crate::reuse::write(id, fingerprint, || clipd_capture::write_clip(content))
    })?;
    tracing::debug!(%id, kind = kind.as_str(), plain, "wrote clip to clipboard");
    Ok(kind)
}

/// A text clip run through a transform. Sensitive (masked) and non-text
/// clips are refused: transforms are for things you meant to paste as text.
pub(crate) fn transformed_text(p: &Pipeline, id: &str, t: Transform) -> CmdResult<String> {
    let clip = guard("reading clip", || p.store().get(id))?
        .ok_or_else(|| "That clip no longer exists".to_string())?;
    if clip.summary.masked || clip.summary.kind == Kind::Sensitive {
        return Err("Sensitive clips can't be transformed".into());
    }
    let Some(text) = clip.text.as_deref() else {
        return Err("This clip has no text to transform".into());
    };
    clipd_core::apply_transform_for(t, clip.summary.subkind.as_deref(), text)
        .map_err(|e| format!("That action doesn't apply to this clip ({e})"))
}

/// Write a clip to the clipboard; with a transform, the transformed text
/// goes out as plain text (no HTML flavor).
#[cfg(desktop)]
fn write_back_with(
    p: &Pipeline,
    id: &str,
    plain: bool,
    transform: Option<Transform>,
    strip_html: bool,
) -> CmdResult<()> {
    let Some(t) = transform else {
        return write_format(p, id, plain, strip_html).map(|_| ());
    };
    let text = transformed_text(p, id, t)?;
    guard("writing to clipboard", || {
        p.protect_derived_text([id], &text)?;
        clipd_capture::write_clip(WriteContent::Text {
            text: &text,
            html: None,
        })
    })?;
    tracing::debug!(%id, transform = ?t, "wrote transformed clip to clipboard");
    Ok(())
}

#[cfg(desktop)]
#[tauri::command]
pub async fn copy_joined(app: AppHandle, ids: Vec<String>, separator: String) -> CmdResult<()> {
    let p = pipeline(&app)?;
    blocking(move || {
        guard("joining clips", || {
            anyhow::ensure!(
                (1..=20).contains(&ids.len()) && separator.len() <= 256,
                "Invalid selection"
            );
            let mut joined = String::new();
            for (i, id) in ids.iter().enumerate() {
                let clip = p
                    .store()
                    .get(id)?
                    .ok_or_else(|| anyhow::anyhow!("Clip no longer available"))?;
                anyhow::ensure!(
                    !clip.summary.masked
                        && !matches!(
                            clip.summary.kind,
                            Kind::Sensitive | Kind::File | Kind::Image
                        )
                        && clip
                            .summary
                            .expires_at
                            .is_none_or(|t| t > clipd_core::now_millis()),
                    "Only ordinary text clips can be combined"
                );
                let text = clip
                    .text
                    .ok_or_else(|| anyhow::anyhow!("Text unavailable"))?;
                if i > 0 {
                    joined.push_str(&separator);
                }
                anyhow::ensure!(
                    joined.len() + text.len() <= 2 * 1024 * 1024,
                    "Combined text exceeds 2 MiB"
                );
                joined.push_str(&text);
            }
            p.protect_derived_text(ids.iter().map(String::as_str), &joined)?;
            clipd_capture::write_clip(WriteContent::Text {
                text: &joined,
                html: None,
            })
        })
    })
    .await
}

#[cfg(desktop)]
#[tauri::command]
pub async fn save_draft(
    app: AppHandle,
    id: String,
    original: String,
    revision: Millis,
    draft: String,
) -> CmdResult<()> {
    let p = pipeline(&app)?;
    blocking(move || {
        guard("saving draft", || {
            p.save_draft(&id, &original, revision, &draft)
        })
    })
    .await?;
    notify_updated(&app);
    Ok(())
}

/// Private one-time edit or excerpt. Never record the draft in history.
#[cfg(desktop)]
#[tauri::command]
pub fn copy_draft(
    app: AppHandle,
    id: String,
    original: String,
    revision: i64,
    draft: String,
) -> CmdResult<()> {
    let p = pipeline(&app)?;
    guard("copying draft", || {
        let clip = p
            .store()
            .get(&id)?
            .ok_or_else(|| anyhow::anyhow!("Clip unavailable"))?;
        anyhow::ensure!(
            !clip.summary.masked
                && !matches!(
                    clip.summary.kind,
                    Kind::Sensitive | Kind::File | Kind::Image
                )
                && clip
                    .summary
                    .expires_at
                    .is_none_or(|t| t > clipd_core::now_millis())
                && clip.summary.last_seen_at == revision
                && clip.text.as_deref() == Some(original.as_str()),
            "Clip changed. Reopen it."
        );
        anyhow::ensure!(
            !draft.is_empty() && draft.len() <= 2 * 1024 * 1024,
            "Choose up to 2 MiB of text"
        );
        p.protect_derived_text([id.as_str()], &draft)?;
        clipd_capture::write_sensitive_text(&draft)
    })
}

/// Preview of a transform: the text that copy/paste with it would write.
#[tauri::command]
pub async fn transform_clip(app: AppHandle, id: String, transform: Transform) -> CmdResult<String> {
    let p = pipeline(&app)?;
    blocking(move || transformed_text(&p, &id, transform)).await
}

/// Transforms that make sense for this clip and would change it.
#[tauri::command]
pub async fn clip_actions(app: AppHandle, id: String) -> CmdResult<Vec<Transform>> {
    let p = pipeline(&app)?;
    blocking(move || {
        let clip = guard("reading clip", || p.store().get(&id))?
            .ok_or_else(|| "That clip no longer exists".to_string())?;
        if clip.summary.masked {
            return Ok(Vec::new());
        }
        Ok(clipd_core::available_transforms(
            clip.summary.kind,
            clip.summary.subkind.as_deref(),
            clip.text.as_deref().unwrap_or_default(),
        ))
    })
    .await
}

#[cfg(desktop)]
#[tauri::command]
pub async fn copy_clip(
    app: AppHandle,
    id: String,
    plain: bool,
    transform: Option<Transform>,
) -> CmdResult<()> {
    let p = pipeline(&app)?;
    note_transform_write(&app, transform);
    blocking(move || write_back_with(&p, &id, plain, transform, false)).await
}

/// See [`AppState::transform_write`].
#[cfg(desktop)]
fn note_transform_write(app: &AppHandle, transform: Option<Transform>) {
    if transform.is_some() {
        *lock(&app.state::<AppState>().transform_write) = Some(std::time::Instant::now());
    }
}

#[cfg(desktop)]
#[tauri::command]
pub fn picker_format(
    app: AppHandle,
    change: Option<(String, bool)>,
) -> CmdResult<Option<(String, bool)>> {
    let state = app.state::<AppState>();
    let Some(exe) = (*lock(&state.paste_target)).and_then(clipd_capture::destination_name) else {
        return Ok(None);
    };
    if let Some((expected, plain)) = change {
        if exe != expected {
            return Err("Paste target changed".into());
        }
        state.change_settings(
            |s| {
                s.plain_destinations.retain(|d| d != &exe);
                if plain {
                    s.plain_destinations.push(exe.clone());
                }
                Ok(())
            },
            |_, _| Ok(()),
        )?;
    }
    let plain = state.settings().plain_destinations.contains(&exe);
    Ok(Some((exe, plain)))
}

/// Write the clip, hide the picker and paste into the window that was
/// focused before it opened. A rejected paste still leaves one successful copy.
#[cfg(desktop)]
#[tauri::command]
pub async fn paste_clip(
    app: AppHandle,
    id: String,
    plain: bool,
    transform: Option<Transform>,
    original_format: Option<bool>,
) -> CmdResult<&'static str> {
    let p = pipeline(&app)?;
    let generation = app
        .state::<AppState>()
        .picker_generation
        .load(std::sync::atomic::Ordering::SeqCst);
    let target = *lock(&app.state::<AppState>().paste_target);
    let destination = target.and_then(clipd_capture::destination_name);
    let prefer_plain = destination.as_ref().is_some_and(|name| {
        app.state::<AppState>()
            .settings()
            .plain_destinations
            .contains(name)
    });
    let strip_html = prefer_plain && !original_format.unwrap_or(false);
    note_transform_write(&app, transform);
    blocking(move || write_back_with(&p, &id, plain, transform, strip_html)).await?;
    let Some(target) = target else {
        return Ok("copiedOnly");
    };
    if (cfg!(windows)
        && (destination.is_none() || clipd_capture::destination_name(target) != destination))
        || generation
            != app
                .state::<AppState>()
                .picker_generation
                .load(std::sync::atomic::Ordering::SeqCst)
    {
        return Ok("copiedOnly");
    }
    windows::hide_picker(&app);
    if blocking(move || guard("paste", || clipd_capture::paste_into(target)))
        .await
        .is_err()
    {
        windows::show_copy_hint(&app, generation);
        return Ok("copiedOnly");
    }
    Ok("pasted")
}

#[cfg(desktop)]
#[tauri::command]
pub fn hide_picker(app: AppHandle) {
    windows::hide_picker(&app);
}

#[cfg(desktop)]
#[tauri::command]
pub fn show_dashboard(app: AppHandle) {
    windows::hide_picker(&app);
    windows::show_dashboard(&app);
}

#[tauri::command]
pub fn open_url(app: AppHandle, url: String) -> CmdResult<()> {
    let lower = url.to_ascii_lowercase();
    let phone = cfg!(target_os = "android")
        && lower.strip_prefix("tel:").is_some_and(|n| {
            let digits = n.strip_prefix('+').unwrap_or(n);
            (7..=15).contains(&digits.len()) && digits.bytes().all(|c| c.is_ascii_digit())
        });
    if !(phone
        || lower.starts_with("https://")
        || lower.starts_with("http://")
        || lower.starts_with("mailto:"))
    {
        return Err("Unsupported destination".into());
    }
    app.opener()
        .open_url(url, None::<&str>)
        .map_err(|_| "Couldn't open the link".to_string())
}

#[cfg(desktop)]
#[tauri::command]
pub fn reveal_path(app: AppHandle, path: String) -> CmdResult<()> {
    if !std::path::Path::new(&path).exists() {
        return Err("That file was moved or deleted".to_string());
    }
    app.opener()
        .reveal_item_in_dir(path)
        .map_err(|_| "Couldn't show that file".to_string())
}

#[cfg(desktop)]
#[tauri::command]
pub fn open_data_dir(app: AppHandle) -> CmdResult<()> {
    let dir = app.state::<AppState>().data_dir.clone();
    app.opener()
        .open_path(dir.to_string_lossy(), None::<&str>)
        .map_err(|_| "Couldn't open the data folder".to_string())
}

/// Settings → AI assistants: the AI apps found here and whether ClipTrail is connected.
#[cfg(desktop)]
#[tauri::command]
pub fn ai_clients() -> Vec<crate::assistants::ClientView> {
    crate::assistants::clients()
}

#[cfg(desktop)]
#[tauri::command]
pub fn ai_connect(id: String) -> CmdResult<Vec<crate::assistants::ClientView>> {
    crate::assistants::connect(&id).map_err(|e| format!("{e:#}"))?;
    Ok(crate::assistants::clients())
}

#[cfg(desktop)]
#[tauri::command]
pub fn ai_disconnect(id: String) -> CmdResult<Vec<crate::assistants::ClientView>> {
    crate::assistants::disconnect(&id).map_err(|e| format!("{e:#}"))?;
    Ok(crate::assistants::clients())
}

#[cfg(desktop)]
#[tauri::command]
pub fn ai_connect_all() -> CmdResult<Vec<crate::assistants::ClientView>> {
    crate::assistants::connect_all().map_err(|e| format!("{e:#}"))?;
    Ok(crate::assistants::clients())
}

#[cfg(desktop)]
#[tauri::command]
pub fn ai_disconnect_all() -> CmdResult<Vec<crate::assistants::ClientView>> {
    crate::assistants::disconnect_all().map_err(|e| format!("{e:#}"))?;
    Ok(crate::assistants::clients())
}

/// The setup block for any other MCP app.
#[cfg(desktop)]
#[tauri::command]
pub fn ai_config_snippet() -> CmdResult<String> {
    crate::assistants::snippet().map_err(|e| format!("{e:#}"))
}

#[cfg(desktop)]
#[tauri::command]
pub fn get_autostart(app: AppHandle) -> bool {
    app.autolaunch().is_enabled().unwrap_or(false)
}

/// Quit from the dashboard (the only way when the tray icon is hidden).
#[cfg(desktop)]
#[tauri::command]
pub fn quit_app(app: AppHandle) {
    app.exit(0);
}

#[cfg(desktop)]
#[tauri::command]
pub fn set_autostart(app: AppHandle, enabled: bool) -> CmdResult<()> {
    let al = app.autolaunch();
    let r = if enabled { al.enable() } else { al.disable() };
    r.map_err(|_| "Couldn't change the login item".to_string())?;
    app.state::<AppState>().remember_autostart(enabled);
    let _ = app.emit("settings-changed", ());
    tray::refresh(&app);
    Ok(())
}

pub fn pause(app: &AppHandle, p: Pause) -> CmdResult<()> {
    let state = app.state::<AppState>();
    state.set_pause(p)?;
    tracing::info!(?p, "capture pause changed");
    let _ = app.emit("capture-changed", state.capture_state());
    tray::refresh(app);
    Ok(())
}

#[tauri::command]
pub fn capture_state(app: AppHandle) -> CaptureState {
    app.state::<AppState>().capture_state()
}

#[tauri::command]
pub fn skip_next_copy(app: AppHandle, armed: bool) -> CmdResult<()> {
    let state = app.state::<AppState>();
    state.change_settings(
        |s| {
            s.skip_next = armed;
            Ok(())
        },
        |_, _| Ok(()),
    )?;
    let _ = app.emit("capture-changed", state.capture_state());
    tray::refresh(&app);
    Ok(())
}

/// `minutes`: None = until resumed.
#[tauri::command]
pub fn pause_capture(app: AppHandle, minutes: Option<u32>) -> CmdResult<()> {
    let p = match minutes {
        Some(m) => Pause::Until(clipd_core::now_millis() + m as Millis * 60_000),
        None => Pause::Indefinite,
    };
    pause(&app, p)
}

#[tauri::command]
pub fn resume_capture(app: AppHandle) -> CmdResult<()> {
    pause(&app, Pause::Off)
}

/// Whether paste-back can post synthetic input. Always true off macOS;
/// the Settings page shows the Accessibility explainer when this is false.
#[cfg(desktop)]
#[tauri::command]
pub fn accessibility_state() -> bool {
    clipd_capture::accessibility_trusted()
}

/// Deep-link into System Settings → Privacy & Security → Accessibility so
/// the user can allow paste-back. (There's no programmatic grant; the OS
/// requires the toggle in Settings.)
#[cfg(desktop)]
#[tauri::command]
pub fn open_accessibility_settings() -> CmdResult<()> {
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility")
            .status()
            .map_err(|_| "Couldn't open System Settings".to_string())?;
        Ok(())
    }
    #[cfg(not(target_os = "macos"))]
    {
        Err("Accessibility permission is only needed on macOS".into())
    }
}

#[cfg(desktop)]
#[tauri::command]
pub fn window_effects(window: Window, app: AppHandle) -> bool {
    app.state::<AppState>().effect(window.label())
}

/// Pause ClipTrail's global hotkeys while Settings records a new one.
#[cfg(desktop)]
#[tauri::command]
pub fn suspend_hotkeys(app: AppHandle, suspended: bool) {
    shortcuts::suspend(&app, suspended);
}

#[cfg(desktop)]
#[tauri::command]
pub fn set_window_theme(app: AppHandle, dark: bool) {
    windows::set_theme(&app, dark);
}

#[tauri::command]
pub fn backend_status(app: AppHandle) -> Option<String> {
    let state = app.state::<AppState>();
    let error = state.init_error();
    #[cfg(desktop)]
    if error.is_none()
        && !lock(&state.watcher)
            .as_ref()
            .is_some_and(|h| h.is_running())
    {
        return Some("Clipboard watcher stopped".into());
    }
    error
}

#[cfg(desktop)]
#[tauri::command]
pub async fn retry_watcher(app: AppHandle) -> CmdResult<()> {
    pipeline(&app)?;
    crate::start_watcher(&app);
    let _ = app.emit("backend-changed", ());
    tray::refresh(&app);
    backend_status(app).map_or(Ok(()), Err)
}

#[derive(Serialize)]
pub struct SettingsView {
    settings: Settings,
    default_excluded_apps: Vec<String>,
    autostart: bool,
    pub(crate) data_dir: String,
    version: String,
    capture: CaptureState,
    platform: &'static str,
    #[cfg(target_os = "linux")]
    session_support: &'static str,
    /// A global hotkey from the settings that couldn't be registered.
    hotkey_error: Option<String>,
}

fn settings_view(app: &AppHandle) -> SettingsView {
    let state = app.state::<AppState>();
    SettingsView {
        settings: state.settings(),
        default_excluded_apps: lock(&state.default_excluded).clone(),
        #[cfg(desktop)]
        autostart: app.autolaunch().is_enabled().unwrap_or(false),
        #[cfg(mobile)]
        autostart: false,
        data_dir: state.data_dir.display().to_string(),
        version: app.package_info().version.to_string(),
        capture: state.capture_state(),
        platform: std::env::consts::OS,
        #[cfg(target_os = "linux")]
        session_support: clipd_capture::session_support(),
        #[cfg(desktop)]
        hotkey_error: lock(&state.hotkey_error).clone(),
        #[cfg(mobile)]
        hotkey_error: None,
    }
}

// ---- passphrase lock --------------------------------------------------------

#[cfg(desktop)]
#[derive(Serialize)]
pub struct LockView {
    /// "off" | "locked" | "unlocked"
    pub state: &'static str,
    /// Where the keys live ("Windows Credential Manager", "file (...)", ...).
    pub keystore: String,
}

#[cfg(desktop)]
fn lock_view(app: &AppHandle) -> CmdResult<LockView> {
    let state = app.state::<AppState>();
    let ks = state.core_arc().keystore()?;
    let s = clipd_sync::lock::state(&*ks).map_err(|e| format!("{e:#}"))?;
    Ok(LockView {
        state: match s {
            clipd_sync::lock::LockState::Off => "off",
            clipd_sync::lock::LockState::Locked => "locked",
            clipd_sync::lock::LockState::Unlocked => "unlocked",
        },
        keystore: ks.describe(),
    })
}

#[cfg(desktop)]
#[tauri::command]
pub fn lock_status(app: AppHandle) -> CmdResult<LockView> {
    lock_view(&app)
}

/// Unlock the key store, then reopen the pipeline (it failed at startup).
#[cfg(desktop)]
#[tauri::command]
pub async fn lock_unlock(app: AppHandle, passphrase: String) -> CmdResult<()> {
    let core = app.state::<AppState>().core_arc();
    let ks = core.keystore()?;
    blocking(move || {
        clipd_sync::lock::unlock(&*ks, &passphrase).map_err(|e| format!("{e:#}"))?;
        core.reload_pipeline()
    })
    .await?;
    crate::sync::start_if_enabled(&app);
    let _ = app.emit("backend-changed", ());
    let _ = app.emit("clips-updated", ());
    Ok(())
}

/// Turn the passphrase lock on (wraps the secrets in the key store).
#[cfg(desktop)]
#[tauri::command]
pub async fn lock_enable(app: AppHandle, passphrase: String) -> CmdResult<()> {
    crate::assistants::end_session();
    let core = app.state::<AppState>().core_arc();
    let ks = core.keystore()?;
    blocking(move || clipd_sync::lock::enable(&*ks, &passphrase).map_err(|e| format!("{e:#}")))
        .await?;
    let _ = app.emit("settings-changed", ());
    Ok(())
}

#[cfg(desktop)]
#[tauri::command]
pub async fn lock_change(app: AppHandle, current: String, new: String) -> CmdResult<()> {
    crate::assistants::end_session();
    let core = app.state::<AppState>().core_arc();
    let ks = core.keystore()?;
    blocking(move || clipd_sync::lock::change(&*ks, &current, &new).map_err(|e| format!("{e:#}")))
        .await?;
    let _ = app.emit("settings-changed", ());
    Ok(())
}

#[cfg(desktop)]
#[tauri::command]
pub async fn lock_disable(app: AppHandle, passphrase: String) -> CmdResult<()> {
    crate::assistants::end_session();
    let core = app.state::<AppState>().core_arc();
    let ks = core.keystore()?;
    blocking(move || clipd_sync::lock::disable(&*ks, &passphrase).map_err(|e| format!("{e:#}")))
        .await?;
    crate::session::disable();
    let _ = app.emit("settings-changed", ());
    Ok(())
}

#[tauri::command]
pub fn get_settings(app: AppHandle) -> SettingsView {
    settings_view(&app)
}

#[tauri::command]
pub async fn update_settings(
    app: AppHandle,
    settings: serde_json::Value,
) -> CmdResult<SettingsView> {
    let state = app.state::<AppState>();
    #[cfg(desktop)]
    let mut restoring = false;
    let (old, new) = state.change_settings(
        |s| s.patch(settings),
        |before, after| {
            #[cfg(desktop)]
            if before.picker_shortcut != after.picker_shortcut
                || before.dashboard_shortcut != after.dashboard_shortcut
                || before.favorite_slots != after.favorite_slots
            {
                // change_settings invokes us again with the saved settings
                // on failure. Some bindings may already have been unavailable.
                if restoring {
                    shortcuts::apply_at_launch(&app, after);
                    return Ok(());
                }
                restoring = true;
                return shortcuts::apply(&app, after);
            }
            #[cfg(mobile)]
            let _ = (before, after);
            Ok(())
        },
    )?;
    if old == new {
        return Ok(settings_view(&app));
    }
    if new.retention_days != old.retention_days && new.retention_days.is_some() {
        let app2 = app.clone();
        std::thread::spawn(move || crate::maintenance::apply_retention(&app2));
    }

    if new.show_tray_icon != old.show_tray_icon {
        tray::set_visible(&app, new.show_tray_icon);
    }

    let _ = app.emit("settings-changed", ());
    tray::refresh(&app);
    Ok(settings_view(&app))
}
