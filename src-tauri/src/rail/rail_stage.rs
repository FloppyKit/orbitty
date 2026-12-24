//! Pure rail visibility. AppKit apply lives in `drawers`; this module only
//! decides Raise vs Park.

pub const RAIL_AWAY_MS: u64 = 700;
/// `NSFloatingWindowLevel` / `kCGFloatingWindowLevel`.
pub const RAIL_LEVEL_FLOATING: i64 = 3;
pub const RAIL_LEVEL_NORMAL: i64 = 0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RailVis {
    Parked,
    Revealed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RailEvent {
    EdgeReveal,
    Hotkey,
    Expand,
    ParkRequest,
    RaisedOther,
    Tick,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RailAct {
    Raise,
    Park,
    Emit(&'static str),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RailFacts {
    pub app_active: bool,
    pub key: bool,
    pub occluded: bool,
    pub cursor_in_frame: bool,
    pub away_ms: u64,
    pub occluded_ms: u64,
    pub button_down: bool,
    pub auto_hide: bool,
    /// Fresh coach is still due. Tick, hotkey, and park requests must not hide it.
    pub coach_hold: bool,
}

impl RailFacts {
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn inactive_clear() -> Self {
        Self {
            app_active: false,
            key: false,
            occluded: false,
            cursor_in_frame: false,
            away_ms: 0,
            occluded_ms: 0,
            button_down: false,
            auto_hide: true,
            coach_hold: false,
        }
    }
}

fn hold_open(state: RailVis) -> (RailVis, Vec<RailAct>) {
    if state == RailVis::Parked {
        return (RailVis::Revealed, vec![RailAct::Raise, RailAct::Emit("coach")]);
    }
    (RailVis::Revealed, Vec::new())
}

/// One step of the reveal / raise machine. `Tick` parks only when auto-hide
/// is on, Orbitty is inactive, no button is down, and either the cursor has
/// been outside the frame or the rail has been occluded for `RAIL_AWAY_MS`.
pub fn rail_vis_step(state: RailVis, event: RailEvent, facts: &RailFacts) -> (RailVis, Vec<RailAct>) {
    if facts.coach_hold {
        // Landing / heal_rail / boot park send ParkRequest. Do not let the
        // coach hold turn that into a Raise, or an empty Planets sheet
        // lingers behind the desk. Expand still raises so an edge or prefs
        // change repositions while the coach line is up.
        return match event {
            RailEvent::ParkRequest | RailEvent::RaisedOther => (
                RailVis::Parked,
                vec![RailAct::Park, RailAct::Emit("request")],
            ),
            RailEvent::Expand | RailEvent::EdgeReveal => (
                RailVis::Revealed,
                vec![RailAct::Raise, RailAct::Emit("coach")],
            ),
            _ => hold_open(state),
        };
    }
    match event {
        RailEvent::EdgeReveal => (RailVis::Revealed, vec![RailAct::Raise, RailAct::Emit("edge")]),
        RailEvent::Expand => (RailVis::Revealed, vec![RailAct::Raise, RailAct::Emit("expand")]),
        RailEvent::Hotkey => match state {
            RailVis::Parked => (RailVis::Revealed, vec![RailAct::Raise, RailAct::Emit("hotkey")]),
            RailVis::Revealed if facts.occluded || !facts.app_active => {
                (RailVis::Revealed, vec![RailAct::Raise, RailAct::Emit("hotkey")])
            }
            RailVis::Revealed => (RailVis::Parked, vec![RailAct::Park, RailAct::Emit("hotkey")]),
        },
        RailEvent::RaisedOther => (RailVis::Parked, vec![RailAct::Park, RailAct::Emit("raised")]),
        RailEvent::ParkRequest => (RailVis::Parked, vec![RailAct::Park, RailAct::Emit("request")]),
        RailEvent::Tick => {
            if state != RailVis::Revealed {
                return (state, Vec::new());
            }
            if !facts.auto_hide || facts.button_down || facts.app_active {
                return (state, Vec::new());
            }
            let away = !facts.cursor_in_frame && facts.away_ms >= RAIL_AWAY_MS;
            let buried = facts.occluded && facts.occluded_ms >= RAIL_AWAY_MS;
            if away || buried {
                (RailVis::Parked, vec![RailAct::Park, RailAct::Emit("native")])
            } else {
                (state, Vec::new())
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChromePlan {
    pub alpha: f64,
    pub ignore_cursor: bool,
    pub level: i64,
    pub steps: &'static [&'static str],
}

/// Pinned rail (auto-hide off) sits at normal window level so STARS / Board
/// can come forward. Auto-hiding edge reveals stay floating.
pub fn reveal_level(auto_hide: bool) -> i64 {
    if auto_hide {
        RAIL_LEVEL_FLOATING
    } else {
        RAIL_LEVEL_NORMAL
    }
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn reveal_plan() -> ChromePlan {
    reveal_plan_for(true)
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn reveal_plan_for(auto_hide: bool) -> ChromePlan {
    let level = reveal_level(auto_hide);
    ChromePlan {
        alpha: 1.0,
        ignore_cursor: false,
        level,
        // Mouse-on lands LAST: a window that starts accepting while it is
        // still invisible or still parked eats a foreign mouse-up along
        // the edge. GO-ORBITTY-FOREIGN-DRAG-RELEASE.
        steps: if auto_hide {
            &[
                "alpha_1",
                "level_floating",
                "place",
                "order_front",
                "activate",
                "make_key",
                "ignore_off",
            ]
        } else {
            &[
                "alpha_1",
                "level_normal",
                "place",
                "order_front",
                "activate",
                "make_key",
                "ignore_off",
            ]
        },
    }
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn park_plan() -> ChromePlan {
    ChromePlan {
        alpha: 0.0,
        ignore_cursor: true,
        level: RAIL_LEVEL_NORMAL,
        // Mouse-off lands FIRST: stop accepting before the window goes
        // invisible, or a parked rail eats a mouse-up along its strip.
        steps: &["ignore_on", "alpha_0", "level_normal", "place"],
    }
}

pub fn plan_has_raise(acts: &[RailAct]) -> bool {
    acts.iter().any(|a| matches!(a, RailAct::Raise))
}

pub fn plan_has_park(acts: &[RailAct]) -> bool {
    acts.iter().any(|a| matches!(a, RailAct::Park))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn live() -> RailFacts {
        RailFacts {
            app_active: true,
            key: true,
            occluded: false,
            cursor_in_frame: true,
            away_ms: 0,
            occluded_ms: 0,
            button_down: false,
            auto_hide: true,
            coach_hold: false,
        }
    }

    #[test]
    fn coach_hold_refuses_park() {
        let mut f = RailFacts::inactive_clear();
        f.coach_hold = true;
        f.away_ms = 5_000;
        f.occluded = true;
        f.occluded_ms = 5_000;
        let (vis, acts) = rail_vis_step(RailVis::Revealed, RailEvent::Tick, &f);
        assert_eq!(vis, RailVis::Revealed);
        assert!(acts.is_empty());
        let (hot, hot_acts) = rail_vis_step(RailVis::Revealed, RailEvent::Hotkey, &f);
        assert_eq!(hot, RailVis::Revealed);
        assert!(hot_acts.is_empty());
        let (parked, raise) = rail_vis_step(RailVis::Parked, RailEvent::Tick, &f);
        assert_eq!(parked, RailVis::Revealed);
        assert!(plan_has_raise(&raise));
    }

    #[test]
    fn hotkey_parks_visible_active() {
        let (vis, acts) = rail_vis_step(RailVis::Revealed, RailEvent::Hotkey, &live());
        assert_eq!(vis, RailVis::Parked);
        assert!(plan_has_park(&acts));
        assert!(!plan_has_raise(&acts));
    }

    #[test]
    fn hotkey_raises_buried() {
        let mut f = live();
        f.occluded = true;
        let (vis, acts) = rail_vis_step(RailVis::Revealed, RailEvent::Hotkey, &f);
        assert_eq!(vis, RailVis::Revealed);
        assert!(plan_has_raise(&acts));
        assert!(!plan_has_park(&acts));
    }

    #[test]
    fn hotkey_raises_inactive() {
        let mut f = live();
        f.app_active = false;
        f.key = false;
        let (vis, acts) = rail_vis_step(RailVis::Revealed, RailEvent::Hotkey, &f);
        assert_eq!(vis, RailVis::Revealed);
        assert!(plan_has_raise(&acts));
        assert!(!plan_has_park(&acts));
    }

    #[test]
    fn edge_reveal_while_revealed_reraises() {
        let (vis, acts) = rail_vis_step(RailVis::Revealed, RailEvent::EdgeReveal, &live());
        assert_eq!(vis, RailVis::Revealed);
        assert!(plan_has_raise(&acts));
        assert!(!plan_has_park(&acts));
        let (from_park, acts2) = rail_vis_step(RailVis::Parked, RailEvent::EdgeReveal, &live());
        assert_eq!(from_park, RailVis::Revealed);
        assert!(plan_has_raise(&acts2));
    }

    #[test]
    fn raised_other_parks() {
        let (vis, acts) = rail_vis_step(RailVis::Revealed, RailEvent::RaisedOther, &live());
        assert_eq!(vis, RailVis::Parked);
        assert!(plan_has_park(&acts));
    }

    #[test]
    fn tick_parks_inactive_away() {
        let mut f = RailFacts::inactive_clear();
        f.away_ms = 700;
        let (vis, acts) = rail_vis_step(RailVis::Revealed, RailEvent::Tick, &f);
        assert_eq!(vis, RailVis::Parked);
        assert!(plan_has_park(&acts));
        f.away_ms = 699;
        let (stay, none) = rail_vis_step(RailVis::Revealed, RailEvent::Tick, &f);
        assert_eq!(stay, RailVis::Revealed);
        assert!(none.is_empty());
    }

    #[test]
    fn tick_parks_inactive_occluded() {
        let mut f = RailFacts::inactive_clear();
        f.cursor_in_frame = true;
        f.occluded = true;
        f.occluded_ms = 700;
        let (vis, acts) = rail_vis_step(RailVis::Revealed, RailEvent::Tick, &f);
        assert_eq!(vis, RailVis::Parked);
        assert!(plan_has_park(&acts));
        f.occluded_ms = 699;
        let (stay, none) = rail_vis_step(RailVis::Revealed, RailEvent::Tick, &f);
        assert_eq!(stay, RailVis::Revealed);
        assert!(none.is_empty());
    }

    #[test]
    fn tick_never_parks_active() {
        let mut f = live();
        f.cursor_in_frame = false;
        f.away_ms = 5_000;
        f.occluded = true;
        f.occluded_ms = 5_000;
        let (vis, acts) = rail_vis_step(RailVis::Revealed, RailEvent::Tick, &f);
        assert_eq!(vis, RailVis::Revealed);
        assert!(acts.is_empty());
    }

    #[test]
    fn tick_never_parks_button_down() {
        let mut f = RailFacts::inactive_clear();
        f.button_down = true;
        f.away_ms = 5_000;
        f.occluded = true;
        f.occluded_ms = 5_000;
        let (vis, acts) = rail_vis_step(RailVis::Revealed, RailEvent::Tick, &f);
        assert_eq!(vis, RailVis::Revealed);
        assert!(acts.is_empty());
    }

    #[test]
    fn autohide_off_disables_tick_park() {
        let mut f = RailFacts::inactive_clear();
        f.auto_hide = false;
        f.away_ms = 5_000;
        f.occluded = true;
        f.occluded_ms = 5_000;
        let (vis, acts) = rail_vis_step(RailVis::Revealed, RailEvent::Tick, &f);
        assert_eq!(vis, RailVis::Revealed);
        assert!(acts.is_empty());
        let (hot, hot_acts) = rail_vis_step(RailVis::Revealed, RailEvent::Hotkey, &f);
        assert_eq!(hot, RailVis::Revealed);
        assert!(plan_has_raise(&hot_acts));
    }

    #[test]
    fn park_state_stops_accepting_before_it_goes_invisible() {
        let p = park_plan();
        assert_eq!(p.alpha, 0.0);
        assert!(p.ignore_cursor);
        assert_eq!(p.level, RAIL_LEVEL_NORMAL);
        assert_eq!(p.steps[0], "ignore_on");
        let ignore = p.steps.iter().position(|s| *s == "ignore_on").unwrap();
        let alpha = p.steps.iter().position(|s| *s == "alpha_0").unwrap();
        assert!(ignore < alpha, "mouse-off before alpha 0: an invisible accepting rail eats an up");
    }

    #[test]
    fn reveal_plan_sets_level_floating_alpha1_before_order_front() {
        let p = reveal_plan();
        assert_eq!(p.alpha, 1.0);
        assert!(!p.ignore_cursor);
        assert_eq!(p.level, RAIL_LEVEL_FLOATING);
        let alpha = p.steps.iter().position(|s| *s == "alpha_1").unwrap();
        let level = p.steps.iter().position(|s| *s == "level_floating").unwrap();
        let order = p.steps.iter().position(|s| *s == "order_front").unwrap();
        assert!(alpha < order, "alpha before orderFront");
        assert!(level < order, "floating level before orderFront");
        // Mouse-on must come after the window is on screen — never an
        // accepting window that is still parked or invisible.
        let ignore_off = p.steps.iter().position(|s| *s == "ignore_off").unwrap();
        assert!(ignore_off > order, "mouse-on after orderFront");
    }

    #[test]
    fn pinned_rail_uses_normal_level_autohide_stays_floating() {
        assert_eq!(reveal_level(true), RAIL_LEVEL_FLOATING);
        assert_eq!(reveal_level(false), RAIL_LEVEL_NORMAL);
        let pinned = reveal_plan_for(false);
        assert_eq!(pinned.level, RAIL_LEVEL_NORMAL);
        assert!(pinned.steps.contains(&"level_normal"));
        let floating = reveal_plan_for(true);
        assert_eq!(floating.level, RAIL_LEVEL_FLOATING);
        assert!(floating.steps.contains(&"level_floating"));
    }

    #[test]
    fn coach_hold_expand_still_raises_to_reposition() {
        let mut f = live();
        f.coach_hold = true;
        let (vis, acts) = rail_vis_step(RailVis::Revealed, RailEvent::Expand, &f);
        assert_eq!(vis, RailVis::Revealed);
        assert!(plan_has_raise(&acts), "prefs/edge change must apply while coach_hold");
        let (park, park_acts) = rail_vis_step(RailVis::Revealed, RailEvent::ParkRequest, &f);
        assert_eq!(park, RailVis::Parked);
        assert!(plan_has_park(&park_acts), "landing/boot park must clear the Planets sheet");
    }

    #[test]
    fn stage_apply_orders_the_same_way() {
        // The AppKit apply in drawers/stage.rs must follow the plans: accept
        // only once the rail is on screen; stop accepting before alpha 0.
        let src = include_str!("../windows/drawers/stage.rs");
        let order = src.find("stage_order_front(&w);").expect("order front call");
        let mouse_on = src
            .find("set_ignore_cursor_events(false)")
            .expect("mouse on");
        let alpha0 = src
            .find("stage_alpha_level(&w, 0.0")
            .expect("alpha 0 call");
        let mouse_off = src
            .find("set_ignore_cursor_events(true)")
            .expect("mouse off");
        assert!(
            mouse_on > order,
            "the rail must be visible and placed before it accepts a press"
        );
        assert!(
            mouse_off < alpha0,
            "the rail must stop accepting before it goes invisible"
        );
        assert!(
            src.contains("reveal_level(crate::rail_edge::cached_auto_hide())"),
            "revealed level must follow auto-hide so a pinned rail can sit under STARS"
        );
    }
}
