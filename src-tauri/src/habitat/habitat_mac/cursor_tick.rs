//! Cursor / click-through / boombox audio / locate / caption tick (DIET-HABITAT).
//!
//! Extracted from habitat_mac/tick.rs. Runs ~10Hz on the habitat tick hop.

#![allow(unexpected_cfgs)]

use objc::runtime::Object;
use objc::{class, msg_send, sel, sel_impl};
use std::collections::HashMap;
use std::sync::atomic::Ordering;

use super::audio;
use super::boombox_hud;
use super::input::over_disc;
use super::{
    lock, panel_frame, panel_set_frame, save_worlds, screens, set_caption, Habitat, NSPoint, NSRect,
    LOCATE_TTL, PLANET_LOCATE_TTL, VIEW_PADDING,
};

/// True while a left-button press is down that no press of ours owns (no
/// habitat drag, no pending press a panel took on mouse-down). While true,
/// every habitat panel must be click-through. A Finder drag's mouse-up is
/// routed by hit-testing, and a mouse-accepting panel eats it. A planet drop
/// is decided from the cursor, not by taking that mouse-up.
pub(crate) fn foreign_press(left_button_down: bool, ours: bool) -> bool {
    left_button_down && !ours
}

pub(crate) fn cursor_tick() {
    // Before the habitat lock: a held card/window drop is read here so a
    // release outside the webview can still claim. No event monitor.
    super::drag_tick::poll_armed_drop();
    let mut h = lock();
    // Boombox: AVAudioPlayer loops while on. Zoom is the fader — set
    // volume in place, never restart the file. Off / unplayable still
    // stop. Runs even mid-drag so music never gaps while moving a planet.
    let audio_state: HashMap<String, (String, f32, bool)> = h
        .worlds
        .iter()
        .map(|(id, w)| {
            (
                id.clone(),
                (w.music.clone(), w.boombox_volume, w.boombox_muted),
            )
        })
        .collect();
    let reduce = h.reduce_motion;
    // Choose-music panel up: no start until it closes (beachball guard).
    let picker_up = audio::MUSIC_PICKER_OPEN.load(Ordering::SeqCst);
    let mut failed: Vec<String> = Vec::new();
    if !picker_up {
        for (project_id, planet) in h.planets.iter_mut() {
            if !planet.boombox {
                continue;
            }
            let (music, remembered, muted) = audio_state
                .get(project_id)
                .cloned()
                .unwrap_or_else(|| (String::new(), 1.0, false));
            // HUD speaker hard mute: the kept player fades to 0 — never
            // the Off end's stop/release, so unmute continues mid-track.
            let live = if muted {
                0.0
            } else {
                audio::live_volume(remembered, planet.radius, reduce)
            };
            if planet.audio.is_some() {
                // Same player: fade even at 0 (marble mute, keep the
                // playhead so zooming back continues the track).
                audio::fade_audio(planet, live);
            } else if live > 0.0 {
                if !audio::start_audio(planet, &music, live) {
                    failed.push(project_id.clone());
                    set_caption(planet, "Choose music…".into());
                }
            }
        }
    }
    for id in failed {
        if let Some(world) = h.worlds.get_mut(&id) {
            world.music.clear();
            h.worlds_dirty = true;
        }
    }
    // Scroll-zoom / menu mutations persist through here (10Hz), never per
    // scroll event.
    if h.worlds_dirty {
        h.worlds_dirty = false;
        save_worlds(&h);
    }
    // HUD self-heal: the box left the world (Remove, a sync, collapse,
    // teardown) → the HUD dies with it, whichever door did it.
    if h.boombox_hud.is_some() {
        let gone = {
            let pid = h.boombox_hud.as_deref().unwrap_or_default();
            h.planets
                .get(pid)
                .map_or(true, |p| p.is_marble || boombox_hud::rects(p).is_none())
        };
        if gone {
            boombox_hud::close(&mut h);
        }
    }
    // Locate stroke expiry (GO-ORBITTY-RAIL-ROW-MENU): 10Hz sweep, so the
    // ring draws out even with Reduce Motion on (anim_tick is parked then).
    if h
        .locate
        .as_ref()
        .is_some_and(|(_, at)| at.elapsed() >= LOCATE_TTL)
    {
        let id = h.locate.take().map(|(id, _)| id).unwrap_or_default();
        for p in h.planets.values() {
            if p.walkers.iter().any(|b| b.entry_id == id) {
                unsafe {
                    let view = p.view as *mut Object;
                    let _: () = msg_send![view, setNeedsDisplay: true];
                }
            }
        }
    }
    if let Some((id, at)) = h.locate_planet.clone() {
        if at.elapsed() < PLANET_LOCATE_TTL {
            if let Some(p) = h.planets.get(&id) {
                unsafe {
                    let view = p.view as *mut Object;
                    let _: () = msg_send![view, setNeedsDisplay: true];
                }
            }
        } else {
            h.locate_planet = None;
            if let Some(p) = h.planets.get(&id) {
                unsafe {
                    let view = p.view as *mut Object;
                    let _: () = msg_send![view, setNeedsDisplay: true];
                }
            }
        }
    }
    // Foreign press guard (GO-ORBITTY-FOREIGN-DRAG-RELEASE): a mouse-up at
    // the end of a press we do not own must never land on a planet panel.
    // This tick is 10 Hz, so a panel's ignore flag lags the cursor by up to
    // 100 ms; a Finder drag that crossed a planet leaves the panel
    // mouse-accepting, and the release is hit-tested to the panel instead of
    // the app that owns the press — the dragged icon sticks to the cursor
    // until Escape. While the guard is up, every panel is click-through.
    // A press of ours keeps its delivery: AppKit binds a press's drag/up to
    // the window that took the down, and every marker path is exempted.
    let foreign = foreign_press(
        unsafe {
            let buttons: usize = msg_send![class!(NSEvent), pressedMouseButtons];
            buttons & 1 != 0
        },
        h.drag.is_some() || h.pending_click.is_some() || h.pending_board_open.is_some(),
    );
    if h.drag.is_some() {
        return; // a drag holds interactivity even if the cursor leaves the disc
    }
    unsafe {
        let ws: *mut Object = msg_send![class!(NSWorkspace), sharedWorkspace];
        let reduce: bool = msg_send![ws, accessibilityDisplayShouldReduceMotion];
        h.reduce_motion = reduce;

        let mouse: NSPoint = msg_send![class!(NSEvent), mouseLocation];
        let all = screens();
        let primary = all.first().map(|(id, _)| id.clone());
        let Habitat { planets, worlds, .. } = &mut *h;
        for (project_id, planet) in planets.iter_mut() {
            let panel = planet.panel as *mut Object;
            // Display unplugged/rearranged: fold onto the primary screen.
            if let Some(state) = worlds.get_mut(project_id) {
                if !all.iter().any(|(id, _)| id == &state.screen_id) {
                    if let Some(p) = &primary {
                        state.screen_id = p.clone();
                        let side = (planet.radius + VIEW_PADDING) * 2.0;
                        let frame = panel_frame(state, side);
                        panel_set_frame(panel, frame, true);
                    }
                }
            }
            let frame: NSRect = msg_send![panel, frame];
            let local = NSPoint {
                x: mouse.x - frame.origin.x,
                y: frame.max_y() - mouse.y,
            };
            // Click acceptance is OrbittyWorldView hitTest: + mouse-accepting
            // panels. Ignore mouse ONLY during a foreign press so a Finder
            // drag's mouse-up is never eaten.
            if foreign {
                let ignores: bool = msg_send![panel, ignoresMouseEvents];
                if !ignores {
                    eprintln!(
                        "foreign-drag-release: planet panel {:#x} ({project_id}) was mouse-accepting during a foreign press; click-through forced",
                        planet.panel
                    );
                }
            }
            let _: () = msg_send![panel, setIgnoresMouseEvents: foreign];
            // marble hover names the planet. Done
            // here in the cursor watcher — the panel ignores mouse events
            // off-disc, so a tracking area would never see the enter. The
            // draw falls back to the name only when no click caption is
            // live, so placed/walker/boombox pills are never stomped.
            let hover = planet.is_marble && over_disc(planet, local);
            if hover != planet.hover_name {
                planet.hover_name = hover;
                let view = planet.view as *mut Object;
                let _: () = msg_send![view, setNeedsDisplay: true];
            }
            // Caption expiry (10Hz here so Reduce Motion can't pin it on).
            if planet.caption.as_ref().is_some_and(|(text, at)| {
                at.elapsed() >= crate::habitat::caption_ttl(text)
            }) {
                planet.caption = None;
                let view = planet.view as *mut Object;
                let _: () = msg_send![view, setNeedsDisplay: true];
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};

    #[test]
    fn foreign_press_is_the_left_button_without_a_press_of_ours() {
        // A Finder drag in flight: no panel may take its mouse-up.
        assert!(foreign_press(true, false));
        // Our own drag / a pending press a panel took: keep interactivity.
        assert!(!foreign_press(true, true));
        // No press down: the per-cursor watcher rules as before.
        assert!(!foreign_press(false, false));
        assert!(!foreign_press(false, true));
    }

    #[test]
    fn cursor_tick_gates_panel_accept_on_the_foreign_guard() {
        let src = include_str!("cursor_tick.rs");
        let flip = src
            .lines()
            .find(|l| l.contains("setIgnoresMouseEvents"))
            .expect("ignore flip");
        assert!(
            flip.contains("foreign"),
            "ignore mouse only during a foreign press: {flip}"
        );
        assert!(
            !flip.contains("!over"),
            "click accept must not wait on the 10Hz chrome poll: {flip}"
        );
        let guard = src
            .lines()
            .find(|l| l.contains("h.drag.is_some() || h.pending_click.is_some()"))
            .expect("ours exemption");
        assert!(guard.contains("h.pending_board_open.is_some()"));
        let view = include_str!("view_class.rs");
        assert!(
            view.contains("sel!(hitTest:)"),
            "chrome click-through is hitTest:, not the cursor poll"
        );
    }

    #[test]
    fn panels_accept_mouse_and_foreign_press_still_forces_ignore() {
        assert!(foreign_press(true, false));
        let src = include_str!("panels.rs");
        let start = src.find("pub(crate) unsafe fn make_panel").expect("make_panel");
        let body = &src[start..];
        let end = body.find("\n}").expect("make_panel end");
        let body = &body[..end];
        assert!(body.contains("setIgnoresMouseEvents: false"));
        assert!(
            !body.contains("setIgnoresMouseEvents: true"),
            "a fresh panel must be born mouse-accepting; hitTest: shapes click-through"
        );
    }

    fn collect_rs(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).expect("read_dir") {
            let entry = entry.expect("entry");
            let path = entry.path();
            if path.is_dir() {
                collect_rs(&path, out);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                out.push(path);
            }
        }
    }

    #[test]
    fn every_local_monitor_handler_returns_the_event() {
        // A global NSEvent monitor cannot swallow events; a local one can,
        // if its handler returns null. No handler in this tree may: a
        // swallowed leftMouseUp strands a drag (ours or Finder's) until
        // Escape. GO-ORBITTY-FOREIGN-DRAG-RELEASE.
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        collect_rs(&root, &mut files);
        let mut monitors = 0;
        let mut handlers = 0;
        for file in &files {
            let src = std::fs::read_to_string(file).expect("read source");
            if !src.contains("addLocalMonitorForEventsMatchingMask") {
                continue;
            }
            monitors += 1;
            for chunk in src.split("extern \"C\" fn ").skip(1) {
                let name = chunk.split('(').next().unwrap_or("");
                if !name.contains("invoke") {
                    continue;
                }
                let sig_end = chunk.find('{').expect("handler signature end");
                let returns_event = chunk[..sig_end].contains("-> *mut Object");
                let end = chunk.find("\n}").expect("handler end");
                let body = &chunk[..end];
                if !returns_event {
                    // A global monitor observes; AppKit ignores its return.
                    continue;
                }
                handlers += 1;
                assert!(
                    body.trim_end().ends_with("event"),
                    "local monitor handler `{name}` in {} must return the event, never null",
                    file.display()
                );
                assert!(
                    !body.contains("null_mut()"),
                    "local monitor handler `{name}` in {} must not return null",
                    file.display()
                );
            }
        }
        assert!(
            monitors >= 4,
            "expected the known local monitors (peek dismiss, boombox HUD, rail mouse buttons/keys, yard esc), found {monitors}"
        );
        assert!(handlers >= 5, "expected their returning handlers, found {handlers}");
    }
}

