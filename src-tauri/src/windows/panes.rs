use tauri::{Emitter, Manager};

/// Panes keep warm on hide, so a hidden webview's
/// `document.hidden` never flips and its timers keep firing into the void.
/// Pages gate those timers on this event instead. Payload: `{ label,
/// visible }`.
pub(crate) fn emit_pane_vis(app: &tauri::AppHandle, label: &str, visible: bool) {
    let _ = app.emit(
        "orbitty:pane-vis",
        serde_json::json!({ "label": label, "visible": visible }),
    );
}

/// Banner × on either webview window. The JS `getCurrentWindow().hide()`
/// path proved unreliable from the Lists window (drag-region eats the
/// click), so the × buttons call this directly. Hide only — never quit;
/// Quit lives on the tray menu alone.
#[tauri::command]
pub fn hide_window(app: tauri::AppHandle, label: String) -> Result<(), String> {
    let Some(w) = app.get_webview_window(&label) else {
        return Err(format!("no window labeled {label}"));
    };
    // A hide while hosted persists the RESTORED
    // idle rect, never the host frame. Same for the hug bar —
    // persist the tall idle, never the bar. And never a
    // composer-grown frame.
    if label == "companion" {
        eprintln!(
            "orbitty:companion-hide path=hide_window miniaturized={}",
            crate::glass::is_miniaturized(&w)
        );
        crate::window_chrome::unzoom_companion(&app);
        unhost_before_persist(&app);
        unhug_before_persist(&app);
        ungrow_companion_composer(&app);
        crate::window_chrome::companion_chrome(&app, false);
    }
    if crate::state::DRAWER_LABELS.contains(&label.as_str()) {
        crate::drawers::persist_shown_place(&app, &label);
    }
    if label == "next-card" || label == "cheatsheet" {
        crate::nextcard::watch(&label, false);
        let _ = w.set_always_on_top(false);
    }
    w.hide().map_err(|e| e.to_string())?;
    // orderOut of a miniaturized window leaves isMiniaturized and the Dock
    // tile (measured on macOS 26). Deminiaturize only after orderOut, then
    // order out again, so the tile goes and the window stays offscreen.
    clear_miniaturized_after_hide(&w);
    emit_pane_vis(&app, &label, false);
    if label == "companion" {
        crate::talk::stop_if_any();
        companion_pin(&app, &w, false);
        persist_companion_hidden(&app, &w);
        crate::companion_clear::hidden(&app);
    }
    Ok(())
}

/// Pane specs mirror the pre-slim tauri.conf.json
/// entries (transparent, Overlay, hiddenTitle, no drag-drop).
/// 619×647 was a miss (oversized persist).
/// Idle floor is 280×360 until Matt sizes and we lock live AX. Hug 280×120.
/// Returns (title, width, height, min (w, h)).
pub(crate) fn pane_spec(label: &str) -> Option<(&'static str, f64, f64, Option<(f64, f64)>)> {
    match label {
        "kanban" => Some(("", 780.0, 520.0, None)),
        "stars" => Some(("", 1040.0, 700.0, Some((600.0, 480.0)))),
        "companion" => Some(("", 619.0, 647.0, Some((280.0, 360.0)))),
        "settings" | "sky" => Some(("", 470.0, 760.0, None)),
        // The Herding Cats confirm is its own small
        // window (like Settings) so ⌘⇧Y works with Settings closed. Plain
        // pane, not a drawer — a confirm never docks on the rail.
        "yard-warn" => Some(("", 400.0, 268.0, None)),
        // Claim prompt: own small pane beside the rail, not a rail card
        // and not a docked drawer. Title stays empty, same as yard-warn.
        "claim-prompt" => Some(("", 320.0, 200.0, None)),
        // Beat 0 landing: transparent floating planet, never a docked drawer.
        "landing" => Some(("", 540.0, 480.0, None)),
        // Pills row beside the walker. One row, not the old 420×320 body.
        "peek-capsule" => Some(("", 400.0, 44.0, None)),
        // Terminal preview: drag strip plus the 240px body. Min keeps a
        // readable pane; the user can resize. Not a drawer.
        "peek-preview" => Some(("", 420.0, 280.0, Some((280.0, 160.0)))),
        // own small card window, not dock chrome.
        "next-card" => Some(("", 360.0, 420.0, Some((280.0, 220.0)))),
        "cheatsheet" => Some(("", 360.0, 420.0, Some((280.0, 240.0)))),
        _ => None,
    }
}

