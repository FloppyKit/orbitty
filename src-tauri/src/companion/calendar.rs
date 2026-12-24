//! Read-only macOS EventKit calendar bridge. Never prompts on read.

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CalEvent {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub start_ts: f64,
    #[serde(default)]
    pub end_ts: f64,
    #[serde(default)]
    pub all_day: bool,
    #[serde(default)]
    pub calendar: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CalInfo {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub source: String,
}

pub fn clamp_days(days_ahead: i32) -> i32 {
    days_ahead.clamp(1, 7)
}

fn json_count(v: &Value, key: &str) -> u32 {
    v.get(key)
        .and_then(|n| n.as_u64().or_else(|| n.as_i64().and_then(|i| u64::try_from(i).ok())))
        .unwrap_or(0) as u32
}

fn events_from_value(v: &Value) -> Vec<CalEvent> {
    let Some(arr) = v.as_array() else {
        return Vec::new();
    };
    arr.iter()
        .filter_map(|row| serde_json::from_value::<CalEvent>(row.clone()).ok())
        .take(40)
        .collect()
}

fn calendars_from_value(v: &Value) -> Vec<CalInfo> {
    let Some(arr) = v.as_array() else {
        return Vec::new();
    };
    arr.iter()
        .filter_map(|row| serde_json::from_value::<CalInfo>(row.clone()).ok())
        .take(50)
        .collect()
}

pub fn parse_calendar_events_json(raw: &str) -> Vec<CalEvent> {
    let Ok(v) = serde_json::from_str::<Value>(raw) else {
        return Vec::new();
    };
    if v.is_array() {
        return events_from_value(&v);
    }
    v.get("events")
        .map(events_from_value)
        .unwrap_or_default()
}

pub fn parse_calendar_snapshot_json(raw: &str) -> (u32, u32, Vec<CalInfo>, Vec<CalEvent>) {
    let Ok(v) = serde_json::from_str::<Value>(raw) else {
        return (0, 0, Vec::new(), Vec::new());
    };
    if v.is_array() {
        return (0, 0, Vec::new(), events_from_value(&v));
    }
    (
        json_count(&v, "calendarCount"),
        json_count(&v, "sourceCount"),
        v.get("calendars")
            .map(calendars_from_value)
            .unwrap_or_default(),
        v.get("events")
            .map(events_from_value)
            .unwrap_or_default(),
    )
}

#[cfg(target_os = "macos")]
mod mac {
    use super::{
        clamp_days, parse_calendar_events_json, parse_calendar_snapshot_json, CalEvent, CalInfo,
    };
    use std::ffi::CStr;
    use std::os::raw::{c_char, c_int};

    extern "C" {
        fn orbitty_cal_status() -> *const c_char;
        fn orbitty_cal_request_access() -> c_int;
        fn orbitty_cal_events_json(days_ahead: c_int) -> *mut c_char;
        fn orbitty_cal_snapshot_json(days_ahead: c_int) -> *mut c_char;
        fn orbitty_cal_refresh();
        fn orbitty_cal_free(ptr: *mut c_char);
    }

    pub fn status() -> String {
        unsafe {
            let p = orbitty_cal_status();
            if p.is_null() {
                return "unavailable".into();
            }
            CStr::from_ptr(p).to_string_lossy().into_owned()
        }
    }

    pub fn request_access() -> bool {
        unsafe { orbitty_cal_request_access() != 0 }
    }

    pub fn refresh() {
        unsafe { orbitty_cal_refresh() }
    }

    pub fn events(days_ahead: i32) -> Vec<CalEvent> {
        let days = clamp_days(days_ahead);
        unsafe {
            let p = orbitty_cal_events_json(days);
            if p.is_null() {
                return Vec::new();
            }
            let raw = CStr::from_ptr(p).to_string_lossy().into_owned();
            orbitty_cal_free(p);
            parse_calendar_events_json(&raw)
        }
    }

    pub fn snapshot(days_ahead: i32) -> (u32, u32, Vec<CalInfo>, Vec<CalEvent>) {
        let days = clamp_days(days_ahead);
        unsafe {
            let p = orbitty_cal_snapshot_json(days);
            if p.is_null() {
                return (0, 0, Vec::new(), Vec::new());
            }
            let raw = CStr::from_ptr(p).to_string_lossy().into_owned();
            orbitty_cal_free(p);
            parse_calendar_snapshot_json(&raw)
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod mac {
    use super::{CalEvent, CalInfo};

    pub fn status() -> String {
        "unavailable".into()
    }

    pub fn request_access() -> bool {
        false
    }

    pub fn refresh() {}

    pub fn events(_days_ahead: i32) -> Vec<CalEvent> {
        Vec::new()
    }

    pub fn snapshot(_days_ahead: i32) -> (u32, u32, Vec<CalInfo>, Vec<CalEvent>) {
        (0, 0, Vec::new(), Vec::new())
    }
}

pub fn status() -> String {
    mac::status()
}

pub fn request_access() -> bool {
    mac::request_access()
}

pub fn refresh() {
    mac::refresh()
}

pub fn events(days_ahead: i32) -> Vec<CalEvent> {
    mac::events(days_ahead)
}

pub fn snapshot_json() -> serde_json::Value {
    let status = status();
    let (calendar_count, source_count, calendars, events) = if status == "authorized" {
        mac::snapshot(7)
    } else {
        (0, 0, Vec::new(), Vec::new())
    };
    serde_json::json!({
        "status": status,
        "calendarCount": calendar_count,
        "sourceCount": source_count,
        "calendars": calendars,
        "events": events,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_clamp_without_host_calendar() {
        assert_eq!(clamp_days(0), 1);
        assert_eq!(clamp_days(99), 7);
        assert_eq!(clamp_days(3), 3);
        let rows = parse_calendar_events_json(
            r#"[{"title":"Standup","startTs":1.0,"endTs":2.0,"allDay":false,"calendar":"Work"}]"#,
        );
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].title, "Standup");
        assert_eq!(rows[0].calendar, "Work");
        assert!(parse_calendar_events_json("nope").is_empty());
        assert!(parse_calendar_events_json("{}").is_empty());
        assert_eq!(parse_calendar_events_json("[]").len(), 0);
        let from_obj = parse_calendar_events_json(
            r#"{"calendarCount":2,"sourceCount":1,"events":[{"title":"Lunch","startTs":3.0,"endTs":4.0}]}"#,
        );
        assert_eq!(from_obj.len(), 1);
        assert_eq!(from_obj[0].title, "Lunch");
        let (n, m, cals, ev) = parse_calendar_snapshot_json(
            r#"{"calendarCount":3,"sourceCount":2,"events":[{"title":"Standup","startTs":1.0,"endTs":2.0}]}"#,
        );
        assert_eq!(n, 3);
        assert_eq!(m, 2);
        assert!(cals.is_empty());
        assert_eq!(ev.len(), 1);
        let named = parse_calendar_snapshot_json(
            r#"{"calendarCount":2,"sourceCount":1,"calendars":[{"title":"Home","source":"iCloud"},{"title":"Work","source":"iCloud"}],"events":[]}"#,
        );
        assert_eq!(named.0, 2);
        assert_eq!(named.2.len(), 2);
        assert_eq!(named.2[0].title, "Home");
        assert_eq!(named.2[0].source, "iCloud");
        assert!(named.3.is_empty());
        let old = parse_calendar_snapshot_json(r#"[{"title":"Old"}]"#);
        assert_eq!(old.0, 0);
        assert_eq!(old.1, 0);
        assert!(old.2.is_empty());
        assert_eq!(old.3.len(), 1);
        assert_eq!(old.3[0].title, "Old");
        let snap = snapshot_json();
        assert!(snap.get("status").is_some());
        assert!(snap.get("calendarCount").is_some());
        assert!(snap.get("sourceCount").is_some());
        assert!(snap.get("calendars").and_then(Value::as_array).is_some());
        assert!(snap.get("events").and_then(Value::as_array).is_some());
        let _ = events(7);
        refresh();
    }
}
