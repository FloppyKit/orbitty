#[path = "companion.rs"]
mod root;
pub(crate) use root::*;
pub(crate) mod chars;
pub(crate) mod companion_backend;
pub(crate) mod companion_clear;
pub(crate) mod companion_tools;
pub(crate) mod brain;
pub(crate) mod calendar;
#[cfg(unix)]
pub(crate) mod companion_go;
#[cfg(unix)]
pub(crate) mod companion_policy;
#[cfg(unix)]
pub(crate) mod companion_todo;
pub(crate) mod mouth_archive;
pub(crate) mod mouth_blip;
pub(crate) mod key_redact;
pub(crate) mod keystore;
pub(crate) mod model_setup;
pub(crate) mod memory;
pub(crate) mod one_wire;
pub(crate) mod mouth_roll;
pub(crate) mod mouth_scan;
pub(crate) mod policy_guard;
#[cfg(unix)]
pub(crate) mod script_cmds;
pub(crate) mod talk;
/// GO-ORBITTY-THREAD-MIRROR: copy a local thread into one seat file.
#[cfg(unix)]
pub(crate) mod thread_mirror;
pub(crate) mod agent_chat;