/// The companion pins only while SHOWN. The
/// avatar-large lock (never pin companion) is why a shown companion's
/// isVisible never stuck and the mouse gate kept hiding it — pin on a
/// verified show so it stays front, unpin on every hide so Show Desktop
/// never keeps a hidden giant avatar. kanban/settings stay pinned from
/// create; this helper is companion-only. Sync main-thread hop, same as
/// the PANE-RAISE raise.
pub(crate) fn companion_pin(app: &tauri::AppHandle, w: &tauri::WebviewWindow, pinned: bool) {
    #[cfg(target_os = "macos")]
    {
        let _ = app;
        let w = w.clone();
        crate::main_thread_sync(move || {
            if pinned {
                crate::glass::pin_stay_visible(&w);
                crate::glass::apply_fullscreen_none(&w);
            } else {
                crate::glass::unpin_stay_visible(&w);
            }
        });
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (app, w, pinned);
}

/// Create-on-first-open: return the window, building it with the pane spec
/// when it doesn't exist yet. Same SPA bundle as the rail — the frontend
/// mounts the page matching the window label. After create: close-to-hide
/// wiring (+ companion bounds throttle), then the S4.3/S4.4 glass recipe;
/// stay-visible pin on every pane except the companion (avatar-large lock).
pub(crate) fn ensure_window(
    app: &tauri::AppHandle,
    label: &str,
) -> Result<tauri::WebviewWindow, String> {
    if let Some(w) = app.get_webview_window(label) {
        // COMPANION-MIN: already-created panes keep the old 280×360 until
        // hug/unhug; re-assert the idle floor on every ensure.
        if label == "companion" && !companion_hugged() {
            companion_min_size(&w, false);
        }
        return Ok(w);
    }
    let Some((title, width, height, min)) = pane_spec(label) else {
        return Err(format!("no window labeled {label}"));
    };
    // Every pane takes the rail recipe —
    // transparent, Overlay, hidden title. The SPA hydrates now, so the
    // PAINT-era Visible titlebar + opaque slab on drawers are retired:
    // no extra native strip above the in-SPA chrome, and the CSS
    // --bg-fill alpha (Settings slider) shows the desk on drawers
    // exactly like the rail.
    // Built through the same from_config path the conf-declared windows
    // used, so every flag (including webview transparency) matches exactly.
    // Default url is App("index.html") — the rail's SPA bundle.
    let mut config = tauri::utils::config::WindowConfig {
        label: label.to_string(),
        title: title.to_string(),
        width,
        height,
        min_width: min.map(|m| m.0),
        min_height: min.map(|m| m.1),
        visible: false,
        center: true,
        resizable: true,
        fullscreen: false,
        transparent: true,
        title_bar_style: tauri::TitleBarStyle::Overlay,
        hidden_title: true,
        // The companion composer takes a dragged file
        // (one chip, original path) — every other pane stays drop-deaf.
        drag_drop_enabled: label == "companion",
        ..Default::default()
    };
    // The pills row hugs its content. It is not a resizable window.
    if label == "peek-capsule" {
        config.resizable = false;
    }
    // Dest chips close in one click while Launchpad/STARS hold key-window
    // — without this, the first click only activates companion.
    config.accept_first_mouse = label == "companion"
        || label == "claim-prompt"
        || label == "landing"
        || label == "peek-capsule"
        || label == "peek-preview";
    // Board and Stars on macOS stay titled Overlay windows so the
    // native traffic lights can sit on the title row. Every other pane
    // stays borderless: the Overlay strip plus the in-SPA banner was
    // two drag sources, and the companion strip blinked on host-grow.
    // The companion flips its mask at expand time instead.
    let mac_titled = cfg!(target_os = "macos") && matches!(label, "kanban" | "stars");
    if !mac_titled
        && (crate::state::DRAWER_LABELS.contains(&label)
            || label == "sky"
            || label == "companion"
            || label == "yard-warn"
            || label == "claim-prompt"
            || label == "landing"
            || label == "peek-capsule"
            || label == "peek-preview"
            || label == "next-card"
            || label == "cheatsheet")
    {
        config.decorations = false;
        config.maximizable = false;
        config.minimizable = false;
    }
    if mac_titled {
        config.decorations = true;
        config.minimizable = true;
        config.maximizable = true;
        config.closable = true;
        config.hidden_title = true;
        config.title_bar_style = tauri::TitleBarStyle::Overlay;
        config.traffic_light_position = Some(tauri::utils::config::LogicalPosition {
            x: crate::window_chrome::TL_X,
            y: crate::window_chrome::TL_Y,
        });
    }
    // The URL is ALWAYS the bare `index.html` — never
    // a `?mode=` query. WKWebView looks up the query-bearing name as a
    // file, misses, and the pinned overlay paints a click-eating 404. The
    // shared pane's mode is persisted before show (show_shared_pane) and
    // the cold webview reconciles it via load_state on mount.
    let builder =
        tauri::WebviewWindowBuilder::from_config(app, &config).map_err(|e| e.to_string())?;
    // Belt-and-braces for any future bad URL or asset miss: on an app URL
    // the nav guard refuses query-bearing navigations (the `?mode=` 404)
    // and a non-2xx document is logged — but a rejected nav or a bad
    // response NEVER hides, click-throughs, or unpins the pane
    // (HOLD says a requested show stays shown; the
    // old path allow-list cancelled real SvelteKit navigations out from
    // under a loading drawer and left a blank document).
    let nav_label = label.to_string();
    let req_label = label.to_string();
    let w = builder
        .on_navigation(move |url| {
            let scheme = url.scheme();
            let app_url = scheme == "tauri"
                || ((scheme == "http" || scheme == "https")
                    && matches!(url.host_str(), Some("localhost") | Some("tauri.localhost")));
            if !app_url {
                return true;
            }
            // The guard is query-only — any bare path
            // on the app origin is the SPA's own (client start / history
            // from index.html). The only poison left is a `?…` URL.
            let ok = url.query().is_none();
            if !ok {
                eprintln!("pane-spa: {nav_label} refused app-url navigation with query: {url}");
            }
            ok
        })
        .on_web_resource_request(move |request, response| {
            let uri = request.uri();
            let is_document = (uri.scheme_str() == Some("tauri")
                || (matches!(uri.scheme_str(), Some("http") | Some("https"))
                    && matches!(uri.host(), Some("localhost") | Some("tauri.localhost"))))
                && matches!(uri.path(), "/" | "/index.html");
            // Log only — never hide a drawer on a bad
            // response.
            if is_document && !response.status().is_success() {
                eprintln!(
                    "pane-spa: {req_label} document came back {} — leaving drawer alone",
                    response.status()
                );
            }
        })
        .build()
        .map_err(|e| e.to_string())?;
    // Stamp the real build (the cache hit above
    // returns before this) — the mount check spares a pane this young
    // from the SPA-law reload while its first paint hydrates.
    crate::drawers::stamp_window_created(label);
    // Mouse on from birth. Hidden panes do not eat clicks; a shown pane
    // is a window, not a privilege gated on placement purity.
    let _ = w.set_ignore_cursor_events(false);
    wire_pane_events(app, &w, label == "companion");
    crate::drawers::wire_drawer_events(app, &w, label);
    // Glass only. Chrome is not pinned — that recipe is for the rail
    // (Show Desktop). Drawers join normal z-order so they can overlap
    // and stay where the user put them.
    let _ = w.set_background_color(Some(tauri::window::Color(0, 0, 0, 0)));
    let surgery = w.clone();
    let surgery_app = app.clone();
    let surgery_label = label.to_string();
    let _ = app.run_on_main_thread(move || {
        crate::glass::ensure_transparent(&surgery);
        let ctx = crate::window_chrome::lights_ctx(&surgery_app);
        crate::window_chrome::apply_lights(&surgery, &surgery_label, ctx);
    });
    if cfg!(target_os = "macos") && matches!(label, "kanban" | "stars" | "companion") {
        let rw = w.clone();
        let rl = label.to_string();
        w.on_window_event(move |event| {
            if let tauri::WindowEvent::Resized(_) = event {
                crate::window_chrome::on_resized(&rw, &rl);
            }
        });
    }
    Ok(w)
}

/// Hide-not-destroy on any close request (Quit lives on the tray menu
/// alone), plus the companion's throttled bounds persist on move/resize.
/// Wired at setup for config-declared windows and at create time for lazy
/// panes.
pub(crate) fn wire_pane_events(
    app: &tauri::AppHandle,
    window: &tauri::WebviewWindow,
    is_companion: bool,
) {
    let keeper = window.clone();
    let handle = app.clone();
    let pane_label = window.label().to_string();
    window.on_window_event(move |event| {
        if let tauri::WindowEvent::Resized(_) = &event {
            // In-memory size for this show. A later reclamp uses it instead
            // of putting the default back over a user resize.
            if pane_label == "peek-preview" && keeper.is_visible().unwrap_or(false) {
                if let Some(live) = crate::drawers::live_points_rect(&keeper) {
                    if live.w >= 160.0 && live.h >= 100.0 {
                        remember_preview_size(live.w, live.h);
                    }
                }
            }
        }
        if let tauri::WindowEvent::CloseRequested { api, .. } = event {
            api.prevent_close();
            if pane_label == "companion" {
                eprintln!(
                    "orbitty:companion-hide path=close miniaturized={}",
                    crate::glass::is_miniaturized(&keeper)
                );
                crate::window_chrome::unzoom_companion(&handle);
                unhost_before_persist(&handle);
                unhug_before_persist(&handle);
                // COLLAPSE-CC: persist the idle rect, never a
                // composer-grown one.
                ungrow_companion_composer(&handle);
                crate::window_chrome::companion_chrome(&handle, false);
            }
            if crate::state::DRAWER_LABELS.contains(&pane_label.as_str()) {
                crate::drawers::persist_shown_place(&handle, &pane_label);
            }
            let restore_pills = pane_label == "peek-preview";
            if pane_label == "peek-capsule" {
                let _ = keeper.set_always_on_top(false);
                clear_peek_arm();
                clear_preview_size();
                hide_labeled(&handle, "peek-preview");
                sync_peek_monitors(false);
            }
            if restore_pills {
                let _ = keeper.set_always_on_top(false);
            }
            let _ = keeper.hide();
            clear_miniaturized_after_hide(&keeper);
            emit_pane_vis(&handle, &pane_label, false);
            if restore_pills {
                let _ = show_pills_from_arm(&handle);
            }
            if is_companion {
                crate::talk::stop_if_any();
                companion_pin(&handle, &keeper, false);
                persist_companion_hidden(&handle, &keeper);
                crate::companion_clear::hidden(&handle);
            }
        }
    });
}

pub(crate) fn toggle_cheatsheet(app: tauri::AppHandle) -> Result<(), String> {
    let up = app
        .get_webview_window("cheatsheet")
        .map(|w| w.is_visible().unwrap_or(false))
        .unwrap_or(false);
    if up {
        hide_window(app, "cheatsheet".to_string())
    } else {
        show_labeled(&app, "cheatsheet")
    }
}

/// Dock tile left behind by orderOut of a miniaturized window.
/// Deminiaturize completes on a later run-loop turn; hiding in this turn
/// runs too early and the window comes back on screen. A second orderOut
/// is scheduled after that turn (and once more at 50ms).
fn clear_miniaturized_after_hide(w: &tauri::WebviewWindow) {
    let still = w.is_minimized().unwrap_or(false) || crate::glass::is_miniaturized(w);
    if !still {
        return;
    }
    eprintln!(
        "orbitty:hide-while-miniaturized label={} orderOut left miniaturized; deminiaturize then orderOut",
        w.label()
    );
    let _ = w.unminimize();
    crate::glass::order_out_after(w, 0.0);
    crate::glass::order_out_after(w, 0.05);
}

/// Deminiaturize when the pane is in the Dock. Returns whether it was
/// minimized. Minimized is not "lost" — callers must not re-place it.

pub(crate) fn restore_if_minimized(w: &tauri::WebviewWindow) -> bool {
    let minimized = w.is_minimized().unwrap_or(false) || crate::glass::is_miniaturized(w);
    let visible = w.is_visible().unwrap_or(false);
    let state = crate::window_chrome::pane_vis_state(visible, minimized);
    if state != crate::window_chrome::PaneVis::Minimized {
        return false;
    }
    let _ = w.unminimize();
    eprintln!(
        "orbitty:restore-minimized label={} lost={}",
        w.label(),
        crate::window_chrome::pane_is_lost(state)
    );
    true
}

#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClaimPromptArm {
    id: String,
    app_name: String,
    title: String,
}

static CLAIM_PROMPT_ARM: std::sync::Mutex<Option<ClaimPromptArm>> = std::sync::Mutex::new(None);

/// Create the prompt hidden so the first shrink does not wait on a new window.
#[tauri::command]
pub fn prewarm_claim_prompt(app: tauri::AppHandle) -> Result<(), String> {
    let w = ensure_window(&app, "claim-prompt")?;
    let _ = w.hide();
    Ok(())
}

/// What the claim-prompt pane should name. Memory only — not state.json.
#[tauri::command]
pub fn claim_prompt_peek() -> Option<ClaimPromptArm> {
    CLAIM_PROMPT_ARM.lock().ok().and_then(|slot| slot.clone())
}

/// Show the claim prompt beside the rail. Not a drawer: no leash, no dock slot.
#[tauri::command]
pub fn show_claim_prompt(
    app: tauri::AppHandle,
    id: String,
    app_name: String,
    title: String,
) -> Result<(), String> {
    let name = app_name.trim();
    if name.is_empty() || name.eq_ignore_ascii_case("App") {
        return Ok(());
    }
    if crate::state::load_state(&app)
        .map(|st| st.projects.is_empty())
        .unwrap_or(true)
    {
        return Ok(());
    }
    if let Ok(mut slot) = CLAIM_PROMPT_ARM.lock() {
        *slot = Some(ClaimPromptArm {
            id,
            app_name,
            title,
        });
    }
    let w = ensure_window(&app, "claim-prompt")?;
    let _ = restore_if_minimized(&w);
    let pvfs = crate::drawers::points_frames(&crate::drawers::screen_visible_frames());
    let size = pane_spec("claim-prompt")
        .map(|(_, width, height, _)| (width, height))
        .unwrap_or((320.0, 200.0));
    if let Some(rail) = crate::drawers::rail_points_rect(&app) {
        if let Some(r) = crate::drawers::place_beside_rail_display(&rail, size, &pvfs, None) {
            // The helper's rect, applied in points. Not place_logical_rect:
            // that floor is the drawer idle size and would stretch this pane.
            crate::drawers::appkit_place_points(&w, &r);
        }
    }
    w.show().map_err(|e| e.to_string())?;
    let _ = w.set_always_on_top(true);
    w.set_focus().map_err(|e| e.to_string())?;
    crate::drawers::appkit_order_front(&app, &w);
    let _ = w.set_ignore_cursor_events(false);
    emit_pane_vis(&app, "claim-prompt", true);
    Ok(())
}

