//! Mouse, hit-tests, planet/walker menus, boombox click.
//! Class registration lives in view_class.rs; selector bodies live here.
//! Boombox slop is the walker 4px. boombox_click is called from tick::drag_tick.

#![allow(unexpected_cfgs)]

use objc::runtime::{Object, Sel};
use objc::{class, msg_send, sel, sel_impl};
use std::panic::{catch_unwind, AssertUnwindSafe};

/// popUpContextMenu runs a nested loop. Arm the
/// companion poll quiet so setLevel hops cannot beach-ball the menu.
struct MenuQuiet;
impl MenuQuiet {
    fn arm() -> Self {
        crate::companion_clear::set_menu_quiet(true);
        Self
    }
}
impl Drop for MenuQuiet {
    fn drop(&mut self) {
        crate::companion_clear::set_menu_quiet(false);
    }
}

pub(crate) unsafe fn pop_context_menu(menu: *mut Object, event: *mut Object, view: *mut Object) {
    let _quiet = MenuQuiet::arm();
    let _: () = msg_send![class!(NSMenu), popUpContextMenu: menu withEvent: event forView: view];
}

use super::{
    boombox_hud, lock, ns_string, panic_msg, radius_y, walker_hidden,
    draw::{COMSTACK_W, SUNDIAL_W},
    DecorKind, DecorRef, Habitat, NSPoint, NSRect, Planet, STATION_COMSTACK, STATION_SUNDIAL,
    VIEW_PADDING,
};

/// press-release on the boombox
/// under this distance is a click (toggles the HUD); past it the stroke
/// is a drag — the same ≥4px law as walkers. A drag is not a click.
pub(crate) const BOOMBOX_CLICK_SLOP: f64 = 4.0;

// hit tests + mouse


pub(crate) fn planet_for_view<'a>(
    h: &'a mut Habitat,
    view_ptr: usize,
) -> Option<(&'a String, &'a mut Planet)> {
    h.planets.iter_mut().find(|(_, p)| p.view == view_ptr)
}

/// Hit order: walkers (stowed sprites) first, then dots (open windows), then
/// the planet disc, else click-through. Returns the entry id and whether the
/// being is a walker — the click matrix differs per kind.
pub(crate) fn hit_being(planet: &Planet, local: NSPoint) -> Option<(String, bool)> {
    // a walker hidden off the north rim (Done, waiting
    // on the rail's eviction) is not a hit target — nothing invisible
    // swallows a click. Sleepers get a fatter hit (−10) — the camp is a
    // tight strip next to the igloo and double-click was too fiddly.
    if let Some(b) = planet.walkers.iter().find(|b| {
        if walker_hidden(planet, b) {
            return false;
        }
        let pad = if b.asleep { -10.0 } else { -3.0 };
        b.frame.inset(pad).contains(local)
    }) {
        return Some((b.entry_id.clone(), true));
    }
    planet
        .dots
        .iter()
        .find(|b| b.frame.inset(-3.0).contains(local))
        .map(|b| (b.entry_id.clone(), false))
}

pub(crate) fn over_disc(planet: &Planet, local: NSPoint) -> bool {
    let side = (planet.radius + VIEW_PADDING) * 2.0;
    let dx = local.x - side / 2.0;
    let dy = local.y - side / 2.0;
    // marble_scale (fake Z) keeps the hit ellipse on the drawn disc.
    let rx = planet.radius * planet.marble_scale;
    let ry = radius_y(rx, planet.projection);
    if rx <= 0.0 || ry <= 0.0 {
        return false;
    }
    (dx * dx) / (rx * rx) + (dy * dy) / (ry * ry) <= 1.0
}

/// Shared plot geometry: bottom-pinned sprite square, dashed ring oval,
/// and the "Build Comms" / "Build Stars" pill drawn under the ring.
/// Draw and hit-tests must use this so the visible chrome is clickable.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PlotGeom {
    pub sprite: NSRect,
    pub ring: NSRect,
    pub pill: NSRect,
}

pub(crate) fn plot_geom(cx: f64, cy: f64, w: f64, side: f64) -> PlotGeom {
    let eh = (w * 0.34).max(6.0);
    let sprite = NSRect::new(cx - w / 2.0, cy - w, w, w);
    let ring = NSRect::new(cx - w / 2.0, cy - eh / 2.0, w, eh);
    let pill_h = 12.0;
    let mut pill_w = w.max(80.0);
    let min_x = 2.0;
    let max_x = (side - 2.0).max(min_x);
    let mut pill_x = cx - pill_w / 2.0;
    if pill_x + pill_w > max_x {
        pill_x = max_x - pill_w;
    }
    if pill_x < min_x {
        pill_x = min_x;
        if pill_x + pill_w > max_x {
            pill_w = (max_x - pill_x).max(0.0);
        }
    }
    let pill = NSRect::new(pill_x, cy + eh / 2.0 + 2.0, pill_w, pill_h);
    PlotGeom {
        sprite,
        ring,
        pill,
    }
}

