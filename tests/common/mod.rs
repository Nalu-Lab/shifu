//! Shared by the integration tests: `mod common;` in a test file. A folder, so Cargo does not build it as a test
//! binary of its own.
#![allow(dead_code)] // each test binary uses only part of this

use std::path::Path;
use std::process::Command;

/// An executable script (mode 755), written by a child process and never by this one. Tests run on several threads,
/// and each starts processes: a process started by one thread while another had the script open for writing keeps a
/// copy of that open file until it has become the command it runs. Linux refuses to run a file open for writing
/// ("Text file busy", ETXTBSY), so until then the script cannot be run.
///
/// The text goes to a temporary name beside `path` and is renamed into place, so a script that is rewritten while
/// something may run it is always seen whole, old or new.
pub fn write_script(path: &Path, text: impl AsRef<str>) {
    write_script_mode(path, text, 0o755);
}

/// `write_script` with the given permission bits.
pub fn write_script_mode(path: &Path, text: impl AsRef<str>, mode: u32) {
    let status = Command::new("/bin/sh")
        .args(["-c", "printf '%s' \"$2\" > \"$1.new.$$\" && chmod \"$3\" \"$1.new.$$\" && mv -f \"$1.new.$$\" \"$1\"", "sh"])
        .arg(path).arg(text.as_ref()).arg(format!("{mode:o}")).status().unwrap();
    assert!(status.success(), "could not write {}: {status}", path.display());
}

/// Keep the private server and ownership checks. The caller sets REAL_TMUX for every operation
/// except the failed capture, whose error must stay out of the CLI and sleep log.
pub fn tmux_without_capture(dir: &Path) -> std::path::PathBuf {
    let wrapper = dir.join("no-capture");
    write_script_mode(&wrapper, r#"#!/bin/sh
for arg do
    if [ "$arg" = capture-pane ]; then echo "private error" >&2; exit 1; fi
done
exec "$REAL_TMUX" "$@"
"#, 0o700);
    wrapper
}

/// `command` with an empty environment but for what any process needs to run, for a process a test starts that reads
/// the tests' settings or starts panes: a child test process, or a tmux server (whose panes get its environment).
/// Passed on: `PATH`; the temporary folder (`TMPDIR`, which `test_dir` builds on); and the locale (`LANG`, `LC_ALL`,
/// `LC_CTYPE`). `HOME` is `home`, a folder of the test's own. Not `SHELL`: tmux then runs pane commands with the
/// account's own shell, which the process counts in `tests/memory.rs` rely on (Ubuntu's `/bin/sh`, dash, would add a
/// process to each pane); a test whose child has Shifu open a terminal (`$SHELL -l`, else `/bin/zsh`, which Linux
/// runners lack) sets `SHELL` itself. Not `TMUX_TMPDIR`: a process that is to reach a tmux server is given that
/// server's own folder by its `TmuxServer` guard (`TmuxServer::env`). The test sets every Shifu setting (`SHIFU_*`)
/// itself, with paths in its own folders: nothing inherited from whoever ran the tests (a `SHIFU_TEST_JOB` naming one
/// of their files, say) reaches the child or a pane, which would act on it.
pub fn clean_env<'a>(command: &'a mut Command, home: &Path) -> &'a mut Command {
    command.env_clear();
    for name in ["PATH", "TMPDIR", "LANG", "LC_ALL", "LC_CTYPE"] {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    command.env("HOME", home)
}

/// Test folders and tmux servers that clean up after themselves.
pub mod test_dir;

/// A test's child process and fake agents, which act only with the socket and in the home the test made for them.
pub mod child;