/// Later. The rail hears this and clears the prompt. The window also hides here,
/// so the click does not depend on the popup talking to the rail itself.
#[tauri::command]
pub fn claim_prompt_later(app: tauri::AppHandle) -> Result<(), String> {
    let _ = app.emit_to("main", "claim-prompt:later", ());
    hide_claim_prompt(app)
}

/// Claim or new planet. The rail does the claim when it hears this.
#[tauri::command]
pub fn claim_prompt_act(
    app: tauri::AppHandle,
    kind: String,
    window_id: String,
    project_id: Option<String>,
    name: Option<String>,
) -> Result<(), String> {
    let _ = app.emit_to(
        "main",
        "claim-prompt:act",
        serde_json::json!({
            "kind": kind,
            "windowId": window_id,
            "projectId": project_id,
            "name": name,
        }),
    );
    Ok(())
}

/// Hide the claim prompt and drop the in-memory arm. Missing window is fine.
#[tauri::command]
pub fn hide_claim_prompt(app: tauri::AppHandle) -> Result<(), String> {
    if let Ok(mut slot) = CLAIM_PROMPT_ARM.lock() {
        *slot = None;
    }
    if let Some(w) = app.get_webview_window("claim-prompt") {
        let _ = w.set_always_on_top(false);
    } else {
        return Ok(());
    }
    hide_window(app, "claim-prompt".to_string())
}

/// Beat 0 landing planet. Centered on the primary visible frame. Not a drawer.
#[tauri::command]
pub fn show_landing(app: tauri::AppHandle) -> Result<(), String> {
    let w = ensure_window(&app, "landing")?;
    let _ = restore_if_minimized(&w);
    let pvfs = crate::drawers::points_frames(&crate::drawers::screen_visible_frames());
    let size = pane_spec("landing")
        .map(|(_, width, height, _)| (width, height))
        .unwrap_or((540.0, 480.0));
    if let Some(vf) = pvfs.first() {
        let x = vf.x + ((vf.w - size.0) / 2.0).max(0.0);
        let y = vf.y + ((vf.h - size.1) / 2.0).max(0.0);
        let r = crate::drawers::clamp_inside_visible(
            crate::state::CompanionBounds {
                x,
                y,
                w: size.0,
                h: size.1,
            },
            &pvfs,
        );
        crate::drawers::appkit_place_points(&w, &r);
    }
    crate::drawers::rail_stage_apply(&app, false);
    w.show().map_err(|e| e.to_string())?;
    let _ = w.set_always_on_top(true);
    w.set_focus().map_err(|e| e.to_string())?;
    crate::drawers::appkit_order_front(&app, &w);
    let _ = w.set_ignore_cursor_events(false);
    emit_pane_vis(&app, "landing", true);
    Ok(())
}

/// Accessibility gate card: never float over macOS consent sheets, and
/// keep the whole card inside the active visibleFrame.
pub(crate) fn apply_untrusted_chrome(app: &tauri::AppHandle) {
    if crate::windows::accessibility_status().trusted {
        return;
    }
    let Some(w) = app.get_webview_window("main") else {
        return;
    };
    let _ = w.set_always_on_top(false);
    crate::drawers::rail_stage_apply(app, true);
    let pvfs = crate::drawers::points_frames(&crate::drawers::screen_visible_frames());
    let Some(vf) = pvfs.first() else {
        return;
    };
    let ww = 420.0_f64.min((vf.w - 16.0).max(280.0));
    let hh = 520.0_f64.min((vf.h - 16.0).max(320.0));
    let r = crate::drawers::clamp_inside_visible(
        crate::state::CompanionBounds {
            x: vf.x + 24.0,
            y: vf.y + 24.0,
            w: ww,
            h: hh,
        },
        &pvfs,
    );
    crate::drawers::appkit_place_points(&w, &r);
}

/// Hide the landing planet. Missing window is fine.
#[tauri::command]
pub fn hide_landing(app: tauri::AppHandle) -> Result<(), String> {
    if let Some(w) = app.get_webview_window("landing") {
        let _ = w.set_always_on_top(false);
    } else {
        return Ok(());
    }
    hide_window(app, "landing".to_string())
}

#[derive(Clone)]
struct PeekArm {
    view: crate::herdr::peek::View,
    /// Walker id from the click, with or without the `agent:` prefix.
    /// `view.card` is the peek target and is not always that id.
    entry_id: String,
}

/// User resize during this show. Cleared on the next walker click and on a
/// full hide. Not state.json.
static PEEK_PREVIEW_SIZE: std::sync::Mutex<Option<(f64, f64)>> = std::sync::Mutex::new(None);

static PEEK_MONITOR_SYNC: std::sync::Mutex<Option<fn(bool)>> = std::sync::Mutex::new(None);

pub(crate) fn set_peek_monitor_sync(f: fn(bool)) {
    if let Ok(mut slot) = PEEK_MONITOR_SYNC.lock() {
        *slot = Some(f);
    }
}

fn sync_peek_monitors(on: bool) {
    let Some(f) = PEEK_MONITOR_SYNC.lock().ok().and_then(|slot| *slot) else {
        return;
    };
    crate::main_thread_sync(move || f(on));
}

fn remember_preview_size(w: f64, h: f64) {
    if let Ok(mut slot) = PEEK_PREVIEW_SIZE.lock() {
        *slot = Some((w, h));
    }
}

fn remembered_preview_size() -> Option<(f64, f64)> {
    PEEK_PREVIEW_SIZE.lock().ok().and_then(|slot| *slot)
}

fn clear_preview_size() {
    if let Ok(mut slot) = PEEK_PREVIEW_SIZE.lock() {
        *slot = None;
    }
}

fn peek_preview_default_size() -> (f64, f64) {
    pane_spec("peek-preview")
        .map(|(_, width, height, _)| (width, height))
        .unwrap_or((420.0, 280.0))
}

fn hide_labeled(app: &tauri::AppHandle, label: &str) {
    if app.get_webview_window(label).is_none() {
        return;
    }
    let _ = hide_window(app.clone(), label.to_string());
}

fn peek_label_visible(app: &tauri::AppHandle, label: &str) -> bool {
    app.get_webview_window(label)
        .map(|w| w.is_visible().unwrap_or(false))
        .unwrap_or(false)
}

/// What one Esc or click-away does. Preview folds back to the pills.
/// A second step hides the pills.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PeekLayer {
    None,
    Pills,
    Preview,
}

pub(crate) fn peek_layer_after_dismiss(layer: PeekLayer) -> PeekLayer {
    match layer {
        PeekLayer::Preview => PeekLayer::Pills,
        PeekLayer::Pills => PeekLayer::None,
        PeekLayer::None => PeekLayer::None,
    }
}

/// A click on the pills, the preview, or a walker is not click-away.
pub(crate) fn peek_click_is_away(on_pills: bool, on_preview: bool, on_walker: bool) -> bool {
    !on_pills && !on_preview && !on_walker
}

/// One Esc or click-away, decided from the visible layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PeekDismiss {
    RestorePills,
    HidePills,
    Nothing,
}

pub(crate) fn peek_dismiss_for_layer(layer: PeekLayer) -> PeekDismiss {
    match peek_layer_after_dismiss(layer) {
        // Preview -> Pills: the preview closes and the pills come back.
        PeekLayer::Pills => PeekDismiss::RestorePills,
        // Pills -> None: the second step hides the pills. hide_peek_capsule is
        // the only path that clears the arm, so only a real step may reach it.
        PeekLayer::None if layer == PeekLayer::Pills => PeekDismiss::HidePills,
        // Neither pane visible -> None: this dismiss landed in the fold gap
        // (pills already hidden, preview not up yet). Not "hide the capsule".
        _ => PeekDismiss::Nothing,
    }
}

/// One event from the global monitor (another app's key or click).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PeekGlobalEvent {
    Escape,
    /// `window_known` is whether the event named a window.
    MouseDown { window_known: bool },
    Other,
}

pub(crate) fn peek_global_is_away(event: PeekGlobalEvent, layer: PeekLayer) -> bool {
    match event {
        // Esc on another app still dismisses one step.
        PeekGlobalEvent::Escape => true,
        // A mouse-down counts only after the preview is the visible layer. The
        // click that opened peek, and anything in the fold gap, is not away.
        PeekGlobalEvent::MouseDown { window_known } => {
            !window_known && layer == PeekLayer::Preview
        }
        PeekGlobalEvent::Other => false,
    }
}

pub(crate) fn current_peek_layer(app: &tauri::AppHandle) -> PeekLayer {
    if peek_label_visible(app, "peek-preview") {
        PeekLayer::Preview
    } else if peek_label_visible(app, "peek-capsule") {
        PeekLayer::Pills
    } else {
        PeekLayer::None
    }
}

fn show_pills_from_arm(app: &tauri::AppHandle) -> Result<(), String> {
    let arm = PEEK_CAPSULE_ARM.lock().ok().and_then(|slot| slot.clone());
    let Some(arm) = arm else {
        sync_peek_monitors(false);
        return Ok(());
    };
    let w = ensure_window(app, "peek-capsule")?;
    let _ = restore_if_minimized(&w);
    let _ = w.set_resizable(false);
    if let Some(r) = peek_capsule_place(&arm.entry_id, peek_capsule_size()) {
        crate::drawers::appkit_place_points(&w, &r);
    }
    w.show().map_err(|e| e.to_string())?;
    let _ = w.set_always_on_top(true);
    // Focus is not success: order front. A focus error must not fail the
    // restore and must not end with the arm cleared.
    crate::drawers::appkit_order_front(app, &w);
    let _ = w.set_ignore_cursor_events(false);
    emit_pane_vis(app, "peek-capsule", true);
    let _ = app.emit_to("peek-capsule", "herdr-peek", &arm.view);
    sync_peek_monitors(true);
    Ok(())
}

