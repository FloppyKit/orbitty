//! The seat a launched harness runs as, stamped on the commits that
//! process makes. Git already reads `GIT_AUTHOR_NAME`, `GIT_AUTHOR_EMAIL`,
//! `GIT_COMMITTER_NAME`, and `GIT_COMMITTER_EMAIL` from the environment,
//! so four variables on the child is the whole mechanism: no dotfile
//! write, no key, no commit hook, no wrapper on PATH.

use super::paths::sq;

/// The four keys git takes a commit identity from, in export order.
pub(crate) const KEYS: [&str; 4] = [
    "GIT_AUTHOR_NAME",
    "GIT_AUTHOR_EMAIL",
    "GIT_COMMITTER_NAME",
    "GIT_COMMITTER_EMAIL",
];

/// Suffix on every seat email. Nothing routes here; it only has to be a
/// plausible addr-spec git accepts.
pub(crate) const EMAIL_DOMAIN: &str = "seat.orbitty";

/// `card:<id>` — the seat id for a launch that has only a card. An empty
/// card gives an empty seat, which is refused downstream.
pub(crate) fn card_seat(card_id: &str) -> String {
    let card = card_id.trim();
    if card.is_empty() {
        return String::new();
    }
    format!("card:{card}")
}

/// A seat id is a token, never a path: refuse an empty id, a `~`, a
/// newline, and anything carrying a home path. `None` = refuse, and the
/// launch goes with nothing stamped. A quote or a space is fine — `sq`
/// quotes it (see `export_lines`).
pub(crate) fn clean_id(raw: &str) -> Option<String> {
    let id = raw.trim();
    if id.is_empty() || id.contains('~') || id.contains('\n') || id.contains('\r') {
        return None;
    }
    if id.to_lowercase().contains("/users/") {
        return None;
    }
    Some(id.to_string())
}