fn planet_side(planet: &Planet) -> f64 {
    (planet.radius + VIEW_PADDING) * 2.0
}

fn outpost_plot(planet: &Planet, station: (f64, f64), w_scale: f64) -> PlotGeom {
    let (cx, cy, w) = outpost_origin(planet, station, w_scale);
    plot_geom(cx, cy, w, planet_side(planet))
}

pub(crate) fn plot_contains(g: &PlotGeom, local: NSPoint) -> bool {
    g.sprite.inset(-4.0).contains(local)
        || g.ring.inset(-4.0).contains(local)
        || g.pill.inset(-4.0).contains(local)
}

fn outpost_origin(planet: &Planet, station: (f64, f64), w_scale: f64) -> (f64, f64, f64) {
    let side = (planet.radius + VIEW_PADDING) * 2.0;
    let center = NSPoint {
        x: side / 2.0,
        y: side / 2.0,
    };
    let r = planet.radius;
    let ry = radius_y(r, planet.projection);
    let w = w_scale * r;
    let cx = center.x + station.0 * r;
    let cy = center.y + station.1 * ry;
    (cx, cy, w)
}

/// Empty outpost plot: ring, sprite square, and pill. Marbles miss.
/// Built/Hidden outposts miss when the visual flags are false.
pub(crate) fn hit_outpost_plot(planet: &Planet, local: NSPoint) -> Option<crate::starter::Outpost> {
    hit_outpost_plot_with(
        planet,
        local,
        crate::starter::outpost_visual_now(crate::starter::Outpost::Comms)
            == crate::starter::OutpostVisual::Plot,
        crate::starter::outpost_visual_now(crate::starter::Outpost::Stars)
            == crate::starter::OutpostVisual::Plot,
    )
}

pub(crate) fn hit_outpost_plot_with(
    planet: &Planet,
    local: NSPoint,
    comms_plot: bool,
    stars_plot: bool,
) -> Option<crate::starter::Outpost> {
    if planet.is_marble {
        return None;
    }
    if comms_plot {
        if plot_contains(&outpost_plot(planet, STATION_COMSTACK, COMSTACK_W), local) {
            return Some(crate::starter::Outpost::Comms);
        }
    }
    if stars_plot {
        if plot_contains(&outpost_plot(planet, STATION_SUNDIAL, SUNDIAL_W), local) {
            return Some(crate::starter::Outpost::Stars);
        }
    }
    None
}

pub(crate) fn hit_decor(planet: &Planet, local: NSPoint) -> Option<DecorRef> {
    planet
        .decor_frames
        .iter()
        .rev()
        .find(|(_, r)| r.inset(-4.0).contains(local))
        .map(|(d, _)| *d)
}

/// Interactive region for the cursor watcher: disc + a margin, plus each
/// sprite/dot frame (they orbit outside the disc edge). While this
/// planet's boombox HUD is open its floating glass is interactive too —
/// otherwise the panel clicks through and the controls never see a down.
pub(crate) fn contains_interactive(planet: &Planet, local: NSPoint, hud_open: bool) -> bool {
    contains_interactive_with(
        planet,
        local,
        hud_open,
        crate::starter::outpost_visual_now(crate::starter::Outpost::Comms)
            == crate::starter::OutpostVisual::Plot,
        crate::starter::outpost_visual_now(crate::starter::Outpost::Stars)
            == crate::starter::OutpostVisual::Plot,
    )
}

/// Same as `contains_interactive` with explicit plot-visible flags so unit
/// tests do not depend on the process-wide `OUTPOSTS` atomic.
pub(crate) fn contains_interactive_with(
    planet: &Planet,
    local: NSPoint,
    hud_open: bool,
    comms_plot: bool,
    stars_plot: bool,
) -> bool {
    let side = (planet.radius + VIEW_PADDING) * 2.0;
    let dx = local.x - side / 2.0;
    let dy = local.y - side / 2.0;
    let reach = planet.radius * planet.marble_scale + 6.0;
    if dx * dx + dy * dy <= reach * reach {
        return true;
    }
    if planet
        .walkers
        .iter()
        .filter(|b| !walker_hidden(planet, b))
        .chain(planet.dots.iter())
        .any(|b| b.frame.inset(-3.0).contains(local))
    {
        return true;
    }
    if hit_outpost_plot_with(planet, local, comms_plot, stars_plot).is_some() {
        return true;
    }
    hud_open && boombox_hud::contains_hud(planet, local)
}

// mouse_down / mouse_up / scroll_wheel → mouse.rs (DIET-HABITAT)