static PEEK_CAPSULE_ARM: std::sync::Mutex<Option<PeekArm>> = std::sync::Mutex::new(None);

fn clear_peek_arm() {
    if let Ok(mut slot) = PEEK_CAPSULE_ARM.lock() {
        *slot = None;
    }
}

fn peek_capsule_size() -> (f64, f64) {
    pane_spec("peek-capsule")
        .map(|(_, width, height, _)| (width, height))
        .unwrap_or((400.0, 44.0))
}

fn peek_capsule_place(entry_id: &str, size: (f64, f64)) -> Option<crate::state::CompanionBounds> {
    let frames = crate::drawers::points_frames(&crate::drawers::screen_visible_frames());
    if let Some(walker) = crate::herdr::walker_points(entry_id) {
        return Some(crate::drawers::place_beside_walker(&walker, size, &frames));
    }
    frames
        .first()
        .copied()
        .map(|vf| crate::drawers::centered_on_frame(vf, size, 0.0))
}

/// Show the single peek capsule beside the walker. Not a drawer: no leash
/// and not the drawer size floor. The arm is memory only — not state.json.
pub fn show_peek_capsule(
    app: &tauri::AppHandle,
    view: &crate::herdr::peek::View,
    entry_id: &str,
) -> Result<(), String> {
    // A new walker click is pills only. The next preview may place the default.
    hide_labeled(app, "peek-preview");
    clear_preview_size();
    if let Ok(mut slot) = PEEK_CAPSULE_ARM.lock() {
        *slot = Some(PeekArm {
            view: view.clone(),
            entry_id: entry_id.to_string(),
        });
    }
    let w = ensure_window(app, "peek-capsule")?;
    let _ = restore_if_minimized(&w);
    let _ = w.set_resizable(false);
    if let Some(r) = peek_capsule_place(entry_id, peek_capsule_size()) {
        crate::drawers::appkit_place_points(&w, &r);
    }
    w.show().map_err(|e| e.to_string())?;
    let _ = w.set_always_on_top(true);
    // Focus is not success: order front. A focus error must not fail the show.
    crate::drawers::appkit_order_front(app, &w);
    let _ = w.set_ignore_cursor_events(false);
    emit_pane_vis(app, "peek-capsule", true);
    sync_peek_monitors(true);
    Ok(())
}

/// Hide the pills and the preview and drop the in-memory arm.
/// Does not bring the pills back. Missing windows are fine.
#[tauri::command]
pub fn hide_peek_capsule(app: tauri::AppHandle) -> Result<(), String> {
    clear_peek_arm();
    clear_preview_size();
    hide_labeled(&app, "peek-preview");
    hide_labeled(&app, "peek-capsule");
    sync_peek_monitors(false);
    Ok(())
}

/// What the peek pane should show if it missed the herdr-peek event.
#[tauri::command]
pub fn peek_capsule_arm() -> Option<crate::herdr::peek::View> {
    PEEK_CAPSULE_ARM
        .lock()
        .ok()
        .and_then(|slot| slot.as_ref().map(|arm| arm.view.clone()))
}

/// If a display change left the live pane fully off every visible frame, place it again.
#[tauri::command]
pub fn reclamp_peek_capsule(app: tauri::AppHandle) -> Result<(), String> {
    let Some(w) = app.get_webview_window("peek-capsule") else {
        return Ok(());
    };
    if !w.is_visible().unwrap_or(false) {
        return Ok(());
    }
    let Some(live) = crate::drawers::live_points_rect(&w) else {
        return Ok(());
    };
    let frames = crate::drawers::points_frames(&crate::drawers::screen_visible_frames());
    if !crate::drawers::rect_fully_off_all(&live, &frames) {
        return Ok(());
    }
    let entry_id = PEEK_CAPSULE_ARM
        .lock()
        .ok()
        .and_then(|slot| slot.as_ref().map(|arm| arm.entry_id.clone()))
        .unwrap_or_default();
    if let Some(r) = peek_capsule_place(&entry_id, peek_capsule_size()) {
        crate::drawers::appkit_place_points(&w, &r);
    }
    Ok(())
}

/// Create the capsule hidden so the first walker click does not wait on a new webview.
#[tauri::command]
pub fn prewarm_peek_capsule(app: tauri::AppHandle) -> Result<(), String> {
    let w = ensure_window(&app, "peek-capsule")?;
    let _ = w.set_resizable(false);
    let _ = w.hide();
    Ok(())
}

/// Peek pill: fold the pills away and open the preview beside the walker.
#[tauri::command]
pub fn show_peek_preview(app: tauri::AppHandle) -> Result<(), String> {
    let arm = PEEK_CAPSULE_ARM.lock().ok().and_then(|slot| slot.clone());
    let Some(arm) = arm else {
        return Err("peek capsule is not open".into());
    };
    let w = ensure_window(&app, "peek-preview")?;
    let _ = restore_if_minimized(&w);
    let _ = w.set_resizable(true);
    let size = remembered_preview_size().unwrap_or_else(peek_preview_default_size);
    if let Some(r) = peek_capsule_place(&arm.entry_id, size) {
        crate::drawers::appkit_place_points(&w, &r);
    }
    // Fold: show the preview first, then hide the pills row, so a failed show
    // is not a return with the pills already hidden. The arm stays so a close
    // can bring the pills back. Never leave both on screen.
    w.show().map_err(|e| e.to_string())?;
    let _ = w.set_always_on_top(true);
    crate::drawers::appkit_order_front(&app, &w);
    let _ = w.set_ignore_cursor_events(false);
    emit_pane_vis(&app, "peek-preview", true);
    let _ = app.emit_to("peek-preview", "herdr-peek", &arm.view);
    // The preview is up and ordered front, so the fold is safe now. Nothing
    // past this point can fail: a focus error must not hide the preview and
    // must not clear the arm. Peek does not take focus.
    hide_labeled(&app, "peek-capsule");
    sync_peek_monitors(true);
    Ok(())
}

/// Hide the preview. `restore` defaults true: the pills come back.
/// `restore: false` is seat-end and the pills Hide control.
#[tauri::command]
pub fn hide_peek_preview(app: tauri::AppHandle, restore: Option<bool>) -> Result<(), String> {
    hide_labeled(&app, "peek-preview");
    if restore.unwrap_or(true) {
        return show_pills_from_arm(&app);
    }
    if !peek_label_visible(&app, "peek-capsule") {
        sync_peek_monitors(false);
    }
    Ok(())
}

/// If a display change left the preview fully off every visible frame,
/// place it again at the in-memory size. A pane still on a frame is left
/// alone so a user resize is not stomped back to the default.
#[tauri::command]
pub fn reclamp_peek_preview(app: tauri::AppHandle) -> Result<(), String> {
    let Some(w) = app.get_webview_window("peek-preview") else {
        return Ok(());
    };
    if !w.is_visible().unwrap_or(false) {
        return Ok(());
    }
    let Some(live) = crate::drawers::live_points_rect(&w) else {
        return Ok(());
    };
    let frames = crate::drawers::points_frames(&crate::drawers::screen_visible_frames());
    if !crate::drawers::rect_fully_off_all(&live, &frames) {
        return Ok(());
    }
    let entry_id = PEEK_CAPSULE_ARM
        .lock()
        .ok()
        .and_then(|slot| slot.as_ref().map(|arm| arm.entry_id.clone()))
        .unwrap_or_default();
    let size = remembered_preview_size().unwrap_or((live.w, live.h));
    if let Some(r) = peek_capsule_place(&entry_id, size) {
        crate::drawers::appkit_place_points(&w, &r);
    }
    Ok(())
}

/// Create the preview hidden so the first peek click does not wait on a new webview.
#[tauri::command]
pub fn prewarm_peek_preview(app: tauri::AppHandle) -> Result<(), String> {
    let w = ensure_window(&app, "peek-preview")?;
    let _ = w.set_resizable(true);
    let _ = w.hide();
    Ok(())
}

/// Esc or empty-glass click-away. One step: preview back to pills, then pills away.
pub(crate) fn peek_dismiss_one_step(app: &tauri::AppHandle) -> Result<(), String> {
    match peek_dismiss_for_layer(current_peek_layer(app)) {
        PeekDismiss::RestorePills => hide_peek_preview(app.clone(), Some(true)),
        PeekDismiss::HidePills => hide_peek_capsule(app.clone()),
        PeekDismiss::Nothing => Ok(()),
    }
}

pub(crate) fn show_labeled(app: &tauri::AppHandle, label: &str) -> Result<(), String> {
    // The three chrome drawers show through the
    // leash (docked slot / plucked bounds). `sky` and the rail stay plain.
    if crate::state::DRAWER_LABELS.contains(&label) {
        return crate::drawers::show_drawer(app, label);
    }
    let w = ensure_window(app, label)?;
    let _ = restore_if_minimized(&w);
    w.show().map_err(|e| e.to_string())?;
    if label == "next-card" || label == "cheatsheet" {
        let _ = w.set_always_on_top(true);
        crate::nextcard::watch(label, true);
    }
    w.set_focus().map_err(|e| e.to_string())?;
    crate::drawers::appkit_order_front(app, &w);
    if !crate::drawers::pane_appkit_visible(&w) {
        let _ = w.show();
        crate::drawers::appkit_order_front(app, &w);
    }
    let _ = w.set_ignore_cursor_events(false);
    emit_pane_vis(app, label, true);
    Ok(())
}

