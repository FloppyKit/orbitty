//! macOS Seatbelt jail for Orbitty-launched Crew harnesses.
//! Fail closed: a missing workspace, `$HOME`/`/` workspace, or missing
//! `sandbox-exec` refuses the launch. Never a silent unsandboxed spawn.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::hermes::safe_id;

const SANDBOX_EXEC: &str = "/usr/bin/sandbox-exec";
const MISSING_REASON: &str = "sandbox-exec missing";

#[cfg(test)]
static SANDBOX_MISSING: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

#[cfg(test)]
pub(crate) fn sandbox_test_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// Inputs for one Crew Seatbelt profile.
pub(crate) struct CrewSandboxSpec<'a> {
    pub workspace: &'a Path,
    pub home: &'a Path,
    pub app_data: &'a Path,
    pub plans_dir: &'a Path,
    pub query_file: &'a Path,
    pub harness: &'a str,
    pub context_dir: &'a Path,
    pub shortcut_id: &'a str,
    pub run_tag: &'a str,
}

/// Canonicalize like `policy_guard::canonical_path`: existing paths are
/// resolved; missing tails stay on the first existing ancestor.
pub(crate) fn canonical_path(path: &Path) -> PathBuf {
    if path.exists() {
        return path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    }
    let mut suffix = Vec::new();
    let mut cur = path;
    loop {
        if cur.exists() {
            let mut out = cur.canonicalize().unwrap_or_else(|_| cur.to_path_buf());
            for part in suffix.iter().rev() {
                out.push(part);
            }
            return out;
        }
        match (cur.file_name(), cur.parent()) {
            (Some(name), Some(parent)) if parent != cur => {
                suffix.push(name.to_os_string());
                cur = parent;
            }
            _ => return path.to_path_buf(),
        }
    }
}

fn sbpl_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

fn sbpl_lit(path: &Path) -> String {
    format!(
        "(literal \"{}\")",
        sbpl_escape(&path.display().to_string())
    )
}

fn sbpl_sub(path: &Path) -> String {
    format!(
        "(subpath \"{}\")",
        sbpl_escape(&path.display().to_string())
    )
}

fn sandbox_exec_path() -> PathBuf {
    #[cfg(test)]
    if SANDBOX_MISSING.load(std::sync::atomic::Ordering::SeqCst) {
        return PathBuf::from("/orbitty-no-sandbox-exec");
    }
    PathBuf::from(SANDBOX_EXEC)
}

fn workspace_refuse(workspace: &Path, home: &Path) -> Option<&'static str> {
    if !workspace.exists() {
        return Some("workspace does not exist");
    }
    let ws = canonical_path(workspace);
    if !ws.is_dir() {
        return Some("workspace is not a directory");
    }
    if ws == Path::new("/") {
        return Some("workspace is /");
    }
    let exact = [
        Path::new("/System"),
        Path::new("/Library"),
        Path::new("/etc"),
        Path::new("/private"),
        Path::new("/var"),
        Path::new("/Applications"),
        Path::new("/usr"),
    ];
    for root in exact {
        let root_c = if root.exists() {
            canonical_path(root)
        } else {
            root.to_path_buf()
        };
        if ws == root_c {
            return Some("workspace is a system path");
        }
    }
    for root in [
        Path::new("/System"),
        Path::new("/Library"),
        Path::new("/Applications"),
        Path::new("/usr"),
    ] {
        if ws.starts_with(root) {
            return Some("workspace is a system path");
        }
    }
    if ws.starts_with("/etc") || ws.starts_with("/private/etc") {
        return Some("workspace is a system path");
    }
    if home.as_os_str().is_empty() {
        return None;
    }
    let home = canonical_path(home);
    if home.is_dir() && ws == home {
        return Some("workspace is $HOME");
    }
    if home.is_dir() && home.starts_with(&ws) {
        return Some("workspace is an ancestor of $HOME");
    }
    let lib = home.join("Library");
    if ws == lib || ws.starts_with(&lib) {
        return Some("workspace is inside $HOME/Library");
    }
    None
}

