//! Planet / decor / walker / boombox / todo-tree drag stroke (DIET-HABITAT).
//!
//! Extracted from habitat_mac/tick.rs. Called every 16ms habitat tick hop.

#![allow(unexpected_cfgs)]

use objc::runtime::Object;
use objc::{class, msg_send, sel, sel_impl};
use std::sync::Mutex as StdMutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tauri::Emitter;

use super::boombox_hud;
use super::input::{boombox_click, BOOMBOX_CLICK_SLOP};
use super::{
    app_handle, default_state, emit_board_checkin, layout_beings, layout_decor, lock, now_epoch,
    save_worlds, screens, view_to_disc, DecorKind, DecorPoint, Drag, Habitat, NSPoint, NSRect,
    DRIFT_PIN_SECS, VIEW_PADDING,
};

pub(crate) fn drag_tick() {
    let mut h = lock();
    let Some(d) = h.drag.as_mut() else {
        return;
    };
    unsafe {
        let buttons: usize = msg_send![class!(NSEvent), pressedMouseButtons];
        if buttons & 1 == 0 {
            let (project_id, moved, kind, entry_id) = match d {
                Drag::Panel { project_id, moved, .. } => {
                    (project_id.clone(), *moved, 0u8, String::new())
                }
                // Boombox decor gets its own code: a press-release that
                // never moved is a click (HUD toggle), not a placement.
                Drag::Decor { project_id, decor, moved, .. } => (
                    project_id.clone(),
                    *moved,
                    if decor.kind == DecorKind::Boombox { 3u8 } else { 1u8 },
                    String::new(),
                ),
                Drag::Walker {
                    project_id,
                    entry_id,
                    moved,
                    ..
                } => (project_id.clone(), *moved, 2u8, entry_id.clone()),
                // HUD slider: no click/drag question on release — the
                // stroke already wrote the remembered volume live.
                Drag::BoomboxSlider { project_id } => {
                    (project_id.clone(), 0.0, 4u8, String::new())
                }
                Drag::TodoTree {
                    project_id,
                    card_id,
                    moved,
                    ..
                } => (project_id.clone(), *moved, 5u8, card_id.clone()),
            };
            h.drag = None;
            // drift paused while this drag held
            // but the shared clock kept ticking — re-arm every orbit lerp
            // at the live frame so marbles ease back onto their rings
            // instead of snapping to the advanced θ.
            for planet in h.planets.values_mut() {
                if !planet.is_marble {
                    continue;
                }
                if let Some(o) = planet.orbit.as_mut() {
                    let panel = planet.panel as *mut Object;
                    let frame: NSRect = msg_send![panel, frame];
                    o.lerp_start = Instant::now();
                    o.lerp_from = NSPoint {
                        x: frame.mid_x(),
                        y: frame.mid_y(),
                    };
                }
            }
            if kind == 0 {
                let panel_and_marble = h.planets.get(&project_id).map(|p| (p.panel, p.is_marble));
                if let Some((panel, is_marble)) = panel_and_marble {
                    persist_position(&mut h, &project_id, panel);
                    // drag wins — the dropped
                    // marble sits ~2s, then eases in polar onto whatever
                    // ring its cluster describes at the drop spot. Orbit
                    // state is KEPT so the 220/280 hysteresis still
                    // decides membership; the pin branch re-arms the lerp.
                    if let Some(planet) = h.planets.get_mut(&project_id) {
                        planet.pin_until =
                            Some(Instant::now() + Duration::from_secs_f64(DRIFT_PIN_SECS));
                    }
                    if moved < 4.0 && is_marble {
                        if let Some(app) = app_handle() {
                            let _ = app.emit_to("main", "habitat:expand", project_id);
                        }
                    }
                }
            } else if kind == 1 {
                h.worlds_dirty = true;
            } else if kind == 3 {
                if moved < BOOMBOX_CLICK_SLOP {
                    boombox_click(&mut h, &project_id);
                } else {
                    h.worlds_dirty = true;
                    // A drag is not a click — and an open HUD never
                    // rides the box to its new spot.
                    boombox_hud::close(&mut h);
                }
            } else if kind == 4 {
                // HUD slider: the value was applied live during the
                // stroke; set_volume's worlds_dirty persists at 10Hz.
            } else if kind == 5 {
                if let Some(planet) = h.planets.get(&project_id) {
                    if let Some(t) = planet.todo_trees.iter().find(|t| t.card_id == entry_id)
                    {
                        super::todo_tree::emit_moved(&entry_id, t.x, t.y);
                    }
                }
            } else if moved >= 4.0 {
                // kind == 2 (walker): a real drag, not a click — the
                // pending click dies. PROPS leftover (town usable): the
                // drop point hit-tests the board columns — a drop on the
                // billboard is a STATUS MOVE, never a failed park. A
                // drop on grass/disc with no column just resumes the
                // pose walk next anim tick.
                h.pending_click = None;
                let mouse: NSPoint = msg_send![class!(NSEvent), mouseLocation];
                let col = h.planets.get(&project_id).and_then(|planet| {
                    let panel = planet.panel as *mut Object;
                    let frame: NSRect = msg_send![panel, frame];
                    let local = NSPoint {
                        x: mouse.x - frame.origin.x,
                        y: frame.origin.y + frame.size.height - mouse.y,
                    };
                    super::draw::hit_board_column(planet, local)
                });
                match col {
                    // Todo column: the card stays/returns todo. Spending
                    // this roam's check-in is what makes "stays todo"
                    // hold — the walker parks at the board lip instead
                    // of re-checking-in a beat later. The rail flips
                    // doing→todo (a todo card no-ops there).
                    Some(0) => {
                        if let Some(planet) = h.planets.get_mut(&project_id) {
                            if let Some(r) = planet.roam.get_mut(&entry_id) {
                                r.via_checkin = true;
                            }
                        }
                        if let Some(app) = app_handle() {
                            let _ = app.emit("habitat:board-todo", entry_id);
                        }
                    }
                    // Doing column: the board touch by hand — emit the
                    // check-in (rail flips todo→doing) and mark it spent
                    // on this roam entry, so a drag back to Todo STAYS
                    // Todo (same stickiness as the walked check-in).
                    Some(1) => {
                        if let Some(planet) = h.planets.get_mut(&project_id) {
                            if let Some(r) = planet.roam.get_mut(&entry_id) {
                                r.via_checkin = true;
                            }
                        }
                        emit_board_checkin(&entry_id);
                    }
                    // Done column: no longer mass-evicts walkers via
                    // habitat:board-done (BOARD-MARK). Drop is a no-op;
                    // complete stays on the board UI / walker Done path.
                    Some(2) => {}
                    _ => {}
                }
            }
            return;
        }
        let mouse: NSPoint = msg_send![class!(NSEvent), mouseLocation];
        // HUD slider strokes compute the value under the drag borrow,
        // then apply after the match (set_volume wants the whole h).
        let mut slider: Option<(String, f32)> = None;
        match h.drag.as_mut() {
            Some(Drag::Panel {
                project_id,
                grab_dx,
                grab_dy,
                start,
                moved,
            }) => {
                *moved = moved.max((mouse.x - start.x).hypot(mouse.y - start.y));
                let (dx, dy, pid) = (*grab_dx, *grab_dy, project_id.clone());
                if let Some(planet) = h.planets.get_mut(&pid) {
                    // A dragged planet is user-placed. Orbit state is
                    // kept through the drag so the hysteresis — not the
                    // drag — decides whether it leaves its ring;
                    // drift_pass re-arms the lerp under the pin.
                    let panel = planet.panel as *mut Object;
                    let frame: NSRect = msg_send![panel, frame];
                    let cx = mouse.x - dx;
                    let cy = mouse.y - dy;
                    let _: () = msg_send![panel,
                        setFrameOrigin: NSPoint {
                            x: cx - frame.size.width / 2.0,
                            y: cy - frame.size.height / 2.0,
                        }];
                }
            }
            Some(Drag::Decor {
                project_id,
                decor,
                start,
                moved,
            }) => {
                *moved = moved.max((mouse.x - start.x).hypot(mouse.y - start.y));
                let dref = *decor;
                let pid = project_id.clone();
                // Boombox: do not slide the sprite until past click slop.
                // Under that, mouse-up is the HUD toggle and boombox_pos stays.
                if dref.kind == DecorKind::Boombox && *moved < BOOMBOX_CLICK_SLOP {
                    return;
                }
                if let Some(planet) = h.planets.get_mut(&pid) {
                    let panel = planet.panel as *mut Object;
                    let frame: NSRect = msg_send![panel, frame];
                    let local = NSPoint {
                        x: mouse.x - frame.origin.x,
                        y: frame.origin.y + frame.size.height - mouse.y,
                    };
                    let side = (planet.radius + VIEW_PADDING) * 2.0;
                    let center = NSPoint { x: side / 2.0, y: side / 2.0 };
                    let (x, y) = view_to_disc(center, planet.radius, planet.projection, local);
                    match dref.kind {
                        DecorKind::Plant => {
                            if let Some(d) = planet.plants.get_mut(dref.index) {
                                d.x = x;
                                d.y = y;
                            }
                        }
                        DecorKind::Mushroom => {
                            if let Some(d) = planet.mushrooms.get_mut(dref.index) {
                                d.x = x;
                                d.y = y;
                            }
                        }
                        DecorKind::Building => {
                            if let Some(d) = planet.buildings.get_mut(dref.index) {
                                d.x = x;
                                d.y = y;
                            }
                        }
                        DecorKind::Boombox => {
                            planet.boombox_pos = Some(DecorPoint { x, y });
                        }
                    }
                    let snap = (
                        planet.plants.clone(),
                        planet.mushrooms.clone(),
                        planet.buildings.clone(),
                        planet.boombox_pos,
                    );
                    layout_decor(planet);
                    let view = planet.view as *mut Object;
                    let _: () = msg_send![view, setNeedsDisplay: true];
                    // `&mut Planet` — dropping the reference ends the borrow and does not free the planet.
                    let _ = planet;
                    if let Some(w) = h.worlds.get_mut(&pid) {
                        w.plants = snap.0;
                        w.mushrooms = snap.1;
                        w.buildings = snap.2;
                        w.boombox_pos = snap.3;
                    }
                }
            }
            Some(Drag::Walker {
                project_id,
                entry_id,
                start,
                moved,
            }) => {
                *moved = moved.max((mouse.x - start.x).hypot(mouse.y - start.y));
                // Same 4px click slop as boombox décor — hand jitter during
                // a click / double-click must not jiggle the walker.
                if *moved < 4.0 {
                    return;
                }
                let pid = project_id.clone();
                let eid = entry_id.clone();
                if let Some(planet) = h.planets.get_mut(&pid) {
                    let panel = planet.panel as *mut Object;
                    let frame: NSRect = msg_send![panel, frame];
                    let local = NSPoint {
                        x: mouse.x - frame.origin.x,
                        y: frame.origin.y + frame.size.height - mouse.y,
                    };
                    let side = (planet.radius + VIEW_PADDING) * 2.0;
                    let center = NSPoint { x: side / 2.0, y: side / 2.0 };
                    let (x, y) = view_to_disc(center, planet.radius, planet.projection, local);
                    if let Some(r) = planet.roam.get_mut(&eid) {
                        r.x = x;
                        r.y = y;
                        r.tx = x;
                        r.ty = y;
                    }
                    layout_beings(planet);
                    let view = planet.view as *mut Object;
                    let _: () = msg_send![view, setNeedsDisplay: true];
                }
            }
            Some(Drag::TodoTree {
                project_id,
                card_id,
                start,
                moved,
            }) => {
                *moved = moved.max((mouse.x - start.x).hypot(mouse.y - start.y));
                let pid = project_id.clone();
                let cid = card_id.clone();
                if let Some(planet) = h.planets.get_mut(&pid) {
                    let panel = planet.panel as *mut Object;
                    let frame: NSRect = msg_send![panel, frame];
                    let local = NSPoint {
                        x: mouse.x - frame.origin.x,
                        y: frame.origin.y + frame.size.height - mouse.y,
                    };
                    let side = (planet.radius + VIEW_PADDING) * 2.0;
                    let center = NSPoint { x: side / 2.0, y: side / 2.0 };
                    let (x, y) = view_to_disc(center, planet.radius, planet.projection, local);
                    if let Some(t) = planet.todo_trees.iter_mut().find(|t| t.card_id == cid) {
                        let (cx, cy) = crate::todo_trees::clamp_to_grove(x, y);
                        t.x = cx;
                        t.y = cy;
                    }
                    super::todo_tree::layout(planet);
                    let view = planet.view as *mut Object;
                    let _: () = msg_send![view, setNeedsDisplay: true];
                }
            }
            Some(Drag::BoomboxSlider { project_id }) => {
                let pid = project_id.clone();
                if let Some(planet) = h.planets.get(&pid) {
                    let panel = planet.panel as *mut Object;
                    let frame: NSRect = msg_send![panel, frame];
                    let local = NSPoint {
                        x: mouse.x - frame.origin.x,
                        y: frame.origin.y + frame.size.height - mouse.y,
                    };
                    if let Some(r) = boombox_hud::rects(planet) {
                        slider = Some((pid, boombox_hud::slider_value(&r, local)));
                    }
                }
            }
            None => {}
        }
        if let Some((pid, v)) = slider {
            boombox_hud::set_volume(&mut h, &pid, v);
        }
    }
}

