//! Shifu 的共用逻辑：命令行（`shifu`）和桌面应用（`app/src-tauri`）都用这些模块。

/// Fingerprint of this crate's `src/` (see `build.rs`). `shifu version` prints it; the desktop app compares it
/// with its own to notice a CLI built from other source.
pub const SOURCE: &str = env!("SHIFU_SOURCE");

pub mod actions;
pub mod app_session;
pub mod app_statusline;
pub mod added;
pub mod agent;
pub mod agents_spec;
pub mod ask_you;
pub mod bridge;
pub mod clis;
pub mod browser;
pub mod web;
pub mod codex_questions;
pub mod commands;
pub mod computer;
pub mod earlier;
pub mod end;
pub mod find;
pub mod hook;
pub mod inbox;
pub mod lang;
pub mod launch;
pub mod launch_failure;
pub mod memory;
pub mod menu;
pub mod node_runtime;
pub mod remote;
pub mod sidebar;
pub mod status;
pub mod sign;
pub mod sleep_log;
pub mod stage;
pub mod rest;
pub mod snooze;
pub mod supervision;
pub mod stepfun;
pub mod subprocess;
pub mod qwen;
pub mod read_grants;
pub mod record;
pub mod report;
pub mod tabs;
pub mod taskfile;
pub mod placement;
pub mod taskmode;
pub mod tmux;
pub mod topic;
pub mod user_agents;
pub mod workspace;

/// The integration tests' helpers (`tests/common/mod.rs`), for the unit tests here that run a script they write.
#[cfg(test)]
#[path = "../tests/common/mod.rs"]
mod test_common;
