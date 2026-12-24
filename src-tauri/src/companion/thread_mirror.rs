//! GO-ORBITTY-THREAD-MIRROR (68). Copy new lines out of a local text thread
//! into one seat file. No window scrape, no login, no send.
//!
//! The seat file is `<app data>/chats/<seat>.jsonl`: one JSON object per line,
//! `{"role":"mirror","text":"…"}`, mode 0600. The appends are the whole
//! contract — nothing here writes `state.json` and nothing here touches
//! `companion.turns`. A later GO shows this file; this one only fills it.
//!
//! A source is a local thing only: an absolute file path, a local Unix socket
//! path, or `127.0.0.1:port`. A URL is refused (`https://`, `http://`, and
//! every other scheme) and so is a clip of a secret key.

use serde::Serialize;
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use tauri::Manager;

pub const FLAG: &str = "thread_mirror";

/// The one line `thread pull` answers while the flag is off.
pub const OFF_LINE: &str = "thread_mirror off";

/// App-data folder the seat files live in.
pub const CHATS_DIR: &str = "chats";

/// `role` on every row this module writes. A reader can tell a mirrored line
/// from a real turn without guessing.
pub const ROLE: &str = "mirror";

/// Where the lines come from. Both kinds are local; there is no remote one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// An absolute path: a text file, or a local Unix socket.
    Path(PathBuf),
    /// `127.0.0.1:port` — a localhost TCP port, port only, host fixed.
    Port(u16),
}

impl Source {
    /// Human label, and the `source` field of a `Pull`.
    pub fn label(&self) -> String {
        match self {
            Source::Path(p) => p.display().to_string(),
            Source::Port(p) => format!("127.0.0.1:{p}"),
        }
    }
}

/// Accept a local source. Refuse a URL of any scheme, a relative path, and
/// anything carrying a key clip (`nsec`).
pub fn source_ok(s: &str) -> Result<Source, String> {
    let t = s.trim();
    if t.is_empty() {
        return Err("thread pull needs --source <value>".to_string());
    }
    let low = t.to_ascii_lowercase();
    // A secret key must never become a source, a path, or an error line.
    if low.contains("nsec") {
        return Err("source refused: that carries a key (nsec)".to_string());
    }
    // Every scheme, not only https and http: a URL is not a local source.
    if low.contains("://") {
        return Err(format!(
            "source refused: {t:?} is a URL — a local path, a socket, or 127.0.0.1:port"
        ));
    }
    if let Some(rest) = low.strip_prefix("127.0.0.1:") {
        let port: u16 = rest
            .parse()
            .map_err(|_| format!("source refused: {t:?} is not 127.0.0.1:port"))?;
        if port == 0 {
            return Err("source refused: port 0".to_string());
        }
        return Ok(Source::Port(port));
    }
    if t.starts_with('/') {
        return Ok(Source::Path(PathBuf::from(t)));
    }
    Err(format!(
        "source refused: {t:?} is not absolute — a local path, a socket, or 127.0.0.1:port"
    ))
}

/// A seat id is a file stem: lowercase, digits, `_`, `-`, bounded.
fn seat_ok(seat: &str) -> Result<String, String> {
    let s = seat.trim();
    if s.is_empty() {
        return Err("thread pull needs --seat <id>".to_string());
    }
    if s.len() > 64 {
        return Err("seat refused: longer than 64 characters".to_string());
    }
    if !s
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(format!(
            "seat refused: {s:?} — letters, digits, _ and - only (it is a file name)"
        ));
    }
    Ok(s.to_string())
}

/// Pure: which of `incoming` are not in `already`, and not repeated inside
/// the same batch. `seat_file` names the seat the answer is for; nothing here
/// opens it (the caller does the read and the write).
pub fn append_new(seat_file: &Path, incoming: &[String], already: &[String]) -> Vec<String> {
    let _ = seat_file;
    let mut seen: Vec<&str> = already.iter().map(String::as_str).collect();
    let mut out = Vec::new();
    for line in incoming {
        if seen.iter().any(|s| *s == line.as_str()) {
            continue;
        }
        seen.push(line.as_str());
        out.push(line.clone());
    }
    out
}

