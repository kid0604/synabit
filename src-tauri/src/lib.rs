pub mod app_shell;
pub mod calendar;
pub mod commands;
pub mod db;
pub mod error;
pub mod models;
pub mod people;
pub mod pipeline;
pub mod query;
pub mod refusal;
pub mod path_utils;
pub mod quit;
pub mod search;
pub mod search_fold;
#[cfg(test)]
mod search_gate;
pub mod utils;

pub mod chat_engine;
pub mod feed_engine;
pub mod invariants;
pub mod file_index;
pub mod file_text;
pub mod safe;
pub mod secrets;
pub mod syn;
pub mod sync;
pub mod timeline;
pub mod utilities;
pub mod vault_archive;
pub mod watcher;


use commands::{
    calendar_subs, capture, chat, feeds, files, finance, kept_copies, migration, nexus, nodes, people as people_commands,
    syn as syn_commands,
    rename_property,
    sync as sync_cmds, thumbnails, trash, vault_health, versions, whiteboards,
};
use db::DbBridge;

/// The system-wide shortcut that opens the compose box.
///
/// This is the desktop half of what a share sheet and a launcher shortcut do
/// on a phone: the point of a capture inbox is the distance between having a
/// thought and having it written down, and on a desktop that distance is
/// measured in whether you had to leave what you were doing.
///
/// It fires the same `quickcap/compose` deep link the Android launcher
/// shortcut does, so there is one path to "let me write something" rather
/// than one per surface.
#[cfg(desktop)]
fn register_capture_hotkey(app: &tauri::AppHandle) {
    use tauri_plugin_global_shortcut::{Code, Modifiers, Shortcut, ShortcutState};

    // Cmd/Ctrl+Shift+Space. Chosen to sit clear of the obvious neighbours —
    // Spotlight owns Cmd+Space, and input-source switching owns Ctrl+Space.
    let shortcut = Shortcut::new(Some(Modifiers::SHIFT | Modifiers::SUPER), Code::Space);
    // Cmd+Alt+Backslash on a Mac, Ctrl+Alt+Backslash elsewhere — `SUPER`
    // there is the Windows key. Safe's Quick Access. One plugin holds both,
    // so the handler tells them apart by id.
    #[cfg(target_os = "macos")]
    let safe_modifiers = Modifiers::ALT | Modifiers::SUPER;
    #[cfg(not(target_os = "macos"))]
    let safe_modifiers = Modifiers::ALT | Modifiers::CONTROL;
    let safe_shortcut = Shortcut::new(Some(safe_modifiers), Code::Backslash);
    let safe_id = safe_shortcut.id();

    let handler_app = app.clone();
    let plugin = tauri_plugin_global_shortcut::Builder::new()
        .with_handler(move |_app, pressed, event| {
            // Key-down only. Without this the window is raised twice per press.
            if event.state() != ShortcutState::Pressed {
                return;
            }
            if pressed.id() == safe_id {
                surface_safe_quick(&handler_app);
            } else {
                surface_quick_entry(&handler_app);
            }
        })
        .build();

    if let Err(e) = app.plugin(plugin) {
        log::error!("global shortcut plugin failed to start: {e}");
        return;
    }

    // Another app may already own the combination. That is a normal thing for
    // a shortcut to lose, and no reason to fail startup — every other way into
    // QuickCap still works.
    use tauri_plugin_global_shortcut::GlobalShortcutExt;
    match app.global_shortcut().register(shortcut) {
        Ok(()) => log::info!("capture hotkey registered: Cmd/Ctrl+Shift+Space"),
        Err(e) => log::warn!("capture hotkey unavailable, most likely taken by another app: {e}"),
    }
    match app.global_shortcut().register(safe_shortcut) {
        Ok(()) => log::info!("Safe Quick Access hotkey registered: Cmd/Ctrl+Alt+\\"),
        Err(e) => log::warn!("Safe Quick Access hotkey unavailable, most likely taken by another app: {e}"),
    }
}