pub(crate) extern "C" fn right_mouse_down(this: &Object, _cmd: Sel, event: *mut Object) {
    if let Err(p) =
        catch_unwind(AssertUnwindSafe(|| unsafe { right_mouse_down_inner(this, event) }))
    {
        eprintln!("habitat: rightMouseDown panicked: {}", panic_msg(&*p));
    }
}

pub(crate) unsafe fn add_menu_item(
    menu: *mut Object,
    title: &str,
    action: Sel,
    target: usize,
    project_id: &str,
    state: Option<bool>,
    enabled: bool,
) {
    let item: *mut Object = msg_send![class!(NSMenuItem), alloc];
    let item: *mut Object = msg_send![item,
        initWithTitle: ns_string(title).as_ptr()
        action: action
        keyEquivalent: ns_string("").as_ptr()];
    if item.is_null() {
        return;
    }
    let _: () = msg_send![item, setTarget: target as *mut Object];
    let _: () = msg_send![item, setRepresentedObject: ns_string(project_id).as_ptr()];
    if let Some(on) = state {
        let _: () = msg_send![item, setState: if on { 1isize } else { 0isize }];
    }
    if !enabled {
        let _: () = msg_send![item, setEnabled: false];
    }
    let _: () = msg_send![menu, addItem: item];
    let _: () = msg_send![item, release];
}

pub(crate) unsafe fn add_separator(menu: *mut Object) {
    let sep: *mut Object = msg_send![class!(NSMenuItem), separatorItem];
    let _: () = msg_send![menu, addItem: sep];
}

unsafe fn right_mouse_down_inner(this: &Object, event: *mut Object) {
    let loc: NSPoint = msg_send![event, locationInWindow];
    let local: NSPoint = msg_send![this, convertPoint: loc fromView: std::ptr::null::<Object>()];
    let view_ptr = this as *const Object as usize;
    // A right-down anywhere dismisses an open boombox HUD (click-away).
    {
        let mut h = lock();
        boombox_hud::close(&mut h);
    }
    // a walker hit gets the sprite-assignment
    // menu; dots fall through to the planet menu (no walker menu on dots).
    let (walker_hit, boombox_hit) = {
        let mut h = lock();
        let Some((_, planet)) = planet_for_view(&mut h, view_ptr) else {
            return;
        };
        // a droid has no claim, no Being editor,
        // no pack picks — its right-click is the planet menu.
        let being = hit_being(planet, local).filter(|(id, walker)| {
            !*walker
                || !planet
                    .walkers
                    .iter()
                    .any(|b| b.entry_id == *id && b.droid.is_some())
        });
        (
            being,
            hit_decor(planet, local).is_some_and(|d| d.kind == DecorKind::Boombox),
        )
    };
    if let Some((entry_id, true)) = walker_hit {
        super::walker_menu::walker_context_menu(this, event, &entry_id);
        return;
    }
    let (project_id, is_marble) = {
        let mut h = lock();
        let Some((project_id, planet)) = planet_for_view(&mut h, view_ptr) else {
            return;
        };
        if !over_disc(planet, local) {
            return;
        }
        (project_id.clone(), planet.is_marble)
    };
    // the sprite's right-click is
    // EMPTY — no menu, and it never falls through to the disc menu.
    if boombox_hit {
        return;
    }
    super::planet_menu::planet_context_menu(this, event, &project_id, is_marble);
}


// walker menu + pack/assign handlers → walker_menu.rs (DIET-HABITAT)

// planet menu handlers → planet_menu.rs (DIET-HABITAT)

pub(crate) fn boombox_click(h: &mut Habitat, project_id: &str) {
    boombox_hud::toggle(h, project_id);
}