fn persist_position(h: &mut Habitat, project_id: &str, panel: usize) {
    unsafe {
        let panel = panel as *mut Object;
        let frame: NSRect = msg_send![panel, frame];
        let center = NSPoint {
            x: frame.mid_x(),
            y: frame.mid_y(),
        };
        let mouse: NSPoint = msg_send![class!(NSEvent), mouseLocation];
        let all = screens();
        let chosen = all
            .iter()
            .find(|(_, f)| f.contains(center))
            .or_else(|| all.iter().find(|(_, f)| f.contains(mouse)))
            .or_else(|| all.first());
        let Some((screen_id, sframe)) = chosen else { return };
        let entry = h
            .worlds
            .entry(project_id.to_string())
            .or_insert_with(|| default_state(screen_id, 0));
        entry.screen_id = screen_id.clone();
        entry.x = center.x - sframe.origin.x;
        entry.y = sframe.origin.y + sframe.size.height - center.y;
        entry.last_used = now_epoch();
        save_worlds(h);
    }
}

struct ArmedDrop {
    kind: String,
    id: String,
}

static ARMED_DROP: StdMutex<Option<ArmedDrop>> = StdMutex::new(None);
static ARMED_WAS_DOWN: AtomicBool = AtomicBool::new(false);

/// Remember a card or window the human is dragging out of a webview.
/// The next left-button release asks which planet panel is under the
/// cursor. No NSEvent monitor: a local monitor is what swallowed
/// mouse-up and stuck the cursor.
pub fn arm_drop_watch(kind: String, id: String) {
    let kind = if kind == "window" { "window" } else { "card" };
    let id = id.trim().to_string();
    if id.is_empty() {
        return;
    }
    if let Ok(mut slot) = ARMED_DROP.lock() {
        *slot = Some(ArmedDrop {
            kind: kind.to_string(),
            id,
        });
    }
}