/// Safe's Quick Access: find an item and copy from it without opening the
/// app — the desktop's stand-in for a browser extension.
///
/// A window of its own rather than a mode of the capture box: this one may
/// use Safe's commands and that one has no business to. Built hidden, like the
/// capture box, so the hotkey shows it at once.
#[cfg(desktop)]
fn build_safe_quick_window(app: &tauri::AppHandle) -> tauri::Result<()> {
    use tauri::{WebviewUrl, WebviewWindowBuilder};

    WebviewWindowBuilder::new(app, "safe-quick", WebviewUrl::App("index.html#/safe-quick".into()))
        .title("Synabit — Safe")
        .inner_size(560.0, 420.0)
        .decorations(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .resizable(false)
        .visible(false)
        .center()
        .build()?;
    Ok(())
}

#[cfg(desktop)]
fn surface_safe_quick(app: &tauri::AppHandle) {
    use tauri::{Emitter, Manager};
    #[cfg(target_os = "macos")]
    {
        let _ = app.show();
    }
    let Some(window) = app.get_webview_window("safe-quick") else {
        surface_main_window(app);
        return;
    };
    let _ = window.center();
    let _ = window.show();
    let _ = window.set_focus();
    // The window was built once and hidden since; tell it to look again —
    // the Safe may have locked, or the vault changed, while it was away.
    let _ = window.emit("safe-quick://shown", ());
}

/// The window the hotkey opens: a box over the user's work, not the app.
///
/// Built hidden at startup and shown on demand, because a window created at
/// the moment the hotkey fires would have to load a webview first — and a
/// capture box that takes a second to appear is one people stop reaching for.
/// Kept alive afterwards for the same reason.
#[cfg(desktop)]
fn build_quick_entry_window(app: &tauri::AppHandle) -> tauri::Result<()> {
    use tauri::{WebviewUrl, WebviewWindowBuilder};

    WebviewWindowBuilder::new(
        app,
        "quick-entry",
        WebviewUrl::App("index.html#/quick-entry".into()),
    )
    .title("Synabit — quick capture")
    .inner_size(620.0, 148.0)
    // No title bar: this is a panel, and a close button on it would only
    // offer a worse version of Escape.
    .decorations(false)
    .always_on_top(true)
    .skip_taskbar(true)
    .resizable(false)
    .visible(false)
    .center()
    .build()?;

    Ok(())
}

/// Put the capture box in front of whatever the user is doing.
///
/// Centred on every appearance rather than once: the window outlives the
/// screen arrangement, and a panel that opens on a monitor that is no longer
/// there is indistinguishable from a hotkey that does not work.
#[cfg(desktop)]
fn surface_quick_entry(app: &tauri::AppHandle) {
    use tauri::Manager;
    #[cfg(target_os = "macos")]
    {
        let _ = app.show();
    }
    let Some(window) = app.get_webview_window("quick-entry") else {
        // The panel failed to build at startup; the main window is a worse
        // answer than nothing at all.
        surface_main_window(app);
        return;
    };
    let _ = window.center();
    let _ = window.show();
    let _ = window.set_focus();
}

/// Hand a question from the quick-entry box to the main window's ask bar.
///
/// The box does not grow a chat of its own. It is a panel over somebody else's
/// work, sized for one sentence, and an answer is paragraphs with links into
/// the vault — which the main window already knows how to show, open and
/// continue in Messages. So the question goes where answers already live, and
/// the main window is brought forward to show it.
///
/// The text is left in `QuickQuestion` and the event carries nothing; see that
/// type for why the words must not ride on an event every webview can hear.
#[cfg(desktop)]
#[tauri::command]
fn ask_syn_from_quick_entry(
    app: tauri::AppHandle,
    state: tauri::State<'_, capture::QuickQuestion>,
    text: String,
) -> Result<(), String> {
    use tauri::Emitter;
    state.put(&text).map_err(|e| e.to_string())?;
    surface_main_window(&app);
    app.emit("syn-quick-question", ()).map_err(|e| e.to_string())
}

/// Bring the main window to the front, wherever it was.
///
/// Shared by the hotkey and the tray, because "make Synabit visible" has more
/// than one wrong way to do it: a window minimised to the dock stays invisible
/// if it is only asked to show, and one that is merely behind another needs
/// focus rather than showing at all.
#[cfg(desktop)]
fn surface_main_window(app: &tauri::AppHandle) -> Option<tauri::window::Window> {
    // Closing hides the whole application on macOS, so bringing one window
    // forward starts by bringing the application back.
    #[cfg(target_os = "macos")]
    {
        let _ = app.show();
    }
    // `app_window`, not `get_webview_window`: the latter answers `None` as soon
    // as a second webview joins the window, which docking the browsing pane
    // does — and this is the code that brings the app back when somebody clicks
    // the Dock icon. See `app_shell::app_window`.
    let window = app_shell::app_window(app)?;
    let _ = window.unminimize();
    let _ = window.show();
    let _ = window.set_focus();
    Some(window)
}

/// The tray menu's items, kept so their text can be translated once the front
/// end knows which language the user reads.
///
/// The menu is drawn by the operating system, so it is the one piece of the
/// app's own wording that its i18n cannot reach — the same gap the Android
/// text-selection label had, and worth closing for the same reason.
#[cfg(desktop)]
pub struct TrayLabels {
    pub capture: tauri::menu::MenuItem<tauri::Wry>,
    pub open: tauri::menu::MenuItem<tauri::Wry>,
    pub quit: tauri::menu::MenuItem<tauri::Wry>,
    #[cfg(target_os = "macos")]
    pub stop_rooms: tauri::menu::MenuItem<tauri::Wry>,
}

/// Translate the tray menu. Called by the front end at startup and whenever
/// the language changes.
#[cfg(desktop)]
#[tauri::command]
#[cfg_attr(not(target_os = "macos"), allow(unused_variables))]
fn set_tray_labels(
    state: tauri::State<'_, TrayLabels>,
    capture: String,
    open: String,
    quit: String,
    stop_rooms: String,
) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    state.stop_rooms.set_text(stop_rooms).map_err(|e| e.to_string())?;
    state.capture.set_text(capture).map_err(|e| e.to_string())?;
    state.open.set_text(open).map_err(|e| e.to_string())?;
    state.quit.set_text(quit).map_err(|e| e.to_string())?;
    Ok(())
}

/// QuickCap's lightning bolt, drawn rather than loaded.
///
/// A menu-bar icon has to be a template: macOS reads only its alpha channel
/// and paints the result to match the bar. That rules out the app icon, an
/// opaque square which becomes a solid block, and it rules out reusing any of
/// `icons/` for the same reason.
///
/// Rasterising the shape here keeps it to one function with the outline
/// visible in it, instead of five PNGs nobody can edit — the same call as the
/// Android shortcut, which is a vector for the same reason. The outline is
/// lucide's `zap`, so the tray matches the icon QuickCap uses inside the app.
#[cfg(desktop)]
fn bolt_icon(size: u32) -> tauri::image::Image<'static> {
    // lucide `zap`, in its own 24×24 box.
    const OUTLINE: [(f32, f32); 6] = [
        (13.0, 2.0),
        (3.0, 14.0),
        (12.0, 14.0),
        (11.0, 22.0),
        (21.0, 10.0),
        (12.0, 10.0),
    ];
    const BOX: f32 = 24.0;
    /// Samples per axis. Edges of a bolt are all diagonal, and without this
    /// they come out as visible stairs at menu-bar size.
    const SAMPLES: u32 = 4;

    let inside = |x: f32, y: f32| {
        let mut hit = false;
        let mut j = OUTLINE.len() - 1;
        for i in 0..OUTLINE.len() {
            let (xi, yi) = OUTLINE[i];
            let (xj, yj) = OUTLINE[j];
            if (yi > y) != (yj > y) && x < (xj - xi) * (y - yi) / (yj - yi) + xi {
                hit = !hit;
            }
            j = i;
        }
        hit
    };

    let mut rgba = Vec::with_capacity((size * size * 4) as usize);
    let scale = BOX / size as f32;

    for py in 0..size {
        for px in 0..size {
            let mut covered = 0u32;
            for sy in 0..SAMPLES {
                for sx in 0..SAMPLES {
                    let x = (px as f32 + (sx as f32 + 0.5) / SAMPLES as f32) * scale;
                    let y = (py as f32 + (sy as f32 + 0.5) / SAMPLES as f32) * scale;
                    if inside(x, y) {
                        covered += 1;
                    }
                }
            }
            let alpha = (covered * 255 / (SAMPLES * SAMPLES)) as u8;
            // Black where it is opaque. Under a template the colour is
            // discarded, and off a template a dark glyph is still the right
            // answer for a light menu bar.
            rgba.extend_from_slice(&[0, 0, 0, alpha]);
        }
    }

    tauri::image::Image::new_owned(rgba, size, size)
}

