mod common;
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Repo {
    dir: PathBuf,
    root: PathBuf,
}

impl Repo {
    fn new() -> Self {
        let dir = common::test_dir::root().join(format!(
            "shifu-workspace-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let root = dir.join("repo with 空格");
        fs::create_dir_all(&root).unwrap();
        git(&root, &["init", "-b", "main"]);
        git(&root, &["config", "user.name", "Fixture"]);
        git(&root, &["config", "user.email", "fixture@example.invalid"]);
        fs::write(root.join("src.txt"), "original\n").unwrap();
        fs::write(root.join(".gitignore"), "/target\n").unwrap();
        git(&root, &["add", "."]);
        git(&root, &["commit", "-m", "initial"]);
        Self { dir, root }
    }
    fn tree(&self, name: &str) -> PathBuf {
        let path = self.dir.join(name);
        json(
            &self.root,
            &[
                "create",
                name,
                path.to_str().unwrap(),
                "--goal",
                "修改指定文件",
                "--scope",
                "src.txt",
                "--json",
            ],
        );
        path
    }
}

impl Drop for Repo {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn git(cwd: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .current_dir(cwd)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

fn run(cwd: &Path, args: &[&str]) -> Output {
    // A home of its own: the shell running the tests may point SHIFU_HOME at a real one, whose recorded language
    // would change what these expectations read.
    let home = common::test_dir::root().join(format!("shifu-workspace-test-home-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    Command::new(env!("CARGO_BIN_EXE_shifu"))
        .arg("workspace")
        .args(args)
        .env("SHIFU_HOME", &home)
        .current_dir(cwd)
        .output()
        .unwrap()
}

fn json(cwd: &Path, args: &[&str]) -> Value {
    let out = run(cwd, args);
    assert!(
        out.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

#[test]
fn real_worktree_handoff_keeps_versions_and_references_without_copying_payloads() {
    let repo = Repo::new();
    fs::write(repo.root.join("src.txt"), "uncommitted main work\n").unwrap();
    fs::create_dir(repo.root.join("target")).unwrap();
    fs::write(repo.root.join("target/large.bin"), vec![1; 1024 * 1024]).unwrap();
    let tree = repo.tree("worker-a");
    assert_eq!(
        git(
            &repo.root,
            &["rev-parse", "--path-format=absolute", "--git-common-dir"]
        ),
        git(
            &tree,
            &["rev-parse", "--path-format=absolute", "--git-common-dir"]
        )
    );
    assert_eq!(
        fs::read_to_string(tree.join("src.txt")).unwrap(),
        "original\n"
    );
    assert!(!tree.join("target").exists());
    let initial = json(&tree, &["brief", "--json"]);
    assert_eq!(initial["task"]["goal"], "修改指定文件");
    assert_eq!(initial["task"]["scope"][0], "src.txt");
    assert_eq!(initial["branch"], "shifu/worker-a");
    assert_eq!(initial["head"], initial["task"]["base_commit"]);
    fs::write(tree.join("src.txt"), "agent A result\n").unwrap();
    json(
        &tree,
        &[
            "handoff",
            "--done",
            "已修改 src.txt",
            "--next",
            "检查行为，再提交",
            "--artifact",
            "src.txt",
            "--json",
        ],
    );
    let next = json(
        &repo.root,
        &["brief", "--path", tree.to_str().unwrap(), "--json"],
    );
    assert_eq!(next["task"]["done"], "已修改 src.txt");
    assert_eq!(next["task"]["next"], "检查行为，再提交");
    assert_eq!(next["task"]["artifacts"][0], "src.txt");
    assert!(
        next["changes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v.as_str().unwrap().contains("src.txt"))
    );
    assert_eq!(
        fs::read_to_string(repo.root.join("src.txt")).unwrap(),
        "uncommitted main work\n"
    );
    assert!(
        !String::from_utf8(run(&tree, &["brief"]).stdout)
            .unwrap()
            .contains("agent A result")
    );
    let listed = json(&repo.root, &["list", "--json"]);
    assert_eq!(listed.as_array().unwrap().len(), 2);
}

#[test]
fn list_shows_each_goal_and_marks_workspaces_nobody_registered() {
    let repo = Repo::new();
    repo.tree("recorded");
    let bare = repo.dir.join("bare");
    git(
        &repo.root,
        &["worktree", "add", "-q", "-b", "bare", bare.to_str().unwrap()],
    );

    let listed = json(&repo.root, &["list", "--json"]);
    let goal = |branch: &str| {
        listed
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["branch"] == branch)
            .unwrap()["goal"]
            .clone()
    };
    assert_eq!(goal("shifu/recorded"), "修改指定文件");
    assert!(goal("bare").is_null());

    let text = String::from_utf8(run(&repo.root, &["list"]).stdout).unwrap();
    let line = |branch: &str| {
        text.lines()
            .find(|l| l.split('\t').next() == Some(branch))
            .unwrap()
            .to_string()
    };
    assert!(line("shifu/recorded").ends_with("\t修改指定文件"));
    assert!(line("bare").ends_with("\t（没有任务记录）"));
    assert!(text.trim_end().ends_with("workspace init --goal … --scope … 补登记。"));
}

#[test]
fn reclamation_plan_preserves_dirty_unmerged_locked_and_ignored_work() {
    let repo = Repo::new();
    let clean = repo.tree("clean");
    let dirty = repo.tree("dirty");
    fs::write(dirty.join("draft.txt"), "keep this draft").unwrap();
    let ignored = repo.tree("ignored");
    fs::create_dir(ignored.join("target")).unwrap();
    fs::write(
        ignored.join("target/draft.txt"),
        "ignored is not disposable",
    )
    .unwrap();
    let unmerged = repo.tree("unmerged");
    fs::write(unmerged.join("src.txt"), "new feature").unwrap();
    git(&unmerged, &["add", "src.txt"]);
    git(&unmerged, &["commit", "-m", "unmerged feature"]);
    let locked = repo.tree("locked");
    git(&repo.root, &["worktree", "lock", locked.to_str().unwrap()]);
    let plan = json(&repo.root, &["plan", "--base", "main", "--json"]);
    let row = |path: &Path| {
        plan.as_array()
            .unwrap()
            .iter()
            .find(|r| r["path"].as_str() == path.canonicalize().unwrap().to_str())
            .unwrap()
    };
    assert_eq!(row(&clean)["disposition"], "review");
    for (path, reason) in [
        (&dirty, "changes"),
        (&ignored, "ignored-files"),
        (&unmerged, "unmerged"),
        (&locked, "locked"),
        (&repo.root, "primary"),
    ] {
        let r = row(path);
        assert_eq!(r["disposition"], "keep");
        assert!(
            r["reasons"].as_array().unwrap().iter().any(|v| v == reason),
            "{r}"
        );
    }
    assert_eq!(
        fs::read_to_string(ignored.join("target/draft.txt")).unwrap(),
        "ignored is not disposable"
    );
    assert_eq!(
        git(&repo.root, &["worktree", "list", "--porcelain"])
            .matches("worktree ")
            .count(),
        6
    );
}

#[test]
fn handoff_refuses_missing_task_and_paths_that_escape_the_workspace() {
    let repo = Repo::new();
    assert!(
        !run(&repo.root, &["handoff", "--done", "x", "--next", "y"])
            .status
            .success()
    );
    let invalid = run(
        &repo.root,
        &[
            "create",
            "bad",
            repo.dir.join("bad").to_str().unwrap(),
            "--goal",
            "x",
            "--scope",
            "../outside",
        ],
    );
    assert!(!invalid.status.success());
    assert!(!repo.dir.join("bad").exists());
    let tree = repo.tree("safe");
    fs::write(repo.dir.join("outside"), "secret").unwrap();
    let out = run(
        &tree,
        &[
            "handoff",
            "--done",
            "x",
            "--next",
            "y",
            "--artifact",
            "../outside",
        ],
    );
    assert!(!out.status.success());
    assert_eq!(json(&tree, &["brief", "--json"])["task"]["next"], "");
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(repo.dir.join("outside"), tree.join("outside-link")).unwrap();
        assert!(
            !run(
                &tree,
                &[
                    "handoff",
                    "--done",
                    "x",
                    "--next",
                    "y",
                    "--artifact",
                    "outside-link"
                ]
            )
            .status
            .success()
        );
    }
}

#[test]
fn invalid_base_and_unknown_options_never_create_a_workspace() {
    let repo = Repo::new();
    let dest = repo.dir.join("never");
    let args = [
        "create",
        "never",
        dest.to_str().unwrap(),
        "--goal",
        "x",
        "--scope",
        "src.txt",
        "--base",
        "nonexistent",
    ];
    assert!(!run(&repo.root, &args).status.success());
    assert!(!dest.exists());
    assert!(!run(&repo.root, &["plan", "--force"]).status.success());
    assert!(!run(&repo.dir, &["brief"]).status.success());
}

#[test]
fn source_workspaces_stay_outside_build_output_and_notes_remain_small() {
    let repo = Repo::new();
    let dest = repo.root.join("target/source");
    assert!(
        !run(
            &repo.root,
            &[
                "create",
                "nested",
                dest.to_str().unwrap(),
                "--goal",
                "x",
                "--scope",
                "src.txt"
            ]
        )
        .status
        .success()
    );
    assert!(!dest.exists());
    let tree = repo.tree("small");
    let huge = "x".repeat(17 * 1024);
    assert!(
        !run(&tree, &["handoff", "--done", &huge, "--next", "continue"])
            .status
            .success()
    );
    assert_eq!(json(&tree, &["brief", "--json"])["task"]["done"], "");
    let before = json(&tree, &["brief", "--json"])["head"].clone();
    fs::write(tree.join("src.txt"), "another version").unwrap();
    git(&tree, &["add", "src.txt"]);
    git(&tree, &["commit", "-m", "another version"]);
    let current = json(&tree, &["brief", "--json"]);
    assert_ne!(current["head"], before);
    assert_eq!(current["task"]["saved_head"], before);
    assert!(
        String::from_utf8(run(&tree, &["brief"]).stdout)
            .unwrap()
            .contains("提交已变化")
    );
}

#[test]
fn existing_checkout_can_keep_one_task_note_without_creating_a_new_worktree() {
    let repo = Repo::new();
    json(
        &repo.root,
        &[
            "init",
            "--goal",
            "接续现有任务",
            "--scope",
            "src.txt",
            "--json",
        ],
    );
    json(
        &repo.root,
        &[
            "handoff",
            "--done",
            "材料已看",
            "--next",
            "修复后检查",
            "--json",
        ],
    );
    let brief = json(&repo.root, &["brief", "--json"]);
    assert_eq!(brief["task"]["goal"], "接续现有任务");
    assert_eq!(brief["task"]["next"], "修复后检查");
    assert_eq!(git(&repo.root, &["status", "--porcelain"]), "");
    assert_eq!(
        json(&repo.root, &["list", "--json"])
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert!(
        !run(
            &repo.root,
            &["init", "--goal", "覆盖", "--scope", "src.txt"]
        )
        .status
        .success()
    );
    assert_eq!(
        json(&repo.root, &["brief", "--json"])["task"]["goal"],
        "接续现有任务"
    );
}

fn commit_all(tree: &Path, message: &str) {
    git(tree, &["add", "-A"]);
    git(tree, &["commit", "-q", "-m", message]);
}

fn ready(tree: &Path) {
    json(
        tree,
        &["handoff", "--done", "已提交", "--next", "等合并", "--ready", "--json"],
    );
}

fn today() -> String {
    let out = Command::new("date").arg("+%m-%d").output().unwrap();
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

impl Repo {
    fn scoped(&self, name: &str, scope: &str) -> (PathBuf, Output) {
        let path = self.dir.join(name);
        let out = run(
            &self.root,
            &[
                "create",
                name,
                path.to_str().unwrap(),
                "--goal",
                "并行修改",
                "--scope",
                scope,
                "--json",
            ],
        );
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        (path, out)
    }
    fn with_changelog(self) -> Self {
        fs::write(
            self.root.join("CHANGELOG.md"),
            // Not a day of any year: the older heading is never today's, on January 1 either.
            "# 改动记录\n\n说明。\n\n## 00-00\n\n- 旧条目\n",
        )
        .unwrap();
        commit_all(&self.root, "changelog");
        self
    }
}

#[test]
fn creating_a_workspace_warns_when_an_active_one_already_covers_the_same_files() {
    let repo = Repo::new();
    let (_a, _) = repo.scoped("style-a", "app/src");
    let (_b, out) = repo.scoped("style-b", "app/src/style.css");
    let warning = String::from_utf8_lossy(&out.stderr);
    assert!(warning.contains("shifu/style-a"), "{warning}");
    assert!(warning.contains("app/src"), "{warning}");
    let (_c, quiet) = repo.scoped("docs-c", "docs");
    assert!(quiet.stderr.is_empty(), "{}", String::from_utf8_lossy(&quiet.stderr));
}

#[test]
fn a_branch_that_landed_as_one_squashed_commit_counts_as_finished() {
    let repo = Repo::new();
    let (done, _) = repo.scoped("squashed", "src.txt");
    fs::write(done.join("src.txt"), "squashed work\n").unwrap();
    commit_all(&done, "work");
    // What a pull request merged with "squash" leaves behind: the same change as a new commit on main.
    git(&repo.root, &["merge", "-q", "--squash", "shifu/squashed"]);
    git(&repo.root, &["commit", "-q", "-m", "work (#1)"]);

    let (_next, out) = repo.scoped("follow-up", "src.txt");
    assert!(out.stderr.is_empty(), "{}", String::from_utf8_lossy(&out.stderr));

    let plan = json(&repo.root, &["plan", "--base", "main", "--json"]);
    let row = plan
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["branch"] == "shifu/squashed")
        .unwrap();
    assert!(
        !row["reasons"].as_array().unwrap().contains(&Value::from("unmerged")),
        "{row}"
    );

    // Work that main does not have yet is still reported.
    let (live, _) = repo.scoped("live", "docs");
    fs::write(live.join("src.txt"), "not on main\n").unwrap();
    commit_all(&live, "more");
    let plan = json(&repo.root, &["plan", "--base", "main", "--json"]);
    let row = plan.as_array().unwrap().iter().find(|r| r["branch"] == "shifu/live").unwrap();
    assert!(row["reasons"].as_array().unwrap().contains(&Value::from("unmerged")), "{row}");
}

#[test]
fn merge_lands_every_ready_branch_and_folds_their_changelog_notes_without_touching_main_edits() {
    let repo = Repo::new().with_changelog();
    let (a, _) = repo.scoped("feat-a", "a.txt");
    let (b, _) = repo.scoped("feat-b", "b.txt");
    let (c, _) = repo.scoped("feat-c", "c.txt");
    for (tree, file, note) in [(&a, "a.txt", "- 新增 A"), (&b, "b.txt", "- 新增 B")] {
        fs::write(tree.join(file), "work\n").unwrap();
        fs::create_dir_all(tree.join("changelog.d")).unwrap();
        let branch = git(tree, &["branch", "--show-current"]).replace('/', "-");
        fs::write(tree.join(format!("changelog.d/{branch}.md")), format!("{note}\n")).unwrap();
        commit_all(tree, file);
        ready(tree);
    }
    fs::write(c.join("c.txt"), "not ready\n").unwrap();
    commit_all(&c, "c");
    // Someone else's uncommitted edit in the main checkout must survive the merge.
    fs::write(repo.root.join("src.txt"), "uncommitted main work\n").unwrap();

    let report = json(&repo.root, &["merge", "--json"]);
    let merged: Vec<_> = report["merged"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
    assert_eq!(merged, ["shifu/feat-a", "shifu/feat-b"]);
    assert_eq!(report["main_updated"], true);
    assert!(repo.root.join("a.txt").exists() && repo.root.join("b.txt").exists());
    assert!(!repo.root.join("c.txt").exists());
    assert_eq!(fs::read_to_string(repo.root.join("src.txt")).unwrap(), "uncommitted main work\n");
    let log = fs::read_to_string(repo.root.join("CHANGELOG.md")).unwrap();
    let head = format!("## {}\n", today());
    let at = log.find(&head).expect("today's heading");
    assert!(at < log.find("## 00-00").unwrap());
    assert!(log[at..].contains("- 新增 A") && log[at..].contains("- 新增 B"), "{log}");
    assert!(!repo.root.join("changelog.d").join("shifu-feat-a.md").exists());
    // Running again finds nothing new to merge.
    let again = json(&repo.root, &["merge", "--json"]);
    assert!(again["merged"].as_array().unwrap().is_empty());
}

#[test]
fn a_merge_does_not_write_over_a_file_git_ignores_in_the_main_checkout() {
    let repo = Repo::new();
    fs::write(repo.root.join(".gitignore"), "notes.md\n").unwrap();
    commit_all(&repo.root, "ignore notes");
    fs::write(repo.root.join("notes.md"), "my own notes\n").unwrap();
    let (a, _) = repo.scoped("feat-a", "notes.md");
    fs::write(a.join("notes.md"), "the branch's\n").unwrap();
    git(&a, &["add", "-f", "notes.md"]);
    git(&a, &["commit", "-q", "-m", "notes"]);
    ready(&a);

    let report = json(&repo.root, &["merge", "--json"]);
    assert_eq!((&report["merged"][0], &report["main_updated"]), (&Value::from("shifu/feat-a"), &Value::from(false)));
    assert!(report["main_error"].as_str().unwrap().contains("notes.md"), "{report}");
    assert_eq!(fs::read_to_string(repo.root.join("notes.md")).unwrap(), "my own notes\n");
    // Moved out of the way, the same merge goes through.
    fs::rename(repo.root.join("notes.md"), repo.dir.join("kept.md")).unwrap();
    assert_eq!(json(&repo.root, &["merge", "--json"])["main_updated"], true);
    assert_eq!(fs::read_to_string(repo.root.join("notes.md")).unwrap(), "the branch's\n");
}

#[test]
fn a_merge_does_not_write_over_a_file_git_ignores_in_the_integration_workspace() {
    let repo = Repo::new();
    fs::write(repo.root.join(".gitignore"), "local.json\ncache\nsettings\n").unwrap();
    commit_all(&repo.root, "ignore local settings");
    let branch = |name: &str, files: &[&str]| {
        let (tree, _) = repo.scoped(name, files[0]);
        for file in files {
            fs::create_dir_all(tree.join(file).parent().unwrap()).unwrap();
            fs::write(tree.join(file), format!("from {name}\n")).unwrap();
        }
        git(&tree, &[&["add", "-f"][..], files].concat());
        git(&tree, &["commit", "-q", "-m", name]);
        tree
    };
    // This one will also conflict with the first, and is not tried further.
    let conflicting = branch("conflicting", &["first.txt", "local.json"]);
    ready(&branch("first", &["first.txt"]));
    let kept = PathBuf::from(json(&repo.root, &["merge", "--json"])["integration"].as_str().unwrap());
    // Kept there for the checks: a file, and a folder and a file where a branch has it the other way round.
    fs::write(kept.join("local.json"), "mine\n").unwrap();
    fs::create_dir(kept.join("cache")).unwrap();
    fs::write(kept.join("cache/notes.md"), "mine\n").unwrap();
    fs::write(kept.join("settings"), "mine\n").unwrap();
    let mine = || ["local.json", "cache/notes.md", "settings"].map(|file| fs::read_to_string(kept.join(file)).unwrap());
    ready(&conflicting);
    for (name, files) in [("same-file", &["local.json", "a.txt"][..]), ("a-file-for-a-folder", &["cache"]),
        ("a-folder-for-a-file", &["settings/one.json"]), ("beside", &["beside.txt"])] { ready(&branch(name, files)); }

    let report = json(&repo.root, &["merge", "--json"]);
    assert_eq!(mine(), ["mine\n"; 3]);
    assert_eq!(report["merged"], serde_json::json!(["shifu/beside"]), "{report}");
    let skipped = |branch: &str| report["would_overwrite"].as_array().unwrap().iter().find(|s| s["branch"] == branch).unwrap()["files"].clone();
    assert_eq!(skipped("shifu/same-file"), serde_json::json!(["local.json"]));
    assert_eq!(skipped("shifu/a-file-for-a-folder"), serde_json::json!(["cache"]));
    assert_eq!(skipped("shifu/a-folder-for-a-file"), serde_json::json!(["settings"]));
    assert_eq!((report["would_overwrite"].as_array().unwrap().len(), &report["main_updated"]), (3, &Value::from(true)));
    assert_eq!((&report["conflicts"][0]["branch"], &report["conflicts"][0]["files"]), (&"shifu/conflicting".into(), &serde_json::json!(["first.txt"])));
    assert!(git(&kept, &["status", "--porcelain"]).is_empty());
    let text = String::from_utf8(run(&repo.root, &["merge"]).stdout).unwrap();
    assert!(text.contains("shifu/same-file\tlocal.json"), "{text}");

    // Main itself has the file by now: the workspace is not moved to it.
    fs::write(repo.root.join("local.json"), "main's\n").unwrap();
    git(&repo.root, &["add", "-f", "local.json"]);
    git(&repo.root, &["commit", "-q", "-m", "track local.json"]);
    let out = run(&repo.root, &["merge"]);
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success() && said.contains("local.json") && said.contains(kept.to_str().unwrap()), "{out:?}");
    assert_eq!(mine(), ["mine\n"; 3]);
}

#[test]
fn a_merge_keeps_changes_in_the_integration_workspace_that_are_not_committed() {
    let repo = Repo::new();
    for file in ["beside.txt", "one.txt", "two.txt", "four.txt"] { fs::write(repo.root.join(file), "main\n").unwrap(); }
    commit_all(&repo.root, "files");
    for (name, file) in [("first", "one.txt"), ("clash", "one.txt"), ("second", "two.txt"), ("edited", "four.txt"), ("failing", "bad.txt"), ("third", "three.txt")] {
        let (tree, _) = repo.scoped(name, file);
        fs::write(tree.join(file), format!("from {name}\n")).unwrap();
        commit_all(&tree, name);
    }
    let merge = |branches: &[&str], check: &str| {
        let branches = branches.iter().flat_map(|name| ["--branch".to_string(), format!("shifu/{name}")]);
        let args: Vec<String> = ["merge".to_string()].into_iter().chain(branches).chain(["--check", check, "--json"].map(String::from)).collect();
        run(&repo.root, &args.iter().map(String::as_str).collect::<Vec<_>>())
    };
    let report = |out: &Output| -> Value { assert!(out.status.success(), "{out:?}"); serde_json::from_slice(&out.stdout).unwrap() };

    // While the first branch is checked, somebody changes two files there; nobody does so again.
    let changed = repo.dir.join("changed");
    let once = format!("test -e '{0}' || {{ touch '{0}'; echo mine > beside.txt; echo mine > four.txt; }}", changed.display());
    let done = report(&merge(&["first", "clash", "second", "edited"], &once));
    let kept = PathBuf::from(done["integration"].as_str().unwrap());
    let read = |tree: &Path, file: &str| fs::read_to_string(tree.join(file)).unwrap();
    assert_eq!(done["merged"], serde_json::json!(["shifu/first", "shifu/second"]), "{done}");
    assert_eq!((&done["conflicts"][0]["branch"], &done["conflicts"][0]["files"]), (&"shifu/clash".into(), &serde_json::json!(["one.txt"])));
    assert_eq!((&done["would_overwrite"][0]["branch"], &done["would_overwrite"][0]["files"]), (&"shifu/edited".into(), &serde_json::json!(["four.txt"])));
    assert_eq!([read(&kept, "beside.txt"), read(&kept, "four.txt")], ["mine\n"; 2]);
    assert_eq!(["one.txt", "two.txt", "four.txt", "beside.txt"].map(|file| read(&repo.root, file)), ["from first\n", "from second\n", "main\n", "main\n"]);

    // A check that fails: what is changed beside its branch stays, and the next branch is merged.
    git(&kept, &["checkout", "-q", "--", "."]);
    let done = report(&merge(&["failing", "third"], "test ! -e bad.txt || { echo mine > beside.txt; false; }"));
    assert_eq!((&done["check_failed"][0]["branch"], &done["merged"]), (&"shifu/failing".into(), &serde_json::json!(["shifu/third"])), "{done}");
    assert_eq!((read(&kept, "beside.txt").as_str(), kept.join("bad.txt").exists(), read(&repo.root, "three.txt").as_str()), ("mine\n", false, "from third\n"));
    // The next merge says what is in its way.
    let out = merge(&["failing"], "true");
    assert!(!out.status.success() && String::from_utf8_lossy(&out.stderr).contains(" M beside.txt"), "{out:?}");

    // In a file of that branch: the merge stops and says which.
    git(&kept, &["checkout", "-q", "--", "."]);
    let main = git(&repo.root, &["rev-parse", "main"]);
    let out = merge(&["failing"], "echo mine > bad.txt; echo the check said no; false");
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success() && ["shifu/failing", "bad.txt", "the check said no"].iter().all(|part| said.contains(part)), "{out:?}");
    assert_eq!((read(&kept, "bad.txt").as_str(), git(&repo.root, &["rev-parse", "main"])), ("mine\n", main));
}

/// `git merge --abort` cannot take back a conflict between a folder and a file.
#[test]
fn a_branch_that_changes_a_file_in_a_folder_that_is_gone_is_skipped_and_the_others_are_merged() {
    let repo = Repo::new();
    fs::create_dir(repo.root.join("docs")).unwrap();
    fs::write(repo.root.join("docs/a.md"), "main\n").unwrap();
    commit_all(&repo.root, "docs");
    let branch = |name: &str, change: &dyn Fn(&Path)| {
        let (tree, _) = repo.scoped(name, name);
        change(&tree);
        commit_all(&tree, name);
    };
    branch("a-link", &|tree| {
        fs::remove_dir_all(tree.join("docs")).unwrap();
        std::os::unix::fs::symlink("elsewhere", tree.join("docs")).unwrap();
    });
    branch("an-edit", &|tree| fs::write(tree.join("docs/a.md"), "edited\n").unwrap());
    branch("beside", &|tree| fs::write(tree.join("beside.txt"), "beside\n").unwrap());
    let done = json(&repo.root, &["merge", "--branch", "shifu/a-link", "--branch", "shifu/an-edit", "--branch", "shifu/beside", "--json"]);
    assert_eq!((&done["merged"], &done["conflicts"][0]["branch"]), (&serde_json::json!(["shifu/a-link", "shifu/beside"]), &"shifu/an-edit".into()), "{done}");
    assert!(done["conflicts"][0]["files"].as_array().unwrap().contains(&"docs/a.md".into()) && done["conflicts"][0]["detail"].as_str().unwrap().contains("CONFLICT"), "{done}");
    assert_eq!((git(&repo.dir.join("repo with 空格-integrate-wt"), &["status", "--porcelain"]).as_str(), fs::read_to_string(repo.root.join("beside.txt")).unwrap().as_str()), ("", "beside\n"));
}

/// A branch with a file of its own and a note for the changelog, ready to merge.
fn with_note(repo: &Repo, name: &str) -> PathBuf {
    let (tree, _) = repo.scoped(name, name);
    fs::write(tree.join(name), "work\n").unwrap();
    fs::create_dir_all(tree.join("changelog.d")).unwrap();
    fs::write(tree.join(format!("changelog.d/{name}.md")), format!("- Adds {name}\n")).unwrap();
    commit_all(&tree, name);
    ready(&tree);
    tree
}

#[test]
fn changelog_notes_go_only_into_a_changelog_that_is_as_committed() {
    let repo = Repo::new();
    // Also where Git is set to say nothing of files it does not track.
    git(&repo.root, &["config", "status.showUntrackedFiles", "no"]);
    fs::write(repo.root.join("CHANGELOG.md"), "# Changelog\n").unwrap();
    commit_all(&repo.root, "changelog");
    // The first branch's check changes the changelog.
    for name in ["first", "second"] { with_note(&repo, name); }
    let kept = repo.dir.join("repo with 空格-integrate-wt");
    let check = "test -e second || echo mine >> CHANGELOG.md";
    let done = json(&repo.root, &["merge", "--branch", "shifu/first", "--branch", "shifu/second", "--check", check, "--json"]);
    assert_eq!((&done["merged"], &done["would_overwrite"][0]["branch"]), (&serde_json::json!(["shifu/first"]), &"shifu/second".into()), "{done}");
    assert_eq!(done["would_overwrite"][0]["files"], serde_json::json!(["CHANGELOG.md"]));
    let log = fs::read_to_string(repo.root.join("CHANGELOG.md")).unwrap();
    assert!(log.contains("- Adds first") && !log.contains("Adds second") && !log.contains("mine"), "{log}");
    assert_eq!((fs::read_to_string(kept.join("CHANGELOG.md")).unwrap(), kept.join("second").exists()), (format!("{log}mine\n"), false));

    // One that git ignores, kept there for the checks, in a repository that has none; on most Macs also under this name.
    git(&kept, &["checkout", "-q", "--", "."]);
    git(&repo.root, &["rm", "-q", "CHANGELOG.md"]);
    fs::write(repo.root.join(".gitignore"), "CHANGELOG.md\nChangelog.md\n").unwrap();
    commit_all(&repo.root, "no changelog");
    json(&repo.root, &["merge", "--branch", "shifu/first", "--json"]);
    git(&kept, &["checkout", "-q", "--detach", "main"]);
    let plain = |name: &str| {
        let (tree, _) = repo.scoped(name, name);
        fs::write(tree.join(name), "work\n").unwrap();
        commit_all(&tree, name);
        ready(&tree);
    };
    for (name, file) in [("third", "CHANGELOG.md"), ("fourth", "Changelog.md")] {
        fs::write(kept.join(file), "mine\n").unwrap();
        plain(name);
        if kept.join("CHANGELOG.md").exists() {
            let done = json(&repo.root, &["merge", "--json"]);
            assert_eq!((&done["merged"], &done["would_overwrite"][0]["branch"]), (&serde_json::json!([format!("shifu/{name}")]), &"shifu/second".into()), "{done}");
            assert_eq!(done["would_overwrite"][0]["files"], serde_json::json!([file]));
        }
        assert_eq!(fs::read_to_string(kept.join(file)).unwrap(), "mine\n");
        fs::remove_file(kept.join(file)).unwrap();
    }
    // Not there, and git ignores the name: nothing is left behind for the next merge.
    let out = run(&repo.root, &["merge"]);
    assert!(!out.status.success() && String::from_utf8_lossy(&out.stderr).contains("CHANGELOG.md"), "{out:?}");
    assert!(!kept.join("CHANGELOG.md").exists() && repo.root.join("changelog.d").symlink_metadata().is_err());
}

#[test]
fn changelog_notes_do_not_go_through_links() {
    let link = |target: &Path, at: &Path| std::os::unix::fs::symlink(target, at).unwrap();
    let repo = Repo::new();
    fs::write(repo.root.join("CHANGELOG.md"), "# Changelog\n").unwrap();
    commit_all(&repo.root, "changelog");
    // A note that is a link to somebody's file, beside one that is none.
    let secret = repo.dir.join("secret.md");
    fs::write(&secret, "not for the repository\n").unwrap();
    let tree = with_note(&repo, "first");
    link(&secret, &tree.join("changelog.d/other.md"));
    commit_all(&tree, "a link");
    ready(&tree);
    assert_eq!(json(&repo.root, &["merge", "--json"])["merged"], serde_json::json!(["shifu/first"]));
    let log = fs::read_to_string(repo.root.join("CHANGELOG.md")).unwrap();
    assert!(log.contains("- Adds first") && !log.contains("not for the repository"), "{log}");
    assert_eq!(fs::read_link(repo.root.join("changelog.d/other.md")).unwrap(), secret);
    assert!(!repo.root.join("changelog.d/first.md").exists());

    // The changelog itself is one: the notes stay, and what it leads to is as it was.
    fs::remove_file(repo.root.join("CHANGELOG.md")).unwrap();
    link(&secret, &repo.root.join("CHANGELOG.md"));
    commit_all(&repo.root, "a linked changelog");
    with_note(&repo, "second");
    let main = git(&repo.root, &["rev-parse", "main"]);
    let out = run(&repo.root, &["merge"]);
    assert!(!out.status.success() && String::from_utf8_lossy(&out.stderr).contains("CHANGELOG.md"), "{out:?}");
    assert_eq!((fs::read_to_string(&secret).unwrap().as_str(), git(&repo.root, &["rev-parse", "main"])), ("not for the repository\n", main));

    // A workspace that leaves out the notes' folder merges and keeps them; one that leaves out the changelog makes no second one.
    let kept = repo.dir.join("repo with 空格-integrate-wt");
    fs::remove_file(repo.root.join("CHANGELOG.md")).unwrap();
    fs::write(repo.root.join("CHANGELOG.md"), "# Changelog\n").unwrap();
    commit_all(&repo.root, "an ordinary changelog");
    git(&kept, &["sparse-checkout", "set", "--no-cone", "/*", "!/CHANGELOG.md"]);
    let out = run(&repo.root, &["merge"]);
    assert!(!out.status.success() && !kept.join("CHANGELOG.md").exists(), "{out:?}");
    git(&kept, &["sparse-checkout", "set", "--no-cone", "/*", "!/changelog.d"]);
    assert_eq!(json(&repo.root, &["merge", "--json"])["merged"], serde_json::json!(["shifu/second"]));
    assert_eq!(fs::read_to_string(repo.root.join("changelog.d/second.md")).unwrap(), "- Adds second\n");
}

#[test]
fn a_git_that_cannot_try_a_merge_first_merges_only_where_no_ignored_file_is() {
    use std::os::unix::fs::PermissionsExt;
    let repo = Repo::new();
    for (name, file) in [("first", "one.txt"), ("clash", "one.txt"), ("second", "two.txt"), ("third", "three.txt"), ("fourth", "four.txt"), ("tracks", "target/result.txt")] {
        let (tree, _) = repo.scoped(name, file);
        fs::create_dir_all(tree.join(file).parent().unwrap()).unwrap();
        fs::write(tree.join(file), format!("from {name}\n")).unwrap();
        git(&tree, &["add", "-f", file]);
        commit_all(&tree, name);
    }
    // As Git before 2.38: it knows no `merge-tree --write-tree`.
    let old = repo.dir.join("old");
    fs::create_dir(&old).unwrap();
    fs::write(old.join("git"), "#!/bin/sh\ncase \" $* \" in *' merge-tree '*) echo 'usage: git merge-tree <base-tree> <branch1> <branch2>' >&2; exit 129;; esac\nPATH=${PATH#*:}\nexec git \"$@\"\n").unwrap();
    fs::set_permissions(old.join("git"), fs::Permissions::from_mode(0o755)).unwrap();
    let merge = |branches: &[&str], check: &str| {
        let branches = branches.iter().flat_map(|name| ["--branch".to_string(), format!("shifu/{name}")]);
        Command::new(env!("CARGO_BIN_EXE_shifu")).args(["workspace", "merge", "--json", "--check", check]).args(branches).current_dir(&repo.root)
            .env("SHIFU_HOME", &repo.dir).env("PATH", format!("{}:{}", old.display(), std::env::var("PATH").unwrap())).output().unwrap()
    };
    let kept = repo.dir.join("repo with 空格-integrate-wt");
    // A new workspace, then the one kept from that merge: nothing in there could be lost.
    for (branches, merged, conflicts) in [(&["first", "clash", "second"][..], serde_json::json!(["shifu/first", "shifu/second"]), 1), (&["third"], serde_json::json!(["shifu/third"]), 0)] {
        // The first branch's check changes a file that no branch has: taking the conflict back keeps that.
        let out = merge(branches, "test -e two.txt || echo mine > src.txt");
        assert!(out.status.success(), "{out:?}");
        let done: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!((&done["merged"], done["conflicts"].as_array().unwrap().len()), (&merged, conflicts), "{done}");
        if conflicts > 0 {
            assert_eq!((&done["conflicts"][0]["files"], fs::read_to_string(kept.join("src.txt")).unwrap().as_str()), (&serde_json::json!(["one.txt"]), "mine\n"));
            git(&kept, &["checkout", "-q", "--", "src.txt"]);
        }
    }
    // The first branch's check leaves a file there that Git ignores, and the next branch has one by that name.
    let main = git(&repo.root, &["rev-parse", "main"]);
    let out = merge(&["fourth", "tracks"], "mkdir -p target && echo mine > target/result.txt");
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success() && said.contains("2.38") && said.contains("git worktree remove"), "{out:?}");
    assert_eq!((fs::read_to_string(kept.join("target/result.txt")).unwrap().as_str(), git(&repo.root, &["rev-parse", "main"])), ("mine\n", main));
}

#[test]
fn merge_skips_conflicts_failed_checks_and_branches_changed_after_ready() {
    let repo = Repo::new();
    let (a, _) = repo.scoped("first", "src.txt");
    let (b, _) = repo.scoped("second", "src.txt");
    let (c, _) = repo.scoped("moved", "c.txt");
    let (d, _) = repo.scoped("broken", "d.txt");
    for (tree, text) in [(&a, "from A\n"), (&b, "from B\n")] {
        fs::write(tree.join("src.txt"), text).unwrap();
        commit_all(tree, "edit src");
        ready(tree);
    }
    fs::write(c.join("c.txt"), "v1\n").unwrap();
    commit_all(&c, "c1");
    ready(&c);
    fs::write(c.join("c.txt"), "v2\n").unwrap();
    commit_all(&c, "c2 after ready");
    fs::write(d.join("d.txt"), "bad\n").unwrap();
    commit_all(&d, "d");
    ready(&d);

    let report = json(&repo.root, &["merge", "--check", "! grep -q bad d.txt 2>/dev/null", "--json"]);
    let names = |k: &str| -> Vec<String> {
        report[k].as_array().unwrap().iter().map(|v| v["branch"].as_str().unwrap_or(v.as_str().unwrap_or("")).to_owned()).collect()
    };
    assert_eq!(report["merged"].as_array().unwrap().len(), 1);
    assert!(names("conflicts").iter().any(|n| n == "shifu/second") || names("conflicts").iter().any(|n| n == "shifu/first"));
    assert_eq!(report["conflicts"][0]["files"][0], "src.txt");
    assert_eq!(names("changed_after_ready"), ["shifu/moved"]);
    assert_eq!(names("check_failed"), ["shifu/broken"]);
    assert!(!repo.root.join("d.txt").exists());
    assert_eq!(git(&repo.root, &["status", "--porcelain"]), "");
}

#[test]
fn named_branches_can_be_merged_without_a_ready_mark() {
    let repo = Repo::new();
    git(&repo.root, &["branch", "old/feature"]);
    let old = repo.dir.join("old");
    git(&repo.root, &["worktree", "add", "-q", old.to_str().unwrap(), "old/feature"]);
    fs::write(old.join("old.txt"), "legacy\n").unwrap();
    commit_all(&old, "legacy");
    let report = json(&repo.root, &["merge", "--branch", "old/feature", "--json"]);
    assert_eq!(report["merged"][0], "old/feature");
    assert!(repo.root.join("old.txt").exists());
}

#[test]
fn the_exclude_file_is_only_added_to_and_a_changelog_that_does_not_read_is_left_alone() {
    let repo = Repo::new();
    let rules = repo.dir.join("private-rules.md");
    fs::write(&rules, "# rules\n").unwrap();
    git(&repo.root, &["config", "shifu.rules", rules.to_str().unwrap()]);
    fs::write(repo.root.join("AGENTS.md"), "theirs\n").unwrap();
    commit_all(&repo.root, "rules");
    let exclude = repo.root.join(".git/info/exclude");
    // Not UTF-8, with a line of its own already there, and no line end at the end.
    let theirs: &[u8] = b"caf\xe9/\r\n/CLAUDE.md\r\nnotes";
    fs::write(&exclude, theirs).unwrap();
    let (a, _) = repo.scoped("feat-a", "a.txt");
    assert_eq!(fs::read_to_string(a.join("AGENTS.md")).unwrap(), "theirs\n");
    assert!(fs::read_to_string(a.join("CLAUDE.md")).unwrap().contains(rules.to_str().unwrap()));
    let grown = [theirs, b"\n/AGENTS.md\n"].concat();
    assert_eq!(fs::read(&exclude).unwrap(), grown);
    repo.scoped("feat-b", "b.txt");
    assert_eq!(fs::read(&exclude).unwrap(), grown, "nothing twice");
    // One that cannot be read is not an empty one. Root reads it all the same.
    let mode = |mode: u32| fs::set_permissions(&exclude, std::os::unix::fs::PermissionsExt::from_mode(mode)).unwrap();
    mode(0o200);
    if fs::read(&exclude).is_err() {
        let failed = run(&repo.root, &["create", "feat-c", repo.dir.join("feat-c").to_str().unwrap(), "--goal", "c", "--scope", "c.txt"]);
        assert!(!failed.status.success() && String::from_utf8_lossy(&failed.stderr).contains("info/exclude"), "{failed:?}");
    }
    mode(0o644);
    assert_eq!(fs::read(&exclude).unwrap(), grown);
    // A changelog in another encoding: the merge says so, and it is as it was.
    let log: &[u8] = b"# Changelog\n\n## 2001-01-01\n\n- caf\xe9\n";
    fs::write(repo.root.join("CHANGELOG.md"), log).unwrap();
    commit_all(&repo.root, "changelog");
    let (d, _) = repo.scoped("feat-d", "d.txt");
    fs::write(d.join("d.txt"), "work\n").unwrap();
    fs::create_dir_all(d.join("changelog.d")).unwrap();
    fs::write(d.join("changelog.d/shifu-feat-d.md"), "- Adds D\n").unwrap();
    commit_all(&d, "d");
    ready(&d);
    let merged = run(&repo.root, &["merge", "--json"]);
    assert!(!merged.status.success() && String::from_utf8_lossy(&merged.stderr).contains("CHANGELOG.md"), "{merged:?}");
    assert_eq!(fs::read(repo.root.join("CHANGELOG.md")).unwrap(), log);
    assert_eq!(git(&repo.root, &["status", "--porcelain"]), "");
}

#[test]
fn changelog_notes_follow_the_existing_heading_style_and_new_workspaces_get_the_private_rules_pointer() {
    let repo = Repo::new();
    fs::write(
        repo.root.join("CHANGELOG.md"),
        "# Change log\n\n## Source update — 2001-01-01 (not in preview downloads)\n\n- old\n",
    )
    .unwrap();
    commit_all(&repo.root, "changelog");
    let rules = repo.dir.join("private-rules.md");
    fs::write(&rules, "# rules\n").unwrap();
    git(&repo.root, &["config", "shifu.rules", rules.to_str().unwrap()]);
    let (a, _) = repo.scoped("feat-a", "a.txt");
    let agents = fs::read_to_string(a.join("AGENTS.md")).unwrap();
    assert!(agents.contains(rules.to_str().unwrap()), "{agents}");
    assert!(fs::read_to_string(a.join("CLAUDE.md")).unwrap().contains(rules.to_str().unwrap()));
    // The pointer files stay out of commits.
    assert_eq!(git(&a, &["status", "--porcelain"]), "");
    fs::write(a.join("a.txt"), "work\n").unwrap();
    fs::create_dir_all(a.join("changelog.d")).unwrap();
    fs::write(a.join("changelog.d/shifu-feat-a.md"), "- 新增 A\n- Adds A\n").unwrap();
    commit_all(&a, "a");
    ready(&a);
    json(&repo.root, &["merge", "--json"]);
    let log = fs::read_to_string(repo.root.join("CHANGELOG.md")).unwrap();
    let out = Command::new("date").arg("+%Y-%m-%d").output().unwrap();
    let day = String::from_utf8(out.stdout).unwrap().trim().to_owned();
    let heading = format!("## Source update — {day} (not in preview downloads)\n\n- 新增 A\n- Adds A\n");
    assert!(log.contains(&heading), "{log}");
    assert!(log.find(&heading).unwrap() < log.find("2001-01-01").unwrap());
}
