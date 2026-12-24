//! Mouse-up on the world view (DIET-HABITAT).
//!
//! Board-open release, then the being click matrix. AX runs after the
//! lock drops. Peeled from `mouse.rs`.

#![allow(unexpected_cfgs)]

use objc::runtime::Object;
use objc::{class, msg_send, sel, sel_impl};
use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;
use tauri::Emitter;

use super::draw::hit_board_open;
use super::input::{hit_being, hit_decor, over_disc};
use super::{app_handle, lock, set_caption, walker_hidden, DecorKind, Drag, NSPoint};

/// Empty-disc double-click only. Walkers (sleepers and droids included),
/// dots, the board, the boombox, other décor, and todo trees keep their
/// own gestures. A click on the disc must never fall through to Finder:
/// the panel accepts mouse events while `over_disc` / `contains_interactive`.
pub(crate) fn empty_surface_double(
    over_disc: bool,
    on_walker: bool,
    on_dot: bool,
    on_sleeper: bool,
    on_droid: bool,
    on_board: bool,
    on_boombox: bool,
    on_decor: bool,
    on_todo: bool,
) -> bool {
    over_disc
        && !on_walker
        && !on_dot
        && !on_sleeper
        && !on_droid
        && !on_board
        && !on_boombox
        && !on_decor
        && !on_todo
}

fn release_is_empty_surface(planet: &super::Planet, local: NSPoint) -> bool {
    let being = hit_being(planet, local);
    let on_walker = being.as_ref().is_some_and(|(_, walker)| *walker);
    let on_dot = being.as_ref().is_some_and(|(_, walker)| !*walker);
    let on_sleeper = being.as_ref().is_some_and(|(id, _)| {
        planet
            .walkers
            .iter()
            .any(|b| b.entry_id == *id && b.asleep)
    });
    let on_droid = being.as_ref().is_some_and(|(id, _)| {
        planet
            .walkers
            .iter()
            .any(|b| b.entry_id == *id && b.droid.is_some())
    });
    let decor = hit_decor(planet, local);
    empty_surface_double(
        over_disc(planet, local),
        on_walker,
        on_dot,
        on_sleeper,
        on_droid,
        hit_board_open(planet, local),
        decor.is_some_and(|d| d.kind == DecorKind::Boombox),
        decor.is_some(),
        super::todo_tree::hit(planet, local).is_some(),
    )
}

/// Double-click with no real drag. Clicks other than 2 do not toggle.
/// A panel drag of ≥4px, and any other grab, do not toggle.
fn surface_toggle_gesture(clicks: usize, drag: Option<&Drag>) -> bool {
    if clicks != 2 {
        return false;
    }
    match drag {
        Some(Drag::Panel { moved, .. }) if *moved >= 4.0 => false,
        Some(Drag::Panel { .. }) | None => true,
        Some(_) => false,
    }
}

/// Stationary empty-surface double-click. A real panel drag (≥4px) and any
/// other grab (décor, walker, slider, todo tree) are not this toggle.
fn surface_toggle_id(
    h: &super::Habitat,
    view_ptr: usize,
    local: NSPoint,
    clicks: usize,
) -> Option<String> {
    if !surface_toggle_gesture(clicks, h.drag.as_ref()) {
        return None;
    }
    let (project_id, planet) = h.planets.iter().find(|(_, p)| p.view == view_ptr)?;
    if !release_is_empty_surface(planet, local) {
        return None;
    }
    Some(project_id.clone())
}

/// What the click matrix decided; AX calls run after the lock is dropped.
enum BeingAction {
    /// Double-click live walker / parked dot: live AX minimize/raise toggle.
    ToggleMinimized { entry_id: String, label: String },
    /// Sleeper double: wake via the claim's stamps (live → file → session →
    /// recipe → app) — a dead pid:cgid would only fail restore_window.
    Wake(String),
    /// droid double-click — no window to restore;
    /// raise the run's planet (the pane/TTY raise is HERDR-ADAPTER's).
    Planet(String),
    /// droid single-click leftover: focus herdr pane (caption already set).
    Inspect(String),
}

/// Cancels a pending overlap-safe delayed focus (click 1 of a double-click).
static FOCUS_GEN: AtomicU64 = AtomicU64::new(0);

pub(crate) fn bump_pending_focus() {
    FOCUS_GEN.fetch_add(1, Ordering::SeqCst);
}

fn clamp_focus_delay_ms(interval_s: f64) -> u64 {
    ((interval_s * 1000.0).round() as u64).clamp(180, 300)
}

fn focus_delay_ms() -> u64 {
    let interval: f64 = unsafe { msg_send![class!(NSEvent), doubleClickInterval] };
    clamp_focus_delay_ms(interval)
}