/// Falling edge of the left button, if a drop was armed. Emits
/// `habitat:drop-on-planet` with the planet panel under the cursor, or
/// null when the release is not on a planet. The webview owns the write.
pub(crate) fn poll_armed_drop() {
    let down = unsafe {
        let buttons: usize = msg_send![class!(NSEvent), pressedMouseButtons];
        buttons & 1 != 0
    };
    let was = ARMED_WAS_DOWN.swap(down, Ordering::SeqCst);
    if down || !was {
        return;
    }
    let armed = ARMED_DROP.lock().ok().and_then(|mut slot| slot.take());
    let Some(armed) = armed else {
        return;
    };
    let planet_id = disc_under_cursor_now();
    let Some(app) = app_handle() else {
        return;
    };
    let _ = app.emit(
        "habitat:drop-on-planet",
        serde_json::json!({
            "kind": armed.kind,
            "id": armed.id,
            "planetId": planet_id,
        }),
    );
}

/// Planet panel under the cursor. The whole panel counts, including while
/// it is click-through, so a drop can claim without taking the mouse-up.
/// A mouse-accepting window in front of that panel is a miss.
pub fn disc_under_cursor() -> Option<String> {
    let main: bool = unsafe { msg_send![class!(NSThread), isMainThread] };
    if main {
        return disc_under_cursor_now();
    }
    let app = app_handle()?;
    let (tx, rx) = std::sync::mpsc::channel();
    app.run_on_main_thread(move || {
        let _ = tx.send(disc_under_cursor_now());
    })
    .ok()?;
    rx.recv_timeout(Duration::from_millis(500)).ok().flatten()
}

fn disc_under_cursor_now() -> Option<String> {
    let h = lock();
    if h.planets_hidden {
        return None;
    }
    unsafe {
        let mouse: NSPoint = msg_send![class!(NSEvent), mouseLocation];
        let app: *mut Object = msg_send![class!(NSApplication), sharedApplication];
        let wins: *mut Object = msg_send![app, orderedWindows];
        let count: usize = msg_send![wins, count];
        let mut blocked = false;
        for i in 0..count {
            let win: *mut Object = msg_send![wins, objectAtIndex: i];
            let frame: NSRect = msg_send![win, frame];
            if !frame.contains(mouse) {
                continue;
            }
            if let Some((project_id, _)) = h
                .planets
                .iter()
                .find(|(_, p)| p.panel as *mut Object == win)
            {
                return if blocked {
                    None
                } else {
                    Some(project_id.clone())
                };
            }
            let visible: bool = msg_send![win, isVisible];
            let ignores: bool = msg_send![win, ignoresMouseEvents];
            if visible && !ignores {
                blocked = true;
            }
        }
    }
    None
}

