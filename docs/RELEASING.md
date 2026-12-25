# Releasing Shifu

How a release is built, signed, notarized and published, which secrets it needs, how to rotate them, and what to do
when something fails. The scripts are the source of truth: `.github/workflows/release.yml`,
`scripts/release/package.sh`, `.github/workflows/update-feed.yml`, `scripts/release/check-docs.py`.

## The flow

1. Prepare the release commit on `main`: bump the version files, point `RELEASE` in `site/tools/build.py` and the
   download links in `README.md`, `README.zh-CN.md`, `docs/INSTALL.md` and `docs/INSTALL.zh-CN.md` at the new tag,
   rebuild the site (`python3 site/tools/build.py`), fold `changelog.d/*.md` into `docs/UPDATES.md` (each note's
   English line in the English half at the top, its Chinese line under `## 中文`).
   `python3 scripts/release/check-docs.py --tag <tag>` must print `ok`.
   Then run the [real-agent smoke test](#real-agent-smoke-test) on the release commit and put its summary on the
   release pull request.
2. Push a tag `remote-v<version>-preview.<n>`. The `release` workflow (macOS runner) then:
   - imports the signing certificate into a temporary keychain (see [Signing modes](#signing-modes)); the decoded
     `.p12` is written owner-only and removed whatever fails, and the keychain and API key are removed by an
     always-run step;
   - runs `check-docs.py --tag`;
   - runs `scripts/release/package.sh <tag>`: helper → app → inside-out signing → notarization and stapling →
     the zip, the in-app update package (`.app.tar.gz` + `.sig`) and `latest.json`, all from the stapled app;
   - checks the package (checksums, signatures, hardened runtime, timestamps, stapled tickets, Gatekeeper, the
     bundled tmux, the CLI) and that the update package is the same app as the zip's;
   - creates a **draft** pre-release with the zip, `SHA256SUMS`, the update package, its `.sig` and `latest.json`.
3. Edit the draft's notes (Chinese, a line with `---`, then English: the app's update card shows the half in the
   menu language) and publish it. The card shows only the newest notes, so what a person must do before or after
   updating stays in the notes of every later release, worded "from <version> or earlier", with a link to the notes
   that say it in full; everything else in them is about this release only. `update-feed.yml` then waits for approval
   (the run shows "Review deployments" for the `update-feed` environment), and once approved copies its `latest.json`
   onto the fixed `update-feed-preview` release, which is where installed apps look for updates. Until it is approved,
   the release is published but no installed app is offered it. An approval can still end with the feed unchanged (no
   `latest.json`, or the feed already offers something newer). A run nobody approves fails after 30 days: start
   the workflow by hand for that tag. A second run waits behind one that is still waiting for approval, and a
   third replaces the second, so approve or reject the waiting run before publishing again or rolling back.
   The agent holding the release claim approves the run in one of two cases (AGENTS.md rule 3), and writes in the
   approval comment which it was. The release pull request says which way this release went out: the claim comment,
   and a later comment if a default release came to need Eddie's yes at any step (a condition failed, or something
   unexpected happened, before the feed moved); the claimant writes that comment when it happens, and the release does
   not switch back. A release that went out by default at every step: just before approving, check again that no P0 or
   P1 issue is open (one reported after publishing counts) and that the build, signing, notarization and package
   checks of this tag went as expected; if not, ask Eddie. A release that needed Eddie's yes at any step: only when he
   has said yes to this release's update in the conversation; quote his words and the date. His yes to tag or publish
   it, for example so that he can download it, is not that yes, and conditions that come to hold later do not replace
   it
   (`gh api -X POST repos/Nalu-Lab/shifu/actions/runs/<run>/pending_deployments -F 'environment_ids[]=<id>' -f state=approved -f comment=…`;
   the id comes from a GET of the same path). A yes Eddie gave for one release's update does not cover the
   next. Nobody bypasses the environment, though the shared GitHub account would allow it.

Nothing is public until the draft is published. A broken draft can simply be deleted together with its tag.

### What the feed refuses

`update-feed.yml` runs `scripts/release/update-manifest.py feed`, which puts a release on the feed only if:

- its `latest.json` names a package that is an asset of `Nalu-Lab/shifu` at that tag, with a signature;
- it is not older than the release the feed offers now. Releases are ordered by tag, preview number included
  (`0.4.4-preview.1` < `0.4.4-preview.2` < `0.4.4` < `0.4.10-preview.1`); `latest.json` itself says only `0.4.4`, so
  the current release is read from its package URL. The same tag again is accepted (to refresh its notes).

A refused release fails the run with the reason and leaves the feed as it is. To move the feed back on purpose (a
withdrawn release), run the workflow by hand with that tag and **force**. If the feed's `latest.json` cannot be listed
or downloaded the run fails rather than skip the check. Tests: `python3 scripts/release/test_update_manifest.py`
(also run by `checks.yml`).

### Real-agent smoke test

Before the tag is pushed, run `scripts/dev/smoke-real-agents.sh` in a checkout of the release commit, on a Mac where
Claude Code and Codex are signed in. A freshly built `shifu` starts a real Claude Code and a real Codex, with the
person's own logins (Eddie approved the API cost on 2026-12-16, #454), and checks what unit tests cannot: Codex in
Bypass starts with no "Hooks need review"; Claude answers a prompt; `shifu ask --you` and `shifu reply` make the round
trip with Claude and with Codex; a remembered read folder (#433) lets Claude read without asking, while a conversation
without it is asked. It takes a few minutes and a handful of one-line prompts on the cheapest models
(`SMOKE_CLAUDE_MODEL`, default `haiku`; `SMOKE_CODEX_MODEL`, default `gpt-6-luna`).

It runs in a temporary Shifu home and private tmux servers (never the running Shifu, the relay or a window), and it
can be run from inside a Shifu conversation. Its header says what the agents write under `~/.claude`,
`~/.claude.json` and `~/.codex`, which of that it removes again, and what stays. Paste the summary it prints (also
`summary.txt` in the log folder it names) into a comment on the release pull request. A FAIL is a finding like any
other: rank it (AGENTS.md rule 4); a P0 or P1 holds the release, a P2 or P3 is filed and does not.

## Release profile

The CLI, the relay and the app each set `[profile.release]` in their own `Cargo.toml` (`strip = "symbols"`,
`lto = "fat"`, `codegen-units = 1`; `tests/release_profile.rs` checks all three). The shipped binaries are about a
fifth to two fifths smaller, and their clean release builds take 2–3.5 times as long (on a busy development Mac:
CLI 20 → 40 s, relay 27 → 97 s, app 80 → 210 s). `build-cache.py run` stops a build after 20 minutes unless told
otherwise, which a slow runner could reach: the last seven release runs before this profile already spent 290–914 s
in `tauri build`, always with a cold cache. So `build:desktop`, which `package.sh` uses, gives it an hour
(`--timeout-seconds 3600`, checked by `tests/test_build_cache.py`); the release job has GitHub's six-hour limit.
Stripping happens at link time, before `package.sh` signs anything. A macOS crash report from a release build
shows addresses instead of Rust function names (no release keeps a dSYM today; `debug = "line-tables-only"` with
`split-debuginfo = "packed"` would produce one beside the binary if that is ever wanted). The wasm crate in
`remote/crypto` is its own build and keeps Cargo's defaults.

## Pinned actions

Every `uses:` in `.github/workflows/*.yml` names a full commit SHA, with the release it was taken from in a comment
(`actions/checkout@<sha> # v4.4.0`), so a moved or hijacked tag cannot change what runs next to the signing secrets.
To update one, take the new release's commit (dereference an annotated tag) and replace SHA and comment everywhere:

```sh
gh api repos/actions/checkout/git/ref/tags/v4.4.0 --jq '.object.type + " " + .object.sha'
# type "tag": gh api repos/actions/checkout/git/tags/<sha> --jq .object.sha
```

The release job does not restore a cached `wasm-bindgen` executable: the desktop build installs `wasm-bindgen-cli`
with `cargo install --locked`. Apple's Developer ID G2 intermediate, downloaded only when the runner lacks it, is
checked against its SHA-256 in `release.yml` before it is imported (it expires 2031-09-17; Apple's replacement needs
a new hash).

## Signing modes

`release.yml` picks one, from the secrets that are set:

| Mode | Secrets | Signature | Gatekeeper on first open |
| --- | --- | --- | --- |
| Developer ID, notarized | all five `APPLE_*` below | `Developer ID Application: … (TEAMID)`, hardened runtime, secure timestamp, notarized, stapled | opens after one "downloaded from the internet" question |
| Self-signed (0.4.1 – 0.4.6) | `SHIFU_RELEASE_P12`, `SHIFU_RELEASE_P12_PASSWORD` | "Shifu Release Signing", hardened runtime, no timestamp | blocked until allowed in Privacy & Security |
| Ad-hoc | none | `-` | blocked; permissions lost on every update |

Some but not all of the five Apple secrets is an error, not a fallback. Once the first notarized release is out, set
the repository **variable** `SHIFU_REQUIRE_NOTARIZATION` to `true` (Settings → Secrets and variables → Actions →
Variables): the workflow then refuses to build without the Apple secrets, because a release that went back to the
self-signed certificate would cost every user their Computer Use permissions again.

Every certificate signature (self-signed or Developer ID) is applied inside out by `package.sh`:

1. `Shifu Computer Use.app` (`native/computer-use-macos/build-app.sh`, with
   `native/computer-use-macos/ShifuComputerUse.entitlements`); notarized and stapled on its own before it is copied
   anywhere, so the copy inside Shifu.app, the zip's `helpers/` and an installed one are the same bytes.
2. Every Mach-O file in `Shifu.app/Contents/Resources` except the helper: `bin/shifu`, `bin/tmux`,
   `remote/shifu-remote` (Tauri leaves them with the linker's ad-hoc signature, which notarization refuses).
3. `Shifu.app` itself, with `app/src-tauri/entitlements/Shifu.entitlements`.
4. The zip's `bin/shifu` and `bin/tmux` are copies of the signed ones in the app (same cdhash, so notarizing the app
   covers them; a bare executable cannot carry a stapled ticket, Gatekeeper looks it up online). Any Mach-O that a
   dependency of `bin/web` might bring is signed too.
5. Shifu.app and `bin/` go to Apple in one submission; the ticket is stapled to Shifu.app.

`package.sh` reads these variables (the workflow sets them; you can set them for a local run):

| Variable | Meaning |
| --- | --- |
| `SHIFU_RELEASE_IDENTITY` | codesign identity; unset or `-` = ad-hoc. A `Developer ID Application: … (TEAMID)` identity also gets `--timestamp`, and its team id is compiled into the app as `SHIFU_APPLE_TEAM_ID` (see [Computer Use helper](#the-computer-use-helper-after-the-switch)). |
| `SHIFU_NOTARY_KEY`, `SHIFU_NOTARY_KEY_ID`, `SHIFU_NOTARY_ISSUER` | path of the App Store Connect API key (`.p8`), its key id, its issuer id. All three or none; they require a Developer ID identity. |

It unsets `APPLE_API_KEY`, `APPLE_API_ISSUER`, `APPLE_API_KEY_PATH`, `APPLE_ID`, `APPLE_PASSWORD` and `APPLE_TEAM_ID`
before `tauri build`, because Tauri notarizes on its own when it sees them; here notarization happens once, after
the inside-out signing. Notarization logs land in `target/release-package.noindex/notarization/`.

## Secrets

Repository → Settings → Secrets and variables → Actions → New repository secret.

| Secret | Content |
| --- | --- |
| `APPLE_DEVELOPER_ID_P12` | base64 of a `.p12` holding the **Developer ID Application** certificate, its private key and (recommended) Apple's Developer ID G2 intermediate. One line, `base64 -i developer-id.p12`. |
| `APPLE_DEVELOPER_ID_P12_PASSWORD` | the password the `.p12` was exported with. |
| `APPLE_API_KEY_P8` | the App Store Connect API key file `AuthKey_<KEYID>.p8`: either its text as is (`-----BEGIN PRIVATE KEY-----` …) or its base64. |
| `APPLE_API_KEY_ID` | the key's id, 10 characters, e.g. `2X9R4HXF34` (also in the file name). |
| `APPLE_API_ISSUER_ID` | the issuer id shown above the key list, a UUID such as `57246542-96fe-1a63-e053-0824d011072a`. |
| `SHIFU_RELEASE_P12`, `SHIFU_RELEASE_P12_PASSWORD` | the old self-signed certificate. Keep them until the first notarized release is published, then they can be deleted. |
| `TAURI_SIGNING_PRIVATE_KEY`, `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | the in-app updater's minisign key (unchanged by any of this). |

With `gh` (from a machine where you are logged in as an admin of the repository):

```sh
base64 -i developer-id.p12 | gh secret set APPLE_DEVELOPER_ID_P12 -R Nalu-Lab/shifu
gh secret set APPLE_DEVELOPER_ID_P12_PASSWORD -R Nalu-Lab/shifu     # paste, Enter
gh secret set APPLE_API_KEY_P8 -R Nalu-Lab/shifu < AuthKey_XXXXXXXXXX.p8
gh secret set APPLE_API_KEY_ID -R Nalu-Lab/shifu --body XXXXXXXXXX
gh secret set APPLE_API_ISSUER_ID -R Nalu-Lab/shifu --body 00000000-0000-0000-0000-000000000000
```

### Getting the Developer ID certificate

The account holder of the Apple Developer Program team does this (only the Account Holder can create Developer ID
certificates).

1. Make a private key and a certificate signing request (CSR), once:

   ```sh
   mkdir -p ~/.shifu/signing/apple && cd ~/.shifu/signing/apple && umask 077
   openssl req -new -newkey rsa:2048 -nodes -keyout developer-id.key -out developer-id.csr \
     -subj "/CN=Shifu Developer ID/C=US"
   ```

   `developer-id.key` never leaves this folder except inside the password-protected `.p12`.
2. developer.apple.com → Account → Certificates, IDs & Profiles → Certificates → **+** → under Software choose
   **Developer ID Application** → Continue → Profile Type **G2 Sub-CA (Xcode 11.4.1 or later)** → upload
   `developer-id.csr` → Continue → **Download** (`developerID_application.cer`).
3. Turn the `.cer` and the key into a `.p12`:

   ```sh
   cd ~/.shifu/signing/apple
   openssl x509 -inform DER -in ~/Downloads/developerID_application.cer -out developer-id.pem
   curl -fsSLO https://www.apple.com/certificateauthority/DeveloperIDG2CA.cer
   openssl x509 -inform DER -in DeveloperIDG2CA.cer -out DeveloperIDG2CA.pem
   # The certificate must belong to this key: the two lines must be equal.
   openssl x509 -noout -pubkey -in developer-id.pem | openssl sha256
   openssl pkey -pubout -in developer-id.key | openssl sha256
   openssl x509 -noout -subject -enddate -in developer-id.pem   # CN=Developer ID Application: … (TEAMID), OU=TEAMID
   pass=$(openssl rand -base64 24); echo "$pass"                  # → APPLE_DEVELOPER_ID_P12_PASSWORD
   openssl pkcs12 -export -legacy -inkey developer-id.key -in developer-id.pem -certfile DeveloperIDG2CA.pem \
     -name "Developer ID Application" -out developer-id.p12 -passout "pass:$pass"
   ```

   `-legacy` matters: macOS `security import` (which the workflow uses) rejects OpenSSL 3/4's default AES-encrypted
   `.p12`. If your OpenSSL has no `-legacy`, use `-keypbe PBE-SHA1-3DES -certpbe PBE-SHA1-3DES -macalg sha1`.
4. Optional check on a Mac: `security import developer-id.p12 -k <a temporary keychain> -P "$pass"` then
   `security find-identity -v -p codesigning <that keychain>` lists `Developer ID Application: … (TEAMID)`.

### Getting the App Store Connect API key

appstoreconnect.apple.com → Users and Access → **Integrations** → App Store Connect API → **Team Keys** → **+** (the
first time: Request Access, which the Account Holder accepts) → name `Shifu notarization`, access **Developer** →
Generate. Download `AuthKey_<KEYID>.p8` (it can be downloaded only once), note the **Key ID** and the **Issuer ID**
shown above the list.

## Entitlements

Hardened runtime forbids JIT, unsigned executable memory, `DYLD_*` variables and loading libraries not signed by
Apple or the same team, unless an entitlement allows it. Shifu needs none of those exceptions; both entitlements
files are empty dictionaries with the reasons written inside:

- `app/src-tauri/entitlements/Shifu.entitlements` (also `bundle.macOS.entitlements` in `tauri.conf.json`, with
  `hardenedRuntime: true`, so a local `build:desktop` signs the same way). WKWebView's JavaScript JIT runs in Apple's
  WebContent process, not in Shifu, so no `com.apple.security.cs.allow-jit`. No third-party dylibs, so no
  `disable-library-validation`. The osascript calls (closed-lid setting, the updater's privileged install) are
  `do shell script … with administrator privileges` inside osascript and send no Apple Event to another app, so no
  `com.apple.security.automation.apple-events`.
- `native/computer-use-macos/ShifuComputerUse.entitlements`. Accessibility and Screen Recording are TCC permissions,
  not entitlements. The helper sends no Apple Events. The private symbols it resolves with `dlopen`/`dlsym` come from
  Apple's own frameworks (SkyLight, HIServices), which pass library validation.
- `bin/shifu`, `bin/tmux`, `remote/shifu-remote` are signed with the hardened runtime and no entitlements.

Note that hardened runtime makes dyld drop `DYLD_*` variables from Shifu's own environment, so they do not reach the
agents it starts either. Add a key only with its reason next to it, and test it as below.

### Testing hardened runtime locally

No Apple account is needed: the local identity behaves the same as far as the runtime is concerned.

```sh
bash scripts/local-signing.sh create          # once: "Shifu Local Signing" in the login keychain
SHIFU_RELEASE_IDENTITY="Shifu Local Signing" bash scripts/release/package.sh remote-v0.0.0-preview.1
```

Then run a copy as a separate instance, without touching the Shifu you use: copy `Shifu.app` into a `.noindex`
folder, set its `CFBundleIdentifier` to a test id (e.g. `dev.longado.shifu.hr1`, so WebKit storage stays apart) and
re-sign the bundle (`codesign --force --sign "Shifu Local Signing" --options runtime --entitlements
app/src-tauri/entitlements/Shifu.entitlements <copy>`), then start `<copy>/Contents/MacOS/shifu-app` with
`HOME=<tmp>/home SHIFU_APP_HOME=<tmp>/apphome SHIFU_APP_SOCKET=<unique> SHIFU_TMUX=<copy>/Contents/Resources/bin/tmux`
and a fake `claude` first on `PATH`. Check the window, the first-run screen, a started session, `shifu status` with
the bundled CLI, a `shifu hook claude Stop` (notifications; register the copy with `lsregister -f` first or
notifications fall back to Terminal's id), and `shifu computer doctor` / `get-app-state --app pid:<PID>` with
`SHIFU_COMPUTER_HELPER` pointing at a hardened helper copy outside the app bundle. Quit the copy by PID, kill its tmux
server, `lsregister -u` it, and remove `~/Library/{WebKit,Caches}/<test id>`.

## The switch from the self-signed certificate

**In-app updater.** Tauri's updater checks the update package's minisign signature (`TAURI_SIGNING_PRIVATE_KEY`,
public half in `tauri.conf.json`) and replaces the bundle; it does not look at the code signature
(`tauri-plugin-updater`, `install_inner` on macOS: extract, swap, no `codesign`/`spctl`). So 0.4.4 – 0.4.6 update to
the notarized release in the app like to any other.

**macOS permissions.** TCC ties permissions to the designated requirement, which changes from
`certificate leaf = H"656f84a1…"` to `anchor apple generic … certificate leaf[subject.OU] = <TEAMID>`. After the
switch macOS asks once more: Accessibility and Screen Recording for Shifu Computer Use, and possibly folder access
(Desktop, Documents) for Shifu. Notification permission follows the bundle id and stays. From then on the requirement
names the team, not one certificate, so renewing the Developer ID certificate does not ask again.

### The Computer Use helper after the switch

`app/src-tauri/src/update.rs` replaces an installed helper with the app's copy only when both have the same
designated requirement. The one exception is this switch: the installed helper satisfies the pinned old requirement
`identifier "dev.longado.shifu.computer-use" and certificate leaf = H"656f84a16146cebd29c641a87c361defa0c45e53"` and
the bundled one satisfies `identifier "dev.longado.shifu.computer-use" and anchor apple generic and certificate
1[field.1.2.840.113635.100.6.2.6] exists and certificate leaf[field.1.2.840.113635.100.6.1.13] exists and certificate
leaf[subject.OU] = "<TEAMID>"`, where `<TEAMID>` is compiled into the app from `SHIFU_APPLE_TEAM_ID` at build time
(the staged copy is checked again before it is moved in). Both checks are `codesign --verify -R=…`, so they rest on
the signatures, not on what the bundles say about themselves. The previous helper is kept in
`~/.shifu/computer/backups/app-update-<seconds>` (the next replacement removes that copy's
signed files, by name, if its signature is intact and Shifu's, and the folders that are then empty; Apple's ticket stays), and the app shows one notice that macOS will ask for Accessibility and
Screen Recording again. Helpers with any other signature (built from source, ad-hoc) are left alone, as before.

The docs, site and release notes for the switch shipped with 0.4.7 (#199), the first notarized release; the one-time
patch that carried their wording has been retired.

## Rotating

- **Developer ID certificate** (valid 5 years; Apple allows a few at once). Make a new CSR and certificate as above,
  export a new `.p12`, replace `APPLE_DEVELOPER_ID_P12` and its password. The team id stays the same, so users keep
  their permissions and the helper sync is unaffected. Let the old certificate expire rather than revoking it: what
  was signed with a secure timestamp while it was valid keeps opening after it expires, whereas revoking it can make
  Gatekeeper refuse releases signed with it. Revoke only if its private key leaked.
- **API key.** Create a new key, replace `APPLE_API_KEY_P8` and `APPLE_API_KEY_ID` (the issuer id stays), then revoke
  the old key in App Store Connect. Revoking a key does not affect anything already notarized.
- **`.p12` password.** Re-export the `.p12` with a new password and replace both secrets together.
- **Changing teams** would change every user's designated requirement again: avoid it. If it must happen, extend the
  helper sync in `update.rs` with the previous team's requirement the way it handles the old self-signed leaf.

## When notarization fails

The `Build the package` step stops at `notarize_zip` and prints Apple's log (also in
`target/release-package.noindex/notarization/<helper|app>-log.json` on the runner). Nothing is uploaded. Re-running
the same job for the same tag, with nothing changed, is allowed (the last three cases below). A failure that needs
a change is "unexpected" under AGENTS.md rule 3: before deleting or pushing any tag, write on the release pull
request that this release now waits for Eddie's yes, tell him what failed, and go on only with his yes. Then delete
the tag (`git push --delete origin <tag>`), fix, tag again; the update of such a release needs his yes for that
update as well (step 3 of [The flow](#the-flow)).

- **`Invalid`** with issues in the log: usually a Mach-O that is not signed with the Developer ID, lacks the hardened
  runtime (`The executable does not have the hardened runtime enabled`) or the secure timestamp (`The signature does
  not include a secure timestamp`), or carries `com.apple.security.get-task-allow`. The log names the path: make sure
  `package.sh` signs it (a new binary in `Contents/Resources`, or a native module under `bin/web`) and that the
  helper is still signed by `build-app.sh` with `--options runtime`.
- **`The signature of the binary is invalid`** after signing: something modified the bundle after `codesign` (e.g. a
  file written into `Shifu.app`). Sign last; staple only after notarization.
- **HTTP 401 / `Unable to authenticate`**: wrong `APPLE_API_KEY_ID` / `APPLE_API_ISSUER_ID`, a revoked key, or a
  `.p8` that was pasted with lost line breaks (paste its base64 instead).
- **Agreement errors (HTTP 403)**: the Account Holder has to accept updated agreements on developer.apple.com.
- **Timeout / `In Progress`**: Apple's service is slow; re-run the job. `xcrun notarytool history` and
  `xcrun notarytool info <submission id>` (same `--key/--key-id/--issuer`) show what happened to a submission.
- **`stapler staple` fails with error 65** right after `Accepted`: the ticket is not yet published; re-run the job.
- **`spctl` rejects** with `source=Unnotarized Developer ID`: the stapling step was skipped or ran on another copy.

Do not work around a failed notarization by removing the Apple secrets: that builds a self-signed release and moves
users back to the old certificate (blocked by `SHIFU_REQUIRE_NOTARIZATION` once set).