/// Last board-open planet, memory only. The kanban page takes it once
/// on mount so a click that beat the webview listener still lands.
const BOARD_FOCUS_TTL: std::time::Duration = std::time::Duration::from_secs(5);

struct BoardFocus {
    id: String,
    at: std::time::Instant,
}

static BOARD_FOCUS: std::sync::Mutex<Option<BoardFocus>> = std::sync::Mutex::new(None);

pub(crate) fn remember_board_focus(id: &str) {
    remember_board_focus_at(id, std::time::Instant::now());
}

pub(crate) fn remember_board_focus_at(id: &str, at: std::time::Instant) {
    let Ok(mut slot) = BOARD_FOCUS.lock() else {
        return;
    };
    *slot = Some(BoardFocus {
        id: id.to_string(),
        at,
    });
}

/// Read-and-clear. `None` when empty or when `now` is at/after the 5s TTL.
pub(crate) fn take_board_focus_at(now: std::time::Instant) -> Option<String> {
    let mut slot = BOARD_FOCUS.lock().ok()?;
    let held = slot.take()?;
    if now.saturating_duration_since(held.at) >= BOARD_FOCUS_TTL {
        return None;
    }
    Some(held.id)
}

#[tauri::command]
pub fn take_board_focus() -> Option<String> {
    take_board_focus_at(std::time::Instant::now())
}

/// Launchpad (`kanban`) and STARS (`stars`) are separate windows.
pub(crate) fn show_shared_pane(app: &tauri::AppHandle, mode: &str) -> Result<(), String> {
    if mode == "stars" {
        show_labeled(app, "stars")
    } else {
        show_labeled(app, "kanban")
    }
}

/// The companion window is the host for the
/// Launchpad/STARS well. The idle rect stash is memory-only — never a
/// persisted hostBounds/hitchedTo key — so a quit while hosted cannot
/// turn the host frame into the new idle size.
static HOST_STASH: std::sync::OnceLock<std::sync::Mutex<Option<crate::state::CompanionBounds>>> =
    std::sync::OnceLock::new();

fn host_stash() -> &'static std::sync::Mutex<Option<crate::state::CompanionBounds>> {
    HOST_STASH.get_or_init(|| std::sync::Mutex::new(None))
}

/// Idle collapsed + sprite off hugs the window to
/// the JS-measured CC+dock bar (keep the bottom — the dock never jumps).
/// HUG_STASH holds the TALL idle rect while hugged — separate from
/// HOST_STASH — and the persisted idle place is always the tall rect
/// (unhug_before_persist, the unhost_before_persist analog): a quit while
/// hugged reopens sprite-off from the tall rect and the page re-hugs.
/// HUG_HEIGHT is the last JS-measured bar height, reused by the native
/// re-hug on dismiss-host.
static HUG_STASH: std::sync::OnceLock<std::sync::Mutex<Option<crate::state::CompanionBounds>>> =
    std::sync::OnceLock::new();
static HUG_HEIGHT: std::sync::OnceLock<std::sync::Mutex<Option<f64>>> = std::sync::OnceLock::new();

fn hug_stash() -> &'static std::sync::Mutex<Option<crate::state::CompanionBounds>> {
    HUG_STASH.get_or_init(|| std::sync::Mutex::new(None))
}

fn hug_height_slot() -> &'static std::sync::Mutex<Option<f64>> {
    HUG_HEIGHT.get_or_init(|| std::sync::Mutex::new(None))
}

/// True while the companion is hugged to the bar. drawers::show_drawer
/// reads this so the sub-360 bar is never mistaken for a ghosted
/// min-size window and re-placed to spec on a summon.
pub(crate) fn companion_hugged() -> bool {
    hug_stash().lock().map(|s| s.is_some()).unwrap_or(false)
}

/// Hug bar sits below the idle min, so the floor drops to 120 while
/// hugged and returns to the pane-spec min on unhug.
fn companion_min_size(w: &tauri::WebviewWindow, hugged: bool) {
    let (mw, mh) = if hugged {
        (280.0, 120.0)
    } else {
        pane_spec("companion")
            .and_then(|(_, _, _, m)| m)
            .unwrap_or((280.0, 360.0))
    };
    let _ = w.set_min_size(Some(tauri::LogicalSize::new(mw, mh)));
}

/// Hug the shown idle collapsed companion to `hug_height` (None = the
/// last JS measure), keeping the bottom edge: y' = y + (h - hug_h). The
/// first hug stashes the tall idle rect; re-hugs with a fresh height
/// grow/shrink the bar from that same bottom (never taller than the
/// stash, so a first hug with nothing to trim is a no-op). Never hugs
/// while hosted; never persists the bar.

/// After a hug/unhug resize under a stationary cursor, AppKit/WKWebView
/// often stop delivering clicks until the mouse moves. Flip ignore-cursor
/// and re-assert mouse-on so the next press lands without a nudge.
// objc 0.2 macros probe `cfg(feature = "cargo-clippy")`.
#[allow(unexpected_cfgs)]
fn refresh_companion_mouse(app: &tauri::AppHandle) {
    if let Some(w) = app.get_webview_window("companion") {
        let _ = w.set_ignore_cursor_events(true);
        let _ = w.set_ignore_cursor_events(false);
    }
    crate::companion_clear::apply_mode(app);
    // Micro-nudge so WKWebView re-hit-tests under a stationary cursor.
    #[cfg(target_os = "macos")]
    unsafe {
        use objc::runtime::Object;
        use objc::{class, msg_send, sel, sel_impl};
        #[repr(C)]
        #[derive(Clone, Copy)]
        struct CGPoint {
            x: f64,
            y: f64,
        }
        #[repr(C)]
        struct NSSize {
            width: f64,
            height: f64,
        }
        #[repr(C)]
        struct NSRect {
            origin: CGPoint,
            size: NSSize,
        }
        #[link(name = "CoreGraphics", kind = "framework")]
        extern "C" {
            fn CGWarpMouseCursorPosition(newCursorPosition: CGPoint) -> i32;
            fn CGAssociateMouseAndMouseCursorPosition(connected: bool) -> i32;
        }
        let mouse: CGPoint = msg_send![class!(NSEvent), mouseLocation];
        let all: *mut Object = msg_send![class!(NSScreen), screens];
        let mut top = 900.0_f64;
        if !all.is_null() {
            let n: usize = msg_send![all, count];
            for i in 0..n {
                let s: *mut Object = msg_send![all, objectAtIndex: i];
                let f: NSRect = msg_send![s, frame];
                top = top.max(f.origin.y + f.size.height);
            }
        }
        let cg = CGPoint {
            x: mouse.x,
            y: top - mouse.y,
        };
        let _ = CGAssociateMouseAndMouseCursorPosition(false);
        let _ = CGWarpMouseCursorPosition(CGPoint {
            x: cg.x + 1.0,
            y: cg.y,
        });
        let _ = CGWarpMouseCursorPosition(cg);
        let _ = CGAssociateMouseAndMouseCursorPosition(true);
    }
}

pub(crate) fn hug_companion(app: &tauri::AppHandle, hug_height: Option<f64>) {
    if host_stash().lock().map(|s| s.is_some()).unwrap_or(false) {
        return;
    }
    let h = hug_height.or_else(|| hug_height_slot().lock().ok().and_then(|s| *s));
    let Some(h) = h else { return };
    let Some(w) = app.get_webview_window("companion") else {
        return;
    };
    if !w.is_visible().unwrap_or(false) {
        return;
    }
    if crate::window_chrome::skip_companion_frame(w.is_minimized().unwrap_or(false), "hug") {
        return;
    }
    // never hug from a rect
    // whose dock already hangs below every display — the keep-bottom bar
    // would inherit the sunk bottom and strand the dock unclickable.
    // Rescue first so the bar math below bases on a clickable rect; runs
    // before the already-fit early-return so a lost bar re-fits too.
    crate::drawers::ensure_companion_dock_onscreen(&w);
    let Some(live) = crate::drawers::live_points_rect(&w) else {
        return;
    };
    let existing = hug_stash().lock().ok().and_then(|s| *s);
    let tall = existing.unwrap_or(live);
    // Content may be taller than the stashed idle rect. Grow upward
    // so the user's line is not clipped. Unhug still restores `tall`.
    let h = h.clamp(120.0, tall.h.max(h).min(1400.0));
    if let Ok(mut slot) = hug_height_slot().lock() {
        *slot = Some(h);
    }
    if (live.h - h).abs() < 1.0 {
        return;
    }
    if existing.is_none() {
        // First real hug: stash the tall idle rect.
        if let Ok(mut s) = hug_stash().lock() {
            *s = Some(live);
        }
    }
    companion_min_size(&w, true);
    let bar = crate::state::CompanionBounds {
        x: live.x,
        y: live.y + (live.h - h),
        w: live.w,
        h,
    };
    let pvfs = crate::drawers::points_frames(&crate::drawers::screen_visible_frames());
    let bar = crate::drawers::clamp_inside_visible(bar, &pvfs);
    crate::drawers::place_hug_rect(&w, "companion", &bar);
    refresh_companion_mouse(app);
}

