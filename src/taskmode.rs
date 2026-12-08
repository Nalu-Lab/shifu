//! A task's mode (Eddie, 2026-12-08: "one is light weight as before and one is the team"). Each task in the app's
//! `tasks.json` may carry `"mode": "team"`; anything else, and no mode at all, is Simple. Simple is Shifu as it was
//! before 0.4.17: no lead, no automatic report back after `shifu tell`, no lead told at start, no lead mark in
//! `shifu status`. Team turns those on. `shifu tell`, `ask`, `read` and `status` work in both, by hand.
//!
//! Every team behaviour asks here, in the CLI and in the app's backend; the app's frontend has the same rule in
//! `isTeam` (app/src/tasks.ts).
//!
//! The pinned roles' and resident bots' tasks (`<home>/pm`, `<home>/daily`, `<home>/bots/<bot>`) are always Simple:
//! they are one conversation each with rows of their own, which have no mode switch. A `"team"` stored there is
//! not honoured, and the app never stores one (it reads it as no mode).

use serde_json::Value;
use std::path::Path;

/// The stored value that turns Team mode on.
pub const TEAM: &str = "team";

/// Whether a task with this stored `mode` works as a team. Only `"team"` does; a task with no mode is Simple.
pub fn is_team_mode(mode: Option<&str>) -> bool {
    mode == Some(TEAM)
}

/// Whether `project` is one of Shifu's own folders under `home`: a pinned role's or a resident bot's.
pub fn is_own_dir(home: &Path, project: &str) -> bool {
    let project = Path::new(project);
    let real = home.canonicalize().ok();
    [Some(home), real.as_deref()].into_iter().flatten().any(|home| {
        project == home.join("pm") || project == home.join("daily") || project.parent() == Some(&home.join("bots"))
    })
}

/// Whether a task with this stored `mode`, in `project`, works as a team, for the task list in `home`.
pub fn is_team_task(home: &Path, mode: Option<&str>, project: &str) -> bool {
    is_team_mode(mode) && !is_own_dir(home, project)
}

/// `is_team_task` for a task entry read loosely from the `tasks.json` in `home`.
pub fn is_team_in(home: &Path, task: &Value) -> bool {
    is_team_task(home, task.get("mode").and_then(Value::as_str), task.get("project").and_then(Value::as_str).unwrap_or(""))
}

/// `is_team_in` for this Shifu's own task list.
pub fn is_team(task: &Value) -> bool {
    is_team_in(&crate::agent::shifu_home(), task)
}

/// A typed reader's `mode` field: a string is kept, anything else (a number, `true`, `null`) reads as no mode, so
/// a stray value makes that task Simple instead of making the whole task file unreadable.
pub fn loose<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    let value: Value = serde::Deserialize::deserialize(d)?;
    Ok(value.as_str().map(str::to_string))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_team_is_team_and_no_mode_is_simple() {
        assert!(is_team(&serde_json::json!({"mode": "team"})));
        for task in [serde_json::json!({}), serde_json::json!({"mode": "simple"}), serde_json::json!({"mode": null}), serde_json::json!({"mode": "Team"}), serde_json::json!({"mode": true})] {
            assert!(!is_team(&task), "{task}");
        }
        assert!(!is_team_mode(None));
    }

    #[test]
    fn a_pinned_role_or_resident_bot_is_never_team() {
        let home = Path::new("/h");
        let team = |project: &str| is_team_in(home, &serde_json::json!({"mode": "team", "project": project}));
        for own in ["/h/pm", "/h/daily", "/h/bots/cat"] {
            assert!(is_own_dir(home, own), "{own}");
            assert!(!team(own), "{own}");
        }
        for work in ["/w/app", "/h/pm/sub", "/h/bots", "/h/bots/cat/sub", "/h/other"] {
            assert!(!is_own_dir(home, work), "{work}");
            assert!(team(work), "{work}");
        }
    }

    #[test]
    fn a_typed_reader_takes_any_mode_value_and_only_keeps_a_string() {
        #[derive(serde::Deserialize)]
        struct Entry {
            #[serde(default, deserialize_with = "loose")]
            mode: Option<String>,
        }
        let read = |text: &str| serde_json::from_str::<Entry>(text).unwrap().mode;
        assert_eq!(read(r#"{"mode":"team"}"#).as_deref(), Some("team"));
        for text in [r#"{"mode":true}"#, r#"{"mode":1}"#, r#"{"mode":null}"#, r#"{"mode":{}}"#, "{}"] {
            assert_eq!(read(text), None, "{text}");
        }
    }
}