/// The four environment pairs: name is the harness (`pi`, `goose`, `grok`,
/// `cursor`, `hermes`, `cook`), email is `<seat>@seat.orbitty`. `None` =
/// refused id or an empty harness: nothing to stamp.
pub(crate) fn envs(seat_id: &str, harness: &str) -> Option<[(&'static str, String); 4]> {
    let seat = clean_id(seat_id)?;
    let name = harness.trim().to_lowercase();
    if name.is_empty() {
        return None;
    }
    let email = format!("{seat}@{EMAIL_DOMAIN}");
    Some([
        (KEYS[0], name.clone()),
        (KEYS[1], email.clone()),
        (KEYS[2], name),
        (KEYS[3], email),
    ])
}

/// The four pairs, refused id included: a refusal is four empty values
/// (so `export_lines` prints nothing and a door sets no variable).
pub(crate) fn identity(seat_id: &str, harness: &str) -> [(&'static str, String); 4] {
    envs(seat_id, harness).unwrap_or([
        (KEYS[0], String::new()),
        (KEYS[1], String::new()),
        (KEYS[2], String::new()),
        (KEYS[3], String::new()),
    ])
}

/// Four `export KEY='value'` lines for the `.command` body. Every value
/// goes through `sq`, so a quote or a space in the id cannot end the
/// value or start a command. Empty string when the id is refused.
pub(crate) fn export_lines(seat_id: &str, harness: &str) -> String {
    let four = identity(seat_id, harness);
    if four[0].1.is_empty() {
        return String::new();
    }
    let mut out = String::new();
    for (key, value) in four {
        out.push_str(&format!("export {key}={}\n", sq(&value)));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "orbitty-seat-git-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// `git` with a throwaway `$HOME` (so the machine's own git dotfile is
    /// not in play), the four seat keys removed, and only the pairs a test
    /// passes back in. `-c commit.gpgsign=false` so a signing dotfile
    /// elsewhere cannot fail a test commit.
    fn git(dir: &Path, home: &Path, four: Option<&[(&'static str, String); 4]>, args: &[&str]) -> std::process::Output {
        let mut cmd = Command::new("git");
        cmd.arg("-C")
            .arg(dir)
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .env("HOME", home)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env_remove("XDG_CONFIG_HOME");
        for key in KEYS {
            cmd.env_remove(key);
        }
        if let Some(four) = four {
            cmd.envs(four.iter().map(|(k, v)| (k, v.clone())));
        }
        cmd.output().expect("run git")
    }

    fn out(err: &std::process::Output) -> (bool, String) {
        (
            err.status.success(),
            format!(
                "{}{}",
                String::from_utf8_lossy(&err.stdout),
                String::from_utf8_lossy(&err.stderr)
            ),
        )
    }

    /// A repo with one committed file and a `home` beside it.
    fn repo(tag: &str) -> (PathBuf, PathBuf) {
        let base = tmp(tag);
        let home = base.join("home");
        let dir = base.join("repo");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        let (ok, log) = out(&git(&dir, &home, None, &["init", "-q", "-b", "main"]));
        assert!(ok, "init: {log}");
        std::fs::write(dir.join("a.txt"), "a\n").unwrap();
        let (ok, log) = out(&git(&dir, &home, None, &["add", "a.txt"]));
        assert!(ok, "add: {log}");
        (base, dir)
    }

    /// `name|email|committer name|committer email` of the last commit.
    fn who(dir: &Path, home: &Path) -> String {
        let (ok, log) = out(&git(dir, home, None, &["log", "-1", "--format=%an|%ae|%cn|%ce"]));
        assert!(ok, "log: {log}");
        log.trim().to_string()
    }

    #[test]
    fn identity_names_the_harness_and_the_seat() {
        let seat = card_seat("c-mwkcwoy8-ao5c4o");
        assert_eq!(seat, "card:c-mwkcwoy8-ao5c4o");
        assert_eq!(card_seat("  c-1  "), "card:c-1");
        assert_eq!(card_seat(""), "");
        let four = identity(&seat, "cook");
        let keys: Vec<&str> = four.iter().map(|(k, _)| *k).collect();
        assert_eq!(keys, KEYS.to_vec());
        assert_eq!(four[0].1, "cook");
        assert_eq!(four[2].1, "cook");
        assert_eq!(four[1].1, "card:c-mwkcwoy8-ao5c4o@seat.orbitty");
        assert_eq!(four[3].1, four[1].1);
        // Every door names itself; the row id is a seat id too.
        assert_eq!(identity("a1", "Pi")[0].1, "pi");
        assert_eq!(identity("a1", "pi")[3].1, "a1@seat.orbitty");
    }

    #[test]
    fn refused_ids_stamp_nothing() {
        for bad in ["", "   ", "~/seat", "a\nb", "a\rb", "/Users/example/x", "/users/x"] {
            assert!(clean_id(bad).is_none(), "refused: {bad:?}");
            assert_eq!(identity(bad, "pi")[0].1, "", "no name for {bad:?}");
            assert_eq!(identity(bad, "pi")[1].1, "", "no email for {bad:?}");
            assert_eq!(export_lines(bad, "pi"), "", "no exports for {bad:?}");
        }
        // An empty harness has no name to stamp either.
        assert!(envs("a1", "  ").is_none());
        assert_eq!(export_lines("a1", ""), "");
        // A path is not a seat id, but a colon/quote/space one is.
        assert_eq!(clean_id(" a1:b 'c' d ").unwrap(), "a1:b 'c' d");
    }

    #[test]
    fn export_lines_quote_a_hostile_id() {
        if !Path::new("/bin/zsh").exists() {
            eprintln!("no /bin/zsh; skipped");
            return;
        }
        let base = tmp("hostile");
        let id = "card:a b'c \"d\" $(touch PWNED_S) `touch PWNED_B`; touch PWNED_C";
        let exports = export_lines(id, "cook");
        assert_eq!(exports.lines().count(), 4, "{exports}");
        assert!(exports.starts_with("export GIT_AUTHOR_NAME='cook'\n"), "{exports}");
        // Same law as every other value in a `.command` body: `sq`.
        assert!(exports.contains(&sq(&format!("{id}@seat.orbitty"))), "{exports}");
        // And a real zsh must print them back verbatim, running nothing.
        let script = base.join("run.command");
        std::fs::write(
            &script,
            format!(
                "#!/bin/zsh\n{exports}printf '%s\\n' \"$GIT_AUTHOR_EMAIL\" > out\nprintf '%s\\n' \"$GIT_COMMITTER_NAME\" >> out\n"
            ),
        )
        .unwrap();
        let run = Command::new("/bin/zsh")
            .arg(&script)
            .current_dir(&base)
            .output()
            .expect("run zsh");
        assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
        let got = std::fs::read_to_string(base.join("out")).unwrap();
        assert_eq!(
            got,
            format!("{id}@seat.orbitty\ncook\n"),
            "exports did not survive zsh"
        );
        for pwned in ["PWNED_S", "PWNED_B", "PWNED_C"] {
            assert!(!base.join(pwned).exists(), "{pwned} ran");
        }
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_commit_under_the_four_variables_carries_the_seat() {
        if Command::new("git").arg("--version").output().is_err() {
            eprintln!("no git; skipped");
            return;
        }
        let (base, dir) = repo("commit");
        let home = base.join("home");
        let seat = card_seat("c-seat-1");
        let four = envs(&seat, "cook").unwrap();
        // The conductor's own path: nothing but the environment.
        let (ok, log) = out(&git(&dir, &home, Some(&four), &["commit", "-q", "-m", "seated"]));
        assert!(ok, "commit: {log}");
        assert_eq!(who(&dir, &home), "cook|card:c-seat-1@seat.orbitty|cook|card:c-seat-1@seat.orbitty");
        // Nothing was written to the repo that would outlive the child.
        let (ok, log) = out(&git(&dir, &home, None, &["config", "--local", "--list"]));
        assert!(ok, "local list: {log}");
        assert!(!log.contains("seat.orbitty"), "identity leaked into the repo: {log}");
        assert!(!log.contains("user.name"), "identity leaked into the repo: {log}");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_commit_without_them_does_not_carry_the_seat() {
        if Command::new("git").arg("--version").output().is_err() {
            eprintln!("no git; skipped");
            return;
        }
        let (base, dir) = repo("plain");
        let home = base.join("home");
        let (ok, log) = out(&git(&dir, &home, None, &["commit", "-q", "-m", "plain"]));
        assert!(ok, "commit: {log}");
        let got = who(&dir, &home);
        assert!(!got.contains("seat.orbitty"), "seat stamped without env: {got}");
        assert!(!got.starts_with("cook|"), "seat named without env: {got}");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn this_module_never_runs_git_or_touches_a_dotfile() {
        let src = include_str!("seat_git.rs");
        let body = src.split("mod tests").next().unwrap();
        assert!(!body.contains("Command::new"), "no process from this module");
        assert!(!body.contains("config"), "no git dotfile write from this module");
    }
}