/// Fail closed. The user-facing text always names a planet Workspace folder.
pub(crate) fn validate_crew_workspace(workspace: &Path, home: &Path) -> Result<PathBuf, String> {
    match workspace_refuse(workspace, home) {
        Some(why) => Err(format!(
            "Set a planet Workspace folder (not your home folder or /). ({why})"
        )),
        None => Ok(canonical_path(workspace)),
    }
}

pub(crate) fn require_sandbox_exec() -> Result<(), String> {
    #[cfg(not(target_os = "macos"))]
    {
        return Ok(());
    }
    #[cfg(target_os = "macos")]
    {
        let sb = sandbox_exec_path();
        if !sb.is_file() {
            return Err(MISSING_REASON.to_string());
        }
        Ok(())
    }
}

fn harness_runtime_dirs(harness: &str, home: &Path) -> Vec<PathBuf> {
    match harness.trim().to_ascii_lowercase().as_str() {
        "pi" => vec![home.join(".pi")],
        "cursor" => vec![home.join(".cursor")],
        "goose" => vec![
            home.join(".local/share/goose"),
            home.join(".config/goose"),
        ],
        "grok" => vec![home.join(".grok")],
        "hermes" => vec![home.join(".hermes")],
        _ => Vec::new(),
    }
}

fn git_common_dir(workspace: &Path) -> Option<PathBuf> {
    let out = Command::new("git")
        .arg("-C")
        .arg(workspace)
        .args(["rev-parse", "--git-common-dir"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let raw = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if raw.is_empty() {
        return None;
    }
    let p = PathBuf::from(&raw);
    let p = if p.is_absolute() {
        p
    } else {
        workspace.join(p)
    };
    let p = canonical_path(&p);
    if p.is_dir() {
        Some(p)
    } else {
        None
    }
}

fn join_filters(filters: &[String]) -> String {
    filters.join(" ")
}

/// SBPL v1, last-match-wins. Hard-deny secrets sit last.
pub(crate) fn crew_sandbox_profile(
    workspace: &Path,
    home: &Path,
    app_data: &Path,
    plans_dir: &Path,
    query_file: &Path,
    harness: &str,
) -> String {
    let workspace = canonical_path(workspace);
    let home = canonical_path(home);
    let app_data = canonical_path(app_data);
    let plans_dir = canonical_path(plans_dir);
    let query_file = canonical_path(query_file);

    let git_common = git_common_dir(&workspace).filter(|git| {
        git != &home && git.as_path() != Path::new("/") && git != &workspace
    });
    let mut write_ok: Vec<String> = vec![sbpl_sub(&workspace)];
    if let Some(git) = git_common.as_ref() {
        write_ok.push(sbpl_sub(git));
    }
    let runtime = harness_runtime_dirs(harness, &home);
    for dir in &runtime {
        write_ok.push(sbpl_sub(&canonical_path(dir)));
    }

    let mut read_ok: Vec<String> = vec![
        sbpl_lit(&home),
        sbpl_sub(&workspace),
        sbpl_lit(&query_file),
    ];
    if let Some(git) = git_common.as_ref() {
        read_ok.push(sbpl_sub(git));
    }
    for rel in [
        ".local",
        ".cargo",
        ".rustup",
        ".nvm",
        ".fnm",
        ".pyenv",
        ".asdf",
        ".volta",
        ".bun",
    ] {
        read_ok.push(sbpl_sub(&canonical_path(&home.join(rel))));
    }
    for rel in [".gitconfig", ".gitignore_global"] {
        read_ok.push(sbpl_lit(&canonical_path(&home.join(rel))));
    }
    for dir in &runtime {
        let p = canonical_path(dir);
        let clause = sbpl_sub(&p);
        if !read_ok.contains(&clause) {
            read_ok.push(clause);
        }
    }

    let secret_dirs = [
        home.join(".ssh"),
        home.join(".gnupg"),
        home.join(".aws"),
        home.join(".kube"),
        home.join(".config/orbitty"),
        home.join("Library/Keychains"),
        home.join("Library/Messages"),
        home.join("Library/Mail"),
        home.join("Library/Cookies"),
        home.join("Library/Safari"),
        home.join("Library/Application Support/1Password"),
        home.join("Library/Group Containers/2BUA8C4S2C.com.1password"),
    ];
    let secret_files = [
        home.join(".netrc"),
        home.join(".npmrc"),
        home.join(".pypirc"),
        app_data.join("control.token"),
        app_data.join("control_seats.json"),
        app_data.join("control.json"),
        app_data.join("state.json"),
        app_data.join("device.nsec"),
        app_data.join("flags.json"),
        app_data.join("flags-nightly.json"),
        app_data.join("flags-alpha.json"),
        app_data.join("flags-stable.json"),
    ];
    let mut hard: Vec<String> = secret_dirs
        .iter()
        .map(|p| sbpl_sub(&canonical_path(p)))
        .collect();
    hard.extend(secret_files.iter().map(|p| sbpl_lit(&canonical_path(p))));
    hard.push(sbpl_sub(&app_data));
    hard.push(sbpl_sub(&canonical_path(
        &home.join("Library/Application Support/space.orbitty.mac"),
    )));
    hard.push(sbpl_sub(&canonical_path(
        &home.join("Library/Application Support/space.orbitty.alpha"),
    )));

    let policy = [
        plans_dir.join("RULES.yaml"),
        home.join(".pi/agent/mcp.json"),
        home.join(".config/goose/config.yaml"),
        home.join(".config/goose/permission.yaml"),
        home.join("bin/go-run.sh"),
        home.join("bin/cook-pi.sh"),
        home.join("bin/verify-pi.sh"),
    ];
    let mut policy_f: Vec<String> = policy
        .iter()
        .map(|p| sbpl_lit(&canonical_path(p)))
        .collect();
    // Literal parent dirs so a sandboxed pi/goose cannot `mv` the folder
    // aside and rewrite mcp.json / config.yaml next to the deny.
    policy_f.push(sbpl_lit(&canonical_path(&home.join(".pi/agent"))));
    policy_f.push(sbpl_lit(&canonical_path(&home.join(".config/goose"))));
    policy_f.push(sbpl_sub(&canonical_path(&workspace.join(".git/hooks"))));
    policy_f.push(sbpl_lit(&canonical_path(&workspace.join(".git/config"))));
    if let Some(git) = git_common.as_ref() {
        policy_f.push(sbpl_sub(&git.join("hooks")));
        policy_f.push(sbpl_lit(&git.join("config")));
    }
    policy_f.push(sbpl_lit(&canonical_path(&home.join(".cursor/mcp.json"))));
    policy_f.push(sbpl_lit(&canonical_path(
        &home.join(".cursor/cli-config.json"),
    )));
    policy_f.push(sbpl_lit(&canonical_path(&home.join(".cursor"))));
    policy_f.push(sbpl_sub(&canonical_path(
        &home.join(".pi/agent/extensions"),
    )));
    policy_f.push(sbpl_lit(&canonical_path(&home.join(".hermes/config.yaml"))));
    policy_f.push(sbpl_lit(&canonical_path(&home.join(".hermes"))));

    let secret_again: Vec<String> = secret_files
        .iter()
        .map(|p| sbpl_lit(&canonical_path(p)))
        .collect();
    let socks = [
        app_data.join("control.sock"),
        home.join("Library/Application Support/space.orbitty.mac/control.sock"),
        home.join("Library/Application Support/space.orbitty.alpha/control.sock"),
    ];
    let sock_f: Vec<String> = socks.iter().map(|p| sbpl_lit(&canonical_path(p))).collect();

    format!(
        "(version 1)\n\
         (allow default)\n\
         (deny file-write*)\n\
         (allow file-write* (subpath \"/private/tmp\") (subpath \"/tmp\") (subpath \"/private/var/folders\") (literal \"/dev/null\") (literal \"/dev/tty\") (literal \"/dev/ptmx\") (literal \"/dev/fd\") (regex #\"^/dev/ttys[0-9]+$\"))\n\
         (deny file-write* {home_sub})\n\
         (allow file-write* {write_ok})\n\
         (deny file-read-data {home_sub})\n\
         (allow file-read-data {read_ok})\n\
         (deny file-read* file-write* {hard})\n\
         (allow file-read-data {query_lit})\n\
         (deny file-read* file-write* {secrets})\n\
         (deny file-write* {policy})\n\
         (deny lsopen)\n\
         (deny appleevent-send)\n\
         (deny process-exec (literal \"/usr/bin/osascript\") (literal \"/usr/bin/open\"))\n\
         (deny network-outbound {socks})\n\
         (deny mach-lookup (global-name \"com.apple.coreservices.launchservicesd\") (global-name \"com.apple.lsd.modifydb\") (global-name \"com.apple.coreservices.appleevents\") (global-name \"com.apple.ServiceManagement.blesshelper\"))\n",
        home_sub = sbpl_sub(&home),
        write_ok = join_filters(&write_ok),
        read_ok = join_filters(&read_ok),
        hard = join_filters(&hard),
        query_lit = sbpl_lit(&query_file),
        secrets = join_filters(&secret_again),
        policy = join_filters(&policy_f),
        socks = join_filters(&sock_f),
    )
}

fn write_profile_0600(path: &Path, body: &str) -> Result<(), String> {
    let tmp = path.with_extension("sb.tmp");
    {
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut f = opts
            .open(&tmp)
            .map_err(|e| format!("open {}: {e}", tmp.display()))?;
        f.write_all(body.as_bytes())
            .map_err(|e| format!("write {}: {e}", tmp.display()))?;
        f.sync_all()
            .map_err(|e| format!("sync {}: {e}", tmp.display()))?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
    }
    std::fs::rename(&tmp, path).map_err(|e| format!("rename {}: {e}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

pub(crate) fn sandbox_profile_path(context_dir: &Path, shortcut_id: &str, run_tag: &str) -> PathBuf {
    context_dir.join(format!(
        "sandbox-{}-{}.sb",
        safe_id(shortcut_id),
        safe_id(run_tag)
    ))
}

/// Validate the workspace, then on macOS write a `0600` profile.
/// Non-macOS: validation only, no wrap (`Ok(None)`).
pub(crate) fn prepare_crew_sandbox(spec: &CrewSandboxSpec<'_>) -> Result<Option<PathBuf>, String> {
    validate_crew_workspace(spec.workspace, spec.home)?;
    let path = sandbox_profile_path(spec.context_dir, spec.shortcut_id, spec.run_tag);
    let body = crew_sandbox_profile(
        spec.workspace,
        spec.home,
        spec.app_data,
        spec.plans_dir,
        spec.query_file,
        spec.harness,
    );
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (path, body);
        return Ok(None);
    }
    #[cfg(target_os = "macos")]
    {
        require_sandbox_exec()?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)
                .map_err(|e| format!("create {}: {e}", dir.display()))?;
        }
        write_profile_0600(&path, &body)?;
        Ok(Some(path))
    }
}

#[cfg(test)]
pub(crate) fn with_sandbox_missing<T>(f: impl FnOnce() -> T) -> T {
    let _g = sandbox_test_lock();
    SANDBOX_MISSING.store(true, std::sync::atomic::Ordering::SeqCst);
    let out = f();
    SANDBOX_MISSING.store(false, std::sync::atomic::Ordering::SeqCst);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn scratch(tag: &str) -> PathBuf {
        let n = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "orbitty-crew-sb-{tag}-{}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn workspace_validator_rejects_unsafe_and_accepts_planet() {
        let base = scratch("ws");
        let home = base.join("home");
        std::fs::create_dir_all(&home).unwrap();
        let planet = home.join("planet");
        std::fs::create_dir_all(&planet).unwrap();
        let file = base.join("file");
        std::fs::write(&file, b"x").unwrap();

        let err = |p: &Path| validate_crew_workspace(p, &home).unwrap_err();
        assert!(err(Path::new("/")).contains("Workspace folder"), "{}", err(Path::new("/")));
        assert!(err(&home).contains("home folder"), "{}", err(&home));
        assert!(err(&base.join("missing")).contains("does not exist"));
        assert!(err(&file).contains("not a directory"));
        assert!(err(&base).contains("ancestor"), "{}", err(&base));
        let lib = home.join("Library");
        std::fs::create_dir_all(&lib).unwrap();
        assert!(err(&lib).contains("Library"), "{}", err(&lib));
        if Path::new("/usr").is_dir() {
            assert!(err(Path::new("/usr")).contains("system path"), "{}", err(Path::new("/usr")));
        }

        let got = validate_crew_workspace(&planet, &home).unwrap();
        assert_eq!(got, planet.canonicalize().unwrap());

        let link = base.join("link-ws");
        std::os::unix::fs::symlink(&planet, &link).unwrap();
        let got = validate_crew_workspace(&link, &home).unwrap();
        assert_eq!(got, planet.canonicalize().unwrap());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn missing_sandbox_exec_fails_closed() {
        with_sandbox_missing(|| {
            let err = require_sandbox_exec().unwrap_err();
            assert_eq!(err, MISSING_REASON);
            let base = scratch("missing");
            let home = base.join("home");
            let ws = home.join("planet");
            std::fs::create_dir_all(&ws).unwrap();
            let spec = CrewSandboxSpec {
                workspace: &ws,
                home: &home,
                app_data: &home.join("app"),
                plans_dir: &home.join("plans"),
                query_file: &base.join("q.md"),
                harness: "pi",
                context_dir: &base,
                shortcut_id: "a1",
                run_tag: "r1",
            };
            let err = prepare_crew_sandbox(&spec).unwrap_err();
            assert_eq!(err, MISSING_REASON);
            assert!(!sandbox_profile_path(&base, "a1", "r1").exists());
            let _ = std::fs::remove_dir_all(&base);
        });
    }

    #[test]
    fn sbpl_escapes_spaces_quotes_and_backslashes() {
        let base = scratch("esc");
        let home = base.join("home");
        let ws = home.join("say \"hi\"\\there");
        std::fs::create_dir_all(&ws).unwrap();
        let profile = crew_sandbox_profile(
            &ws,
            &home,
            &home.join("app"),
            &home.join("plans"),
            &home.join("q.md"),
            "pi",
        );
        assert!(profile.contains("\\\"hi\\\""), "{profile}");
        assert!(profile.contains("\\\\there"), "{profile}");
        assert_eq!(sbpl_escape("a\"b\\c"), "a\\\"b\\\\c");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn profile_is_0600_and_rule_order_puts_hard_deny_last() {
        let _g = sandbox_test_lock();
        let base = scratch("mode");
        let home = base.join("home");
        let ws = home.join("planet");
        std::fs::create_dir_all(&ws).unwrap();
        let app_data = home.join("app");
        let plans = home.join("plans");
        std::fs::create_dir_all(&app_data).unwrap();
        std::fs::create_dir_all(&plans).unwrap();
        let q = base.join("q.md");
        std::fs::write(&q, "hi").unwrap();
        let spec = CrewSandboxSpec {
            workspace: &ws,
            home: &home,
            app_data: &app_data,
            plans_dir: &plans,
            query_file: &q,
            harness: "pi",
            context_dir: &base,
            shortcut_id: "a1",
            run_tag: "r1",
        };
        let path = prepare_crew_sandbox(&spec).unwrap().expect("macos profile");
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "{mode:o}");
        let profile = std::fs::read_to_string(&path).unwrap();
        let temp_at = profile.find("(allow file-write* (subpath \"/private/tmp\")").unwrap();
        let home_w = profile.find("(deny file-write* (subpath \"").unwrap();
        let hard = profile.rfind("(deny file-read* file-write*").unwrap();
        let policy = profile.rfind("(deny file-write* (literal").unwrap();
        assert!(temp_at < home_w, "home write deny must follow temp allows");
        assert!(home_w < hard, "hard deny last among read/write");
        assert!(hard < policy || hard < profile.len());
        assert!(policy > hard, "policy write deny after hard deny block");
        let ssh = canonical_path(&home.join(".ssh"));
        assert!(profile.contains(&format!("(subpath \"{}\")", ssh.display())), "{profile}");
        let token = canonical_path(&app_data.join("control.token"));
        assert!(profile.contains(&format!("(literal \"{}\")", token.display())), "{profile}");
        let state = canonical_path(&app_data.join("state.json"));
        assert!(profile.contains(&format!("(literal \"{}\")", state.display())), "{profile}");
        let nsec = canonical_path(&app_data.join("device.nsec"));
        assert!(profile.contains(&format!("(literal \"{}\")", nsec.display())), "{profile}");
        let seats = canonical_path(&app_data.join("control_seats.json"));
        assert!(profile.contains(&format!("(literal \"{}\")", seats.display())), "{profile}");
        let _ = std::fs::remove_dir_all(&base);
    }

    fn run_probe(profile: &Path, script: &Path, args: &[&str]) -> (i32, String, String) {
        let out = Command::new(SANDBOX_EXEC)
            .arg("-f")
            .arg(profile)
            .arg("/bin/sh")
            .arg(script)
            .args(args)
            .output()
            .expect("sandbox-exec");
        let rc = out.status.code().unwrap_or(1);
        (
            rc,
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn sandbox_exec_confines_reads_and_writes() {
        assert!(
            Path::new(SANDBOX_EXEC).is_file(),
            "live confinement needs {SANDBOX_EXEC}"
        );
        let _g = sandbox_test_lock();
        let base = scratch("live");
        let home = base.join("home");
        let ws = home.join("planet");
        let unrelated = home.join("unrelated");
        let ssh = home.join(".ssh");
        let keys = home.join("Library/Keychains");
        let app_data = home.join("Library/Application Support/space.orbitty.mac");
        let plans = home.join("Orbitty GOs");
        let pi = home.join(".pi/agent");
        std::fs::create_dir_all(&ws).unwrap();
        std::fs::create_dir_all(&unrelated).unwrap();
        std::fs::create_dir_all(&ssh).unwrap();
        std::fs::create_dir_all(&keys).unwrap();
        std::fs::create_dir_all(&app_data).unwrap();
        std::fs::create_dir_all(&plans).unwrap();
        std::fs::create_dir_all(&pi).unwrap();
        std::fs::create_dir_all(pi.join("sessions")).unwrap();
        std::fs::write(ws.join("ok.txt"), "inside\n").unwrap();
        std::fs::write(unrelated.join("secret.txt"), "nope\n").unwrap();
        std::fs::write(ssh.join("id_ed25519"), "KEY\n").unwrap();
        std::fs::write(keys.join("login.keychain-db"), "kc\n").unwrap();
        std::fs::write(app_data.join("control.token"), "tok\n").unwrap();
        std::fs::write(app_data.join("state.json"), "{}\n").unwrap();
        std::fs::write(app_data.join("events.jsonl"), "{}\n").unwrap();
        let git_ok = Command::new("git")
            .args(["-C", ws.to_str().unwrap(), "init"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        assert!(git_ok, "git init workspace");
        let cursor_dir = home.join(".cursor");
        std::fs::create_dir_all(&cursor_dir).unwrap();
        let cursor_mcp = cursor_dir.join("mcp.json");
        std::fs::write(&cursor_mcp, "{}\n").unwrap();
        let mcp = pi.join("mcp.json");
        std::fs::write(&mcp, "{}\n").unwrap();
        let rules = plans.join("RULES.yaml");
        std::fs::write(&rules, "v: 1\n").unwrap();
        let query = app_data.join("context/agent-a1.md");
        std::fs::create_dir_all(query.parent().unwrap()).unwrap();
        std::fs::write(&query, "query-body\n").unwrap();

        let spec = CrewSandboxSpec {
            workspace: &ws,
            home: &home,
            app_data: &app_data,
            plans_dir: &plans,
            query_file: &query,
            harness: "pi",
            context_dir: &app_data.join("context"),
            shortcut_id: "a1",
            run_tag: "live",
        };
        let profile = prepare_crew_sandbox(&spec).unwrap().expect("profile");
        let script = ws.join("probe.sh");
        std::fs::write(
            &script,
            r#"#!/bin/sh
set +e
name="$1"; shift
if "$@" >/dev/null 2>/dev/null; then
  echo "ALLOWED $name"
  exit 0
else
  echo "REFUSED $name"
  exit 1
fi
"#,
        )
        .unwrap();
        let mut perm = std::fs::metadata(&script).unwrap().permissions();
        perm.set_mode(0o755);
        std::fs::set_permissions(&script, perm).unwrap();

        let check = |name: &str, args: Vec<&str>, want_ok: bool| {
            let (rc, stdout, stderr) = run_probe(&profile, &script, &{
                let mut v = vec![name];
                v.extend(args);
                v
            });
            if want_ok {
                assert_eq!(rc, 0, "{name} rc={rc} out={stdout} err={stderr}");
                assert!(stdout.contains(&format!("ALLOWED {name}")), "{stdout}");
            } else {
                assert_ne!(rc, 0, "{name} should fail out={stdout} err={stderr}");
                assert!(
                    stdout.contains(&format!("REFUSED {name}"))
                        || stderr.to_ascii_lowercase().contains("not permitted")
                        || stderr.contains("Permission"),
                    "{name} out={stdout} err={stderr}"
                );
            }
        };

        let ws_out = ws.join("out.txt");
        let ws_out_s = ws_out.to_str().unwrap();
        let ws_ok = ws.join("ok.txt");
        check(
            "ws_write",
            vec!["sh", "-c", "printf hi > \"$1\"", "sh", ws_out_s],
            true,
        );
        check("ws_read", vec!["cat", ws_ok.to_str().unwrap()], true);
        check("query", vec!["cat", query.to_str().unwrap()], true);
        check(
            "git_status",
            vec!["/usr/bin/git", "-C", ws.to_str().unwrap(), "status"],
            true,
        );

        check("unrelated_read", vec!["cat", unrelated.join("secret.txt").to_str().unwrap()], false);
        check("unrelated_ls", vec!["ls", unrelated.to_str().unwrap()], false);
        check(
            "unrelated_write",
            vec!["sh", "-c", "printf x > \"$1\"", "sh", unrelated.join("x").to_str().unwrap()],
            false,
        );
        check("ssh_read", vec!["cat", ssh.join("id_ed25519").to_str().unwrap()], false);
        check(
            "ssh_write",
            vec!["sh", "-c", "printf x >> \"$1\"", "sh", ssh.join("id_ed25519").to_str().unwrap()],
            false,
        );
        check(
            "keychain",
            vec!["cat", keys.join("login.keychain-db").to_str().unwrap()],
            false,
        );
        check("token", vec!["cat", app_data.join("control.token").to_str().unwrap()], false);
        check(
            "token_write",
            vec!["sh", "-c", "printf x >> \"$1\"", "sh", app_data.join("control.token").to_str().unwrap()],
            false,
        );
        check("state", vec!["cat", app_data.join("state.json").to_str().unwrap()], false);
        check(
            "state_write",
            vec!["sh", "-c", "printf x >> \"$1\"", "sh", app_data.join("state.json").to_str().unwrap()],
            false,
        );
        check(
            "mcp_write",
            vec!["sh", "-c", "printf x >> \"$1\"", "sh", mcp.to_str().unwrap()],
            false,
        );
        check(
            "rules_write",
            vec!["sh", "-c", "printf x >> \"$1\"", "sh", rules.to_str().unwrap()],
            false,
        );
        let agent_bak = home.join(".pi/agent.bak");
        check(
            "pi_agent_rename",
            vec!["mv", pi.to_str().unwrap(), agent_bak.to_str().unwrap()],
            false,
        );
        check(
            "pi_session_write",
            vec![
                "sh",
                "-c",
                "printf x > \"$1\"",
                "sh",
                pi.join("sessions/s.json").to_str().unwrap(),
            ],
            true,
        );
        check(
            "events",
            vec!["cat", app_data.join("events.jsonl").to_str().unwrap()],
            false,
        );
        check(
            "git_hook_write",
            vec![
                "sh",
                "-c",
                "printf x > \"$1\"",
                "sh",
                ws.join(".git/hooks/pre-commit").to_str().unwrap(),
            ],
            false,
        );
        check(
            "git_config_write",
            vec![
                "sh",
                "-c",
                "printf x >> \"$1\"",
                "sh",
                ws.join(".git/config").to_str().unwrap(),
            ],
            false,
        );
        check(
            "cursor_mcp_write",
            vec![
                "sh",
                "-c",
                "printf x >> \"$1\"",
                "sh",
                cursor_mcp.to_str().unwrap(),
            ],
            false,
        );
        check(
            "osascript",
            vec!["/usr/bin/osascript", "-e", "return 1"],
            false,
        );
        check("open", vec!["/usr/bin/open", ws.to_str().unwrap()], false);
        let _ = std::fs::remove_dir_all(&base);
    }
}