/// The menu-bar icon, and the reason closing the window no longer quits.
///
/// A global hotkey only exists while the process does. Without somewhere for
/// the app to live after its window is closed, the shortcut works exactly
/// during the period when the user already has the compose box in front of
/// them — and stops working the moment it would start being useful.
#[cfg(desktop)]
fn setup_tray(app: &tauri::AppHandle) -> tauri::Result<()> {
    use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
    use tauri::tray::TrayIconBuilder;
    use tauri::Manager;

    // English to begin with; `set_tray_labels` replaces these as soon as the
    // front end has loaded the user's language.
    let capture = MenuItem::with_id(app, "capture", "New quick cap", true, None::<&str>)?;
    let open = MenuItem::with_id(app, "open", "Open Synabit", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit Synabit", true, None::<&str>)?;

    // Always there rather than only while a room runs: this is what somebody
    // reaches for when something has gone wrong, and it does nothing if nothing is
    // running. It asks no model and depends on nothing but the kernel's answer.
    #[cfg(target_os = "macos")]
    let stop_rooms =
        MenuItem::with_id(app, "stop_rooms", "Stop all commands Syn is running", true, None::<&str>)?;

    let menu = Menu::with_items(
        app,
        &[
            &capture,
            &open,
            &PredefinedMenuItem::separator(app)?,
            #[cfg(target_os = "macos")]
            &stop_rooms,
            &quit,
        ],
    )?;

    app.manage(TrayLabels {
        capture: capture.clone(),
        open: open.clone(),
        quit: quit.clone(),
        #[cfg(target_os = "macos")]
        stop_rooms: stop_rooms.clone(),
    });

    TrayIconBuilder::with_id("main")
        .icon(bolt_icon(44))
        // macOS builds a menu-bar icon out of the alpha channel when it is a
        // template, which is what lets one image read correctly against both a
        // light and a dark menu bar. It is also why the app icon cannot be
        // used here: it is an opaque square, so as a template it renders as a
        // filled white block — which is exactly what appeared.
        .icon_as_template(cfg!(target_os = "macos"))
        .tooltip("Synabit")
        .menu(&menu)
        // The menu is the whole point of the icon on Windows and Linux, where
        // a left click would otherwise do nothing discoverable.
        .show_menu_on_left_click(true)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "capture" => surface_quick_entry(app),
            "open" => {
                surface_main_window(app);
            }
            // The only way out, now that closing the window hides it. Without
            // this the app would be genuinely impossible to quit.
            "quit" => app.exit(0),
            #[cfg(target_os = "macos")]
            "stop_rooms" => commands::machine::stop_all_from_tray(app),
            _ => {}
        })
        .build(app)?;

    log::info!("tray icon created");
    Ok(())
}

/// Put Synabit out of the way without stopping it.
///
/// The app has to outlive its window for the global hotkey to mean anything,
/// otherwise the shortcut works only while the compose box is already on
/// screen. The tray's Quit is the way out.
///
/// macOS hides the *application*, not the window, and the difference decides
/// whether the Dock icon works: with only the window hidden, the app keeps an
/// icon that does nothing, because the one thing that would restore it —
/// `applicationShouldHandleReopen` — never arrives. Hiding the application
/// makes the Dock click AppKit's business, and AppKit has always known how to
/// unhide an app.
#[cfg(desktop)]
#[tauri::command]
fn hide_to_background(app: tauri::AppHandle) {
    #[cfg(target_os = "macos")]
    {
        let _ = app.hide();
    }
    #[cfg(not(target_os = "macos"))]
    {
        if let Some(window) = app_shell::app_window(app) {
            let _ = window.hide();
        }
    }
}

#[tauri::command]
fn open_app_log_folder(app: tauri::AppHandle) -> Result<(), String> {
    use tauri::Manager;
    let log_dir = app.path().app_log_dir().map_err(|e| e.to_string())?;
    let log_file = log_dir.join("Synabit.log");

    // Android has no file manager to hand a path to. Every arm below is a
    // desktop `cfg`, so this used to fall through all of them and return
    // `Ok(())` having done nothing at all — the caller was told the folder had
    // been opened. Saying so is more useful than a silent success.
    #[cfg(target_os = "android")]
    {
        let _ = log_file;
        return Err(format!(
            "Opening the log folder is a desktop feature. The log is at {}",
            log_dir.display()
        ));
    }

    #[cfg(target_os = "macos")]
    std::process::Command::new("open")
        .arg("-R")
        .arg(&log_file)
        .spawn()
        .map_err(|e| e.to_string())?;

    #[cfg(target_os = "windows")]
    std::process::Command::new("explorer")
        .arg("/select,")
        .arg(&log_file)
        .spawn()
        .map_err(|e| e.to_string())?;

    #[cfg(target_os = "linux")]
    {
        let parent = log_file.parent().unwrap_or(&log_file);
        std::process::Command::new("xdg-open")
            .arg(parent)
            .spawn()
            .map_err(|e| e.to_string())?;
    }

    // Unreachable on Android, where the arm above returns. Reachable on every
    // other target, where each arm falls through to it.
    #[allow(unreachable_code)]
    Ok(())
}

#[cfg(target_os = "android")]
#[ctor::ctor]
fn init_rustls() {
    let _ = rustls::crypto::ring::default_provider().install_default();
}

/// Send every panic to the log file as well as to stderr.
///
/// A bundled app has no terminal, so the default hook's message goes nowhere a
/// user can find it, and a panic on a background thread — a sync task, the
/// watcher — just stops that work with no trace. The default hook still runs
/// after, so development output is unchanged.
///
/// Installed before the log plugin exists; `log` drops records until a logger
/// is set, which costs only panics from the first moments of startup.
fn install_panic_logger() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let payload = info.payload();
        let message = payload
            .downcast_ref::<&str>()
            .copied()
            .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
            .unwrap_or("(non-string panic payload)");
        let location = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_else(|| "unknown location".to_string());
        let thread = std::thread::current();
        // `capture` honours RUST_BACKTRACE, so this is free unless someone
        // asked for backtraces.
        let backtrace = std::backtrace::Backtrace::capture();
        let backtrace = match backtrace.status() {
            std::backtrace::BacktraceStatus::Captured => format!("\n{backtrace}"),
            _ => String::new(),
        };
        log::error!(
            "panic on thread '{}' at {}: {}{}",
            thread.name().unwrap_or("<unnamed>"),
            location,
            message,
            backtrace
        );
        default_hook(info);
    }));
}