/// What one `thread pull` did. Serialized straight into the socket reply.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Pull {
    /// The flag as it was read. Off means the reader did not run.
    pub on: bool,
    pub seat: String,
    pub source: String,
    /// The seat file this pull was for (may not exist).
    pub file: String,
    /// Lines the source handed over (0 when the flag is off).
    pub read: usize,
    /// Lines appended to the seat file.
    pub written: usize,
    /// The lines that landed, or `["thread_mirror off"]`.
    pub lines: Vec<String>,
}

/// `<app data>/chats` — the folder the seat files live in. Not created here.
pub fn chats_dir(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_data_dir()
        .map(|d| d.join(CHATS_DIR))
        .map_err(|e| format!("app data dir: {e}"))
}

/// True when the flag is on. Off: one line, and the source is never opened.
pub fn pull(app: &tauri::AppHandle, seat: &str, source: &str) -> Result<Pull, String> {
    let chats = chats_dir(app)?;
    let on = crate::flags::on(app, FLAG);
    pull_at(&chats, seat, source, on)
}

/// The same pull with the folder and the flag passed in, so a test needs no
/// app handle. Everything real happens here.
pub(crate) fn pull_at(
    chats: &Path,
    seat: &str,
    source: &str,
    on: bool,
) -> Result<Pull, String> {
    let seat = seat_ok(seat)?;
    let file = chats.join(format!("{seat}.jsonl"));
    // Off first: a bad source still answers the one line, and nothing is read.
    if !on {
        return Ok(Pull {
            on: false,
            seat,
            source: source.trim().to_string(),
            file: file.display().to_string(),
            read: 0,
            written: 0,
            lines: vec![OFF_LINE.to_string()],
        });
    }
    let src = source_ok(source)?;
    let incoming = read_source(&src)?;
    let already = seat_texts(&file);
    let new = append_new(&file, &incoming, &already);
    if !new.is_empty() {
        append_lines(&file, &new)?;
    }
    Ok(Pull {
        on: true,
        seat,
        source: src.label(),
        file: file.display().to_string(),
        read: incoming.len(),
        written: new.len(),
        lines: new,
    })
}

/// The source's lines. A missing file is an error and creates nothing.
fn read_source(src: &Source) -> Result<Vec<String>, String> {
    match src {
        Source::Path(p) => {
            let meta = fs::metadata(p).map_err(|e| format!("source {}: {e}", p.display()))?;
            if meta.is_dir() {
                return Err(format!("source {}: is a directory", p.display()));
            }
            if is_socket(&meta) {
                let s = std::os::unix::net::UnixStream::connect(p)
                    .map_err(|e| format!("source {}: {e}", p.display()))?;
                s.set_nonblocking(true)
                    .map_err(|e| format!("source {}: {e}", p.display()))?;
                return read_buffered(s, &p.display().to_string());
            }
            let bytes = fs::read(p).map_err(|e| format!("source {}: {e}", p.display()))?;
            Ok(lines_of(&String::from_utf8_lossy(&bytes)))
        }
        Source::Port(port) => {
            let addr = std::net::SocketAddr::from(([127, 0, 0, 1], *port));
            // A dead port refuses at once; the timeout only stops a wedged one.
            let s = std::net::TcpStream::connect_timeout(&addr, std::time::Duration::from_millis(500))
                .map_err(|e| format!("source 127.0.0.1:{port}: {e}"))?;
            s.set_nonblocking(true)
                .map_err(|e| format!("source 127.0.0.1:{port}: {e}"))?;
            read_buffered(s, &format!("127.0.0.1:{port}"))
        }
    }
}

fn is_socket(meta: &fs::Metadata) -> bool {
    use std::os::unix::fs::FileTypeExt;
    meta.file_type().is_socket()
}

