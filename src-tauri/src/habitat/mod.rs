//! Habitat — one borderless planet panel per project that has a home claim.
//! The frontend owns claims/projects/collapse state and pushes a snapshot;
//! the platform side owns panels, sprites, drag, and planet positions.
//! Tags never reach this module: only home-claimed windows become sprites.

use serde::Deserialize;
use std::time::Duration;

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct HabitatEntry {
    pub id: String,
    pub app_name: String,
    pub title: String,
    pub bundle_id: Option<String>,
    pub minimized: bool,
    pub icon_base64: Option<String>,
    /// Zombie age class from the rail's lastTouchedAt: fresh | fade | park.
    /// `gone` entries are omitted by the rail and never reach the habitat.
    #[serde(default = "default_age")]
    pub age: String,
    /// Sprite picker (claim menu): packs/<id> folder; empty = the generated
    /// being. Unknown ids (pack removed) also fall back
    /// to the generated being.
    #[serde(default)]
    pub sprite_pack_id: String,
    /// Generated-person roll seed (0 = pre-GO snapshot;
    /// still derives a stable look from seed 0).
    #[serde(default)]
    pub char_seed: u64,
    /// Explicit layer picks from the Being editor; None = derive from seed.
    #[serde(default)]
    pub char_look: Option<crate::chars::CharLook>,
    /// Per-walker size (0.4–2.5); 0 = inherit the gear's global spriteScale.
    #[serde(default)]
    pub sprite_scale: f64,
    /// The claim's window is closed — the walker
    /// sleeps (idle frame 0, dim, no bounce) until Done/Unclaim, and a
    /// double-click wakes it (file → session → recipe → app), never a bare
    /// restore_window on a dead id.
    #[serde(default)]
    pub asleep: bool,
    // walker_home (the occupancy teleport) is gone —
    // occupancy is the entry's planet, i.e. the claim's projectId. One
    // windowId, one projectId.
    /// The window-linked card's column
    /// ("todo" | "doing" | "done"; "" = no linked card). The rail resolves
    /// which card wins; the native side holds the status → station/pose
    /// table. Needed cards never land here (their status is a dummy).
    #[serde(default)]
    pub card_status: String,
    /// The linked card's kind ("window" | "todo"; "" = no card).
    /// Informational — the pose table keys off card_status + needed_state.
    #[serde(default)]
    pub card_kind: String,
    /// "open" | "later" when an open/later Needed card
    /// names this window or its project (Needed sits the walker, and wins
    /// over Doing); "" = nothing needed from the user here.
    /// DOING-WALKER leftover (doing orbit): for an AGENT walker this is
    /// the run's OWN blocked signal only — a working droid never reports
    /// a planet Needed, so Needed never wins over Doing for that walker.
    #[serde(default)]
    pub needed_state: String,
    /// Non-empty = this entry is an AGENT walker
    /// (a doing-run's droid, not a claimed window). The value is the bake
    /// seed string `"<planetId>:<cardId>"` — the native side hashes it and
    /// bakes the android atlas once per run. Bitty-crew sheets stay for
    /// window walkers.
    #[serde(default)]
    pub agent_seed: String,
    /// Door word for an AGENT walker ("working" | "waiting_on_you" | "idle" | "failed" | "done");
    /// "" = flag off or no seat. Snapshot in only; never saved.
    #[serde(default)]
    pub outcome: String,
}

fn default_age() -> String {
    "fresh".to_string()
}

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct HabitatPlanet {
    pub project_id: String,
    pub name: String,
    pub collapsed: bool,
    pub entries: Vec<HabitatEntry>,
    /// The project board's ticks for the back-board
    /// blit — id + column only, no titles. The rail fills from kanbanCards
    /// on this projectId (kind !== "needed"), capped ~12: oldest open
    /// first, then recent done.
    #[serde(default)]
    pub board_cards: Vec<BoardCardTick>,
    /// Unbound-todo trees on this disc. Ids + disc coords only.
    #[serde(default)]
    pub todo_trees: Vec<TodoTreeTick>,
}

/// One board tick — a card's id (hashed for the
/// tick color) and its column ("todo" | "doing" | "done").
#[derive(Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BoardCardTick {
    pub id: String,
    pub status: String,
    /// Window this tick is linked to, if any. Native holds the blit on
    /// "doing" until that walker touches the board (WalkOff + via_board).
    #[serde(default)]
    pub window_id: Option<String>,
}