/// Restore the tall idle from the hug stash at the live origin,
/// keep-bottom (y' = y - (tall_h - hug_h) — the dock stays). No-op when
/// not hugged.
pub(crate) fn unhug_companion(app: &tauri::AppHandle) {
    let minimized = app
        .get_webview_window("companion")
        .and_then(|w| w.is_minimized().ok())
        .unwrap_or(false);
    if crate::window_chrome::skip_companion_frame(minimized, "unhug") {
        return;
    }
    let tall = hug_stash().lock().ok().and_then(|mut s| s.take());
    let Some(tall) = tall else { return };
    if let Some(w) = app.get_webview_window("companion") {
        let live = crate::drawers::live_points_rect(&w);
        let r = crate::state::CompanionBounds {
            x: live.as_ref().map(|r| r.x).unwrap_or(tall.x),
            y: live.as_ref().map(|r| r.y + r.h - tall.h).unwrap_or(tall.y),
            w: tall.w,
            h: tall.h,
        };
        crate::drawers::place_logical_rect(&w, "companion", &r);
        // the keep-bottom
        // restore inherits the bar's bottom — rescue if that leaves the
        // dock sunk below every display.
        crate::drawers::ensure_companion_dock_onscreen(&w);
        companion_min_size(&w, false);
        refresh_companion_mouse(app);
    }
}

/// A hide/close while hugged persists the TALL
/// idle rect, never the bar — restore the stash first (the
/// unhost_before_persist analog). The page re-hugs on the next show.
pub(crate) fn unhug_before_persist(app: &tauri::AppHandle) {
    if !companion_hugged() {
        return;
    }
    unhug_companion(app);
}

/// Collapsed sprite-ON composer grow — the window
/// grows DOWN (keep top) with the wrapping composer instead of squashing
/// the spirit. COMPOSER_GROW is the last applied px delta, never a rect
/// stash: a grow adds only the delta from the last report and ungrow
/// removes exactly what was added, so a user edge-resize mid-type
/// survives. Session-only — expand / host / sprite-off / hide / close
/// shed the extra first, so the persisted idle place never includes it.
static COMPOSER_GROW: std::sync::OnceLock<std::sync::Mutex<f64>> = std::sync::OnceLock::new();

fn composer_grow_slot() -> &'static std::sync::Mutex<f64> {
    COMPOSER_GROW.get_or_init(|| std::sync::Mutex::new(0.0))
}

/// Take the outstanding composer extra (0 when none). Host-enter reads
/// this to strip the extra from its stash base without placing first.
pub(crate) fn composer_grow_take() -> f64 {
    composer_grow_slot()
        .lock()
        .map(|mut s| std::mem::take(&mut *s))
        .unwrap_or(0.0)
}

/// Remove an outstanding composer grow (keep top). No-op at 0.
pub(crate) fn ungrow_companion_composer(app: &tauri::AppHandle) {
    let minimized = app
        .get_webview_window("companion")
        .and_then(|w| w.is_minimized().ok())
        .unwrap_or(false);
    if crate::window_chrome::skip_companion_frame(minimized, "ungrow") {
        return;
    }
    let extra = composer_grow_take();
    if extra <= 0.0 {
        return;
    }
    let Some(w) = app.get_webview_window("companion") else {
        return;
    };
    if !w.is_visible().unwrap_or(false) {
        return;
    }
    let Some(live) = crate::drawers::live_points_rect(&w) else {
        return;
    };
    let r = crate::state::CompanionBounds {
        x: live.x,
        y: live.y,
        w: live.w,
        h: live.h - extra,
    };
    crate::drawers::place_logical_rect(&w, "companion", &r);
}

/// JS report of the composer's grown-past-one-line px. Only idle
/// collapsed + sprite-on + not-hosted grows (keep top); every other
/// surface sheds an outstanding extra and no-ops. A hidden window
/// no-ops — the hide already ungrew and the show re-reports.
#[tauri::command]
pub fn set_companion_composer_grow(app: tauri::AppHandle, extra: f64) -> Result<(), String> {
    let st = crate::state::load_state(&app)?;
    let hosted = host_stash().lock().map(|s| s.is_some()).unwrap_or(false);
    if st.companion.expanded || !st.companion.sprite || hosted || companion_hugged() {
        ungrow_companion_composer(&app);
        return Ok(());
    }
    let extra = extra.clamp(0.0, 600.0);
    let prev = composer_grow_slot().lock().map(|s| *s).unwrap_or(0.0);
    let delta = extra - prev;
    if delta.abs() < 1.0 {
        return Ok(());
    }
    let Some(w) = app.get_webview_window("companion") else {
        return Ok(());
    };
    if !w.is_visible().unwrap_or(false) {
        return Ok(());
    }
    if crate::window_chrome::skip_companion_frame(w.is_minimized().unwrap_or(false), "grow") {
        return Ok(());
    }
    let Some(live) = crate::drawers::live_points_rect(&w) else {
        return Ok(());
    };
    if let Ok(mut s) = composer_grow_slot().lock() {
        *s = extra;
    }
    let r = crate::state::CompanionBounds {
        x: live.x,
        y: live.y,
        w: live.w,
        h: live.h + delta,
    };
    crate::drawers::place_logical_rect(&w, "companion", &r);
    // A grow-down can sink the dock below every display — the dock-click
    // law rescues (the composer never strands off-screen).
    crate::drawers::ensure_companion_dock_onscreen(&w);
    Ok(())
}

/// While hosted, hug the live frame to `height`
/// (keep-bottom), clamped to [280, host_grown_rect.h]. Never writes
/// HOST_STASH. No-op when not hosted / hidden / already fit.
#[tauri::command]
pub fn set_companion_host_hug(app: tauri::AppHandle, height: f64) -> Result<(), String> {
    let hosted = host_stash().lock().map(|s| s.is_some()).unwrap_or(false);
    if !hosted {
        return Ok(());
    }
    let Some(w) = app.get_webview_window("companion") else {
        return Ok(());
    };
    if !w.is_visible().unwrap_or(false) {
        return Ok(());
    }
    if crate::window_chrome::skip_companion_frame(w.is_minimized().unwrap_or(false), "host-hug") {
        return Ok(());
    }
    let Some(live) = crate::drawers::live_points_rect(&w) else {
        return Ok(());
    };
    let max_h = crate::drawers::host_grown_rect(live).h;
    let h = height.clamp(280.0, max_h);
    if (live.h - h).abs() < 2.0 {
        return Ok(());
    }
    let (mw, mh) = pane_spec("companion")
        .and_then(|(_, _, _, m)| m)
        .unwrap_or((280.0, 360.0));
    let _ = w.set_min_size(Some(tauri::LogicalSize::new(mw, 280.0_f64.min(mh))));
    let pinned = crate::drawers::pin_bottom_center(live, live.w, h);
    let placed = crate::drawers::clamp_on_displays_keep_bottom(pinned).unwrap_or(pinned);
    crate::drawers::place_logical_rect_keep_bottom(&w, "companion", &placed);
    crate::drawers::ensure_companion_dock_onscreen(&w);
    Ok(())
}