/// Whatever is buffered now. Never waits for more: EOF or `WouldBlock` ends it.
fn read_buffered<R: Read>(mut r: R, label: &str) -> Result<Vec<String>, String> {
    let mut out: Vec<u8> = Vec::new();
    let mut buf = [0u8; 8192];
    loop {
        match r.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => out.extend_from_slice(&buf[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(format!("source {label}: {e}")),
        }
    }
    Ok(lines_of(&String::from_utf8_lossy(&out)))
}

/// Text → lines. Blank lines are not a thread line, so they are dropped.
fn lines_of(text: &str) -> Vec<String> {
    text.lines()
        .map(|l| l.trim_end_matches(['\r', ' ', '\t']).to_string())
        .filter(|l| !l.is_empty())
        .collect()
}

/// The texts already in the seat file, oldest first. A row that is not one of
/// ours is skipped rather than counted.
fn seat_texts(file: &Path) -> Vec<String> {
    let Ok(raw) = fs::read_to_string(file) else {
        return Vec::new();
    };
    raw.lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .filter_map(|v| v.get("text").and_then(|t| t.as_str()).map(str::to_string))
        .collect()
}

fn ensure_dir(dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| format!("mkdir {}: {e}", dir.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
    }
    Ok(())
}

/// Append the lines as JSON rows. The file is 0600, created if needed.
fn append_lines(file: &Path, lines: &[String]) -> Result<(), String> {
    if let Some(dir) = file.parent() {
        ensure_dir(dir)?;
    }
    let mut opts = OpenOptions::new();
    opts.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts
        .open(file)
        .map_err(|e| format!("open {}: {e}", file.display()))?;
    restrict_0600(file);
    for line in lines {
        let row = serde_json::json!({ "role": ROLE, "text": line });
        let text = serde_json::to_string(&row).map_err(|e| format!("row: {e}"))?;
        writeln!(f, "{text}").map_err(|e| format!("write {}: {e}", file.display()))?;
    }
    f.sync_all()
        .map_err(|e| format!("sync {}: {e}", file.display()))?;
    Ok(())
}

fn restrict_0600(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    let _ = path;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(label: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "orbitty-thread-mirror-{label}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    /// Every file under `dir`, relative to it. Used to prove that one pull
    /// writes one file and nothing else (no turn log, no state).
    fn files_under(dir: &Path) -> Vec<String> {
        let mut out = Vec::new();
        let mut stack = vec![dir.to_path_buf()];
        while let Some(d) = stack.pop() {
            let Ok(rd) = fs::read_dir(&d) else { continue };
            for ent in rd.flatten() {
                let p = ent.path();
                if p.is_dir() {
                    stack.push(p);
                } else {
                    out.push(
                        p.strip_prefix(dir)
                            .unwrap_or(&p)
                            .display()
                            .to_string(),
                    );
                }
            }
        }
        out.sort();
        out
    }

    fn rows(file: &Path) -> Vec<serde_json::Value> {
        fs::read_to_string(file)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    #[test]
    fn two_new_lines_land_once() {
        let root = scratch("land");
        let src = root.join("thread.txt");
        fs::write(&src, "hi\n\nsecond\n").unwrap();
        let appdata = root.join("appdata");
        let chats = appdata.join("chats");
        let p = pull_at(&chats, "seat-a", &src.display().to_string(), true).unwrap();
        assert!(p.on);
        assert_eq!(p.read, 2);
        assert_eq!(p.written, 2);
        assert_eq!(p.lines, vec!["hi".to_string(), "second".to_string()]);

        let seat = chats.join("seat-a.jsonl");
        let got = rows(&seat);
        assert_eq!(got.len(), 2);
        assert_eq!(got[0]["role"], "mirror");
        assert_eq!(got[0]["text"], "hi");
        assert_eq!(got[1]["text"], "second");
        // Only the seat file under the app data: no state.json, no
        // companion.turns, nothing else written beside it.
        assert_eq!(files_under(&appdata), vec!["chats/seat-a.jsonl".to_string()]);
        let dir_mode = {
            use std::os::unix::fs::PermissionsExt;
            fs::metadata(&chats).unwrap().permissions().mode() & 0o777
        };
        assert_eq!(dir_mode, 0o700, "chats dir is 0700");
        let mode = {
            use std::os::unix::fs::PermissionsExt;
            fs::metadata(&seat).unwrap().permissions().mode() & 0o777
        };
        assert_eq!(mode, 0o600, "seat file is 0600");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn second_pull_adds_nothing() {
        let root = scratch("again");
        let src = root.join("thread.txt");
        fs::write(&src, "one\ntwo\n").unwrap();
        let chats = root.join("chats");
        let first = pull_at(&chats, "seat-b", &src.display().to_string(), true).unwrap();
        assert_eq!(first.written, 2);
        let seat = chats.join("seat-b.jsonl");
        let before = fs::read_to_string(&seat).unwrap();

        let again = pull_at(&chats, "seat-b", &src.display().to_string(), true).unwrap();
        assert_eq!(again.read, 2, "the source is still read");
        assert_eq!(again.written, 0, "nothing new lands");
        assert!(again.lines.is_empty());
        assert_eq!(fs::read_to_string(&seat).unwrap(), before);

        // One fresh line on the end is the only one that lands.
        fs::write(&src, "one\ntwo\nthree\n").unwrap();
        let third = pull_at(&chats, "seat-b", &src.display().to_string(), true).unwrap();
        assert_eq!(third.written, 1);
        assert_eq!(third.lines, vec!["three".to_string()]);
        assert_eq!(rows(&seat).len(), 3);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_url_is_refused() {
        assert!(source_ok("https://example.com/t").is_err());
        assert!(source_ok("http://127.0.0.1:9/t").is_err());
        assert!(source_ok("relative/thread.txt").is_err());
        assert!(source_ok("nsec1qqqqqqqq").is_err());
        assert!(source_ok("/tmp/thread.txt").is_ok());
        assert!(source_ok("127.0.0.1:9000").is_ok());
        assert!(source_ok("127.0.0.1:notaport").is_err());
        assert!(source_ok("").is_err());

        let root = scratch("url");
        let chats = root.join("chats");
        let err = pull_at(&chats, "seat-c", "https://example.com/t", true).unwrap_err();
        assert!(err.contains("URL"), "{err}");
        assert!(!chats.join("seat-c.jsonl").exists(), "nothing written");
        // A seat id is a file name, so a path is not a seat.
        assert!(pull_at(&chats, "../seat", "/tmp/thread.txt", true).is_err());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_missing_file_writes_nothing() {
        let root = scratch("missing");
        let src = root.join("nope.txt");
        let chats = root.join("chats");
        let err = pull_at(&chats, "seat-d", &src.display().to_string(), true).unwrap_err();
        assert!(err.contains("source"), "{err}");
        assert!(!src.exists(), "the source is not created");
        assert!(!chats.join("seat-d.jsonl").exists(), "no seat file");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn flag_off_does_not_read() {
        let root = scratch("off");
        let chats = root.join("chats");
        // A directory as the source: any read attempt would fail. The off
        // answer proves the reader never opened it.
        let dir = root.display().to_string();
        let off = pull_at(&chats, "seat-e", &dir, false).unwrap();
        assert!(!off.on);
        assert_eq!(off.read, 0);
        assert_eq!(off.written, 0);
        assert_eq!(off.lines, vec![OFF_LINE.to_string()]);
        assert!(!chats.join("seat-e.jsonl").exists(), "no seat file, no dir");

        // The same source with the flag on does fail: off really is off.
        assert!(pull_at(&chats, "seat-e", &dir, true).is_err());
        // A refused source still answers the one line while the flag is off.
        let off = pull_at(&chats, "seat-e", "https://example.com/t", false).unwrap();
        assert_eq!(off.lines, vec![OFF_LINE.to_string()]);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn append_new_is_pure() {
        let seat = Path::new("/tmp/seat.jsonl");
        let incoming = vec![
            "a".to_string(),
            "b".to_string(),
            "a".to_string(),
        ];
        let already = vec!["a".to_string()];
        assert_eq!(
            append_new(seat, &incoming, &already),
            vec!["b".to_string()],
            "already-there and in-batch repeats are dropped"
        );
        assert!(append_new(seat, &[], &already).is_empty());
        assert_eq!(
            append_new(seat, &["c".to_string()], &[]),
            vec!["c".to_string()]
        );
    }
}