/// One unbound-todo tree for the native painter.
#[derive(Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TodoTreeTick {
    pub card_id: String,
    pub x: f64,
    pub y: f64,
    pub planted_at: f64,
    #[serde(default)]
    pub due_at: Option<f64>,
    #[serde(default)]
    pub status: String,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct HabitatSnapshot {
    pub planets: Vec<HabitatPlanet>,
    /// Gear walker-size slider (0.4–2.5, default 1.0).
    #[serde(default = "default_sprite_scale")]
    pub sprite_scale: f64,
    /// The Settings toggle rides the snapshot —
    /// one path, so the native side never reads state.json for this.
    #[serde(default)]
    pub marble_drift: bool,
    /// All named planets (including empty ones) so the walker Assign-to
    /// submenu can list destinations that currently have no walkers.
    #[serde(default)]
    pub all_planets: Vec<HabitatPlanetName>,
    /// Settings: days to a full tree when the todo has no due. Default 14.
    #[serde(default = "default_tree_grow_days")]
    pub tree_grow_days: f64,
}

fn default_tree_grow_days() -> f64 {
    14.0
}

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct HabitatPlanetName {
    pub project_id: String,
    pub name: String,
}

fn default_sprite_scale() -> f64 {
    1.0
}

#[cfg(target_os = "macos")]
#[path = "habitat_mac/mod.rs"]
mod habitat_mac;

#[cfg(not(target_os = "macos"))]
#[path = "habitat_stub.rs"]
mod habitat_mac;

pub use habitat_mac::{
    arm_drop_watch, boombox_playing, bring_all_front, bring_planet_front, caption_planet,
    char_preview, disc_under_cursor, locate_planet, locate_walker, persist_now, reload_pack_frames,
    restore_all, set_planets_hidden, start, sync,
};

/// Shown on the planet when Tray / MCP tries to open Companion before Comms.
/// Short enough for the default expanded panel (204px) at 11pt + 8px pad.
pub const PRE_COMMS_CAPTION: &str = "Click Build Comms first";
/// JSON `reason` on `companion.open` while that gate holds.
pub const PRE_COMMS_REASON: &str = "waiting_on_comms";
/// Default planet caption lifetime (placed / hover names).
pub const CAPTION_TTL: Duration = Duration::from_secs(2);
/// Pre-Comms gate caption stays up past the 1.4s locate glow.
pub const PRE_COMMS_CAPTION_TTL: Duration = Duration::from_secs(8);

/// Draw, dirty, and expire sites must share this so a longer pre-Comms
/// caption is not filtered out at 2s.
pub fn caption_ttl(text: &str) -> Duration {
    if text == PRE_COMMS_CAPTION {
        PRE_COMMS_CAPTION_TTL
    } else {
        CAPTION_TTL
    }
}

/// Human-readable caption + reason when Show Companion is gated on Build Comms.
pub fn pre_comms_companion_note(
    unlocked: bool,
    has_projects: bool,
) -> Option<(&'static str, &'static str)> {
    if !unlocked && has_projects {
        Some((PRE_COMMS_CAPTION, PRE_COMMS_REASON))
    } else {
        None
    }
}

#[cfg(test)]
mod pre_comms_tests {
    use super::*;

    #[test]
    fn pre_comms_gate_message_and_helper() {
        let (note, reason) = pre_comms_companion_note(false, true).expect("gated");
        assert_eq!(note, PRE_COMMS_CAPTION);
        assert_eq!(reason, PRE_COMMS_REASON);
        assert!(note.contains("Build Comms"));
        assert_eq!(caption_ttl(PRE_COMMS_CAPTION), PRE_COMMS_CAPTION_TTL);
        assert_eq!(caption_ttl("placed"), CAPTION_TTL);
        assert!(
            PRE_COMMS_CAPTION.len() <= 24,
            "pre-Comms caption must fit the 204px expanded planet panel"
        );
        assert!(pre_comms_companion_note(true, true).is_none());
        assert!(pre_comms_companion_note(false, false).is_none());
        assert!(pre_comms_companion_note(true, false).is_none());
    }
}

pub(crate) mod droid_inspect;
pub(crate) mod herdr;
pub(crate) mod packs;
