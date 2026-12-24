//! Zero-token hinge detector, surprise/delta gate, and two-threshold hysteresis.
//! clinical_claim: false. Engineering analogy only. No model calls.

use std::collections::BTreeMap;

pub const ENTER_THRESHOLD: f32 = 0.65;
pub const EXIT_THRESHOLD: f32 = 0.35;
pub const MAX_CUES_PER_DAY: u32 = 2;
pub const CUE_GAP_SECS: f64 = 90.0 * 60.0;
pub const DAY_SECS: f64 = 86_400.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Regime {
    Escalate,
    HoldQuiet,
    Explore,
}

impl Regime {
    pub fn as_str(self) -> &'static str {
        match self {
            Regime::Escalate => "Escalate",
            Regime::HoldQuiet => "HoldQuiet",
            Regime::Explore => "Explore",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct FocusContext {
    pub in_sustained_focus: bool,
    pub focus_minutes: u32,
    pub idle_return_minutes: u32,
    pub switched_context: bool,
}

#[derive(Clone, Debug)]
pub struct RunwaySignal {
    pub key: String,
    pub category: String,
    pub headline: String,
    pub urgency: f32,
    pub changed: bool,
}

#[derive(Clone, Debug)]
pub struct SalienceState {
    pub lit: bool,
    #[allow(dead_code)]
    pub last_regime: Regime,
}

impl Default for SalienceState {
    fn default() -> Self {
        Self {
            lit: false,
            last_regime: Regime::HoldQuiet,
        }
    }
}

#[derive(Clone, Debug)]
pub struct SalienceDecision {
    pub regime: Regime,
    pub lantern_lit: bool,
    pub top_signal: Option<RunwaySignal>,
    pub score: f32,
    #[allow(dead_code)]
    pub reason: &'static str,
}

#[derive(Clone, Debug, Default)]
pub struct CueBudget {
    #[allow(dead_code)]
    pub day: String,
    pub count: u32,
    pub last_cue_ts: f64,
}

#[derive(Clone, Debug, Default)]
pub struct CompactPromise {
    pub id: String,
    pub done: bool,
    pub done_at: Option<f64>,
}

#[derive(Clone, Debug, Default)]
pub struct CompactRefractory {
    pub declines: u32,
    pub cooldown_until_ts: f64,
}

pub fn is_hinge(ctx: &FocusContext, pull: bool, day_boundary: bool) -> bool {
    pull
        || day_boundary
        || ctx.idle_return_minutes >= 5
        || (ctx.switched_context && ctx.focus_minutes >= 20)
}

pub fn backoff_days(declines: u32) -> u32 {
    match declines {
        0 | 1 => 3,
        2 => 7,
        3 => 14,
        _ => 30,
    }
}

pub fn backoff_secs(declines: u32) -> f64 {
    backoff_days(declines) as f64 * DAY_SECS
}

fn in_cooldown(entry: Option<&CompactRefractory>, now_ts: f64) -> bool {
    entry
        .map(|e| e.cooldown_until_ts > now_ts)
        .unwrap_or(false)
}

fn score_signal(sig: &RunwaySignal, now_ts: f64, last_surfaced: &BTreeMap<String, f64>) -> f32 {
    if !sig.changed {
        if let Some(&ts) = last_surfaced.get(&sig.key) {
            if now_ts - ts < 14.0 * DAY_SECS {
                return 0.0;
            }
        }
    }
    sig.urgency.clamp(0.0, 1.0)
}

pub fn decide(
    prev: &SalienceState,
    ctx: &FocusContext,
    signals: &[RunwaySignal],
    now_ts: f64,
    refractory: &BTreeMap<String, CompactRefractory>,
    cues: &CueBudget,
    last_surfaced: &BTreeMap<String, f64>,
    pull: bool,
    day_boundary: bool,
) -> SalienceDecision {
    if ctx.in_sustained_focus && !ctx.switched_context && ctx.idle_return_minutes < 5 {
        return SalienceDecision {
            regime: Regime::HoldQuiet,
            lantern_lit: false,
            top_signal: None,
            score: 0.0,
            reason: "focus",
        };
    }

    let mut top: Option<(f32, &RunwaySignal)> = None;
    for sig in signals {
        if in_cooldown(refractory.get(&sig.category), now_ts) {
            continue;
        }
        let score = score_signal(sig, now_ts, last_surfaced);
        match top {
            None => top = Some((score, sig)),
            Some((s, _)) if score > s => top = Some((score, sig)),
            _ => {}
        }
    }
    let score = top.map(|t| t.0).unwrap_or(0.0);
    let top_signal = top.map(|t| t.1.clone());
    let hinge = is_hinge(ctx, pull, day_boundary);
    let gap_ok = cues.last_cue_ts <= 0.0 || now_ts - cues.last_cue_ts >= CUE_GAP_SECS;
    let budget_ok = cues.count < MAX_CUES_PER_DAY;

    if prev.lit {
        if score >= EXIT_THRESHOLD {
            return SalienceDecision {
                regime: Regime::Escalate,
                lantern_lit: true,
                top_signal,
                score,
                reason: "hysteresis",
            };
        }
        return SalienceDecision {
            regime: Regime::HoldQuiet,
            lantern_lit: false,
            top_signal,
            score,
            reason: "exit",
        };
    }

    if score >= ENTER_THRESHOLD && budget_ok && gap_ok && hinge {
        return SalienceDecision {
            regime: Regime::Escalate,
            lantern_lit: true,
            top_signal,
            score,
            reason: "hinge",
        };
    }
    if score >= EXIT_THRESHOLD && score < ENTER_THRESHOLD {
        return SalienceDecision {
            regime: Regime::Explore,
            lantern_lit: false,
            top_signal,
            score,
            reason: "explore",
        };
    }
    if score >= ENTER_THRESHOLD && !budget_ok {
        return SalienceDecision {
            regime: Regime::HoldQuiet,
            lantern_lit: false,
            top_signal,
            score,
            reason: "cue-cap",
        };
    }
    SalienceDecision {
        regime: Regime::HoldQuiet,
        lantern_lit: false,
        top_signal,
        score,
        reason: "quiet",
    }
}

/// Pure low-frequency cleanup. Active VIPs and open promises stay.
pub fn compact_runway(
    now_ts: f64,
    promises: &mut Vec<CompactPromise>,
    refractory: &mut BTreeMap<String, CompactRefractory>,
    last_surfaced_keys: &mut BTreeMap<String, f64>,
) {
    promises.retain(|p| {
        if !p.done {
            return true;
        }
        match p.done_at {
            Some(at) => now_ts - at <= 30.0 * DAY_SECS,
            None => false,
        }
    });
    refractory.retain(|_, e| {
        if e.cooldown_until_ts > now_ts {
            return true;
        }
        if e.declines == 0 {
            return false;
        }
        now_ts - e.cooldown_until_ts <= 60.0 * DAY_SECS
    });
    last_surfaced_keys.retain(|_, ts| now_ts - *ts <= 14.0 * DAY_SECS);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sig(key: &str, cat: &str, urgency: f32, changed: bool) -> RunwaySignal {
        RunwaySignal {
            key: key.into(),
            category: cat.into(),
            headline: key.into(),
            urgency,
            changed,
        }
    }

    fn ctx_focus() -> FocusContext {
        FocusContext {
            in_sustained_focus: true,
            focus_minutes: 40,
            idle_return_minutes: 1,
            switched_context: false,
        }
    }

    fn ctx_hinge() -> FocusContext {
        FocusContext {
            in_sustained_focus: false,
            focus_minutes: 25,
            idle_return_minutes: 6,
            switched_context: true,
        }
    }

    #[test]
    fn focus_silence_hold_quiet() {
        let d = decide(
            &SalienceState::default(),
            &ctx_focus(),
            &[sig("vip:1", "vip", 0.9, true)],
            1_000.0,
            &BTreeMap::new(),
            &CueBudget::default(),
            &BTreeMap::new(),
            false,
            false,
        );
        assert_eq!(d.regime, Regime::HoldQuiet);
        assert!(!d.lantern_lit);
        assert_eq!(d.reason, "focus");
    }

    #[test]
    fn hinge_escalation() {
        let d = decide(
            &SalienceState::default(),
            &ctx_hinge(),
            &[sig("cal:1", "calendar", 0.9, true)],
            1_000.0,
            &BTreeMap::new(),
            &CueBudget::default(),
            &BTreeMap::new(),
            false,
            false,
        );
        assert_eq!(d.regime, Regime::Escalate);
        assert!(d.lantern_lit);
        assert_eq!(d.reason, "hinge");
    }

    #[test]
    fn two_threshold_hysteresis_no_flicker() {
        let mid = sig("p:1", "promise", 0.50, true);
        let quiet = decide(
            &SalienceState::default(),
            &ctx_hinge(),
            &[mid.clone()],
            1_000.0,
            &BTreeMap::new(),
            &CueBudget::default(),
            &BTreeMap::new(),
            true,
            false,
        );
        assert_eq!(quiet.regime, Regime::Explore);
        assert!(!quiet.lantern_lit);

        let stay = decide(
            &SalienceState {
                lit: true,
                last_regime: Regime::Escalate,
            },
            &ctx_hinge(),
            &[mid],
            1_000.0,
            &BTreeMap::new(),
            &CueBudget::default(),
            &BTreeMap::new(),
            true,
            false,
        );
        assert_eq!(stay.regime, Regime::Escalate);
        assert!(stay.lantern_lit);
    }

    #[test]
    fn daily_cap_blocks_third_cue() {
        let cues = CueBudget {
            day: "2026-12-14".into(),
            count: 2,
            last_cue_ts: 10.0,
        };
        let d = decide(
            &SalienceState::default(),
            &ctx_hinge(),
            &[sig("vip:9", "vip", 0.95, true)],
            10.0 + CUE_GAP_SECS + 1.0,
            &BTreeMap::new(),
            &cues,
            &BTreeMap::new(),
            true,
            false,
        );
        assert!(!d.lantern_lit);
        assert_eq!(d.reason, "cue-cap");
        assert_eq!(d.regime, Regime::HoldQuiet);
    }

    #[test]
    fn refractory_suppresses_category() {
        let mut refra = BTreeMap::new();
        refra.insert(
            "vip".into(),
            CompactRefractory {
                declines: 1,
                cooldown_until_ts: 9_000.0,
            },
        );
        let d = decide(
            &SalienceState::default(),
            &ctx_hinge(),
            &[sig("vip:1", "vip", 0.95, true)],
            1_000.0,
            &refra,
            &CueBudget::default(),
            &BTreeMap::new(),
            true,
            false,
        );
        assert!(!d.lantern_lit);
        assert!(d.score < ENTER_THRESHOLD);
    }

    #[test]
    fn compact_runway_prunes_stale() {
        let now = 100.0 * DAY_SECS;
        let mut promises = vec![
            CompactPromise {
                id: "keep-open".into(),
                done: false,
                done_at: None,
            },
            CompactPromise {
                id: "old-done".into(),
                done: true,
                done_at: Some(now - 40.0 * DAY_SECS),
            },
            CompactPromise {
                id: "fresh-done".into(),
                done: true,
                done_at: Some(now - 2.0 * DAY_SECS),
            },
        ];
        let mut refractory = BTreeMap::new();
        refractory.insert(
            "gone".into(),
            CompactRefractory {
                declines: 0,
                cooldown_until_ts: now - 1.0,
            },
        );
        refractory.insert(
            "stale".into(),
            CompactRefractory {
                declines: 4,
                cooldown_until_ts: now - 61.0 * DAY_SECS,
            },
        );
        refractory.insert(
            "live".into(),
            CompactRefractory {
                declines: 1,
                cooldown_until_ts: now + DAY_SECS,
            },
        );
        let mut last = BTreeMap::new();
        last.insert("old".into(), now - 15.0 * DAY_SECS);
        last.insert("fresh".into(), now - 1.0 * DAY_SECS);
        compact_runway(now, &mut promises, &mut refractory, &mut last);
        let ids: Vec<_> = promises.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, vec!["keep-open", "fresh-done"]);
        assert!(!refractory.contains_key("gone"));
        assert!(!refractory.contains_key("stale"));
        assert!(refractory.contains_key("live"));
        assert!(!last.contains_key("old"));
        assert!(last.contains_key("fresh"));
    }

    #[test]
    fn backoff_steps_3_7_14_30() {
        assert_eq!(backoff_days(1), 3);
        assert_eq!(backoff_days(2), 7);
        assert_eq!(backoff_days(3), 14);
        assert_eq!(backoff_days(4), 30);
        assert_eq!(backoff_days(9), 30);
    }
}
