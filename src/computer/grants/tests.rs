use super::*;

fn temp(name: &str) -> PathBuf {
    let dir = crate::test_common::test_dir::root().join(format!("shifu-grants-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    dir
}

/// 2026-12-07T09:30:00.123Z
fn noon() -> SystemTime { UNIX_EPOCH + Duration::from_millis(1_796_635_800_123) }

fn me(name: &str) -> Caller { Caller { name: name.into(), key: name.into() } }

/// The launch secret of the process called `who` in a test.
fn tk(who: &str) -> String { sha256_hex(&format!("launch secret of {who}")) }

fn ask(apps: &[&str], foreground: bool) -> Ask {
    Ask { apps: apps.iter().map(|a| a.to_string()).collect(), foreground, menubar: false, duration: DEFAULT_DURATION, reason: "fill in the form".into() }
}

fn id_of(response: &Value) -> String { response["result"]["requestId"].as_str().unwrap().to_string() }

/// Every file under `dir`, with its text.
fn files(dir: &Path) -> Vec<(PathBuf, String)> {
    let mut out = Vec::new();
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() { out.extend(files(&path)); } else { out.push((path.clone(), String::from_utf8_lossy(&fs::read(&path).unwrap()).into_owned())); }
    }
    out
}

#[test]
fn a_request_and_its_grant_keep_only_the_launch_tokens_hash() {
    let dir = temp("token");
    let token = tk("claude-a");
    let response = request(&dir, &me("claude-a"), &token, Some("task-1"), &ask(&["com.apple.TextEdit"], false), noon()).unwrap();
    assert!(!response.to_string().contains(token.as_str()), "the token is printed");
    let stored: Value = serde_json::from_str(&fs::read_to_string(dir.join(REQUESTS).join(format!("{}.json", id_of(&response)))).unwrap()).unwrap();
    assert_eq!(stored["tokenSha256"], sha256_hex(&token));
    assert_eq!((&stored["conversation"], &stored["task"], &stored["apps"], &stored["foreground"], &stored["durationSeconds"], &stored["createdAt"]),
        (&json!("claude-a"), &json!("task-1"), &json!(["com.apple.TextEdit"]), &json!(false), &json!(7200), &json!("2026-12-07T09:30:00.123Z")));
    // The person's view has no hash either; the approved grant keeps only the hash.
    let listed = list_requests(&dir, noon());
    assert_eq!(listed.len(), 1);
    assert!(listed[0]["tokenSha256"].is_null());
    let grant = approve(&dir, &id_of(&response), noon()).unwrap();
    assert!(grant["tokenSha256"].is_null(), "the app is shown the hash");
    // The token itself is in no file at all, and there is no token folder.
    assert!(files(&dir).iter().all(|(_, text)| !text.contains(token.as_str())), "the token was written down");
    assert!(!dir.join("tokens").exists());
    assert!(dir.join(GRANTS).join(format!("{}.json", &sha256_hex(&token)[..32])).exists());
    // Not a launch token: nothing is asked.
    assert!(request(&dir, &me("claude-a"), "not a token", None, &ask(&["com.apple.TextEdit"], false), noon()).is_err());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn an_approved_grant_is_bound_to_the_stop_generation_and_a_stop_voids_it_for_good() {
    let dir = temp("generation");
    record::stop_all(&dir, noon()).unwrap();
    record::resume(&dir, noon(), |_| Ok(())).unwrap();
    let asked = request(&dir, &me("a"), &tk("a"), None, &ask(&["com.apple.TextEdit"], false), noon()).unwrap();
    let grant = approve(&dir, &id_of(&asked), noon()).unwrap();
    assert_eq!(grant["generation"], 1);
    assert_eq!((&grant["approvedAt"], &grant["expiresAt"], &grant["revokedAt"]), (&json!("2026-12-07T09:30:00.123Z"), &json!("2026-12-07T11:30:00.123Z"), &Value::Null));
    let tokens = vec![tk("a")];
    let found = find(&dir, &tokens, 1, noon()).unwrap();
    assert_eq!(found.apps, vec!["com.apple.TextEdit".to_string()]);
    // Stop, then Resume: the grant stays revoked.
    record::stop_all(&dir, noon()).unwrap();
    record::resume(&dir, noon(), |_| Ok(())).unwrap();
    assert_eq!(find(&dir, &tokens, 2, noon()), Err(Denial::Revoked));
    assert!(fs::read_to_string(dir.join(GRANTS).join(format!("{}.json", &sha256_hex(&tk("a"))[..32]))).unwrap().contains("\"revokedAt\": \"2026"));

    // A Stop interrupted before it marked the files: the generation alone voids the grant.
    let asked = request(&dir, &me("b"), &tk("b"), None, &ask(&["com.apple.TextEdit"], false), noon()).unwrap();
    approve(&dir, &id_of(&asked), noon()).unwrap();
    let tokens = vec![tk("b")];
    assert!(find(&dir, &tokens, 2, noon()).is_ok());
    assert_eq!(find(&dir, &tokens, 3, noon()), Err(Denial::Revoked), "approved before the last Stop");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_permission_does_not_hold_again_after_the_switch_was_damaged_or_lost() {
    // What happened to `control.json` since the approval, and whether a Stop or a Resume mends it.
    for (case, damage, stop) in [("damaged, then Stop", Some("{\"v\":1,\"sto"), true), ("damaged, then Resume", Some("{\"v\":1,\"sto"), false),
        ("its count damaged, then Resume", Some(r#"{"stopped":true,"stopGeneration":"x"}"#), false), ("deleted, then Stop", None, true),
        ("damaged before any Stop, then Resume", Some("{\"v\":1,\"sto"), false)] {
        let dir = temp("damaged");
        if !case.contains("before any Stop") {
            record::stop_all(&dir, noon()).unwrap();
            record::resume(&dir, noon(), |_| Ok(())).unwrap();
        }
        let asked = request(&dir, &me("a"), &tk("a"), None, &ask(&["com.apple.TextEdit"], false), noon()).unwrap();
        approve(&dir, &id_of(&asked), noon()).unwrap();
        let held = || find(&dir, &[tk("a")], record::read_control(&dir).unwrap().generation, noon());
        assert!(held().is_ok());
        let switch = dir.join("control.json");
        match damage { Some(text) => fs::write(&switch, text).unwrap(), None => fs::remove_file(&switch).unwrap() }
        if stop { record::stop_all(&dir, noon()).unwrap(); }
        for _ in 0..3 {
            record::resume(&dir, noon(), |_| Ok(())).unwrap();
            assert_eq!(held(), Err(Denial::Revoked), "{case}");
            record::stop_all(&dir, noon()).unwrap();
        }
        let _ = fs::remove_dir_all(&dir);
    }
}

#[test]
fn nothing_is_approved_while_stopped_and_answered_requests_are_gone() {
    let dir = temp("approve");
    let first = id_of(&request(&dir, &me("a"), &tk("a"), None, &ask(&["com.apple.TextEdit"], false), noon()).unwrap());
    record::stop_all(&dir, noon()).unwrap();
    assert!(approve(&dir, &first, noon()).is_err(), "approved while stopped");
    assert!(!dir.join(GRANTS).exists());
    record::resume(&dir, noon(), |_| Ok(())).unwrap();
    approve(&dir, &first, noon()).unwrap();
    assert!(approve(&dir, &first, noon()).is_err(), "approved twice");
    let second = id_of(&request(&dir, &me("b"), &tk("b"), None, &ask(&["com.apple.Notes"], false), noon()).unwrap());
    // A denial hands back what was turned down, for the record, and nothing once there is nothing left to turn down.
    let turned_down = deny(&dir, &second, noon()).unwrap().expect("it was waiting");
    assert_eq!((&turned_down["id"], &turned_down["conversation"], &turned_down["apps"], &turned_down["durationSeconds"]),
        (&json!(second), &json!("b"), &json!(["com.apple.Notes"]), &json!(7200)));
    assert!(turned_down["tokenSha256"].is_null(), "the app is shown the hash");
    assert_eq!(deny(&dir, &second, noon()).unwrap(), None, "denied twice");
    assert!(list_requests(&dir, noon()).is_empty());
    assert!(approve(&dir, &second, noon()).is_err(), "a denied request was approved");
    assert_eq!(find(&dir, &[tk("b")], 1, noon()), Err(Denial::Missing));
    for bad in ["../a", "x/y", "", "UPPER"] { assert!(approve(&dir, bad, noon()).is_err() && deny(&dir, bad, noon()).is_err(), "{bad}"); }
    // A file that is not that request stays: another program's, or a copy of a request.
    let copied = id_of(&request(&dir, &me("c"), &tk("c"), None, &ask(&["com.apple.Notes"], false), noon()).unwrap());
    let copy = fs::read_to_string(dir.join(REQUESTS).join(format!("{copied}.json"))).unwrap();
    let other = "1796634600123-0a1b2c3d";
    for text in ["{\"mine\":true}", "[1]", "not json", copy.as_str()] {
        let file = dir.join(REQUESTS).join(format!("{other}.json"));
        fs::write(&file, text).unwrap();
        assert_eq!(deny(&dir, other, noon()).unwrap(), None);
        assert_eq!(fs::read_to_string(&file).unwrap(), text);
    }
    // Nor is one that says its own name, when that is no ID of Shifu's.
    let file = dir.join(REQUESTS).join("abc.json");
    fs::write(&file, r#"{"id":"abc"}"#).unwrap();
    assert!(deny(&dir, "abc", noon()).is_err() && approve(&dir, "abc", noon()).is_err());
    assert!(file.exists());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn asking_again_never_widens_the_grant_until_the_person_approves_the_new_request() {
    let dir = temp("again");
    let first = id_of(&request(&dir, &me("a"), &tk("a"), None, &ask(&["com.apple.TextEdit"], false), noon()).unwrap());
    approve(&dir, &first, noon()).unwrap();
    let wider = id_of(&request(&dir, &me("a"), &tk("a"), None, &ask(&["com.apple.TextEdit", "com.apple.finder"], true), noon()).unwrap());
    let tokens = vec![tk("a")];
    // The same token's grant keeps working, as it was, while the wider request waits.
    let grant = find(&dir, &tokens, 0, noon()).unwrap();
    assert_eq!((grant.apps, grant.foreground), (vec!["com.apple.TextEdit".to_string()], false));
    approve(&dir, &wider, noon()).unwrap();
    let grant = find(&dir, &tokens, 0, noon()).unwrap();
    assert_eq!((grant.apps.len(), grant.foreground), (2, true));
    assert_eq!(fs::read_dir(dir.join(GRANTS)).unwrap().count(), 1, "replaced, not added");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn many_new_requests_keep_the_working_grant_and_replace_each_other() {
    let dir = temp("many");
    approve(&dir, &id_of(&request(&dir, &me("a"), &tk("a"), None, &ask(&["com.apple.TextEdit"], false), noon()).unwrap()), noon()).unwrap();
    let mut last = String::new();
    for _ in 0..6 {
        let earlier = last.clone();
        last = id_of(&request(&dir, &me("a"), &tk("a"), None, &ask(&["com.apple.Notes"], false), noon()).unwrap());
        // The earlier waiting request is withdrawn: approving it now does nothing.
        if !earlier.is_empty() { assert!(approve(&dir, &earlier, noon()).is_err()); }
    }
    assert_eq!(list_requests(&dir, noon()).len(), 1);
    assert_eq!(find(&dir, &[tk("a")], 0, noon()).unwrap().apps, ["com.apple.TextEdit"], "the working grant still works");
    approve(&dir, &last, noon()).unwrap();
    assert_eq!(find(&dir, &[tk("a")], 0, noon()).unwrap().apps, ["com.apple.Notes"]);
    // A denied request cannot be approved afterwards.
    let denied = id_of(&request(&dir, &me("a"), &tk("a"), None, &ask(&["com.apple.Safari"], false), noon()).unwrap());
    deny(&dir, &denied, noon()).unwrap();
    assert!(approve(&dir, &denied, noon()).is_err());
    assert_eq!(find(&dir, &[tk("a")], 0, noon()).unwrap().apps, ["com.apple.Notes"]);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_waiting_request_expiry_and_revocation_each_say_so() {
    let dir = temp("states");
    assert_eq!(find(&dir, &[], 0, noon()), Err(Denial::NoToken));
    assert_eq!(find(&dir, &["not a token".into()], 0, noon()), Err(Denial::NoToken));
    let asked = id_of(&request(&dir, &me("a"), &tk("a"), None, &Ask { duration: Duration::from_secs(60), ..ask(&["com.apple.TextEdit"], false) }, noon()).unwrap());
    let tokens = vec![tk("a")];
    assert_eq!(find(&dir, &tokens, 0, noon()), Err(Denial::Waiting(asked.clone())));
    assert!(denial_refusal(&Denial::Waiting(asked.clone()))["error"]["message"].as_str().unwrap().contains(&asked));
    approve(&dir, &asked, noon()).unwrap();
    assert!(find(&dir, &tokens, 0, noon() + Duration::from_secs(59)).is_ok());
    assert_eq!(find(&dir, &tokens, 0, noon() + Duration::from_secs(60)), Err(Denial::Expired));
    assert_eq!(revoke(&dir, Which::Conversation("a"), noon()).unwrap(), 1);
    assert_eq!(find(&dir, &tokens, 0, noon()), Err(Denial::Revoked));
    assert_eq!(revoke(&dir, Which::All, noon()).unwrap(), 0, "revoked twice");
    for (denial, code) in [(Denial::NoToken, "grant_required"), (Denial::Missing, "grant_required"), (Denial::Expired, "grant_expired"), (Denial::Revoked, "grant_revoked")] {
        assert_eq!(denial_refusal(&denial)["error"]["code"], code);
    }
    // Renewing: while the new request waits, the caller hears that, not the old grant's state.
    let renewal = id_of(&request(&dir, &me("a"), &tk("a"), None, &ask(&["com.apple.TextEdit"], false), noon()).unwrap());
    assert_eq!(find(&dir, &[tk("a")], 0, noon()), Err(Denial::Waiting(renewal)));
    // A request nobody answered for a day is dropped.
    let late = noon() + REQUEST_LIFETIME + Duration::from_secs(1);
    let old = id_of(&request(&dir, &me("b"), &tk("b"), None, &ask(&["com.apple.TextEdit"], false), noon()).unwrap());
    assert!(list_requests(&dir, late).is_empty());
    assert!(approve(&dir, &old, late).is_err());
    assert_eq!(deny(&dir, &old, late).unwrap(), None, "a request that had lapsed was turned down");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_name_without_the_launch_token_holds_nothing() {
    let dir = temp("borrow");
    let root = temp("borrow-homes");
    let (default_home, other_home) = (root.join(".shifu"), root.join("elsewhere"));
    fs::create_dir_all(&default_home).unwrap();
    fs::create_dir_all(&other_home).unwrap();
    let here = caller(Some("claude-a"), None, &default_home, Some(&default_home)).unwrap();
    let there = caller(Some("claude-a"), None, &other_home, Some(&default_home)).unwrap();
    assert_eq!(here.key, "claude-a");
    assert!(there.key.starts_with("claude-a@") && there.key != here.key, "{there:?}");
    let asked = id_of(&request(&dir, &here, &tk("first"), None, &ask(&["com.apple.TextEdit"], false), noon()).unwrap());
    approve(&dir, &asked, noon()).unwrap();
    assert!(find(&dir, &[tk("first")], 0, noon()).is_ok());
    // A second process with the same SHIFU_ID (or --session), but not the first one's launch token: nothing.
    assert_eq!(find(&dir, &[], 0, noon()), Err(Denial::NoToken));
    assert_eq!(find(&dir, &[tk("second")], 0, noon()), Err(Denial::Missing));
    // Its own request, under the same name, neither withdraws the first one's nor opens its grant.
    let second = id_of(&request(&dir, &here, &tk("second"), None, &ask(&["com.apple.TextEdit"], true), noon()).unwrap());
    request(&dir, &there, &tk("third"), None, &ask(&["com.apple.TextEdit"], false), noon()).unwrap();
    assert_eq!(find(&dir, &[tk("second")], 0, noon()), Err(Denial::Waiting(second.clone())));
    assert!(find(&dir, &[tk("first")], 0, noon()).is_ok_and(|g| !g.foreground));
    assert_eq!(list_requests(&dir, noon()).len(), 2);
    // Handing one's own grant back (by token) leaves the others alone; by name takes back every one of that name.
    approve(&dir, &second, noon()).unwrap();
    assert_eq!(revoke(&dir, Which::Token(&sha256_hex(&tk("first"))), noon()).unwrap(), 1);
    assert!(find(&dir, &[tk("second")], 0, noon()).is_ok());
    approve(&dir, list_requests(&dir, noon())[0]["id"].as_str().unwrap(), noon()).unwrap();
    assert_eq!(revoke(&dir, Which::Conversation("claude-a"), noon()).unwrap(), 2, "both homes' grants of that name");
    // No name, or an unsafe one: no caller.
    assert!(caller(None, None, &default_home, Some(&default_home)).is_none());
    assert!(caller(Some("../x"), None, &default_home, Some(&default_home)).is_none());
    for path in [&dir, &root] { let _ = fs::remove_dir_all(path); }
}

#[test]
fn requests_are_checked_before_anything_is_written() {
    let words = |w: &[&str]| w.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let (asked, session) = parse_ask(&words(&["--app", "com.apple.TextEdit, com.apple.finder,com.apple.TextEdit", "--foreground", "--for", "30m", "--reason", "rename\tfiles", "--session", "s"])).unwrap();
    assert_eq!(asked, Ask { apps: vec!["com.apple.TextEdit".into(), "com.apple.finder".into()], foreground: true, menubar: false, duration: Duration::from_secs(1800), reason: "rename files".into() });
    assert_eq!(session.as_deref(), Some("s"));
    assert_eq!(parse_ask(&words(&["--app", "a.b", "--reason", "x"])).unwrap().0.duration, DEFAULT_DURATION);
    for bad in [
        vec!["--reason", "x"],
        vec!["--app", "com.apple.TextEdit"],
        vec!["--app", "com.apple.TextEdit", "--reason", "  "],
        vec!["--app", "TextEdit", "--reason", "x"],
        vec!["--app", "com.apple.TextEdit;rm", "--reason", "x"],
        vec!["--app", "a.b", "--reason", "x", "--for", "25h"],
        vec!["--app", "a.b", "--reason", "x", "--for", "0m"],
        vec!["--app", "a.b", "--reason", "x", "--for", "2d"],
        vec!["--app", "a.b", "--reason", "x", "--for", "中h"],
        vec!["--app", "a.b", "--app", "c.d", "--reason", "x"],
        vec!["--app", "a.b", "--reason", "x", "--typo"],
    ] { assert!(parse_ask(&words(&bad)).is_err(), "{bad:?}"); }
    assert_eq!(parse_duration("24h").unwrap(), MAX_DURATION);
}

#[test]
fn times_read_back_as_they_were_written() {
    for at in [noon(), UNIX_EPOCH, UNIX_EPOCH + Duration::from_secs(951_782_400), noon() + Duration::from_millis(7)] {
        assert_eq!(parse_time(&record::iso_time(at)), Some(at), "{}", record::iso_time(at));
    }
    assert_eq!(parse_time("2026-12-07T09:30:00Z"), Some(UNIX_EPOCH + Duration::from_secs(1_796_635_800)));
    for bad in ["2026-12-07T09:30:00", "2026-13-07T09:30:00Z", "2026-12-07 09:30:00Z", "2026-12-07T09:30:00.1Z", "２026-12-07T09:30:00Z"] {
        assert_eq!(parse_time(bad), None, "{bad}");
    }
}

#[test]
fn revoking_never_skips_a_grant_it_cannot_read() {
    let dir = temp("unreadable");
    approve(&dir, &id_of(&request(&dir, &me("a"), &tk("a"), None, &ask(&["com.apple.TextEdit"], false), noon()).unwrap()), noon()).unwrap();
    let grant = |t: &str| dir.join(GRANTS).join(format!("{}.json", &sha256_hex(&tk(t))[..32]));
    // A live one that cannot be read for now.
    approve(&dir, &id_of(&request(&dir, &me("b"), &tk("b"), None, &ask(&["com.apple.Notes"], false), noon()).unwrap()), noon()).unwrap();
    let lock = |path: &Path, mode: u32| fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(mode)).unwrap();
    lock(&grant("b"), 0);
    // Root reads it all the same.
    if fs::read(grant("b")).is_err() {
        // Revoking by name cannot tell whose it is: reported, not passed over as done.
        assert!(revoke(&dir, Which::Conversation("c"), noon()).is_err());
        // Another token's revoke leaves it; its own token's puts it away, and all that is not known is still there.
        assert_eq!(revoke(&dir, Which::Token(&sha256_hex(&tk("z"))), noon()).unwrap(), 0);
        assert!(grant("b").exists());
        assert_eq!(revoke(&dir, Which::Token(&sha256_hex(&tk("b"))), noon()).unwrap(), 1);
        let away = |n: &str| grant("b").with_extension(format!("json.withdrawn{n}"));
        lock(&away(""), 0o600);
        let kept = fs::read_to_string(away("")).unwrap();
        assert!(kept.contains(&sha256_hex(&tk("b"))) && !grant("b").exists());
        assert_eq!(find(&dir, &[tk("b")], 0, noon()), Err(Denial::Missing));
        // The same again, for all: the first one put away is not replaced.
        for which in [Which::All, Which::Before(1)] {
            fs::write(grant("b"), &kept).unwrap();
            assert!(find(&dir, &[tk("b")], 0, noon()).is_ok());
            lock(&grant("b"), 0);
            assert!(revoke(&dir, which, noon()).unwrap() >= 1);
            assert_eq!(find(&dir, &[tk("b")], 0, noon()), Err(Denial::Missing));
        }
        for n in ["", ".2", ".3"] { lock(&away(n), 0o600); assert_eq!(fs::read_to_string(away(n)).unwrap(), kept, "{n}"); }
    }
    assert_eq!(find(&dir, &[tk("a")], 0, noon()), Err(Denial::Revoked));
    // A folder that cannot be listed is an error, not "nothing to revoke".
    let blocked = temp("unlistable");
    fs::create_dir_all(&blocked).unwrap();
    fs::write(blocked.join(GRANTS), "a file where the folder should be").unwrap();
    assert!(revoke(&blocked, Which::All, noon()).is_err());
    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&blocked);
}

#[test]
fn revoking_leaves_what_is_no_grant_as_it_is() {
    let dir = temp("no-grants");
    approve(&dir, &id_of(&request(&dir, &me("a"), &tk("a"), None, &ask(&["com.apple.TextEdit"], false), noon()).unwrap()), noon()).unwrap();
    let folder = dir.join(GRANTS);
    let own = folder.join(format!("{}.json", &sha256_hex(&tk("a"))[..32]));
    // A copy of the grant is one, whatever it is called; the rest is somebody's.
    fs::copy(&own, folder.join("copy.json")).unwrap();
    let big = format!("[\"{}\"]", "x".repeat(FILE_LIMIT as usize));
    let hash = format!("{{\"tokenSha256\":\"{}\",\"conversation\":\"a\"}}", sha256_hex(&tk("a")));
    let theirs: [(&str, &[u8]); 7] = [("history.json", b"[{\"conversation\":\"a\"}]"), ("notes.json", b"{\"conversation\":\"a\",\"note\":\"mine\"}"), ("hash.json", hash.as_bytes()),
        ("draft.json", b"{ not json"), ("empty.json", b""), ("latin1.json", b"\"caf\xe9\""), ("big.json", big.as_bytes())];
    for (name, text) in theirs { fs::write(folder.join(name), text).unwrap(); }
    fs::create_dir(folder.join("folder.json")).unwrap();
    std::os::unix::fs::symlink(&own, folder.join("link.json")).unwrap();
    std::os::unix::fs::symlink("nowhere", folder.join("dangling.json")).unwrap();
    assert_eq!(revoke(&dir, Which::Conversation("a"), noon()).unwrap(), 2);
    for which in [Which::Token(&sha256_hex(&tk("a"))), Which::Before(9), Which::All] { assert_eq!(revoke(&dir, which, noon()).unwrap(), 0, "{which:?}"); }
    for (name, text) in theirs { assert!(fs::read(folder.join(name)).unwrap() == text, "{name}"); }
    assert_eq!(fs::read_dir(&folder).unwrap().count(), theirs.len() + 5);
    assert_eq!(find(&dir, &[tk("a")], 0, noon()), Err(Denial::Revoked));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_late_stop_sweep_leaves_a_grant_approved_after_the_resume() {
    let dir = temp("late-sweep");
    approve(&dir, &id_of(&request(&dir, &me("a"), &tk("a"), None, &ask(&["com.apple.TextEdit"], false), noon()).unwrap()), noon()).unwrap();
    // The Stop writes generation 1 and is slow to sweep; meanwhile the person resumes and approves "b" afresh.
    let stop = crate::computer::record::stop_all(&dir, noon()).unwrap();
    assert_eq!(stop["result"]["stopGeneration"], 1);
    crate::computer::record::resume(&dir, noon(), |_| Ok(())).unwrap();
    approve(&dir, &id_of(&request(&dir, &me("b"), &tk("b"), None, &ask(&["com.apple.Notes"], false), noon()).unwrap()), noon()).unwrap();
    // The first Stop's sweep, run again late, takes back only what came before it.
    assert_eq!(revoke(&dir, Which::Before(1), noon()).unwrap(), 0);
    assert!(find(&dir, &[tk("b")], 1, noon()).is_ok());
    assert_eq!(find(&dir, &[tk("a")], 1, noon()), Err(Denial::Revoked));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_grant_is_for_the_task_it_was_approved_in() {
    let dir = temp("task");
    approve(&dir, &id_of(&request(&dir, &me("a"), &tk("a"), Some("t-1"), &ask(&["com.apple.TextEdit"], false), noon()).unwrap()), noon()).unwrap();
    let grant = find(&dir, &[tk("a")], 0, noon()).unwrap();
    assert!(!moved(&grant, Some("t-1")));
    assert!(moved(&grant, Some("t-2")), "moved to another task");
    assert!(moved(&grant, None), "taken out of its task");
    assert_eq!(moved_refusal()["error"]["code"], "grant_scope");
    // Approved while in no task: it holds only while the conversation stays in none.
    approve(&dir, &id_of(&request(&dir, &me("b"), &tk("b"), None, &ask(&["com.apple.TextEdit"], false), noon()).unwrap()), noon()).unwrap();
    let taskless = find(&dir, &[tk("b")], 0, noon()).unwrap();
    assert!(!moved(&taskless, None));
    assert!(moved(&taskless, Some("t-2")), "joined a task the card never named");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_launch_says_who_a_token_is_until_the_conversation_is_relaunched_closed_or_too_old() {
    use std::os::unix::fs::PermissionsExt;
    let dir = temp("launches");
    let (work, app) = (dir.join("user/.shifu"), dir.join("user/.shifu/app"));
    register_launch(&dir, &tk("a"), &work, "claude-same", Some("Fix\nthe build"), noon()).unwrap();
    register_launch(&dir, &tk("b"), &app, "claude-same", None, noon()).unwrap();
    let a = launch_of(&dir, &sha256_hex(&tk("a")), noon()).unwrap();
    assert_eq!((a.home.as_path(), a.conversation.as_str(), a.title.as_deref()), (work.as_path(), "claude-same", Some("Fix the build")));
    assert_eq!(launch_of(&dir, &sha256_hex(&tk("b")), noon()).unwrap().home, app);
    // Private, named by the full hash, never holding the token.
    let path = dir.join(LAUNCHES).join(format!("{}.json", sha256_hex(&tk("a"))));
    assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
    assert!(!files(&dir).iter().any(|(_, text)| text.contains(&tk("a"))));
    // Not a name, a relative home or a malformed token.
    assert!(register_launch(&dir, &tk("c"), Path::new("relative"), "claude-c", None, noon()).is_err());
    assert!(register_launch(&dir, &tk("c"), &work, "../x", None, noon()).is_err());
    assert!(register_launch(&dir, "short", &work, "claude-c", None, noon()).is_err());
    // Relaunched: the same conversation of the same home gets a new token, and the old one stands for no one. Its
    // namesake in the other home is untouched.
    register_launch(&dir, &tk("a2"), &work, "claude-same", None, noon()).unwrap();
    assert!(launch_of(&dir, &sha256_hex(&tk("a")), noon()).is_none());
    assert!(launch_of(&dir, &sha256_hex(&tk("a2")), noon()).is_some());
    assert!(launch_of(&dir, &sha256_hex(&tk("b")), noon()).is_some());
    // Closed: forgotten.
    forget_launches(&dir, &work, "claude-same", noon());
    assert!(launch_of(&dir, &sha256_hex(&tk("a2")), noon()).is_none());
    assert!(launch_of(&dir, &sha256_hex(&tk("b")), noon()).is_some());
    // Too old: not honoured, and pruned at the next launch.
    let later = noon() + LAUNCH_LIFETIME + Duration::from_secs(1);
    assert!(launch_of(&dir, &sha256_hex(&tk("b")), later).is_none());
    register_launch(&dir, &tk("d"), &work, "claude-d", None, later).unwrap();
    assert_eq!(fs::read_dir(dir.join(LAUNCHES)).unwrap().count(), 1);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_grant_holds_in_the_task_of_its_tokens_launch_and_a_standalone_one_in_none() {
    let dir = temp("check-task");
    let home = dir.join("home");
    fs::create_dir_all(&home).unwrap();
    fs::write(home.join("tasks.json"), r#"{"tasks":[{"id":"t-1","name":"One","agents":["claude-a"]}]}"#).unwrap();
    register_launch(&dir, &tk("a"), &home, "claude-a", None, noon()).unwrap();
    approve(&dir, &id_of(&request(&dir, &me("claude-a"), &tk("a"), Some("t-1"), &ask(&["com.apple.TextEdit"], false), noon()).unwrap()), noon()).unwrap();
    let solo = me("mcp-client");
    approve(&dir, &id_of(&request_with(&dir, &solo, &Card { launch: None, standalone: true }, &tk("s"), Some("t-1"), &ask(&["com.apple.TextEdit"], false), noon()).unwrap()), noon()).unwrap();
    let grant = |who: &str| find(&dir, &[tk(who)], 0, noon()).unwrap();
    assert!(check_task(&dir, &grant("a"), noon()).is_ok());
    // A standalone card names no task, whatever it was given; its grant holds anywhere.
    assert_eq!((grant("s").task, grant("s").standalone), (None, true));
    fs::write(home.join("tasks.json"), r#"{"tasks":[{"id":"t-2","name":"Two","agents":["claude-a"]}]}"#).unwrap();
    assert_eq!(check_task(&dir, &grant("a"), noon()).unwrap_err()["error"]["code"], "grant_scope");
    assert!(check_task(&dir, &grant("s"), noon()).is_ok());
    fs::write(home.join("tasks.json"), "{ not json").unwrap();
    assert_eq!(check_task(&dir, &grant("a"), noon()).unwrap_err()["error"]["code"], "task_unknown");
    forget_launches(&dir, &home, "claude-a", noon());
    assert_eq!(check_task(&dir, &grant("a"), noon()).unwrap_err()["result"]["recovery"]["nextStep"], "stop");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn the_menu_bar_is_a_scope_of_its_own_on_the_card_and_in_the_grant() {
    let words = |w: &[&str]| w.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    // Asked for alone, it names no app; without it, --app is still needed.
    let (alone, _) = parse_ask(&words(&["--menubar", "--reason", "identify my menu bar icons"])).unwrap();
    assert_eq!((alone.apps.len(), alone.menubar, alone.foreground), (0, true, false));
    let (both, _) = parse_ask(&words(&["--app", "com.apple.TextEdit", "--menubar", "--reason", "x"])).unwrap();
    assert_eq!((both.apps, both.menubar), (vec!["com.apple.TextEdit".to_string()], true));
    assert!(parse_ask(&words(&["--reason", "x"])).is_err());
    assert!(!parse_ask(&words(&["--app", "com.apple.TextEdit", "--reason", "x"])).unwrap().0.menubar);

    let dir = temp("menubar");
    let asked = request(&dir, &me("a"), &tk("a"), None, &alone, noon()).unwrap();
    assert_eq!((&asked["result"]["menubar"], &asked["result"]["apps"]), (&json!(true), &json!([])));
    // The card the person sees says the menu bar is asked for.
    let listed = list_requests(&dir, noon());
    assert_eq!((listed.len(), &listed[0]["menubar"], &listed[0]["apps"]), (1, &json!(true), &json!([])));
    approve(&dir, &id_of(&asked), noon()).unwrap();
    let grant = find(&dir, &[tk("a")], 0, noon()).unwrap();
    assert_eq!((grant.menubar, grant.apps.len()), (true, 0));

    // An app grant does not include the menu bar, and a request with no app and no menu bar is not one.
    let asked = request(&dir, &me("b"), &tk("b"), None, &ask(&["com.apple.TextEdit"], false), noon()).unwrap();
    assert_eq!(asked["result"]["menubar"], false);
    approve(&dir, &id_of(&asked), noon()).unwrap();
    assert!(!find(&dir, &[tk("b")], 0, noon()).unwrap().menubar);
    let empty = Ask { apps: Vec::new(), ..ask(&["com.apple.TextEdit"], false) };
    request(&dir, &me("c"), &tk("c"), None, &empty, noon()).unwrap();
    assert!(list_requests(&dir, noon()).iter().all(|r| r["conversation"] != "c"), "a request for nothing is no request");
    let _ = fs::remove_dir_all(&dir);
}

/// Launched as Shifu launches conversation `name` of `home` with token `token`, asked and approved as the app approves.
fn launched_and_approved(dir: &Path, home: &Path, name: &str, token: &str) {
    register_launch(dir, token, home, name, None, noon()).unwrap();
    let launch = launch_of(dir, &sha256_hex(token), noon()).unwrap();
    let card = Card { launch: Some(&launch), standalone: false };
    approve(dir, &id_of(&request_with(dir, &launch.caller(), &card, token, None, &ask(&["com.apple.TextEdit"], false), noon()).unwrap()), noon()).unwrap();
}

#[test]
fn a_relaunched_conversation_is_told_its_approval_ended_with_the_earlier_launch() {
    let dir = crate::test_common::test_dir::TestDir::new("grants-relaunched");
    let (home, other_home) = (dir.join("home"), dir.join("other-home"));
    launched_and_approved(&dir, &home, "claude-a", &tk("a"));
    assert!(find(&dir, &[tk("a")], 0, noon()).is_ok());
    // Relaunched (a restart, a resume, a wake from sleep): the new token holds nothing, and is told why.
    register_launch(&dir, &tk("a2"), &home, "claude-a", None, noon()).unwrap();
    assert_eq!(find(&dir, &[tk("a2")], 0, noon()), Err(Denial::Relaunched));
    let refusal = denial_refusal(&Denial::Relaunched);
    assert_eq!((&refusal["error"]["code"], &refusal["result"]["recovery"]["nextStep"]), (&json!("grant_required"), &json!("request_grant")));
    let message = refusal["error"]["message"].as_str().unwrap();
    assert!(message.contains("relaunched") || message.contains("重新启动"), "{message}");
    // Asking again: it waits for the person, as any request does.
    let launch = launch_of(&dir, &sha256_hex(&tk("a2")), noon()).unwrap();
    let card = Card { launch: Some(&launch), standalone: false };
    let asked = request_with(&dir, &launch.caller(), &card, &tk("a2"), None, &ask(&["com.apple.TextEdit"], false), noon()).unwrap();
    assert_eq!(find(&dir, &[tk("a2")], 0, noon()), Err(Denial::Waiting(id_of(&asked))));
    deny(&dir, &id_of(&asked), noon()).unwrap();

    // Only for a grant that would still hold but for its launch: not one expired, revoked or voided by a Stop.
    let later = noon() + DEFAULT_DURATION;
    register_launch(&dir, &tk("a3"), &home, "claude-a", None, later).unwrap();
    assert_eq!(find(&dir, &[tk("a3")], 0, later), Err(Denial::Missing), "expired");
    assert_eq!(find(&dir, &[tk("a3")], 1, noon()), Err(Denial::Missing), "approved before the last Stop");
    revoke(&dir, Which::Conversation("claude-a"), noon()).unwrap();
    assert_eq!(find(&dir, &[tk("a3")], 0, noon()), Err(Denial::Missing), "revoked");
    // Never another conversation's, nor its namesake's in another Shifu home, nor a token with no launch.
    launched_and_approved(&dir, &home, "claude-b", &tk("b"));
    launched_and_approved(&dir, &other_home, "claude-c", &tk("c"));
    register_launch(&dir, &tk("c2"), &home, "claude-c", None, noon()).unwrap();
    register_launch(&dir, &tk("d"), &home, "claude-d", None, noon()).unwrap();
    for who in ["c2", "d", "no launch"] { assert_eq!(find(&dir, &[tk(who)], 0, noon()), Err(Denial::Missing), "{who}"); }
    // Nor a grant whose own launch Shifu still has.
    assert!(find(&dir, &[tk("b")], 0, noon()).is_ok());
    // Closed, and a new conversation started under the same name: told the same, which the message covers.
    forget_launches(&dir, &home, "claude-b", noon());
    register_launch(&dir, &tk("b2"), &home, "claude-b", None, noon()).unwrap();
    assert_eq!(find(&dir, &[tk("b2")], 0, noon()), Err(Denial::Relaunched));
    let message = refusal["error"]["message"].as_str().unwrap();
    assert!(message.contains("same name") || message.contains("同一个名字"), "{message}");
}

#[test]
fn a_live_grant_is_held_by_the_present_launch_of_its_conversation_only() {
    let dir = crate::test_common::test_dir::TestDir::new("grants-held");
    let (home, other_home) = (dir.join("home"), dir.join("other-home"));
    fs::create_dir_all(&home).unwrap();
    let holds = |name: &str, now: SystemTime| holds_live_grant(&dir, &home, name, now);
    assert!(!holds("claude-a", noon()), "nothing launched");
    register_launch(&dir, &tk("a"), &home, "claude-a", None, noon()).unwrap();
    assert!(!holds("claude-a", noon()), "launched, never asked");
    let launch = launch_of(&dir, &sha256_hex(&tk("a")), noon()).unwrap();
    let card = Card { launch: Some(&launch), standalone: false };
    let asked = request_with(&dir, &launch.caller(), &card, &tk("a"), None, &ask(&["com.apple.TextEdit"], false), noon()).unwrap();
    assert!(!holds("claude-a", noon()), "asked, not approved yet");
    approve(&dir, &id_of(&asked), noon()).unwrap();
    assert!(holds("claude-a", noon()));
    // The same home by another spelling of its path.
    assert!(holds_live_grant(&dir, &home.join("."), "claude-a", noon()));
    // Not another conversation, nor the namesake in another home, nor once expired.
    assert!(!holds("claude-b", noon()));
    register_launch(&dir, &tk("elsewhere"), &other_home, "claude-a", None, noon()).unwrap();
    assert!(!holds_live_grant(&dir, &other_home, "claude-a", noon()));
    assert!(holds("claude-a", noon()), "the namesake's launch leaves this one's alone");
    assert!(!holds("claude-a", noon() + DEFAULT_DURATION));
    // A switch that cannot be read refuses everything for now, but a Resume may mend it with the grant's generation.
    fs::write(dir.join(record::CONTROL_FILE), "{ broken").unwrap();
    assert!(holds("claude-a", noon()));
    fs::remove_file(dir.join(record::CONTROL_FILE)).unwrap();
    // Relaunched, the grant is no longer this launch's.
    register_launch(&dir, &tk("a2"), &home, "claude-a", None, noon()).unwrap();
    assert!(!holds("claude-a", noon()));
    launched_and_approved(&dir, &home, "claude-a", &tk("a3"));
    assert!(holds("claude-a", noon()));
    // A Stop voids it at once; so does taking it back.
    record::stop_all(&dir, noon()).unwrap();
    record::resume(&dir, noon(), |_| Ok(())).unwrap();
    assert!(!holds("claude-a", noon()), "approved before the last Stop");
    launched_and_approved(&dir, &home, "claude-a", &tk("a4"));
    assert!(holds("claude-a", noon()));
    revoke(&dir, Which::Token(&sha256_hex(&tk("a4"))), noon()).unwrap();
    assert!(!holds("claude-a", noon()));
}

#[test]
fn wait_and_its_timeout_are_options_of_the_request_alone() {
    let words = |w: &[&str]| w.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let wait = |w: &[&str]| parse_request(&words(w)).map(|(_, _, wait)| wait);
    assert_eq!(wait(&["--app", "a.b", "--reason", "x"]).unwrap(), None, "no --wait, no wait");
    assert_eq!(wait(&["--app", "a.b", "--reason", "x", "--wait"]).unwrap(), Some(DEFAULT_WAIT));
    assert_eq!(wait(&["--wait", "--timeout", "2h", "--app", "a.b", "--reason", "x"]).unwrap(), Some(Duration::from_secs(7200)));
    // A reason that reads like the option is the reason.
    assert_eq!(wait(&["--app", "a.b", "--reason", "--wait"]).unwrap(), None);
    // What is asked is the same with or without waiting for the answer.
    assert_eq!(parse_ask(&words(&["--app", "a.b", "--reason", "x", "--wait", "--timeout", "5m"])).unwrap(), parse_ask(&words(&["--app", "a.b", "--reason", "x"])).unwrap());
    for bad in [
        vec!["--app", "a.b", "--reason", "x", "--timeout", "5m"],
        vec!["--app", "a.b", "--reason", "x", "--wait", "--timeout", "25h"],
        vec!["--app", "a.b", "--reason", "x", "--wait", "--timeout", "0m"],
        vec!["--app", "a.b", "--reason", "x", "--wait", "--timeout", "30s"],
        vec!["--app", "a.b", "--reason", "x", "--wait", "--timeout"],
        vec!["--app", "a.b", "--reason", "x", "--wait", "--timeout", "5m", "--timeout", "6m"],
    ] { assert!(parse_request(&words(&bad)).is_err(), "{bad:?}"); }
    assert!(parse_request(&words(&["--app", "a.b", "--reason", "x", "--wait", "--timeout", "25h"])).unwrap_err().contains("--timeout"), "the error names the option");
}

#[test]
fn a_waited_request_is_answered_by_its_own_approval_only() {
    let dir = temp("answer");
    let token = tk("a");
    register_launch(&dir, &token, &dir.join("home"), "a", None, noon()).unwrap();
    // An earlier grant of the same token, still live, is not the answer to a new request.
    approve(&dir, &id_of(&request(&dir, &me("a"), &token, None, &ask(&["com.apple.TextEdit"], false), noon()).unwrap()), noon()).unwrap();
    let since = noon() + Duration::from_secs(10);
    let wider = id_of(&request(&dir, &me("a"), &token, None, &ask(&["com.apple.TextEdit"], true), since).unwrap());
    assert_eq!(answer(&dir, &wider, &token, since, since + Duration::from_secs(1)), None, "still waiting");
    // Approved: the grant, as the request's answer.
    let approved_at = since + Duration::from_secs(5);
    approve(&dir, &wider, approved_at).unwrap();
    let answered = answer(&dir, &wider, &token, since, approved_at).unwrap();
    assert_eq!(answered["ok"], true, "{answered}");
    assert_eq!((&answered["result"]["state"], &answered["result"]["requestId"], &answered["result"]["foreground"], &answered["result"]["apps"]),
        (&json!("approved"), &json!(wider), &json!(true), &json!(["com.apple.TextEdit"])));
    assert_eq!(answered["result"]["expiresAt"], record::iso_time(approved_at + DEFAULT_DURATION));
    // Turned down: the earlier grant still works, but the request was not approved.
    let since = approved_at + Duration::from_secs(10);
    let more = id_of(&request(&dir, &me("a"), &token, None, &ask(&["com.apple.Notes"], false), since).unwrap());
    deny(&dir, &more, noon()).unwrap();
    let denied = answer(&dir, &more, &token, since, since).unwrap();
    assert_eq!((&denied["ok"], &denied["error"]["code"], &denied["result"]["requestId"], &denied["result"]["recovery"]["nextStep"]),
        (&json!(false), &json!("grant_denied"), &json!(more), &json!("stop")));
    assert!(find(&dir, &[token.clone()], 0, since).is_ok(), "a denial takes nothing back");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_waited_request_replaced_lapsed_or_taken_back_says_which() {
    let dir = temp("answer-states");
    let token = tk("a");
    let home = dir.join("home");
    fs::create_dir_all(&home).unwrap();
    register_launch(&dir, &token, &home, "a", None, noon()).unwrap();
    // Replaced by a newer request of the same token.
    let first = id_of(&request(&dir, &me("a"), &token, None, &ask(&["com.apple.TextEdit"], false), noon()).unwrap());
    let second = id_of(&request(&dir, &me("a"), &token, None, &ask(&["com.apple.Notes"], false), noon()).unwrap());
    assert_eq!(answer(&dir, &first, &token, noon(), noon()).unwrap()["error"]["code"], "grant_request_replaced");
    // Another holder's request is no answer to this one.
    request(&dir, &me("b"), &tk("b"), None, &ask(&["com.apple.Notes"], false), noon()).unwrap();
    assert_eq!(answer(&dir, &second, &token, noon(), noon()), None);
    // Unanswered for a day: lapsed, whether or not it has been cleared away yet.
    let late = noon() + REQUEST_LIFETIME + Duration::from_secs(1);
    assert_eq!(answer(&dir, &second, &token, noon(), late).unwrap()["error"]["code"], "grant_request_expired");
    request(&dir, &me("c"), &tk("c"), None, &ask(&["com.apple.Notes"], false), late).unwrap();
    assert!(!dir.join(REQUESTS).join(format!("{second}.json")).exists(), "cleared away by the next request");
    assert_eq!(answer(&dir, &second, &token, noon(), late).unwrap()["error"]["code"], "grant_request_expired");
    // Approved, then Stop before the answer was read: the approval no longer holds.
    let third = id_of(&request(&dir, &me("a"), &token, None, &ask(&["com.apple.Notes"], false), noon()).unwrap());
    approve(&dir, &third, noon()).unwrap();
    record::stop_all(&dir, noon()).unwrap();
    let code = |answered: Option<Value>| { let answered = answered.unwrap(); assert_eq!(answered["result"]["requestId"], third.as_str(), "{answered}"); answered["error"]["code"].clone() };
    assert_eq!(code(answer(&dir, &third, &token, noon(), noon())), "grant_revoked");
    // A switch that cannot be read counts as stopped.
    fs::write(dir.join(record::CONTROL_FILE), "{ broken").unwrap();
    assert_eq!(code(answer(&dir, &third, &token, noon(), noon())), "computer_stopped");
    fs::remove_file(dir.join(record::CONTROL_FILE)).unwrap();
    // Approved for a task the conversation has left meanwhile: what its next command would hear.
    let fourth = id_of(&request(&dir, &me("a"), &token, None, &ask(&["com.apple.Notes"], false), noon()).unwrap());
    fs::write(home.join("tasks.json"), r#"{"tasks":[{"id":"t-2","name":"Two","agents":["a"]}]}"#).unwrap();
    approve(&dir, &fourth, noon()).unwrap();
    let moved = answer(&dir, &fourth, &token, noon(), noon()).unwrap();
    assert_eq!((&moved["error"]["code"], &moved["result"]["requestId"]), (&json!("grant_scope"), &json!(fourth)), "{moved}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_file_that_is_no_launch_or_request_of_shifus_is_never_cleared_away() {
    let dir = temp("strays");
    register_launch(&dir, &tk("a"), &dir, "a", None, noon()).unwrap();
    let old = id_of(&request(&dir, &me("a"), &tk("a"), None, &ask(&["com.apple.Notes"], false), noon()).unwrap());
    let file = |folder: &str, name: &str| dir.join(folder).join(format!("{name}.json"));
    let hash = sha256_hex(&tk("a"));
    let read = |path: &Path| serde_json::from_str::<Value>(&fs::read_to_string(path).unwrap()).unwrap();
    // Copies the person made of both, with a note in them, and files of their own under names like Shifu's.
    let noted = |path: &Path| { let mut v = read(path); v["note"] = json!("mine"); v.to_string() };
    let (launch, asked) = (noted(&file(LAUNCHES, &hash)), noted(&file(REQUESTS, &old)));
    let mine = "{\"note\":\"mine\",\"id\":\"mine\"}".to_string();
    let zeros = "0".repeat(64);
    let theirs = [(LAUNCHES, "notes", &launch), (LAUNCHES, &zeros, &mine), (REQUESTS, "notes", &asked), (REQUESTS, "1798119972139-0000beef", &asked),
        (REQUESTS, "1798119972139-0000f00d", &mine), (REQUESTS, "mine", &mine)].map(|(folder, name, text)| { let path = file(folder, name); fs::write(&path, text).unwrap(); path });
    let kept = |when: &str| for path in &theirs { assert_eq!(read(path)["note"], "mine", "{when}: {}", path.display()); };
    // The same conversation asks again: its own request is replaced, not the copies.
    let next = id_of(&request(&dir, &me("a"), &tk("a"), None, &ask(&["com.apple.Notes"], false), noon()).unwrap());
    assert!(!file(REQUESTS, &old).exists() && file(REQUESTS, &next).exists());
    kept("asked again");
    // Denied: a copy with its token in it does not stand for a newer request.
    deny(&dir, &next, noon()).unwrap();
    assert_eq!(answer(&dir, &next, &tk("a"), noon(), noon()).unwrap()["error"]["code"], "grant_denied");
    // It is launched again, closed, and much later another one asks: too old, and malformed ones of Shifu's, go.
    fs::write(file(LAUNCHES, &"1".repeat(64)), "{\"v\":1,\"launchedAt\":\"?\"}").unwrap();
    fs::write(file(REQUESTS, "1798119972139-0000cafe"), "{\"id\":\"1798119972139-0000cafe\"}").unwrap();
    let later = noon() + LAUNCH_LIFETIME + REQUEST_LIFETIME + Duration::from_secs(1);
    register_launch(&dir, &tk("b"), &dir, "b", None, later).unwrap();
    forget_launches(&dir, &dir, "b", later);
    let last = id_of(&request(&dir, &me("c"), &tk("c"), None, &ask(&["com.apple.Notes"], false), later).unwrap());
    kept("much later");
    let left = |folder: &str| { let mut all: Vec<String> = fs::read_dir(dir.join(folder)).unwrap().map(|e| stem(&e.unwrap().path())).collect(); all.sort(); all };
    assert_eq!(left(LAUNCHES), [zeros.as_str(), "notes"]);
    let mut requests = vec!["1798119972139-0000beef".to_string(), "1798119972139-0000f00d".into(), last, "mine".into(), "notes".into()];
    requests.sort();
    assert_eq!(left(REQUESTS), requests);
    assert_eq!(list_requests(&dir, later).len(), 1, "a copy is no request");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_request_withdrawn_for_a_newer_one_is_not_read_as_denied_in_between() {
    let dir = temp("answer-between");
    let token = tk("a");
    let id = id_of(&request(&dir, &me("a"), &token, None, &ask(&["com.apple.TextEdit"], false), noon()).unwrap());
    let path = dir.join(REQUESTS).join(format!("{id}.json"));
    let stored = fs::read_to_string(&path).unwrap();
    // A newer request of the same token, as `request_with` makes it under the lock: this one withdrawn first, the
    // new one filed after a moment.
    let (withdrawn, told) = std::sync::mpsc::channel();
    let newer = {
        let (dir, id, path) = (dir.clone(), id.clone(), path.clone());
        std::thread::spawn(move || {
            let _lock = record::lock_control(&dir).unwrap();
            fs::remove_file(&path).unwrap();
            withdrawn.send(()).unwrap();
            std::thread::sleep(Duration::from_millis(200));
            let next = format!("{}-0000beef", &id[..13]);
            fs::write(dir.join(REQUESTS).join(format!("{next}.json")), stored.replace(&id, &next)).unwrap();
        })
    };
    told.recv().unwrap();
    assert_eq!(answer(&dir, &id, &token, noon(), noon()).unwrap()["error"]["code"], "grant_request_replaced");
    newer.join().unwrap();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn waiting_ends_with_the_answer_or_the_timeout_and_leaves_the_request_open() {
    let dir = temp("wait");
    let token = tk("a");
    let since = SystemTime::now();
    register_launch(&dir, &token, &dir.join("home"), "a", None, since).unwrap();
    let id = id_of(&request(&dir, &me("a"), &token, None, &ask(&["com.apple.TextEdit"], false), since).unwrap());
    let timed_out = wait_for_answer(&dir, &id, &token, since, Duration::from_millis(60), Duration::from_millis(10));
    assert_eq!((&timed_out["error"]["code"], &timed_out["result"]["requestId"], &timed_out["result"]["recovery"]["nextStep"]),
        (&json!("grant_wait_timeout"), &json!(id), &json!("wait_for_approval")));
    assert_eq!(list_requests(&dir, SystemTime::now()).len(), 1, "the request stays open");
    // The person approves while it waits.
    let approver = {
        let (dir, id) = (dir.clone(), id.clone());
        std::thread::spawn(move || { std::thread::sleep(Duration::from_millis(80)); approve(&dir, &id, SystemTime::now()).unwrap(); })
    };
    let started = std::time::Instant::now();
    let approved = wait_for_answer(&dir, &id, &token, since, Duration::from_secs(20), Duration::from_millis(10));
    approver.join().unwrap();
    assert_eq!(approved["result"]["state"], "approved", "{approved}");
    assert!(started.elapsed() < Duration::from_secs(10), "it returned at the approval, not the timeout");
    let _ = fs::remove_dir_all(&dir);
}

/// #536: a Stop while the person has not answered ends the wait at once, not at the timeout with advice to wait
/// again; the request stays filed, and is approved as any other once the person resumes.
#[test]
fn a_stop_ends_a_wait_at_once_and_leaves_the_request_filed() {
    let dir = temp("wait-stop");
    let token = tk("a");
    let since = SystemTime::now();
    register_launch(&dir, &token, &dir.join("home"), "a", None, since).unwrap();
    let id = id_of(&request(&dir, &me("a"), &token, None, &ask(&["com.apple.TextEdit"], false), since).unwrap());
    let stopper = {
        let dir = dir.clone();
        std::thread::spawn(move || { std::thread::sleep(Duration::from_millis(80)); record::stop_all(&dir, SystemTime::now()).unwrap(); })
    };
    let started = std::time::Instant::now();
    let stopped = wait_for_answer(&dir, &id, &token, since, Duration::from_secs(20), Duration::from_millis(10));
    stopper.join().unwrap();
    assert!(started.elapsed() < Duration::from_secs(10), "it waited out the timeout: {stopped}");
    assert_eq!((&stopped["ok"], &stopped["error"]["code"], &stopped["result"]["requestId"], &stopped["result"]["recovery"]["nextStep"]),
        (&json!(false), &json!("computer_stopped"), &json!(id), &json!("stop")), "{stopped}");
    assert!(stopped["error"]["message"].as_str().unwrap().contains(id.as_str()), "{stopped}");
    // Waiting again while stopped returns at the first look.
    let again = wait_for_answer(&dir, &id, &token, since, Duration::from_secs(20), Duration::from_millis(10));
    assert_eq!(again["error"]["code"], "computer_stopped", "{again}");
    // The card stays; once the person resumes, approving it is the answer as ever.
    assert_eq!(list_requests(&dir, SystemTime::now()).len(), 1, "the request stays filed");
    record::resume(&dir, SystemTime::now(), |_| Ok(())).unwrap();
    approve(&dir, &id, SystemTime::now()).unwrap();
    let approved = wait_for_answer(&dir, &id, &token, since, Duration::from_secs(20), Duration::from_millis(10));
    assert_eq!(approved["result"]["state"], "approved", "{approved}");
    // A switch that cannot be read counts as stopped here too.
    let since = SystemTime::now();
    let id = id_of(&request(&dir, &me("a"), &token, None, &ask(&["com.apple.Notes"], false), since).unwrap());
    fs::write(dir.join(record::CONTROL_FILE), "{ broken").unwrap();
    let broken = wait_for_answer(&dir, &id, &token, since, Duration::from_secs(20), Duration::from_millis(10));
    assert_eq!((&broken["error"]["code"], &broken["result"]["requestId"], &broken["result"]["recovery"]["nextStep"]),
        (&json!("computer_stopped"), &json!(id), &json!("stop")), "{broken}");
    let _ = fs::remove_dir_all(&dir);
}

/// The person's answer, read before the switch, is told as it is even when Stop came after it: Stop takes the
/// approval back (`grant_revoked`, as the next command would hear), and a denial stays a denial.
#[test]
fn an_answer_given_before_a_stop_is_told_as_it_is() {
    let dir = temp("wait-stop-answered");
    let token = tk("a");
    let since = SystemTime::now();
    register_launch(&dir, &token, &dir.join("home"), "a", None, since).unwrap();
    let id = id_of(&request(&dir, &me("a"), &token, None, &ask(&["com.apple.TextEdit"], false), since).unwrap());
    deny(&dir, &id, noon()).unwrap();
    record::stop_all(&dir, SystemTime::now()).unwrap();
    let denied = wait_for_answer(&dir, &id, &token, since, Duration::from_secs(20), Duration::from_millis(10));
    assert_eq!((&denied["error"]["code"], &denied["result"]["recovery"]["nextStep"]), (&json!("grant_denied"), &json!("stop")), "{denied}");
    record::resume(&dir, SystemTime::now(), |_| Ok(())).unwrap();
    let since = SystemTime::now();
    let id = id_of(&request(&dir, &me("a"), &token, None, &ask(&["com.apple.TextEdit"], false), since).unwrap());
    approve(&dir, &id, SystemTime::now()).unwrap();
    record::stop_all(&dir, SystemTime::now()).unwrap();
    let revoked = wait_for_answer(&dir, &id, &token, since, Duration::from_secs(20), Duration::from_millis(10));
    assert_eq!((&revoked["error"]["code"], &revoked["result"]["requestId"]), (&json!("grant_revoked"), &json!(id)), "{revoked}");
    let _ = fs::remove_dir_all(&dir);
}

/// Before anything is asked with `--wait`: refused while stopped (or while the switch cannot be read), naming no
/// request, since none was filed; nothing while computer use runs.
#[test]
fn a_wait_is_refused_before_asking_while_stopped() {
    let dir = temp("wait-stop-before");
    assert_eq!(stopped_wait(&dir, None), None, "no switch yet: running");
    record::stop_all(&dir, noon()).unwrap();
    let refused = stopped_wait(&dir, None).unwrap();
    assert_eq!((&refused["ok"], &refused["error"]["code"], &refused["result"]["recovery"]["nextStep"]),
        (&json!(false), &json!("computer_stopped"), &json!("stop")), "{refused}");
    assert!(refused["result"]["requestId"].is_null(), "{refused}");
    let message = refused["error"]["message"].as_str().unwrap();
    assert!(message.contains("resume") || message.contains("恢复"), "{message}");
    record::resume(&dir, noon(), |_| Ok(())).unwrap();
    assert_eq!(stopped_wait(&dir, None), None, "resumed");
    fs::write(dir.join(record::CONTROL_FILE), "{ broken").unwrap();
    assert_eq!(stopped_wait(&dir, None).unwrap()["error"]["code"], "computer_stopped");
    let _ = fs::remove_dir_all(&dir);
}
