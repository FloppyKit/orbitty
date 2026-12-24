//! A blocked reason that is really a plan limit (GO 66).
//!
//! `scripts/go-run.sh` mirrors this table in a small `case`, so the shell can
//! call `orbittyctl agent handoff` without a build. This module and its unit
//! test are the source of truth for what counts; the shell copy follows it.

/// Longer than this is not a reason we can trust, so only the head is read.
const CAP: usize = 500;

/// What makes a reason a plan limit: lowercase phrases, matched anywhere.
const PLAN_LIMIT_PHRASES: [&str; 7] = [
    "402",
    "429",
    "insufficient credits",
    "quota",
    "rate limit",
    "billing",
    "payment required",
];

/// Yes only for the table above. `credits` alone is no (a run can be short of
/// credits without the plan dying), and `timeout` / `session` are no. Never
/// calls `lane_cooked`: this answers one question about a string.
///
/// The live caller is the shell copy in `scripts/go-run.sh` (no build on the
/// conductor path), so nothing in the crate calls this yet; the tests are the
/// gate on the table.
#[allow(dead_code)]
pub fn is_plan_limit(reason: &str) -> bool {
    let head: String = reason.chars().take(CAP).collect();
    let low = head.to_lowercase();
    PLAN_LIMIT_PHRASES.iter().any(|p| low.contains(p))
}

#[cfg(test)]
mod tests {
    use super::{is_plan_limit, CAP};

    #[test]
    fn the_table_is_the_whole_yes() {
        let yes = [
            "429",
            "HTTP 429 Too Many Requests",
            "402",
            "402 payment required",
            "402 Payment Required",
            "insufficient credits",
            "Insufficient Credits for this request",
            "quota",
            "monthly quota reached",
            "rate limit",
            "Rate Limit exceeded",
            "billing",
            "billing hard limit reached",
            "payment required",
            "cook: BLOCKED: GO-X rate limit on the run",
        ];
        for r in yes {
            assert!(is_plan_limit(r), "want yes: {r:?}");
        }
    }

    #[test]
    fn credits_alone_and_timeout_are_no() {
        let no = [
            "",
            "credits",
            "out of credits",
            "credits exhausted",
            "timeout",
            "cook: timeout after 900s",
            "session",
            "session expired",
            "no DONE line",
            "disk 100 KiB free, need 21495808 KiB",
            "runner config: pi-grok not approved",
            "verify still FAIL after 2 fix rounds",
            "conductor exited 1",
        ];
        for r in no {
            assert!(!is_plan_limit(r), "want no: {r:?}");
        }
    }

    #[test]
    fn the_tail_past_the_cap_is_not_read() {
        // Past 500 chars a phrase is not a reason we can trust.
        let mut deep = "a".repeat(CAP);
        deep.push_str(" 429 rate limit");
        assert!(!is_plan_limit(&deep));

        // A phrase inside the cap still matches, however long the tail is.
        let mut early = String::from("429 rate limit ");
        early.push_str(&"a".repeat(CAP));
        assert!(is_plan_limit(&early));

        // 500 chars exactly is still inside.
        let mut edge = String::from("429");
        edge.push_str(&"a".repeat(CAP - 3));
        assert_eq!(edge.chars().count(), CAP);
        assert!(is_plan_limit(&edge));
    }
}