extern "C" {
    #[link_name = "_dispatch_main_q"]
    static DISPATCH_MAIN_Q: c_void;
    fn dispatch_after_f(
        when: u64,
        queue: *mut c_void,
        context: *mut c_void,
        work: extern "C" fn(*mut c_void),
    );
    fn dispatch_time(when: i64, delta: i64) -> u64;
}

struct DelayedFocus {
    id: String,
    gen: u64,
}

extern "C" fn delayed_focus_main(ctx: *mut c_void) {
    let job = unsafe { Box::from_raw(ctx as *mut DelayedFocus) };
    if FOCUS_GEN.load(Ordering::SeqCst) != job.gen {
        return;
    }
    let _ = crate::windows::focus_open_window(&job.id);
}

fn schedule_delayed_focus(id: String) {
    let gen = FOCUS_GEN.load(Ordering::SeqCst);
    let delay_ns = (focus_delay_ms() as i64).saturating_mul(1_000_000);
    let job = Box::into_raw(Box::new(DelayedFocus { id, gen })) as *mut c_void;
    unsafe {
        let when = dispatch_time(0, delay_ns);
        dispatch_after_f(
            when,
            &DISPATCH_MAIN_Q as *const c_void as *mut c_void,
            job,
            delayed_focus_main,
        );
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ClickDecision {
    None,
    DroidInspect,
    DroidPlanet,
    LiveSingle { focus: bool },
    LiveToggle,
    SleeperName,
    SleeperWake,
    DotSingle,
    DotToggle,
}

fn decide_being_click(
    is_walker: bool,
    clicks: usize,
    asleep: bool,
    minimized: bool,
    droid: bool,
    dragged: bool,
) -> ClickDecision {
    if dragged {
        return ClickDecision::None;
    }
    if is_walker && droid {
        return if clicks < 2 {
            ClickDecision::DroidInspect
        } else {
            ClickDecision::DroidPlanet
        };
    }
    if is_walker && !asleep && !droid {
        return if clicks < 2 {
            ClickDecision::LiveSingle {
                focus: !minimized,
            }
        } else {
            ClickDecision::LiveToggle
        };
    }
    if is_walker && asleep && !droid {
        return if clicks < 2 {
            ClickDecision::SleeperName
        } else {
            ClickDecision::SleeperWake
        };
    }
    if !is_walker {
        return if clicks < 2 {
            ClickDecision::DotSingle
        } else {
            ClickDecision::DotToggle
        };
    }
    ClickDecision::None
}


pub(crate) unsafe fn mouse_up_inner(this: &Object, event: *mut Object) {
    unsafe {
        let loc: NSPoint = msg_send![event, locationInWindow];
        let local: NSPoint = msg_send![this, convertPoint: loc fromView: std::ptr::null::<Object>()];
        let clicks: usize = msg_send![event, clickCount];
        let view_ptr = this as *const Object as usize;
        {
            let mut h = lock();
            // Stale Done-click latch: clear, never emit board-done
            // (billboard Done no longer evicts walkers).
            let _ = h.pending_board_done.take();
            if let Some(pid) = h.pending_board_open.take() {
                let still = h.planets.get(&pid).is_some_and(|p| {
                    p.view == view_ptr && hit_board_open(p, local)
                });
                if still {
                    if let Some(planet) = h.planets.get_mut(&pid) {
                        set_caption(planet, "board".into());
                    }
                }
                drop(h);
                if still {
                    if let Some(app) = app_handle() {
                        // Full-page kanban (shared pane), this planet only.
                        let _ = crate::panes::show_shared_pane(app, "board");
                        // In-memory backup for a kanban webview that has
                        // not mounted the focus listener yet. Take-once, 5s.
                        crate::panes::remember_board_focus(&pid);
                        let _ = app.emit("orbitty:focus-project", pid);
                    }
                }
                return;
            }
        }
        let (action, delayed_focus) = {
            let mut h = lock();
            let Some(pending) = h.pending_click.take() else {
                // Same emit as menu_minimize → menu_toggle_marble.
                let toggle = surface_toggle_id(&h, view_ptr, local, clicks);
                drop(h);
                if let Some(id) = toggle {
                    super::planet_menu::emit_marble_toggle(&id);
                }
                return;
            };
            let dragged =
                matches!(&h.drag, Some(Drag::Walker { moved, .. }) if *moved >= 4.0);
            let Some(planet) = h.planets.get_mut(&pending.project_id) else {
                return;
            };
            if planet.view != view_ptr {
                return;
            }
            let beings = if pending.walker {
                &planet.walkers
            } else {
                &planet.dots
            };
            // A walker that crossed the Done hide line between mouse-down
            // and mouse-up is off the world — the click dies with it,
            // never a focus/wake on an invisible body.
            let found = beings
                .iter()
                .find(|b| {
                    b.entry_id == pending.entry_id
                        && !(pending.walker && walker_hidden(planet, b))
                })
                .map(|b| {
                    let pad = if b.asleep { -10.0 } else { -3.0 };
                    (
                        b.frame.inset(pad).contains(local),
                        b.label.clone(),
                        b.asleep,
                        b.droid.is_some(),
                        b.minimized,
                    )
                });
            let Some((still_inside, label, asleep, droid, minimized)) = found else {
                return;
            };
            if !still_inside {
                return;
            }
            let entry_id = pending.entry_id.clone();
            let decision = decide_being_click(
                pending.walker,
                clicks,
                asleep,
                minimized,
                droid,
                dragged,
            );
            let mut locate_id: Option<String> = None;
            let mut delayed_focus: Option<String> = None;
            let action = match decision {
                ClickDecision::None => None,
                ClickDecision::DroidInspect => {
                    let cap = app_handle()
                        .map(|app| crate::droid_inspect::capsule(&app, &entry_id))
                        .unwrap_or_default();
                    set_caption(
                        planet,
                        if cap.is_empty() {
                            format!("{label} · agent")
                        } else {
                            format!("{label} · {cap}")
                        },
                    );
                    locate_id = Some(entry_id.clone());
                    Some(BeingAction::Inspect(entry_id.clone()))
                }
                ClickDecision::DroidPlanet => {
                    // Droid double: no window to restore — front the planet
                    // (the pane/TTY raise lands with HERDR-ADAPTER).
                    Some(BeingAction::Planet(pending.project_id.clone()))
                }
                ClickDecision::LiveSingle { focus } => {
                    set_caption(
                        planet,
                        format!(
                            "{label} · {}",
                            if minimized { "stowed" } else { "open" }
                        ),
                    );
                    locate_id = Some(entry_id.clone());
                    if focus {
                        delayed_focus = Some(entry_id.clone());
                    }
                    None
                }
                ClickDecision::LiveToggle | ClickDecision::DotToggle => {
                    bump_pending_focus();
                    Some(BeingAction::ToggleMinimized {
                        entry_id,
                        label,
                    })
                }
                ClickDecision::SleeperName => {
                    set_caption(planet, format!("{label} · closed"));
                    locate_id = Some(entry_id.clone());
                    None
                }
                ClickDecision::SleeperWake => {
                    bump_pending_focus();
                    Some(BeingAction::Wake(entry_id))
                }
                ClickDecision::DotSingle => {
                    set_caption(planet, format!("{label} · open"));
                    delayed_focus = Some(entry_id.clone());
                    None
                }
            };
            if let Some(id) = locate_id {
                h.locate = Some((id, Instant::now()));
                let view = this as *const Object as *mut Object;
                let _: () = msg_send![view, setNeedsDisplay: true];
            }
            (action, delayed_focus)
        };
        if let Some(id) = delayed_focus {
            schedule_delayed_focus(id);
        }
        match action {
            Some(BeingAction::ToggleMinimized { entry_id, label }) => {
                if let Ok(now_minimized) = crate::windows::toggle_window_minimized(&entry_id) {
                    let mut h = lock();
                    if let Some(planet) = h.planets.values_mut().find(|p| {
                        p.walkers.iter().any(|b| b.entry_id == entry_id)
                            || p.dots.iter().any(|b| b.entry_id == entry_id)
                    }) {
                        for b in planet.walkers.iter_mut().chain(planet.dots.iter_mut()) {
                            if b.entry_id == entry_id {
                                b.minimized = now_minimized;
                            }
                        }
                        set_caption(
                            planet,
                            format!(
                                "{label} · {}",
                                if now_minimized { "stowed" } else { "open" }
                            ),
                        );
                    }
                }
            }
            Some(BeingAction::Planet(pid)) => {
                crate::habitat::bring_planet_front(&pid);
            }
            Some(BeingAction::Inspect(id)) => {
                if let Some(app) = app_handle() {
                    // 23 AGENT-CHAT: a droid single-click for an agent /
                    // remote / watch seat opens that seat's chat in the
                    // companion (the same summon event, now with a seat
                    // arg). Flag off, or any other walker, keeps today's
                    // peek capsule — the click is unchanged.
                    let chat_seat = crate::flags::on(&app, "agent_chat")
                        && (id.starts_with("agent:")
                            || id.starts_with("remote:")
                            || id.starts_with("watch:"));
                    if chat_seat {
                        let _ = crate::panes::show_companion(&app);
                        let _ = app.emit_to(
                            "companion",
                            "orbitty:companion-summon",
                            serde_json::json!({ "seat": id }),
                        );
                    } else {
                        crate::herdr::present(&app, &id);
                    }
                }
            }
            Some(BeingAction::Wake(id)) => {
                let msg = match app_handle() {
                    Some(app) => {
                        crate::coordinator::wake_sleeper_with(app, &id).unwrap_or_else(|e| e)
                    }
                    None => "Habitat isn't ready yet — try the rail row.".into(),
                };
                // Caption the wake outcome on the sleeper's own planet.
                let mut h = lock();
                if let Some(planet) = h
                    .planets
                    .values_mut()
                    .find(|p| p.walkers.iter().any(|b| b.entry_id == id))
                {
                    set_caption(planet, msg);
                }
            }
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::empty_surface_double;
    use super::surface_toggle_gesture;
    use super::Drag;
    use super::NSPoint;
    use super::super::{DecorKind, DecorRef};

    fn hit(
        over: bool,
        walker: bool,
        dot: bool,
        sleeper: bool,
        droid: bool,
        board: bool,
        boombox: bool,
        decor: bool,
        todo: bool,
    ) -> bool {
        empty_surface_double(over, walker, dot, sleeper, droid, board, boombox, decor, todo)
    }

    #[test]
    fn only_the_empty_disc_is_a_surface_double() {
        assert!(hit(true, false, false, false, false, false, false, false, false));
        assert!(!hit(false, false, false, false, false, false, false, false, false));
        assert!(!hit(true, true, false, false, false, false, false, false, false));
        assert!(!hit(true, false, true, false, false, false, false, false, false));
        assert!(!hit(true, false, false, true, false, false, false, false, false));
        assert!(!hit(true, false, false, false, true, false, false, false, false));
        assert!(!hit(true, false, false, false, false, true, false, false, false));
        assert!(!hit(true, false, false, false, false, false, true, false, false));
        assert!(!hit(true, false, false, false, false, false, false, true, false));
        assert!(!hit(true, false, false, false, false, false, false, false, true));
    }

    fn panel(moved: f64) -> Drag {
        Drag::Panel {
            project_id: "p".into(),
            grab_dx: 0.0,
            grab_dy: 0.0,
            start: NSPoint { x: 0.0, y: 0.0 },
            moved,
        }
    }

    #[test]
    fn surface_toggle_gesture_is_a_still_double_click() {
        assert!(!surface_toggle_gesture(0, None));
        assert!(!surface_toggle_gesture(1, None));
        assert!(surface_toggle_gesture(2, None));
        assert!(!surface_toggle_gesture(3, None));
        assert!(surface_toggle_gesture(2, Some(&panel(3.9))));
        assert!(!surface_toggle_gesture(2, Some(&panel(4.0))));
        let decor = Drag::Decor {
            project_id: "p".into(),
            decor: DecorRef {
                kind: DecorKind::Plant,
                index: 0,
            },
            start: NSPoint { x: 0.0, y: 0.0 },
            moved: 0.0,
        };
        assert!(!surface_toggle_gesture(2, Some(&decor)));
        let walker = Drag::Walker {
            project_id: "p".into(),
            entry_id: "e".into(),
            start: NSPoint { x: 0.0, y: 0.0 },
            moved: 0.0,
        };
        assert!(!surface_toggle_gesture(2, Some(&walker)));
    }

    #[test]
    fn click_matrix_covers_every_row() {
        use super::{decide_being_click, ClickDecision};
        let d = decide_being_click;
        assert_eq!(d(true, 1, false, false, false, true), ClickDecision::None);
        assert_eq!(d(true, 2, false, false, false, true), ClickDecision::None);
        assert_eq!(d(true, 1, false, false, true, false), ClickDecision::DroidInspect);
        assert_eq!(d(true, 2, false, false, true, false), ClickDecision::DroidPlanet);
        assert_eq!(
            d(true, 1, false, false, false, false),
            ClickDecision::LiveSingle { focus: true }
        );
        assert_eq!(
            d(true, 1, false, true, false, false),
            ClickDecision::LiveSingle { focus: false }
        );
        assert_eq!(d(true, 2, false, false, false, false), ClickDecision::LiveToggle);
        assert_eq!(d(true, 2, false, true, false, false), ClickDecision::LiveToggle);
        assert_eq!(d(true, 1, true, false, false, false), ClickDecision::SleeperName);
        assert_eq!(d(true, 2, true, false, false, false), ClickDecision::SleeperWake);
        assert_eq!(d(false, 1, false, false, false, false), ClickDecision::DotSingle);
        assert_eq!(d(false, 2, false, false, false, false), ClickDecision::DotToggle);
    }

    #[test]
    fn focus_delay_clamps_to_double_click_window() {
        use super::clamp_focus_delay_ms;
        assert_eq!(clamp_focus_delay_ms(0.1), 180);
        assert_eq!(clamp_focus_delay_ms(0.18), 180);
        assert_eq!(clamp_focus_delay_ms(0.25), 250);
        assert_eq!(clamp_focus_delay_ms(0.5), 300);
    }
}