/// The ONE native path that resizes the companion
/// for hosting — the frontend never set_sizes the companion itself.
///   "launchpad" | "stars" | "inspector" → stash the live idle rect (once per host
///     session — a Launchpad ↔ STARS well swap never re-stashes the grown
///     rect), hide the shared `kanban` overlay if it is visible (never
///     destroy), grow to the display-fit host WIDTH (1080 landscape /
///     620 portrait) at the live height (floor 360, cap the display-fit
///     max). JS grows height up to content — never max-then-shrink.
///   "off" → idle size from the stash (spec 520×780 when there is none)
///     at the hosted window's LIVE origin, clamped on that one display
///     only (never re-centered, never another
///     monitor), then persist_shown_place on the RESTORED rect, so the
///     host size never becomes the new idle size.
/// Which component sits in the well is frontend session state; this
/// command only owns the window frame.
#[tauri::command]
pub fn set_companion_host(app: tauri::AppHandle, mode: String) -> Result<(), String> {
    let on = mode == "launchpad" || mode == "stars" || mode == "inspector";
    let Some(w) = app.get_webview_window("companion") else {
        return Err("no window labeled companion".to_string());
    };
    let minimized = w.is_minimized().unwrap_or(false);
    if !minimized {
        crate::window_chrome::unzoom_companion(&app);
    }
    if crate::window_chrome::skip_companion_frame(minimized, "host") {
        return Ok(());
    }
    if on {
        let stashed = host_stash().lock().map(|s| s.is_some()).unwrap_or(false);
        // Already hosted (Launchpad ↔ STARS
        // ↔ inspector well swap, tray re-assert) — host_changed only, so HOSTED
        // re-asserts and apply_mode slabs. Never a second stash, never a
        // re-place: no re-grow, no hop.
        if stashed {
            crate::companion_clear::host_changed(&app, true);
            return Ok(());
        }
        // Enter-host from hugged must NOT
        // physically unhug first — bar → tall → grown is two waited
        // setFrames with a runloop turn between, and the tall idle
        // frame flashes on screen mid-grow (the sprite-off flash).
        // Compute the rect unhug_companion WOULD restore (same math,
        // never placed) so the host stash below is the tall rect —
        // never the live bar — then grow once: bar → grown, a single
        // instant keep-bottom jump. The hug-height slot survives for
        // the dismiss-time re-hug.
        let from_hug = hug_stash().lock().ok().and_then(|mut s| s.take());
        let base = match from_hug {
            Some(tall) => {
                companion_min_size(&w, false);
                let live = crate::drawers::live_points_rect(&w);
                Some(crate::state::CompanionBounds {
                    x: live.as_ref().map(|r| r.x).unwrap_or(tall.x),
                    y: live.as_ref().map(|r| r.y + r.h - tall.h).unwrap_or(tall.y),
                    w: tall.w,
                    h: tall.h,
                })
            }
            None => crate::drawers::live_points_rect(&w),
        };
        // A sprite-on composer grow is session
        // chrome, never the idle rect — strip the outstanding extra from
        // the stash base (never placed) so the host stash and the
        // dismiss-time restore keep the idle height. Hugged and grown
        // are mutually exclusive (sprite off vs on): from_hug bases are
        // untouched by this.
        let grow_extra = composer_grow_take();
        let base = base.map(|mut r| {
            r.h = (r.h - grow_extra).max(360.0);
            r
        });
        if let Some(r) = base {
            if let Ok(mut s) = host_stash().lock() {
                *s = Some(r);
            }
        }
        // Hosted hides the shared overlay — never destroys it.
        if let Some(k) = app.get_webview_window("kanban") {
            if k.is_visible().unwrap_or(false) {
                crate::drawers::persist_shown_place(&app, "kanban");
                let _ = k.hide();
                emit_pane_vis(&app, "kanban", false);
            }
        }
        // The well IS the inspector. Hide the
        // rail window (never destroy) so the desk isn't two inspectors.
        // Tray Inspector / embedded pop-out still show_rail.
        if mode == "inspector" {
            if let Some(m) = app.get_webview_window("main") {
                if m.is_visible().unwrap_or(false) {
                    let _ = m.hide();
                    emit_pane_vis(&app, "main", false);
                }
            }
        }
        // Pin from the same base the stash kept (the would-be-restored
        // tall rect when hugged — its bottom-center is the bar's, so
        // the dock stays put) — never the still-hugged live bar.
        let cur = base.unwrap_or(crate::state::CompanionBounds {
            x: 0.0,
            y: 0.0,
            w: 520.0,
            h: 780.0,
        });
        // WIDTH follows the display (1080 landscape,
        // 620 portrait). Leftover: HEIGHT does
        // not jump to the display max — that max-then-hug-down jittered
        // Launchpad. Enter at the live height (floor 360, cap the max);
        // JS then grows UP to content via set_companion_host_hug.
        // Pin the live bottom-center so the dest
        // dock stays under the cursor.
        let grown = crate::drawers::host_grown_rect(cur);
        let live_h = crate::drawers::live_points_rect(&w)
            .map(|r| r.h)
            .unwrap_or(cur.h);
        // Launchpad opens as a short tile over the dock, not the
        // previous full-screen frame. Stars and inspector still enter
        // at the live height.
        let enter_h = if mode == "launchpad" {
            520.0_f64.min(grown.h)
        } else {
            live_h.clamp(360.0, grown.h)
        };
        let pinned = crate::drawers::pin_bottom_center(cur, grown.w, enter_h);
        let placed = crate::drawers::clamp_on_displays_keep_bottom(pinned).unwrap_or(pinned);
        crate::drawers::place_logical_rect_keep_bottom(&w, "companion", &placed);
        // the keep-bottom
        // grow must not leave the dock sunk below every display (a
        // low-parked idle pins a sunk bottom; a fully-off pinned rect
        // survives the unwrap_or) — rescue onto the display.
        crate::drawers::ensure_companion_dock_onscreen(&w);
    } else {
        companion_min_size(&w, false);
        let stash = host_stash().lock().ok().and_then(|mut s| s.take());
        // Dismiss = idle SIZE pinned
        // to the LIVE hosted bottom-center (stash origin is enter-time
        // history). Clamp on that one display only.
        let live = crate::drawers::live_points_rect(&w);
        let rw = stash.as_ref().map(|r| r.w).unwrap_or(520.0);
        let rh = stash.as_ref().map(|r| r.h).unwrap_or(780.0);
        let pin_from = live.unwrap_or_else(|| {
            stash.unwrap_or(crate::state::CompanionBounds {
                x: 0.0,
                y: 0.0,
                w: rw,
                h: rh,
            })
        });
        let restore = crate::drawers::pin_bottom_center(pin_from, rw, rh);
        let placed = crate::drawers::clamp_on_host_display(live, restore);
        crate::drawers::place_logical_rect_keep_bottom(&w, "companion", &placed);
        // never dismiss into
        // a rect whose dock is sunk — rescue BEFORE the persist so the
        // saved idle place is clickable too.
        crate::drawers::ensure_companion_dock_onscreen(&w);
        // Persist the RESTORED idle rect — never the host frame.
        crate::drawers::persist_shown_place(&app, "companion");
        // Dismiss-host with the sprite still off
        // (and still collapsed) hugs again on this display — the tall
        // restore happened above; the bar re-fit uses the last JS
        // measure and the page's re-report refines it.
        let hug = crate::state::load_state(&app)
            .map(|s| !s.companion.sprite && !s.companion.expanded)
            .unwrap_or(false);
        if hug {
            hug_companion(&app, None);
        }
    }
    // Host on forces the slab (mouse on) NOW;
    // host off reapplies the ghost against the kept hits on the restored
    // idle frame.
    crate::companion_clear::host_changed(&app, on);
    Ok(())
}

/// A hide while hosted must persist the IDLE rect,
/// never the host frame — restore the stash first (a no-op when not
/// hosted). The frontend re-asserts the host frame on the next show while
/// its session flag is still set.
pub(crate) fn unhost_before_persist(app: &tauri::AppHandle) {
    let hosted = host_stash().lock().map(|s| s.is_some()).unwrap_or(false);
    if !hosted {
        return;
    }
    let _ = set_companion_host(app.clone(), "off".to_string());
}

pub(crate) fn show_companion(app: &tauri::AppHandle) -> Result<(), String> {
    if let Ok(st) = crate::state::load_state(app) {
        if !crate::starter::companion_unlocked(&st) {
            if st.projects.is_empty() {
                return show_landing(app.clone());
            }
            if let Some(p) = st.projects.first() {
                crate::habitat::bring_planet_front(&p.id);
                let _ = crate::habitat::locate_planet(app.clone(), p.id.clone());
                let _ = crate::habitat::caption_planet(
                    app.clone(),
                    p.id.clone(),
                    crate::habitat::PRE_COMMS_CAPTION.to_string(),
                );
            }
            return Ok(());
        }
    }
    // Docked companions take the inboard slot;
    // plucked ones restore bounds inside show_drawer.
    // an already-visible summon is raise-only —
    // rewriting companion.visible + emitting state:changed on every ⌘⇧O
    // reloaded every pane and beach-balled the desk.
    let already = app
        .get_webview_window("companion")
        .map(|w| w.is_visible().unwrap_or(false))
        .unwrap_or(false);
    crate::drawers::show_drawer(app, "companion")?;
    if already {
        return Ok(());
    }
    let _ = crate::state::update(app, |st| {
        st.companion.visible = true;
        Ok(())
    });
    let _ = app.emit("state:changed", ());
    Ok(())
}

/// Raise the surface that hosts `<PairRequestCard />`.
/// Fresh profiles before Comms stay companion-locked; pairing then lives
/// on landing (when that pane is up / due) or the rail (`main`).
pub(crate) fn show_pair_surface(app: &tauri::AppHandle) -> Result<(), String> {
    let st = crate::state::load_state(app).ok();
    if let Some(ref st) = st {
        if crate::starter::companion_unlocked(st) {
            return show_companion(app);
        }
    }
    let landing_visible = app
        .get_webview_window("landing")
        .map(|w| w.is_visible().unwrap_or(false))
        .unwrap_or(false);
    let landing_due = st
        .as_ref()
        .map(|st| {
            crate::starter::coach_holds(
                st.starter_story.v,
                st.starter_story.coach_done,
                st.starter_story.skipped,
                st.claims.is_empty(),
            ) && st.projects.is_empty()
        })
        .unwrap_or(false);
    if landing_visible || landing_due {
        return show_landing(app.clone());
    }
    // Parked rail ("main") is not a pairing surface — raise Settings → Connected Agents.
    show_settings(app)?;
    let _ = app.emit("orbitty:settings-tab", "agents");
    Ok(())
}

/// Standalone Settings drawer. Native app menu Cmd+, and pairing both use this.
/// Heavy-raise after show_drawer: chrome drawers only orderFrontRegardless,
/// which leaves Settings buried when the event comes from the macOS menu bar.
pub(crate) fn show_settings(app: &tauri::AppHandle) -> Result<(), String> {
    crate::drawers::show_drawer(app, "settings")?;
    if let Some(w) = app.get_webview_window("settings") {
        crate::drawers::appkit_order_front(app, &w);
    }
    Ok(())
}

/// Launchpad Needed click: native raise (makeKey + orderFront) then tell
/// the companion webview which Needed owns the mouth. JS setFocus from
/// the companion webview cannot steal key from Launchpad — ⌘⇧O already
/// works because it goes through show_companion first.
#[tauri::command]
pub fn arm_companion_mouth(
    app: tauri::AppHandle,
    id: Option<String>,
    title: Option<String>,
) -> Result<(), String> {
    show_companion(&app)?;
    let _ = app.emit_to(
        "companion",
        "orbitty:needed-focus",
        serde_json::json!({ "id": id, "title": title }),
    );
    let _ = app.emit_to("companion", "orbitty:companion-summon", ());
    Ok(())
}

/// Last-ditch companion place when no display geometry is known to
/// drawers: center on the primary monitor. Size stays the live/spec
/// frame — do not resize or maximize here.
pub(crate) fn companion_default_frame(app: &tauri::AppHandle, w: &tauri::WebviewWindow) {
    let mon = w
        .primary_monitor()
        .ok()
        .flatten()
        .or_else(|| w.current_monitor().ok().flatten())
        .or_else(|| {
            app.get_webview_window("main")
                .and_then(|m| m.current_monitor().ok().flatten())
        });
    if let Some(mon) = mon {
        let scale = mon.scale_factor();
        let scale = if scale > 0.0 { scale } else { 1.0 };
        let ms_w = mon.size().width as f64 / scale;
        let ms_h = mon.size().height as f64 / scale;
        let mp_x = mon.position().x as f64 / scale;
        let mp_y = mon.position().y as f64 / scale;
        let (win_w, win_h) = w
            .outer_size()
            .ok()
            .map(|s| (s.width as f64 / scale, s.height as f64 / scale))
            .unwrap_or((520.0, 780.0));
        let x = mp_x + ((ms_w - win_w) / 2.0);
        let y = mp_y + ((ms_h - win_h) / 2.0);
        let pvfs = crate::drawers::points_frames(&crate::drawers::screen_visible_frames());
        let r = crate::drawers::clamp_inside_visible(
            crate::state::CompanionBounds {
                x,
                y,
                w: win_w,
                h: win_h,
            },
            &pvfs,
        );
        crate::drawers::appkit_place_points(w, &r);
        return;
    }
}