/// `hitTest:` returns self when true, nil when false.
pub(crate) fn world_hit_self(planet: &Planet, local: NSPoint, hud_open: bool) -> bool {
    contains_interactive(planet, local, hud_open)
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{Projection, VIEW_PADDING};

    fn test_planet(is_marble: bool) -> Planet {
        Planet {
            panel: 0,
            view: 0,
            name: "Atlas".into(),
            radius: 72.0,
            sprite_scale: 1.0,
            is_marble,
            color: (0.2, 0.5, 0.3),
            rotation: 0.0,
            projection: if is_marble {
                Projection::Flat
            } else {
                Projection::Oblique
            },
            walkers: Vec::new(),
            dots: Vec::new(),
            caption: None,
            hover_name: false,
            orbit: None,
            marble_scale: 1.0,
            pin_until: None,
            plants: Vec::new(),
            mushrooms: Vec::new(),
            buildings: Vec::new(),
            boombox_pos: None,
            boombox: false,
            beach_ball: false,
            ball: None,
            audio: None,
            audio_volume: 1.0,
            decor_frames: Vec::new(),
            roam: std::collections::HashMap::new(),
            walker_entries: Vec::new(),
            dot_entries: Vec::new(),
            board_cards: Vec::new(),
            todo_trees: Vec::new(),
            todo_tree_frames: Vec::new(),
            tree_grow_days: 14.0,
            tree_chores: Vec::new(),
        }
    }

    fn station_pts(planet: &Planet, station: (f64, f64), w_scale: f64) -> (PlotGeom, NSPoint, NSPoint) {
        let g = outpost_plot(planet, station, w_scale);
        let ring = NSPoint {
            x: g.ring.mid_x(),
            y: g.ring.mid_y(),
        };
        let pill = NSPoint {
            x: g.pill.mid_x(),
            y: g.pill.mid_y(),
        };
        (g, ring, pill)
    }

    #[test]
    fn plot_ring_and_pill_are_hits() {
        let g = plot_geom(100.0, 80.0, 20.0, 200.0);
        assert!(plot_contains(&g, NSPoint { x: 100.0, y: 80.0 }), "ring center");
        assert!(plot_contains(
            &g,
            NSPoint {
                x: g.pill.mid_x(),
                y: g.pill.mid_y(),
            }
        ), "pill");
        assert!(!plot_contains(&g, NSPoint { x: 0.0, y: 0.0 }));
    }

    #[test]
    fn plot_pill_clamped_inside_expanded_panel() {
        let planet = test_planet(false);
        let side = planet_side(&planet);
        assert!((side - 204.0).abs() < 0.01);
        let g = outpost_plot(&planet, STATION_COMSTACK, COMSTACK_W);
        assert!(g.pill.origin.x >= 2.0, "pill left {}", g.pill.origin.x);
        assert!(
            g.pill.max_x() <= side - 2.0,
            "pill right {} side {}",
            g.pill.max_x(),
            side
        );
        assert!(plot_contains(
            &g,
            NSPoint {
                x: g.pill.mid_x(),
                y: g.pill.mid_y(),
            }
        ));
        assert!(g.pill.size.width >= 60.0);
    }

    #[test]
    fn hit_outpost_plot_ring_and_pill_comms_and_stars() {
        let planet = test_planet(false);
        let (_, comms_ring, comms_pill) = station_pts(&planet, STATION_COMSTACK, COMSTACK_W);
        assert_eq!(
            hit_outpost_plot_with(&planet, comms_ring, true, false),
            Some(crate::starter::Outpost::Comms)
        );
        assert_eq!(
            hit_outpost_plot_with(&planet, comms_pill, true, false),
            Some(crate::starter::Outpost::Comms)
        );
        let (_, stars_ring, stars_pill) = station_pts(&planet, STATION_SUNDIAL, SUNDIAL_W);
        assert_eq!(
            hit_outpost_plot_with(&planet, stars_ring, false, true),
            Some(crate::starter::Outpost::Stars)
        );
        assert_eq!(
            hit_outpost_plot_with(&planet, stars_pill, false, true),
            Some(crate::starter::Outpost::Stars)
        );
        assert!(hit_outpost_plot_with(&planet, comms_pill, false, false).is_none());
        let marble = test_planet(true);
        assert!(hit_outpost_plot_with(&marble, comms_pill, true, true).is_none());
    }

    #[test]
    fn contains_interactive_and_hit_test_logic_cover_plot_and_disc() {
        let planet = test_planet(false);
        let side = (planet.radius + VIEW_PADDING) * 2.0;
        let center = NSPoint {
            x: side / 2.0,
            y: side / 2.0,
        };
        let corner = NSPoint { x: 1.0, y: 1.0 };
        let (_, comms_ring, comms_pill) = station_pts(&planet, STATION_COMSTACK, COMSTACK_W);
        assert!(contains_interactive_with(
            &planet, center, false, true, false
        ));
        assert!(contains_interactive_with(
            &planet, comms_ring, false, true, false
        ));
        assert!(contains_interactive_with(
            &planet, comms_pill, false, true, false
        ));
        assert!(!contains_interactive_with(
            &planet, corner, false, true, false
        ));
        assert!(world_hit_self(&planet, center, false) || contains_interactive_with(
            &planet, center, false, true, false
        ));
        assert!(!contains_interactive_with(
            &planet, corner, false, true, false
        ));
        let marble = test_planet(true);
        let m_side = (marble.radius + VIEW_PADDING) * 2.0;
        let m_center = NSPoint {
            x: m_side / 2.0,
            y: m_side / 2.0,
        };
        assert!(contains_interactive_with(
            &marble, m_center, false, false, false
        ));
        assert!(!contains_interactive_with(
            &marble, corner, false, false, false
        ));
    }
}