/// The database could not be opened even after setting the damaged one aside.
///
/// Say so in a native dialog and quit, rather than panic with a message only a
/// terminal would show, or carry on with no database for every command to trip
/// over. The dialog is non-blocking because setup runs on the main thread,
/// which the blocking variant must not be called from; quitting waits for the
/// user's click instead.
fn fail_startup_on_database(app: &tauri::AppHandle, error: &crate::error::AppError) {
    use tauri::Manager;
    use tauri_plugin_dialog::{DialogExt, MessageDialogKind};
    log::error!("Synabit cannot start: the database could not be opened: {error}");
    // A phone has no window to hide; the dialog covers the app there.
    #[cfg(desktop)]
    for window in app.webview_windows().values() {
        let _ = window.hide();
    }
    let data_dir = app
        .path()
        .app_data_dir()
        .map(|d| d.display().to_string())
        .unwrap_or_else(|_| "the app data folder".to_string());
    let handle = app.clone();
    app.dialog()
        .message(format!(
            "Synabit could not open its database and has to close.\n\n{error}\n\n\
             Your notes are untouched — they are files in your vault. Any damaged \
             database has been kept beside the new one in {data_dir}."
        ))
        .title("Synabit cannot start")
        .kind(MessageDialogKind::Error)
        .show(move |_| handle.exit(1));
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Behind `black_box`, so the linker keeps the whole app: what is measured
    // has to be this binary, with everything it loads, not a stripped stub.
    #[cfg(all(target_os = "macos", feature = "machine-selftest"))]
    if std::hint::black_box(true) {
        syn::machine::selftest::run_as_the_app();
        return;
    }
    install_panic_logger();
    tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_os::init())
        .plugin(tauri_plugin_deep_link::init())
        // Desktop only: a phone has no login items, and the capture surfaces
        // there survive a reboot on their own.
        //
        // Registering the plugin does not switch anything on. Nothing starts
        // with the machine until the user asks for it in Settings, which is
        // the only defensible default — an app that adds itself to login
        // items unasked is one people uninstall.
        .plugin({
            #[cfg(desktop)]
            {
                tauri_plugin_autostart::init(
                    tauri_plugin_autostart::MacosLauncher::LaunchAgent,
                    None,
                )
            }
            #[cfg(not(desktop))]
            {
                tauri_plugin_os::init()
            }
        })
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_store::Builder::new().build())
        .plugin(
            tauri_plugin_log::Builder::new()
                .level(log::LevelFilter::Info)
                .max_file_size(10_000_000) // 10 MB
                // Five old files and the current one: 60 MB at most. Keeping
                // every rotated file grows without bound, and nobody reads a
                // log from three months ago.
                .rotation_strategy(tauri_plugin_log::RotationStrategy::KeepSome(5))
                // Loro narrates every merge at INFO — version vectors, each
                // text drain — which was all but every line in the file and
                // drowned the app's own. Its warnings and errors still come
                // through.
                .level_for("loro_internal", log::LevelFilter::Warn)
                .level_for("loro", log::LevelFilter::Warn)
                .filter(|metadata| {
                    // Filter out noisy iroh transport logs that flood the file
                    let target = metadata.target();
                    !target.starts_with("iroh::socket::transports")
                        && !target.starts_with("iroh::socket::remote_map")
                        && !target.starts_with("tracing::span")
                })
                .build(),
        )
        .manage(watcher::WatcherState::default())
        .manage(commands::files::ScanControl::default())
        .manage(watcher::SourceWatcherState::default())
        // One page in flight at a time — one window, one thing to watch.
        .manage(syn::browser::Waiting::default())
        // The Telegram bot's tasks and what they share. See `syn::telegram`.
        .manage(syn::telegram::TelegramState::default())
        .manage(feeds::FeedSchedulerState::default())
        // A question from the quick-entry box, until the main window takes it.
        .manage(capture::QuickQuestion::default())
        // The page's heartbeat, watched from here. See `invariants`.
        .manage(invariants::Heartbeat::default())
        // A visual is drawn in a hidden frame of the page and looked at before
        // it is kept. See `syn::visual::look`.
        .manage(syn::visual::look::Looker::Frame)
        .on_window_event(|window, event| {
            // The browsing pane's top edge is a fixed number of pixels, not a
            // fraction of the window, because the app draws its address bar in
            // that strip. `auto_resize` keeps every edge as a fraction, so
            // without this the gap grows with the window and the bar stops
            // meeting the page it belongs to. See `syn::pane::keep_arranged`.
            #[cfg(desktop)]
            if matches!(event, tauri::WindowEvent::Resized(_)) {
                use tauri::Manager;
                crate::syn::pane::keep_arranged(window.app_handle());
            }

            // Closing hides. The app has to outlive its window for the global
            // hotkey to mean anything — otherwise the shortcut stops working
            // at exactly the moment it starts being useful, which is when the
            // user is doing something else.
            //
            // The tray's Quit is the way out, and it is the only one: without
            // a tray this would make the app impossible to close, so the two
            // changes belong together.
            // A fallback only. The front end registers its own
            // `onCloseRequested`, and once it does, Tauri hands the decision to
            // JavaScript and stops delivering this event here — which is why
            // the close kept going through despite `prevent_close`. The real
            // handling lives in `App.vue`; this covers the window closing
            // before the front end has loaded.
            #[cfg(desktop)]
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == "main" {
                    api.prevent_close();

                    // macOS hides the *application*, not the window, and the
                    // difference is the whole bug: with the window hidden the
                    // app keeps a Dock icon that does nothing, because the
                    // only thing that would restore it is
                    // `applicationShouldHandleReopen` — which does not arrive.
                    //
                    // Hiding the app instead makes clicking the Dock icon
                    // AppKit's business, and AppKit has always known how to
                    // unhide an application. Nothing has to be listened for.
                    #[cfg(target_os = "macos")]
                    {
                        use tauri::Manager;
                        let _ = window.app_handle().hide();
                    }
                    #[cfg(not(target_os = "macos"))]
                    {
                        let _ = window.hide();
                    }
                }
            }
            #[cfg(not(desktop))]
            {
                let _ = (window, event);
            }
        })
        // Nothing may take the app off its own pages.
        //
        // A link in one of Syn's answers is an ordinary `<a href>`, and clicking
        // one navigated this webview: the whole window became a news site, with
        // no sidebar, no conversation and no way back — the way back being the
        // app, which was gone. `App.vue` now intercepts those clicks, and this
        // is the answer for everything that never reaches a click handler.
        //
        // The browsing pane is a different webview and is left alone. A page
        // from the internet is exactly what belongs in it.
        .on_page_load(|webview, payload| {
            crate::syn::browser::stay_home(webview, payload.url().as_str());
        })
        .setup(|app| {
            use tauri::Manager;
            log::info!("Starting Synabit Backend...");
            invariants::watch(app.handle().clone());
            #[cfg(target_os = "macos")]
            commands::machine::setup(app.handle());
            // `SYN_VISUAL_LOOK_TRIAL`: time the visual self-check in the real app, then quit.
            #[cfg(debug_assertions)]
            syn::visual::look::trial_on_start(app.handle().clone());

            // Where the app lives, learnt from the app rather than written down:
            // it is `tauri://localhost` in a bundle and `http://localhost:1420`
            // in development.
            if let Some(main) = app.get_webview(crate::app_shell::MAIN_WINDOW) {
                if let Ok(url) = main.url() {
                    crate::syn::browser::note_home(url.as_str());
                }
            }
            // `init` already sets a damaged database aside and starts fresh;
            // an error here means even that failed. Nothing below can run
            // without a database, so stop setup and let the dialog quit.
            let db = match DbBridge::init(app.handle()) {
                Ok(db) => db,
                Err(e) => {
                    fail_startup_on_database(app.handle(), &e);
                    return Ok(());
                }
            };
            log::info!("Database initialized successfully.");
            app.manage(db::DbReadPool::open_beside(&db, db::READERS));
            app.manage(std::sync::Mutex::new(db));

            // The vault the app last had open: opened, and granted, before the
            // window can ask for a file in it. The front end does not wait for
            // `start_vault_watcher` before reading notes or drawing
            // thumbnails, and the invoke gate refuses a vault that is not open.
            // See `app_shell::vault` for why Rust's own record comes first.
            let recorded = app
                .state::<crate::db::DbState>()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get_kv("vault_path")
                .ok()
                .flatten();
            let remembered = app
                .path()
                .app_data_dir()
                .ok()
                .and_then(|dir| crate::app_shell::vault::remembered_by_front_end(&dir));
            if let Some(open) = crate::app_shell::vault::restore(recorded, remembered) {
                crate::watcher::grant_vault_access(app.handle(), &open.given);
            }

            // The timeline lives in its own file beside the cache
            // (docs/features/timeline.md §1.2). Everything in it is derived
            // from the vault, so a timeline that cannot be opened costs an
            // in-memory one that fills on first use, not the app.
            let timeline = crate::timeline::TimelineStore::open_in_app_data(app.handle())
                .unwrap_or_else(|e| {
                    log::error!("timeline.db unavailable, keeping the timeline in memory: {e}");
                    crate::timeline::TimelineStore::open_in_memory()
                        .expect("an in-memory timeline")
                });
            app.manage(std::sync::Mutex::new(timeline));

            // The evidence ledger's own connection to the same file, so a long
            // sweep does not hold the timeline's lock. See `ledger::LedgerDb`.
            let ledger = app
                .path()
                .app_data_dir()
                .ok()
                .and_then(|dir| {
                    crate::timeline::ledger::LedgerDb::open(&dir.join(crate::timeline::store::FILE_NAME))
                        .map_err(|e| log::error!("ledger connection unavailable, keeping it in memory: {e}"))
                        .ok()
                })
                .unwrap_or_else(crate::timeline::ledger::LedgerDb::in_memory);
            app.manage(ledger);

            #[cfg(desktop)]
            {
                if let Err(e) = build_quick_entry_window(app.handle()) {
                    log::error!("quick capture window unavailable: {e}");
                }
                if let Err(e) = build_safe_quick_window(app.handle()) {
                    log::error!("Safe Quick Access window unavailable: {e}");
                }
                if let Err(e) = setup_tray(app.handle()) {
                    log::error!("tray icon unavailable: {e}");
                }
                register_capture_hotkey(app.handle());
            }

            // Every way into QuickCap from outside the app arrives here, as a
            // `synabit://quickcap/new?text=…` URL. Queueing is all this does:
            // the vault may be locked, unchosen, or not loaded yet, and a
            // capture that fails because of any of those teaches the user the
            // fast path cannot be trusted. See `commands::capture`.
            {
                use tauri::Emitter;
                use tauri_plugin_deep_link::DeepLinkExt;
                let capture_handle = app.handle().clone();
                app.deep_link().on_open_url(move |event| {
                    for url in event.urls() {
                        let Some(input) = commands::capture::capture_from_url(url.as_str()) else {
                            continue;
                        };
                        let state: tauri::State<'_, db::DbState> = capture_handle.state();
                        let db = state.lock().unwrap_or_else(|e| e.into_inner());
                        match commands::capture::enqueue(&db, &input) {
                            Ok(id) => {
                                log::info!(
                                    "capture queued from {}: {}",
                                    input.source.as_deref().unwrap_or("a deep link"),
                                    id
                                );
                                // Tell the window, in case one is already open
                                // with a vault: the capture should land now
                                // rather than waiting for the next launch.
                                drop(db);
                                let _ = capture_handle.emit("capture-queued", ());
                            }
                            Err(e) => log::error!("could not queue a capture: {e}"),
                        }
                    }
                });
            }

            // Rebuild FTS5 search index only when needed (schema change or first run)
            {
                let state: tauri::State<'_, db::DbState> = app.state();
                let db = state.lock().unwrap_or_else(|e| e.into_inner());
                let needs_reindex = db
                    .get_kv("fts_needs_reindex")
                    .unwrap_or(None)
                    .map(|v| v == "1")
                    .unwrap_or(false);

                if needs_reindex {
                    let start = std::time::Instant::now();
                    if let Err(e) = db.reindex_search() {
                        log::error!("Failed to build search index: {}", e);
                    } else {
                        let elapsed = start.elapsed().as_millis();
                        log::info!("Search index rebuilt in {}ms.", elapsed);
                        crate::error::logged(
                            "clear reindex flag",
                            "fts_needs_reindex",
                            db.delete_kv("fts_needs_reindex"),
                        );
                    }
                } else {
                    log::info!("FTS index is up-to-date, skipping rebuild.");
                }
            }

            // Initialize Chat Engine
            app.manage(chat_engine::ChatEngineState::default());
            chat_engine::init_engine(app.handle().clone());
            // On a phone the loop above barely runs: the system stops the app
            // moments after the screen goes off. The week ahead is handed to
            // the system's own scheduler instead, and kept in step with the
            // vault. On a desktop this does nothing — see `scheduler`.
            calendar::scheduler::watch(app.handle().clone());

            // The Telegram bot, on the computer whose keychain holds its token.
            // Desktop only: a phone is what talks to it. With no token this
            // waits, and asks nothing of the keychain — see `syn::telegram`.
            #[cfg(desktop)]
            {
                syn::telegram::start(app.handle().clone());
            }

            // App Lock
            app.manage(commands::app_lock::AppLockState::default());

            // Safe: nothing open until the user unlocks it, and it locks
            // itself again when left alone.
            app.manage(safe::clipboard::SafeClipboard::default());
            commands::safe::start_auto_lock(app.handle().clone());

            // P2P Sync
            app.manage(sync_cmds::P2pSyncState::default());

            Ok(())
        })
        // Syn's visuals, served from an origin of their own so that their
        // scripts run under their CSP rather than the app's. See `syn::visual`.
        .register_uri_scheme_protocol(syn::visual::protocol::SCHEME, |_ctx, request| {
            syn::visual::protocol::handle(&request)
        })
        // Every invoke in the app passes through here, which is the point:
        // the app's own commands skip Tauri's ACL, and every webview — remote
        // pages in the browsing pane included — is handed the means to call
        // them. `app_shell::gate` is the rule: which webview may call what,
        // with which vault, writing where. Wrapping the generated handler
        // rather than guarding each command body: one place, one rule, and a
        // new command is covered the day it is added.
        .invoke_handler({
            // Boxed for its type: `generate_handler!` expands to a closure the
            // compiler cannot name a runtime for on its own once it is bound
            // rather than passed straight in.
            #[allow(clippy::type_complexity)]
            let commands: Box<dyn Fn(tauri::ipc::Invoke<tauri::Wry>) -> bool + Send + Sync> =
                Box::new(tauri::generate_handler![
            invariants::page_alive,
            // Nodes (Universal Architecture)
            nodes::scan_all_nodes,
            nodes::scan_specific_nodes,
            nodes::get_node,
            nodes::get_nodes,
            nodes::get_node_summaries,
            nodes::get_events_in_range,
            nodes::get_event_series,
            nodes::convert_event_time,
            nodes::export_calendar_ics,
            nodes::read_calendar_ics,
            people_commands::read_contact_columns,
            people_commands::read_contacts,
            people_commands::find_contact_duplicates,
            people_commands::merge_contact,
            people_commands::last_contact_dates,
            people_commands::person_connections,
            people_commands::person_interactions,
            people_commands::person_brief,
            people_commands::path_between_people,
            people_commands::migrate_people_storage,
            people_commands::export_contacts,
            nodes::match_event_uids,
            nodes::search_event_occurrences,
            nodes::get_tasks_in_range,
            calendar_subs::list_calendar_subscriptions,
            calendar_subs::add_calendar_subscription,
            calendar_subs::set_calendar_subscription_enabled,
            calendar_subs::set_calendar_subscription_remind,
            calendar_subs::rename_calendar_subscription,
            calendar_subs::remove_calendar_subscription,
            calendar_subs::refresh_calendar_subscriptions,
            nodes::count_inbox_caps,
            nodes::get_linked_nodes,
            nodes::get_node_block,
            nodes::get_node_headings,
            nodes::create_block_reference,
            nodes::update_file_node_properties,
            nodes::write_node_file,
            nodes::delete_node_file,
            nodes::archive_done_nodes,
            nodes::save_asset,
            nodes::copy_asset_to_vault,
            nodes::rename_node_file,
            nodes::create_node_file,
            nodes::open_daily_note,
            nodes::spawn_node_window,
            // Files
            files::add_file_source,
            files::get_file_sources,
            files::remove_file_source,
            files::scan_directory,
            files::cancel_file_scan,
            files::extract_file_text,
            files::file_text_backlog,
            files::find_text_page,
            files::bulk_tag_files,
            files::record_photo_facts,
            files::list_cameras,
            files::export_highlights_to_note,
            files::query_file_page,
            files::query_file_ids,
            files::file_tag_counts,
            watcher::watch_file_sources,
            files::set_file_label,
            files::reveal_in_file_manager,
            files::save_file_collection,
            files::list_file_collections,
            files::delete_file_collection,
            files::query_files,
            files::open_local_file,
            files::update_file_metadata,
            files::reindex_sources,
            files::read_local_file_content,
            files::find_duplicate_files,
            files::export_annotated_pdf,
            files::import_files,
            files::get_file_references,
            files::delete_file,
            // Nexus
            nexus::get_nexus_item,
            nexus::get_nexus_graph_data,
            nexus::search_nexus,
            nexus::search_nexus_ids,
            nexus::list_observed_types,
            rename_property::preview_rename_property,
            rename_property::rename_property,
            rename_property::preview_delete_property,
            rename_property::delete_property,
            rename_property::preview_delete_kind,
            rename_property::delete_kind,
            rename_property::retype_kind,
            nexus::run_node_query,
            nexus::search_notes,
            nexus::search_files,
            nexus::search_quickcaps,
            migration::migrate_quickcap_storage,
            migration::migrate_finance_storage,
            finance::upsert_finance_rows,
            trash::trash_node_file,
            trash::purge_trash,
            trash::list_trash,
            trash::restore_from_trash,
            trash::delete_trash_entry,
            vault_health::find_duplicate_notes,
            kept_copies::describe_kept_copies,
            kept_copies::trash_identical_kept_copies,
            versions::list_node_versions,
            versions::read_node_version,
            versions::diff_node_version,
            versions::restore_node_version,
            thumbnails::save_thumbnail,
            thumbnails::list_thumbnails,
            capture::queue_capture,
            capture::import_handoff_captures,
            #[cfg(desktop)]
            set_tray_labels,
            #[cfg(desktop)]
            ask_syn_from_quick_entry,
            capture::take_quick_question,
            #[cfg(desktop)]
            hide_to_background,
            capture::list_queued_captures,
            capture::drop_queued_capture,
            migration::get_migration_flag,
            migration::set_migration_flag,
            migration::migrate_daily_note_dates,
            commands::timeline::timeline_read_line,
            commands::timeline::timeline_write_event,
            commands::timeline::timeline_moment,
            commands::timeline::timeline_moment_write,
            commands::timeline::timeline_moment_delete,
            commands::timeline::timeline_reset_plan,
            commands::timeline::timeline_reset,
            commands::timeline::timeline_presence,
            commands::timeline::timeline_about,
            commands::timeline::ledger_sweep,
            commands::timeline::ledger_history,
            commands::timeline::timeline_extract_status,
            commands::timeline::timeline_reading_left,
            commands::timeline::timeline_extract_configure,
            commands::timeline::timeline_extract_run,
            commands::timeline::timeline_extract_review,
            commands::timeline::timeline_media_status,
            commands::timeline::timeline_media_configure,
            commands::timeline::timeline_media_run,
            // Tags
            commands::tags::get_all_tags,
            commands::tags::rename_tag,
            commands::tags::delete_tag,
            // E2EE
            commands::e2ee::check_e2ee_status,
            commands::e2ee::setup_e2ee,
            commands::e2ee::restore_e2ee_from_phrase,
            commands::e2ee::get_recovery_phrase,
            // Vault location (mobile) + backup
            commands::vault::resolve_mobile_vault_path,
            commands::vault::open_vault_file,
            commands::vault::export_vault_archive,
            commands::tables::export_table_xlsx,
            commands::vault::import_vault_archive,
            // Diagnostics
            commands::diagnostics::diagnostics_info,
            commands::diagnostics::export_diagnostics,
            // Editor
            commands::paste::paste_as_plain_text,
            commands::maps::resolve_map_link,
            // Watcher
            watcher::start_vault_watcher,
            // File dialogs opened by Rust, so a path written to is one picked.
            // See `app_shell::dialogs`.
            app_shell::dialogs::pick_vault_folder,
            app_shell::dialogs::pick_save_path,
            commands::utilities::utility_pick_inputs,
            commands::utilities::utility_stage,
            commands::utilities::utility_new_job,
            commands::utilities::utility_cancel,
            commands::utilities::utility_assemble,
            commands::utilities::utility_images_to_pdf,
            commands::utilities::utility_put_output,
            commands::utilities::utility_job,
            commands::utilities::utility_results,
            commands::utilities::utility_discard,
            commands::utilities::utility_save,
            commands::utilities::utility_save_all,
            commands::utilities::utility_save_zip,
            commands::utilities::utility_save_to_vault,
            commands::utilities::utility_input_from_output,
            commands::utilities::utility_watermark,
            commands::utilities::utility_number_pages,
            commands::utilities::utility_frame,
            commands::utilities::utility_place,
            commands::utilities::utility_fill_form,
            commands::utilities::utility_page_put,
            commands::utilities::utility_redact,
            commands::utilities::utility_protect,
            commands::utilities::utility_unlock,
            commands::utilities::utility_strip_metadata,
            commands::utilities::utility_lock_status,
            commands::utilities::utility_add_from_vault,
            commands::utilities::utility_save_beside,
            commands::utilities::utility_vision_status,
            commands::utilities::utility_subject_mask,
            commands::utilities::utility_recognize,
            commands::utilities::utility_find_document,
            commands::utilities::utility_find_faces,
            commands::utilities::utility_turn_jpegs,
            commands::utilities::utility_searchable,
            commands::utilities::utility_pdf_pictures,
            commands::utilities::utility_pdf_picture,
            commands::utilities::utility_compress_put,
            commands::utilities::utility_compress,
            commands::utilities::utility_office_status,
            commands::utilities::utility_office_to_pdf,
            commands::utilities::utility_install_pdf2docx,
            commands::utilities::utility_pdf_to_word,
            commands::utilities::utility_video_probe,
            commands::utilities::utility_video_picture,
            commands::utilities::utility_video,
            commands::utilities::utility_video_merge,
            commands::utilities::utility_audio,
            commands::utilities::utility_audio_merge,
            commands::utilities::utility_audio_waveform,
            commands::utilities::utility_open,
            commands::utilities::utility_reveal_saved,
            app_shell::dialogs::pick_folder,
            // Whiteboards
            whiteboards::scan_whiteboards,
            whiteboards::create_whiteboard,
            whiteboards::update_whiteboard,
            whiteboards::delete_whiteboard,
            whiteboards::read_whiteboard,
            whiteboards::list_board_versions,
            whiteboards::read_board_version,
            whiteboards::list_board_libraries,
            whiteboards::write_board_library,
            crate::quit::quit_ready,
            #[cfg(target_os = "macos")]
            commands::machine::syn_machine_status,
            #[cfg(target_os = "macos")]
            commands::machine::syn_machine_check,
            #[cfg(target_os = "macos")]
            commands::machine::syn_machine_stop_all,
            commands::machine::syn_machine_stop_job,
            #[cfg(target_os = "macos")]
            commands::machine::syn_doors,
            #[cfg(target_os = "macos")]
            commands::machine::syn_add_door,
            #[cfg(target_os = "macos")]
            commands::machine::syn_pick_door,
            #[cfg(target_os = "macos")]
            commands::machine::syn_confirm_command,
            #[cfg(target_os = "macos")]
            commands::machine::syn_remove_door,
            #[cfg(target_os = "macos")]
            commands::machine::syn_door_away,
            #[cfg(target_os = "macos")]
            commands::machine::syn_waiting_rehearsals,
            #[cfg(target_os = "macos")]
            commands::machine::syn_apply_rehearsal,
            #[cfg(target_os = "macos")]
            commands::machine::syn_decline_rehearsal,
            #[cfg(target_os = "macos")]
            commands::machine::syn_rehearsal_batches,
            #[cfg(target_os = "macos")]
            commands::machine::syn_undo_rehearsal,
            // Chat
            chat::get_chat_history,
            chat::mark_chat_read,
            // App Lock
            commands::app_lock::setup_app_lock,
            commands::app_lock::verify_app_lock,
            commands::app_lock::remove_app_lock,
            commands::app_lock::change_app_lock,
            commands::app_lock::get_app_lock_config,
            commands::app_lock::update_app_lock_config,
            commands::app_lock::get_family_safe,
            commands::app_lock::set_family_safe,
            commands::app_lock::app_lock_reset_begin,
            commands::app_lock::app_lock_reset_finish,
            // Safe
            commands::safe::safe_status,
            commands::safe::safe_create,
            commands::safe::safe_unlock,
            commands::safe::safe_lock,
            commands::safe::safe_change_password,
            commands::safe::safe_secret_key,
            commands::safe::safe_save_emergency_kit,
            commands::safe::safe_import,
            commands::safe::safe_device_secrets,
            commands::safe::safe_set_ai,
            commands::safe::safe_check_breaches,
            commands::safe::safe_ssh_status,
            commands::safe::safe_ssh_answer,
            commands::safe::safe_cli_status,
            commands::safe::safe_rotate_key,
            commands::safe::safe_change_secret_key,
            commands::safe::safe_destinations,
            commands::safe::safe_request_submit,
            commands::safe::safe_forget_device_secret,
            commands::safe::safe_export,
            commands::safe::safe_export_plain,
            commands::safe::safe_refresh,
            commands::safe::safe_overview,
            commands::safe::safe_list,
            commands::safe::safe_get,
            commands::safe::safe_reveal,
            commands::safe::safe_copy,
            commands::safe::safe_totp,
            commands::safe::safe_copy_totp,
            commands::safe::safe_copy_primary,
            commands::safe::safe_create_item,
            commands::safe::safe_update_item,
            commands::safe::safe_set_favorite,
            commands::safe::safe_set_trashed,
            commands::safe::safe_purge,
            commands::safe::safe_generate,
            commands::safe::safe_estimate,
            commands::safe::safe_get_settings,
            commands::safe::safe_set_settings,
            // Feeds
            feeds::feed_get_sources,
            feeds::feed_add_source,
            feeds::feed_remove_source,
            feeds::feed_update_source,
            feeds::feed_get_categories,
            feeds::feed_save_categories,
            feeds::feed_get_config,
            feeds::feed_save_config,
            feeds::feed_get_articles,
            feeds::feed_get_article,
            feeds::feed_search_articles,
            feeds::feed_get_unread_counts,
            feeds::feed_get_total_unread,
            feeds::feed_get_view_counts,
            feeds::feed_mark_read,
            feeds::feed_mark_all_read,
            feeds::feed_mark_read_bulk,
            feeds::feed_toggle_star,
            feeds::feed_toggle_read_later,
            feeds::feed_refresh,
            feeds::feed_discover,
            feeds::feed_fetch_article_content,
            feeds::feed_run_cleanup,
            feeds::feed_get_highlights,
            feeds::feed_add_highlight,
            feeds::feed_remove_highlight,
            feeds::feed_get_rules,
            feeds::feed_save_rules,
            feeds::feed_apply_rules,
            feeds::feed_cache_images,
            feeds::feed_state_sync,
            feeds::feed_start_scheduler,
            feeds::feed_import_opml,
            feeds::feed_export_opml,
            feeds::open_url,
            // Syn (Local AI Chat)
            syn_commands::syn_check_status,
            syn_commands::syn_list_models,
            syn_commands::syn_model_capability,
            syn_commands::syn_list_routines,
            syn_commands::syn_save_routine,
            syn_commands::syn_delete_routine,
            syn_commands::syn_run_routine_now,
            syn_commands::syn_approve_routine,
            syn_commands::syn_waiting,
            syn_commands::syn_pull_model,
            syn_commands::syn_delete_model,
            syn_commands::syn_send_message,
            syn_commands::syn_stop_generation,
            syn_commands::syn_list_conversations,
            syn_commands::syn_get_conversation,
            syn_commands::syn_create_conversation,
            syn_commands::syn_delete_conversation,
            syn_commands::syn_rename_conversation,
            syn_commands::syn_get_settings,
            syn_commands::syn_save_settings,
            syn_commands::syn_set_api_key,
            syn_commands::syn_has_api_key,
            // Syn's connectors (Phase F). See `syn::connector`.
            commands::connector::syn_connector_list,
            commands::connector::syn_connector_reconnect,
            commands::connector::syn_connector_save,
            commands::connector::syn_connector_delete,
            commands::connector::syn_connector_test,
            commands::connector::syn_manifest_list,
            commands::connector::syn_manifest_validate,
            commands::connector::syn_manifest_save,
            commands::connector::syn_instance_approve,
            commands::connector::syn_instance_remove,
            commands::connector::syn_instance_peek_cert,
            commands::syn::syn_answer_writes,
            commands::syn::syn_waiting_changes,
            commands::syn::syn_answer_changes,
            commands::syn::syn_connect_with_key,
            commands::syn::syn_steer,
            commands::syn::syn_continuable,
            commands::syn::syn_waiting_skill_proposals,
            commands::syn::syn_answer_skill_proposal,
            commands::syn::syn_waiting_routine_proposals,
            commands::syn::syn_answer_routine_proposal,
            commands::syn::syn_answer_connector,
            commands::syn::syn_staged_list,
            commands::connector::syn_device_notification_access,
            commands::connector::syn_connect,
            commands::connector::syn_device_open_notification_access,
            commands::syn::syn_staged_text,
            commands::syn::syn_staged_discard,
            commands::telegram::telegram_status,
            commands::telegram::telegram_set_token,
            commands::telegram::telegram_clear_token,
            commands::telegram::telegram_start_pairing,
            commands::telegram::telegram_unpair,
            commands::telegram::telegram_retry,
            commands::telegram::telegram_set_reminders,
            syn_commands::syn_export_conversation,
            syn_commands::syn_list_runs,
            syn_commands::syn_get_run,
            syn_commands::syn_cancel_run,
            syn_commands::syn_run_result,
            syn_commands::syn_delete_run,
            syn_commands::syn_preview_prompt,
            syn_commands::syn_list_threads,
            syn_commands::syn_thread_usage,
            syn_commands::syn_footing_tally,
            syn_commands::syn_stats,
            syn_commands::syn_get_instructions,
            syn_commands::syn_save_instructions,
            syn_commands::syn_instructions_path,
            syn_commands::syn_instructions_template,
            syn_commands::syn_open_thread,
            syn_commands::syn_move_thread,
            syn_commands::syn_list_skills,
            syn_commands::syn_skill_approve_here,
            syn_commands::syn_skill_usage,
            syn_commands::syn_skill_trial,
            syn_commands::syn_narrate_person,
            syn_commands::syn_board_assist,
            syn_commands::syn_create_skill,
            syn_commands::syn_recipe_problems,
            syn_commands::syn_list_tools,
            syn_commands::syn_set_capability,
            syn_commands::syn_browser_content,
            syn_commands::syn_pane_open,
            syn_commands::syn_open_page,
            syn_commands::open_link_in_system_browser,
            syn_commands::syn_pane_close,
            syn_commands::syn_pane_page,
            syn_commands::syn_pane_back,
            syn_commands::syn_pane_forward,
            syn_commands::syn_pane_resize,
            syn_commands::syn_pane_room,
            syn_commands::syn_list_grants,
            syn_commands::syn_revoke_grant,
            syn_commands::syn_audit_log,
            syn_commands::syn_answer_consent,
            syn_commands::syn_answer_choice,
            syn_commands::syn_list_memories,
            syn_commands::syn_memory_budget,
            syn_commands::syn_list_proposals,
            syn_commands::syn_accept_proposal,
            syn_commands::syn_dismiss_proposal,
            // P2P Sync
            sync_cmds::sync_connect,
            sync_cmds::sync_full,
            sync_cmds::sync_disconnect,
            sync_cmds::sync_status,
            sync_cmds::sync_metrics,
            // Key Rotation
            sync_cmds::sync_current_epoch,
            sync_cmds::sync_revoke_device,
            // System
            open_app_log_folder,
            // Syn's visuals. See `syn::visual`.
            syn::visual::store::syn_visual_meta,
            syn::visual::look::syn_visual_looked,
            #[cfg(desktop)]
            syn::visual::store::syn_visual_export,
            // The first spike of Syn's visuals: debug builds only.
            #[cfg(debug_assertions)]
            syn::visual::spike::visual_spike_ping,
            #[cfg(debug_assertions)]
            syn::visual::spike::visual_spike_pings,
            #[cfg(debug_assertions)]
            syn::visual::spike::visual_spike_reset,
            #[cfg(debug_assertions)]
            syn::visual::spike::visual_spike_report,
            #[cfg(debug_assertions)]
            syn::visual::spike::visual_spike_keep,
            #[cfg(debug_assertions)]
            syn::visual::spike::visual_spike_read,
                ]);
            move |invoke| {
                if let Err(refused) = crate::app_shell::gate::check(&invoke) {
                    // Handled: refused, rather than falling through to "not
                    // found". A caller told the command does not exist would
                    // be told something untrue about this app.
                    invoke.resolver.reject(refused);
                    return true;
                }
                commands(invoke)
            }
        })
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app, event| {
            // Quitting locks the Safe the whole way: a password copied a few
            // seconds ago comes off the clipboard, since the timer that would
            // have taken it off dies with the process.
            // Quitting waits for what is still to be written: see `quit`.
            // A restart is not held (it cannot be prevented, and is asked for
            // by the updater, after the front end has had its say).
            if let tauri::RunEvent::ExitRequested { code, api, .. } = &event {
                if *code != Some(tauri::RESTART_EXIT_CODE) && crate::quit::hold(app, *code) {
                    api.prevent_exit();
                }
            }
            if let tauri::RunEvent::Exit = event {
                commands::safe::lock_now(app);
                // Here rather than in `quit`, which a restart does not go through.
                #[cfg(target_os = "macos")]
                commands::machine::stop_all_on_exit(app);
            }
            // Clicking the Dock icon of an app with no open windows fires
            // this, and nothing else does. Without handling it, closing the
            // window and then clicking Synabit in the Dock does nothing at
            // all — the app is running, it simply has nowhere to appear.
            //
            // That only became possible when closing started hiding rather
            // than quitting, so the two belong together.
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen {
                has_visible_windows,
                ..
            } = event
            {
                log::info!("dock reopen; has_visible_windows = {has_visible_windows}");
                if !has_visible_windows {
                    surface_main_window(app);
                }
            }
            #[cfg(not(target_os = "macos"))]
            {
                let _ = (app, event);
            }
        });
}