/// Companion hide bookkeeping: visible=false only. Place is already
/// written by persist_shown_place before hide.
fn persist_companion_hidden(app: &tauri::AppHandle, _w: &tauri::WebviewWindow) {
    let Ok(st) = crate::state::update(app, |st| {
        st.companion.visible = false;
        Ok(st.clone())
    }) else {
        return;
    };
    crate::drawers::drawer_cache_refresh(&st);
    let _ = app.emit("state:changed", ());
}

#[cfg(test)]
mod board_focus_tests {
    use super::{remember_board_focus_at, take_board_focus_at};
    use std::time::{Duration, Instant};

    #[test]
    fn take_once_then_expired() {
        let t0 = Instant::now();
        remember_board_focus_at("planet-b", t0);
        assert_eq!(
            take_board_focus_at(t0 + Duration::from_secs(1)).as_deref(),
            Some("planet-b")
        );
        assert_eq!(take_board_focus_at(t0 + Duration::from_secs(1)), None);

        remember_board_focus_at("planet-a", t0);
        assert_eq!(take_board_focus_at(t0 + Duration::from_secs(5)), None);
    }
}

/// Pins the board-focus wiring that the store test cannot see.
/// `lib.rs` is read-only here; these tests only `include_str!` it.
#[cfg(test)]
mod board_focus_wiring_pins {
    fn strip_comments(src: &str) -> String {
        let mut out = String::with_capacity(src.len());
        let mut chars = src.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '/' && chars.peek() == Some(&'/') {
                chars.next();
                while let Some(&d) = chars.peek() {
                    if d == '\n' {
                        break;
                    }
                    chars.next();
                }
                continue;
            }
            if c == '/' && chars.peek() == Some(&'*') {
                chars.next();
                while let Some(d) = chars.next() {
                    if d == '*' && chars.peek() == Some(&'/') {
                        chars.next();
                        break;
                    }
                }
                continue;
            }
            if c == '"' {
                out.push('"');
                while let Some(d) = chars.next() {
                    out.push(d);
                    if d == '\\' {
                        if let Some(e) = chars.next() {
                            out.push(e);
                        }
                        continue;
                    }
                    if d == '"' {
                        break;
                    }
                }
                continue;
            }
            out.push(c);
        }
        out
    }

    /// R5 + R7: remember the same `pid` the emit sends, with no statement
    /// between them.
    #[test]
    fn mouse_up_remembers_pid_then_emits_same_pid() {
        let src = strip_comments(include_str!("../habitat/habitat_mac/mouse_up.rs"));
        let needle = "remember_board_focus(&pid)";
        let at = src
            .find(needle)
            .expect("remember_board_focus(&pid) before the emit");
        assert_eq!(src.matches(needle).count(), 1, "one remember of &pid");
        let after = &src[at + needle.len()..];
        let semi = after.find(';').expect("remember statement");
        let rest = after[semi + 1..].trim_start();
        let expect = "let _ = app.emit(\"orbitty:focus-project\", pid);";
        assert!(
            rest.starts_with(expect),
            "next statement was {:?}",
            rest.lines().next().unwrap_or("")
        );
    }

    /// R6: the command is on the invoke-handler list.
    #[test]
    fn lib_registers_take_board_focus() {
        let src = strip_comments(include_str!("../lib.rs"));
        let start = src.find("generate_handler!").expect("generate_handler");
        let list = &src[start..];
        let end = list.find(']').expect("handler list");
        let block = &list[..=end];
        assert!(
            block.contains("panes::take_board_focus,"),
            "take_board_focus missing from generate_handler"
        );
    }
}

#[cfg(test)]
mod peek_pills_tests {
    use super::{
        pane_spec, peek_click_is_away, peek_dismiss_for_layer, peek_global_is_away,
        peek_layer_after_dismiss, PeekDismiss, PeekGlobalEvent, PeekLayer,
    };

    /// The arm is one process-wide slot, so the arm test takes a turn.
    static ARM_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn peek_arm_for_test() -> super::PeekArm {
        super::PeekArm {
            view: crate::herdr::peek::View {
                card: "t1".into(),
                status: "blocked".into(),
                state: String::new(),
                text: "peek text".into(),
                source: "test".into(),
                up: false,
                outcome: String::new(),
            },
            entry_id: "agent:t1".into(),
        }
    }

    #[test]
    fn landing_pane_spec_is_floating() {
        let (title, w, h, min) = pane_spec("landing").expect("landing spec");
        assert_eq!(title, "");
        assert!((w - 540.0).abs() < 0.1);
        assert!((h - 480.0).abs() < 0.1);
        assert!(min.is_none());
    }

    #[test]
    fn peek_capsule_pane_spec_is_one_row() {
        let (_, w, h, min) = pane_spec("peek-capsule").expect("pills spec");
        assert!(h <= 48.0, "pills height {h}");
        assert!(h >= 24.0);
        assert!(w >= 200.0 && w <= 520.0);
        assert!(min.is_none());
    }

    #[test]
    fn peek_preview_pane_spec_is_separate() {
        let (_, w, h, min) = pane_spec("peek-preview").expect("preview spec");
        assert!((w - 420.0).abs() < 1.0);
        assert!((h - 280.0).abs() < 1.0);
        let (mw, mh) = min.expect("min size");
        assert!((mw - 280.0).abs() < 1.0);
        assert!((mh - 160.0).abs() < 1.0);
    }

    #[test]
    fn dismiss_restores_pills_then_hides_them() {
        assert_eq!(
            peek_layer_after_dismiss(PeekLayer::Preview),
            PeekLayer::Pills
        );
        assert_eq!(peek_layer_after_dismiss(PeekLayer::Pills), PeekLayer::None);
        assert_eq!(peek_layer_after_dismiss(PeekLayer::None), PeekLayer::None);
    }

    #[test]
    fn walker_pills_and_preview_clicks_are_not_away() {
        assert!(!peek_click_is_away(true, false, false));
        assert!(!peek_click_is_away(false, true, false));
        assert!(!peek_click_is_away(false, false, true));
        assert!(peek_click_is_away(false, false, false));
    }

    /// A dismiss that lands with neither pane visible is a no-op. It must not
    /// hide the capsule, because hide_peek_capsule is the only path that
    /// clears the arm: clearing it there leaves both panes hidden for good.
    #[test]
    fn dismiss_while_neither_visible_keeps_the_arm() {
        let _serial = ARM_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        *super::PEEK_CAPSULE_ARM
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(peek_arm_for_test());

        // Arm set, both panes not visible: this is the fold gap.
        assert_eq!(peek_dismiss_for_layer(PeekLayer::None), PeekDismiss::Nothing);
        assert!(
            super::peek_capsule_arm().is_some(),
            "a dismiss in the fold gap cleared the arm"
        );

        // Pills are the visible layer: the real second step hides them.
        assert_eq!(peek_dismiss_for_layer(PeekLayer::Pills), PeekDismiss::HidePills);
        assert!(
            super::peek_capsule_arm().is_some(),
            "deciding a dismiss cleared the arm"
        );

        // Preview is the visible layer: the pills come back and the arm stays.
        assert_eq!(
            peek_dismiss_for_layer(PeekLayer::Preview),
            PeekDismiss::RestorePills
        );
        assert!(
            super::peek_capsule_arm().is_some(),
            "closing the preview cleared the arm"
        );

        super::clear_peek_arm();
    }

    /// Global left mouse-down is not unconditionally click-away. Esc still
    /// dismisses one step; the click that opened peek does not.
    #[test]
    fn opening_click_is_not_click_away() {
        // The opening click lands while the pills are still the visible layer.
        assert!(!peek_global_is_away(
            PeekGlobalEvent::MouseDown { window_known: false },
            PeekLayer::Pills
        ));
        // Nothing visible at all: the gap between hide and show.
        assert!(!peek_global_is_away(
            PeekGlobalEvent::MouseDown { window_known: false },
            PeekLayer::None
        ));
        // A mouse-down that names a window is our pane, a walker, or another
        // app's window that the local monitor owns: not click-away.
        assert!(!peek_global_is_away(
            PeekGlobalEvent::MouseDown { window_known: true },
            PeekLayer::Preview
        ));
        // Esc on another app still dismisses one step, at any layer.
        assert!(peek_global_is_away(PeekGlobalEvent::Escape, PeekLayer::Pills));
        assert!(peek_global_is_away(PeekGlobalEvent::Escape, PeekLayer::None));
        // Once the preview is the visible layer, an unidentified global
        // mouse-down is a click in another app: one step.
        assert!(peek_global_is_away(
            PeekGlobalEvent::MouseDown { window_known: false },
            PeekLayer::Preview
        ));
        // A key that is not Esc is not away.
        assert!(!peek_global_is_away(PeekGlobalEvent::Other, PeekLayer::Preview));
        // The local monitor's pills / preview / walker exception stays.
        assert!(!peek_click_is_away(true, false, false));
        assert!(!peek_click_is_away(false, true, false));
        assert!(!peek_click_is_away(false, false, true));
    }
}
