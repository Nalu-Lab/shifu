//! The shipped binaries are built with a size-oriented release profile (docs/design/performance.md, row 2): symbols
//! stripped, fat LTO, one codegen unit. Each of the three packages is its own build root (the relay and the app are
//! not members of a workspace), so Cargo reads `[profile.release]` from each `Cargo.toml` separately: dropping the
//! block from one of them silently makes that binary several MB larger again. This test fails if that happens.

use std::path::Path;

/// The manifests whose release builds ship: the CLI (`Contents/Resources/bin/shifu`), the relay
/// (`Contents/Resources/remote/shifu-remote`) and the app itself (`Contents/MacOS/shifu-app`).
const MANIFESTS: [&str; 3] = ["Cargo.toml", "remote/Cargo.toml", "app/src-tauri/Cargo.toml"];

fn release_profile(manifest: &str) -> toml::Table {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(manifest);
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    let doc: toml::Table = text.parse().unwrap_or_else(|e| panic!("parse {}: {e}", path.display()));
    doc.get("profile")
        .and_then(|p| p.get("release"))
        .and_then(|r| r.as_table())
        .cloned()
        .unwrap_or_else(|| panic!("{manifest} has no [profile.release]"))
}

#[test]
fn every_shipped_binary_builds_with_the_small_release_profile() {
    for manifest in MANIFESTS {
        let profile = release_profile(manifest);
        let get = |key: &str| profile.get(key).cloned();
        assert_eq!(get("strip"), Some(toml::Value::String("symbols".into())), "{manifest}: strip");
        assert_eq!(get("lto"), Some(toml::Value::String("fat".into())), "{manifest}: lto");
        assert_eq!(get("codegen-units"), Some(toml::Value::Integer(1)), "{manifest}: codegen-units");
        // Unwinding stays: hooks and the MCP server catch panics (src/hook.rs, src/computer/mcp.rs).
        assert_ne!(get("panic"), Some(toml::Value::String("abort".into())), "{manifest}: panic");
    }
}
