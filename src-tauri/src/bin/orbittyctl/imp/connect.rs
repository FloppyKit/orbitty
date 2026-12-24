//! `orbittyctl connect` — local zero-JSON MCP wiring. No control socket.

use super::parse::Opts;
use std::path::PathBuf;

#[path = "../../../agents/connect.rs"]
mod engine;

pub(crate) fn run(opts: &Opts) -> Result<String, String> {
    let words: Vec<&str> = opts.words.iter().map(String::as_str).collect();
    if words.first() != Some(&"connect") {
        return Err("usage: orbittyctl connect --detect | <target|all>".into());
    }
    let home = opts
        .home
        .as_ref()
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|h| !h.is_empty())
                .map(PathBuf::from)
        })
        .ok_or("connect: HOME unset")?;
    let mcp = engine::resolve_mcp_path(opts.mcp_path.as_deref());
    let detect = opts.detect || opts.list || words.len() == 1;
    if detect && words.len() > 1 {
        return Err("usage: orbittyctl connect --detect [--json] [--home PATH] [--mcp-path PATH]".into());
    }
    if detect {
        let report = engine::detect_report(&home, &mcp, None);
        if opts.json {
            return Ok(format!(
                "{}\n",
                serde_json::to_string_pretty(&report).unwrap_or_else(|_| "{}".into())
            ));
        }
        return Ok(engine::format_detect(&report));
    }
    let target = words.get(1).copied().unwrap_or("");
    if target.is_empty() {
        return Err(
            "usage: orbittyctl connect <target|all> [--dry-run] [--json] [--home PATH] [--mcp-path PATH]"
                .into(),
        );
    }
    let out = engine::apply_target(&home, &mcp, target, opts.dry_run)?;
    if opts.json {
        return Ok(format!(
            "{}\n",
            serde_json::to_string_pretty(&out).unwrap_or_else(|_| "{}".into())
        ));
    }
    Ok(engine::format_apply(&out))
}
