//! `shifu computer mcp`: the same commands as the CLI, served as MCP tools over stdio (JSON-RPC 2.0, one message
//! per line). Each tool call is turned into the CLI's own arguments and goes through `request`, the foreground gate
//! and the relay exactly as the CLI does, so quiet rules and `background_only` behave the same. A screenshot comes
//! back as an MCP image as well as its saved path, so a model sees it without opening a file.
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]
use serde_json::{Value, json};
use std::collections::HashSet;
use std::io::{BufRead, Write};
use std::path::Path;
use std::sync::{Arc, Mutex};

use super::foreground::Gate;

/// Newest first; an `initialize` asking for one of these gets it back, any other gets the newest.
pub const PROTOCOL_VERSIONS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
/// The longest screenshot edge MCP asks for unless the caller names one: what vision models use without downscaling.
pub const DEFAULT_MAX_EDGE: u32 = 1568;
/// A saved screenshot larger than this is not inlined; the response keeps its path instead.
pub const MAX_INLINE_IMAGE: u64 = 3 * 1024 * 1024;
/// The tools a batch may call: those that change nothing on screen.
const BATCHABLE: [&str; 8] = ["guide", "doctor", "capabilities", "list_apps", "list_windows", "get_window_state", "get_desktop_state", "zoom"];

/// Whether a `tools/call` may run in a batch: a batchable tool, asked for nothing that may bring a window forward.
fn batchable(params: &Value) -> bool {
    let foreground = ["restore_window", "keep_foreground", "foreground_fallback"]
        .iter().any(|key| params["arguments"].get(*key).is_some_and(|v| !v.is_null() && *v != false));
    BATCHABLE.contains(&params["name"].as_str().unwrap_or("")) && !foreground
}
/// How long a call waits for its reply to be written before telling the relay it was not delivered; under the
/// relay's own wait for that answer (`runtime::ACK_TIMEOUT`, 5 s).
const ACK_WAIT: std::time::Duration = std::time::Duration::from_secs(4);
/// One incoming message at most; a longer line is answered with a parse error and skipped.
const MAX_LINE: usize = 8 * 1024 * 1024;
/// Messages waiting behind a running call; more are refused (-32000) so a pipelining client cannot exhaust memory.
const MAX_QUEUED: usize = 64;
/// Reply bytes waiting for a client that is not reading; past this the connection is closed.
const MAX_PENDING_OUTPUT: usize = 64 * 1024 * 1024;

/// The helper session for this MCP connection, unique to it: `<SHIFU_ID>.mcp-<pid>-<random>` when Shifu started the
/// client (the conversation stays readable at the front), else `mcp-<pid>-<random>`, never the CLI's `default`. Two
/// connections, even of one conversation, never share a snapshot cache, so neither resolves the other's indexes.
pub fn session_name(shifu_id: Option<&str>) -> String {
    let conversation = shifu_id.map(str::trim).filter(|id| !id.is_empty());
    let mut random = [0u8; 6];
    let read = std::fs::File::open("/dev/urandom").and_then(|mut f| std::io::Read::read_exact(&mut f, &mut random));
    if read.is_err() {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        random.copy_from_slice(&nanos.to_le_bytes()[..6]);
    }
    let hex: String = random.iter().map(|b| format!("{b:02x}")).collect();
    let own = format!("mcp-{}-{hex}", std::process::id());
    match conversation { Some(id) => format!("{id}.{own}"), None => own }
}

#[derive(Clone, Copy)]
enum Kind { Text, Integer, Number, Signed, Positive, Flag, OneOf(&'static [&'static str]) }

struct Param { name: &'static str, flag: &'static str, kind: Kind, about: &'static str }

const fn p(name: &'static str, flag: &'static str, kind: Kind, about: &'static str) -> Param { Param { name, flag, kind, about } }

const APP: Param = p("app", "--app", Kind::Text, "Target app: bundle ID (com.apple.TextEdit), pid:PID, or the app's name.");
const WINDOW_ID: Param = p("window_id", "--window-id", Kind::Integer, "Window ID from list_windows. Name the window explicitly when the app has several.");
const WINDOW_INDEX: Param = p("window_index", "--window-index", Kind::Integer, "Window position in list_windows order; instead of window_id.");
const BACKGROUND_ONLY: Param = p("background_only", "--background-only", Kind::Flag, "Strict no-interruption mode: only reads and set_value on text fields are allowed; anything else is refused before it runs. Use it when the person asked not to be interrupted, and do not drop it to get around a refusal.");
const ELEMENT_INDEX: Param = p("element_index", "--element-index", Kind::Integer, "Element index from the latest observation's treeText; pass that observation's snapshot.id as snapshot_id. Indexes go stale after the window changes: observe again rather than guess.");
const CAPTURE_ID: Param = p("capture_id", "--capture-id", Kind::Text, "For a coordinate action: result.screenshot.captureId of the window screenshot the point was read from (get_window_state, an action's observation, or a window zoom). Good once, within 60 s; if the window moved or something now covers the point, nothing is sent (stale_capture). A null captureId cannot be used: observe again. A display screenshot's or display zoom's ID is for looking only (display_capture_not_actionable). Background only, not with restore_window.");
const ELEMENT_FRAMES: Param = p("element_frames", "--element-frames", Kind::Flag, "Add result.snapshot.elementFrames: each element's box in this screenshot's pixels, [x,y,width,height], keyed by element index (space \"window\": no screenshot, window points). Use it to find an element in the image without scaling by hand.");
const DISPLAY: Param = p("display", "--display", Kind::Integer, "Display ID from get_desktop_state's displays.");
const ZOOM_X: Param = p("x", "--x", Kind::Signed, "Region's left edge in window-local points (may be left of the window; it is clipped).");
const ZOOM_Y: Param = p("y", "--y", Kind::Signed, "Region's top edge in window-local points (may be above the window; it is clipped).");
const WIDTH: Param = p("width", "--width", Kind::Positive, "Region width in points, more than 0.");
const HEIGHT: Param = p("height", "--height", Kind::Positive, "Region height in points, more than 0.");
const ZOOM_APP: Param = p("app", "--app", Kind::Text, "Target app, with window_id (bundle ID, pid:PID or name). Leave out with display.");
const ZOOM_WINDOW_ID: Param = p("window_id", "--window-id", Kind::Integer, "Window ID from list_windows or get_desktop_state, with app. Leave out with display.");
const ZOOM_DISPLAY: Param = p("display", "--display", Kind::Integer, "Instead of app and window_id: a display ID from get_desktop_state. The image shows only the windows of the apps your grant covers.");
const ZOOM_MENUBAR: Param = p("menubar", "--menubar", Kind::Flag, "Instead of a region: the menu bar strip at the top of display (the main display without it), whatever is on screen in it: every app's menu bar icons, the clock, notification indicators and the top edge of any window reaching into it; nothing below the strip. Needs a grant asked with menubar: true (grant_scope otherwise).");
const SNAPSHOT_ID: Param = p("snapshot_id", "--snapshot-id", Kind::Text, "Required with any element index: result.snapshot.id of the observation the index was read from. The helper refuses (observe_first) unless that is still its latest snapshot of the window.");
const X: Param = p("x", "--x", Kind::Number, "Window-local x in points (screenshot pixels divided by scaleX).");
const Y: Param = p("y", "--y", Kind::Number, "Window-local y in points (screenshot pixels divided by scaleY).");
const NO_SCREENSHOT: Param = p("no_screenshot", "--no-screenshot", Kind::Flag, "Skip the screenshot.");
const SCREENSHOT_FORMAT: Param = p("screenshot_format", "--screenshot-format", Kind::OneOf(&["png", "jpeg"]), "Screenshot format; jpeg is smaller for photo-like windows. Default png.");
const SCREENSHOT_SCALE: Param = p("screenshot_scale", "--screenshot-scale", Kind::Number, "Screenshot pixels per window point, e.g. 0.5.");
const SCREENSHOT_MAX_EDGE: Param = p("screenshot_max_edge", "--screenshot-max-edge", Kind::Integer, "Longest screenshot edge in pixels. Default here 1568.");
const FULL_TREE: Param = p("full_tree", "--full-tree", Kind::Flag, "Return the full element tree instead of the changes since the last full snapshot.");
const MATCH: Param = p("match", "--match", Kind::Text, "Keep only elements whose line contains this text; indexes are kept.");
const ROLE: Param = p("role", "--role", Kind::Text, "Keep only these element types, e.g. button or 'text field,link'.");
const WITHIN: Param = p("within", "--within", Kind::Integer, "Read only this element index and what is under it.");
const ANCESTORS: Param = p("ancestors", "--ancestors", Kind::Flag, "With match or role: also show the parents of each matched element.");
const LIMIT: Param = p("limit", "--limit", Kind::Integer, "Most elements to show (1 to 1200).");
const WAIT_FOR: Param = p("wait_for", "--wait-for", Kind::Text, "Observe again until element text containing this appears (needs a full tree; never repeats an action).");
const WAIT_FOR_GONE: Param = p("wait_for_gone", "--wait-for-gone", Kind::Text, "Observe again until element text containing this is gone.");
const WAIT_FOR_ENABLED: Param = p("wait_for_enabled", "--wait-for-enabled", Kind::Text, "Observe again until the element matching this text is enabled.");
const WAIT_FOR_WINDOW: Param = p("wait_for_window", "--wait-for-window", Kind::Text, "Wait for a window whose title contains this; after an action, a newly opened one in the same process.");
const TIMEOUT_MS: Param = p("timeout_ms", "--timeout-ms", Kind::Integer, "Most milliseconds to wait for the conditions (at most 30000). On an action without idle_wait_ms, also the most to wait for the person to stop typing in the target app (or, for foreground or clipboard steps, to be idle).");
const EXPECT_PATH: Param = p("expect_path", "--expect-path", Kind::Text, "Absolute path that must exist afterwards.");
const EXPECT_MISSING_PATH: Param = p("expect_missing_path", "--expect-missing-path", Kind::Text, "Absolute path that must not exist afterwards.");
const FOREGROUND_FALLBACK: Param = p("foreground_fallback", "--foreground-fallback", Kind::Flag, "With a wait condition: read once briefly in the foreground before timing out, then restore the previous app. Skipped while the person is using the computer. Only with the person's permission to take the foreground.");
const RESTORE_WINDOW: Param = p("restore_window", "--restore-window", Kind::Flag, "Bring the window to the front for this step. Runs only after the person has been idle for 10 seconds (else user_active), then restores their app, window and mouse. Only when the background route does not work and the person allows it.");
const KEEP_FOREGROUND: Param = p("keep_foreground", "--keep-foreground", Kind::Flag, "With restore_window, in the middle of a multi-step foreground flow: keep the foreground for the next step (leave it off the last step).");
const IDLE_WAIT_MS: Param = p("idle_wait_ms", "--idle-wait-ms", Kind::Integer, "Most milliseconds to wait for the person before an action: to stop typing in the target app, or, for foreground or clipboard steps, to be idle (default 90000, at most 600000).");
const TEXT: Param = p("text", "--text", Kind::Text, "The text, sent literally.");
const KEY: Param = p("key", "--key", Kind::Text, "Key or chord, e.g. Return, Escape, Tab, CmdOrCtrl+A, Cmd+Shift+G.");

const SCREENSHOT: [&Param; 4] = [&NO_SCREENSHOT, &SCREENSHOT_FORMAT, &SCREENSHOT_SCALE, &SCREENSHOT_MAX_EDGE];
const WAITS: [&Param; 7] = [&WAIT_FOR, &WAIT_FOR_GONE, &WAIT_FOR_ENABLED, &WAIT_FOR_WINDOW, &TIMEOUT_MS, &EXPECT_PATH, &EXPECT_MISSING_PATH];
const FOREGROUND: [&Param; 3] = [&RESTORE_WINDOW, &KEEP_FOREGROUND, &IDLE_WAIT_MS];

struct Tool {
    name: &'static str,
    /// The CLI subcommand it runs; `None` for the tools answered here (guide, doctor).
    command: Option<&'static str>,
    about: &'static str,
    read_only: bool,
    own: Vec<&'static Param>,
    required: &'static [&'static str],
    /// A window tool: takes the screenshot, wait and foreground options and may return a screenshot.
    window: bool,
}

impl Tool {
    fn params(&self) -> Vec<&'static Param> {
        let mut all = self.own.clone();
        if self.window {
            all.extend([&WINDOW_ID, &WINDOW_INDEX]);
            all.extend(SCREENSHOT);
            all.push(&ELEMENT_FRAMES);
            if self.name != "get_window_state" { all.push(&FULL_TREE); }
            all.extend(WAITS);
            all.extend(FOREGROUND);
        }
        if self.command.is_some() && !matches!(self.name, "capabilities" | "request_access") { all.push(&BACKGROUND_ONLY); }
        if self.indexed() { all.push(&SNAPSHOT_ID); }
        all
    }

    /// Whether the tool can act on an element by index.
    fn indexed(&self) -> bool { self.own.iter().any(|p| p.name.ends_with("element_index")) }

    fn schema(&self) -> Value {
        let mut properties = serde_json::Map::new();
        for param in self.params() {
            let mut schema = match param.kind {
                Kind::Text => json!({"type":"string"}),
                Kind::Integer => json!({"type":"integer","minimum":0}),
                Kind::Number => json!({"type":"number","minimum":0}),
                Kind::Signed => json!({"type":"number"}),
                Kind::Positive => json!({"type":"number","exclusiveMinimum":0}),
                Kind::Flag => json!({"type":"boolean"}),
                Kind::OneOf(values) => json!({"type":"string","enum":values}),
            };
            schema["description"] = json!(param.about);
            properties.insert(param.name.into(), schema);
        }
        json!({"type":"object","properties":properties,"required":self.required,"additionalProperties":false})
    }

    fn describe(&self) -> Value {
        json!({"name":self.name,"description":self.about,"inputSchema":self.schema(),
            "annotations":{"readOnlyHint":self.read_only}})
    }

    /// The CLI arguments for these MCP arguments, checked against the schema; `request` then checks them as it does
    /// the CLI's. A `false` flag or a `null` value is the same as leaving it out.
    fn cli_args(&self, arguments: &Value) -> Result<Vec<String>, String> {
        let command = self.command.ok_or("not a CLI tool")?;
        let mut args = vec![command.to_string()];
        let empty = serde_json::Map::new();
        let given = match arguments {
            Value::Null => &empty,
            Value::Object(map) => map,
            _ => return Err("arguments must be an object".into()),
        };
        let params = self.params();
        for (name, value) in given {
            let param = params.iter().find(|p| p.name == name).ok_or_else(|| format!("unknown argument {name} for {}", self.name))?;
            if value.is_null() { continue; }
            let word = match param.kind {
                Kind::Flag => match value.as_bool() {
                    Some(true) => { args.push(param.flag.into()); continue; }
                    Some(false) => continue,
                    None => return Err(format!("{name} must be true or false")),
                },
                Kind::Text => value.as_str().ok_or_else(|| format!("{name} must be a string"))?.to_string(),
                Kind::OneOf(values) => {
                    let text = value.as_str().filter(|v| values.contains(v));
                    text.ok_or_else(|| format!("{name} must be one of {}", values.join(", ")))?.to_string()
                }
                Kind::Integer => match value.as_u64() {
                    Some(n) => n.to_string(),
                    // Models sometimes send 3.0 for 3.
                    None => match value.as_f64() {
                        Some(n) if n >= 0.0 && n.fract() == 0.0 && n <= u32::MAX as f64 => (n as u64).to_string(),
                        _ => return Err(format!("{name} must be a non-negative integer")),
                    },
                },
                Kind::Number => match value.as_f64() {
                    Some(n) if n.is_finite() && n >= 0.0 => n.to_string(),
                    _ => return Err(format!("{name} must be a non-negative number")),
                },
                Kind::Positive => match value.as_f64() {
                    Some(n) if n.is_finite() && n > 0.0 => n.to_string(),
                    _ => return Err(format!("{name} must be a number more than 0")),
                },
                Kind::Signed => match value.as_f64() {
                    Some(n) if n.is_finite() => n.to_string(),
                    _ => return Err(format!("{name} must be a number")),
                },
            };
            args.push(param.flag.into());
            args.push(word);
        }
        for name in self.required {
            if given.get(*name).is_none_or(Value::is_null) { return Err(format!("{} needs {name}", self.name)); }
        }
        Ok(args)
    }
}

fn tools() -> Vec<Tool> {
    #[allow(clippy::too_many_arguments)]
    fn tool(name: &'static str, command: Option<&'static str>, read_only: bool, window: bool, own: Vec<&'static Param>,
        required: &'static [&'static str], about: &'static str) -> Tool {
        Tool { name, command, about, read_only, own, required, window }
    }
    let app_only: &'static [&'static str] = &["app"];
    vec![
        tool("guide", None, true, false, vec![], &[],
            "How to use these tools safely: choosing windows, element indexes, one action at a time, checking results, not interrupting the person. Read it once before the first action."),
        tool("doctor", None, true, false, vec![], &[],
            "Check that the Shifu Computer Use helper is installed and signed and whether Accessibility and Screen Recording are granted. Opens no permission prompt; nextStep says what the person needs to do."),
        tool("request_access", Some("request"), false, false,
            vec![const { &p("app", "--app", Kind::Text, "Bundle IDs of the apps to operate, comma separated, e.g. com.apple.TextEdit,com.apple.finder. May be left out with menubar.") },
                const { &p("reason", "--reason", Kind::Text, "Why, in a sentence the person reads on the approval card.") },
                const { &p("foreground", "--foreground", Kind::Flag, "Also allow foreground steps (restore_window, keep_foreground, paste_text, copy/cut/paste shortcuts).") },
                const { &p("menubar", "--menubar", Kind::Flag, "Also allow screenshots of the menu bar strip (zoom with menubar: true), which show whatever is in the top strip of the screen: every app's menu bar icons, the clock, notification indicators and the top edge of any window reaching into it; the card says so.") },
                const { &p("for", "--for", Kind::Text, "How long, e.g. 30m or 2h; default 2h, at most 24h.") }],
            &["reason"],
            "Ask the person for access to apps. Until they approve it in the Shifu desktop app every read and action is refused (grant_required); then this connection can read and operate only those apps. Tell the person you are waiting, and do not ask again meanwhile."),
        tool("capabilities", Some("capabilities"), true, false, vec![], &[],
            "What the installed helper supports on this Mac (actions, observation and input features)."),
        tool("list_apps", Some("list-apps"), true, false, vec![], &[],
            "List running apps with their bundle IDs and pids."),
        tool("list_windows", Some("list-windows"), true, false, vec![&APP], app_only,
            "List an app's windows (including minimized and offscreen ones) with their IDs, titles, frames and visibility."),
        // Not read-only: restore_window and foreground_fallback can bring the window to the front.
        tool("get_window_state", Some("get-app-state"), false, true,
            vec![&APP, &MATCH, &ROLE, &WITHIN, &ANCESTORS, &LIMIT, &FOREGROUND_FALLBACK], app_only,
            "Read one window: its accessibility tree (treeText, one line per element with its index) and a screenshot, returned as an image. Filters narrow the tree and keep indexes; waits observe again until a condition holds. Read the window before acting and use the indexes it returns."),
        tool("get_desktop_state", Some("get-desktop-state"), true, false,
            vec![&DISPLAY, &NO_SCREENSHOT, &SCREENSHOT_FORMAT, &SCREENSHOT_SCALE, &SCREENSHOT_MAX_EDGE], &[],
            "The whole desktop: displays (IDs, frames), the frontmost app and the on-screen windows of every app with their IDs; password managers and Shifu itself are left out. Only the apps your grant covers are listed and in its screenshot, which comes back as an image; pass no_screenshot: true for the displays and windows alone. If result.screenshotStatus says needs_grants (an older relay or helper), read one window with get_window_state or zoom for pixels."),
        tool("zoom", Some("zoom"), true, false,
            vec![&ZOOM_APP, &ZOOM_WINDOW_ID, &ZOOM_DISPLAY, &ZOOM_MENUBAR, &ZOOM_X, &ZOOM_Y, &WIDTH, &HEIGHT, &SCREENSHOT_FORMAT],
            &[],
            // The target is app and window_id with a region, display with a region, or menubar (with display or not)
            // alone. Not in the schema: clients reject a tool whose input schema has oneOf/anyOf at the top level, so
            // the CLI's check refuses the other combinations, a missing region included.
            "A region of one window at native resolution, returned as an image, for a detail too small to read. Give app and window_id (or display alone; not both) with x, y, width and height. To turn its pixels back into window points: region.x + pixel_x / scaleX. A window zoom's result.screenshot.captureId can go with a coordinate click; a display region's is for looking only. A display region (display instead of app) shows only the windows of the apps your grant covers. menubar: true (no region) returns the menu bar strip instead, if your grant includes the menu bar."),
        tool("click", Some("click"), false, true,
            vec![&APP, &ELEMENT_INDEX, &X, &Y, &CAPTURE_ID,
                const { &p("mouse_button", "--mouse-button", Kind::OneOf(&["left", "right", "middle"]), "Mouse button; default left. right on an element opens its menu.") },
                const { &p("click_count", "--click-count", Kind::Integer, "1 to 3; default 1.") },
                const { &p("modifiers", "--modifiers", Kind::Text, "Modifier keys held during the click, e.g. cmd or cmd+shift.") }],
            app_only,
            "Click an element by index (preferred, through accessibility), or a window-local point given as x and y. Returns the action's verification and a new observation."),
        tool("set_value", Some("set-value"), false, true,
            vec![&APP, &ELEMENT_INDEX, const { &p("value", "--value", Kind::Text, "The new value, set literally.") }],
            &["app", "element_index", "value"],
            "Set an element's value through accessibility (text fields, pop-up choices). Quietest way to write text; the receipt reads the value back."),
        tool("type_text", Some("type-text"), false, true, vec![&APP, &TEXT, &ELEMENT_INDEX], &["app", "text"],
            "Type text. With element_index it writes only that writable text element and reads it back; without, it types into the focused element."),
        tool("paste_text", Some("paste-text"), false, true, vec![&APP, &TEXT], &["app", "text"],
            "Paste text through the clipboard. Uses the person's clipboard, so it waits until they have been idle for 10 seconds; prefer set_value or type_text with element_index."),
        tool("press_key", Some("press-key"), false, true, vec![&APP, &KEY], &["app", "key"],
            "Press one key or chord in the window, e.g. Return or Escape."),
        tool("hotkey", Some("hotkey"), false, true, vec![&APP, &KEY], &["app", "key"],
            "Press a keyboard shortcut in the window, e.g. CmdOrCtrl+A."),
        tool("scroll", Some("scroll"), false, true,
            vec![&APP, &ELEMENT_INDEX, &X, &Y, &CAPTURE_ID,
                const { &p("direction", "--direction", Kind::OneOf(&["up", "down", "left", "right"]), "Scroll direction.") },
                const { &p("pages", "--pages", Kind::Number, "How many pages to scroll; default 1.") }],
            &["app", "direction"],
            "Scroll an element (by index) or a window-local point."),
        tool("drag", Some("drag"), false, true,
            vec![&APP,
                const { &p("from_element_index", "--from-element-index", Kind::Integer, "Element to drag from.") },
                const { &p("to_element_index", "--to-element-index", Kind::Integer, "Element to drop on.") },
                const { &p("from_x", "--from-x", Kind::Number, "Window-local start x in points.") },
                const { &p("from_y", "--from-y", Kind::Number, "Window-local start y in points.") },
                const { &p("to_x", "--to-x", Kind::Number, "Window-local end x in points.") },
                const { &p("to_y", "--to-y", Kind::Number, "Window-local end y in points.") }, &CAPTURE_ID],
            app_only,
            "Drag from one element to another, or between two window-local points. The window must be on screen."),
        tool("perform_secondary_action", Some("perform-secondary-action"), false, true,
            vec![&APP, &ELEMENT_INDEX, const { &p("action", "--action", Kind::Text, "One of the actions the element lists in treeText, e.g. Show menu or AXIncrement.") }],
            &["app", "element_index", "action"],
            "Perform one of an element's own accessibility actions other than a click."),
    ]
}

const MCP_NOTE: &str = "这是 shifu computer 的 MCP 入口。工具对应同名子命令（get_window_state 即 get-app-state），参数是选项去掉 -- 后用下划线（--window-id 即 window_id）。截图随结果作为图片返回，result.screenshot.path 仍是保存的文件；没附图片时 result.screenshot.inline 说明原因，需要时自己打开该路径。用控件索引的动作要带 snapshot_id，即读出该索引的那次回复的 result.snapshot.id。本连接使用独立会话：";
const MCP_NOTE_EN: &str = "This is the MCP entry to shifu computer. Each tool is the subcommand of the same name (get_window_state is get-app-state), and its arguments are the options without -- and with underscores (--window-id is window_id). A screenshot comes back as an image with the result, and result.screenshot.path is still the saved file; when no image is attached, result.screenshot.inline says why, and you can open the path yourself. An action by element index needs snapshot_id: the result.snapshot.id of the reply the index was read from. This connection uses its own session: ";

/// The CLI guide's screenshot lines and what replaces them here, where the image comes with the result.
const GUIDE_FOR_MCP: [(&str, &str); 8] = [
    // `request --wait` is the command line's: request_access answers at once.
    ("要一次等到答复，申请时加 --wait：本人批准后才返回（state: approved，直接运行原来的命令），拒绝时返回 grant_denied（停下，告诉本人）；本人按了停止时立即返回 computer_stopped，停止期间加 --wait 也不会申请（不要重复申请；告诉本人，等本人恢复电脑操作后再申请）；默认最多等 30m（--timeout 可改，最长 24h；命令工具会更早结束命令时，设得比它的上限短），到时返回 grant_wait_timeout，申请仍然有效。", ""),
    (" To wait for the answer in one call, add --wait to the request: it returns once the person approves (state: approved; run your command) or denies it (grant_denied: stop and tell the person). If the person presses Stop, it returns computer_stopped at once, and while stopped --wait asks nothing (do not ask again; tell the person, and ask again only once they have resumed computer use). It waits 30m at most by default (--timeout changes it, up to 24h; if your command tool ends commands sooner, give a shorter one), then returns grant_wait_timeout with the request still open.", ""),
    ("  shifu computer request --app com.apple.TextEdit[,com.apple.finder] --reason \"<为什么要操作这些应用>\" [--foreground] [--for 2h]",
     "  request_access（app: \"com.apple.TextEdit[,com.apple.finder]\"，reason: \"<为什么要操作这些应用>\"，可选 foreground: true、for: \"2h\"）；授权属于这个 MCP 连接"),
    ("  shifu computer request --app com.apple.TextEdit[,com.apple.finder] --reason \"<why you need these apps>\" [--foreground] [--for 2h]",
     "  request_access (app: \"com.apple.TextEdit[,com.apple.finder]\", reason: \"<why you need these apps>\", optional foreground: true, for: \"2h\"); the grant belongs to this MCP connection"),
    ("只需补截图时，使用 get-app-state --app <应用> --window-id <ID> --background-only，并打开返回的截图路径；",
     "只需补截图时，使用 get_window_state（app、window_id、background_only:true），截图随结果返回；"),
    ("截图保存在本地文件，响应的 result.screenshot.path 给出 screenshot 路径，而不是图片内容。\n调用 agent 必须用自己的图片读取工具打开该路径并查看截图；仅拿到路径不代表已经看过，本命令不会替 agent 打开图片。",
     "截图随结果作为图片返回，同时保存在 result.screenshot.path。result.screenshot.inline.state 不是 attached 时没有附图（如超过大小上限），需要时用自己的看图工具打开该路径；没看到图片就不要描述截图内容。"),
    ("To get just a screenshot, use get-app-state --app <app> --window-id <ID> --background-only and open the returned screenshot path;",
     "To get just a screenshot, use get_window_state (app, window_id, background_only: true); the screenshot comes back with the result;"),
    ("Screenshots are saved as local files: result.screenshot.path in the response gives the screenshot path, not the image itself.\nThe calling agent must open that path with its own image-reading tool and look at the screenshot; having the path does not mean it has been seen, and this command does not open the image for the agent.",
     "The screenshot comes back as an image with the result and is also saved at result.screenshot.path. When result.screenshot.inline.state is not attached (for example over the size limit), no image came with it: open the path with your own image tool if you need it, and do not describe a screenshot you have not seen."),
];

/// The guide as an MCP caller should read it: the CLI guide with the screenshot lines rewritten for inline images.
fn mcp_guide(english: bool) -> String {
    let mut guide = if english { super::guide::GUIDE_EN } else { super::guide::GUIDE }.to_string();
    for (cli, mcp) in GUIDE_FOR_MCP { guide = guide.replace(cli, mcp); }
    guide
}

/// One relay request, and the gate asked just before it is written.
pub type Relay<'a> = dyn FnMut(Value, &Gate) -> Result<Value, String> + 'a;

/// What a tool call reaches outside this module, so tests can stand in for the relay and the screenshot folder.
pub struct Backend<'a> {
    /// One request to the relay (`runtime::call`).
    pub call: Box<Relay<'a>>,
    /// The foreground gate, made fresh for each call as the CLI does, so a settings change applies at once.
    pub gate: Box<dyn Fn() -> Result<Gate, String> + 'a>,
    /// Saves `result.screenshot.data` to a file and replaces it with `path` (`runtime::persist_screenshot`); false
    /// when a screenshot could not be saved.
    pub persist: Box<dyn Fn(&mut Value) -> bool + 'a>,
    /// Tells the relay whether the last response's screenshot reached the client (`runtime::acknowledge`).
    pub acknowledge: Box<dyn Fn(bool) + 'a>,
    pub doctor: Box<dyn Fn() -> Result<Value, String> + 'a>,
    /// Sends one request as the CLI does (`computer::dispatch`): the stop switch, the action record and the
    /// foreground gate around `call`.
    pub dispatch: Box<Dispatch<'a>>,
}

/// One request through the stop switch, the record and the gate, given the switch as the call was accepted
/// (`Accept`; null: read it now), the gate and the relay call.
pub type Dispatch<'a> = dyn Fn(Value, &Value, &Gate, &mut Relay) -> Result<Value, String> + 'a;

/// Reads the stop switch for a tool call being accepted: `{"stopped","stoppedAt","generation"}`, `{"error"}` when
/// it cannot be read (treated as stopped), or null where there is no switch (tests).
pub type Accept = dyn Fn() -> Value + Send + Sync;

/// Replaces a relay from an older Shifu (`runtime::ensure_current_relay`).
pub type Ensure<'a> = dyn Fn(&Gate) -> Result<(), String> + 'a;

/// `computer::dispatch` for this connection: the stop switch read when each call starts, the conversation for the
/// record, the connection's grant `token` (the conversation's launch secret, or one this connection made for itself;
/// without an approved grant for it every call is refused as the CLI refuses one, before any relay or helper starts),
/// and a relay from an older Shifu replaced first (`ensure`), unless the call is refused as stopped or without a grant.
#[cfg(target_os = "macos")]
pub fn record_dispatch<'a>(fixed: std::path::PathBuf, shifu_id: Option<String>, token: String, ensure: Box<Ensure<'a>>) -> Box<Dispatch<'a>> {
    use super::record;
    Box::new(move |mut request, accepted, gate, call| {
        // The switch as it was when the call was accepted, for every request it sends (the handshake included).
        let start = match accepted {
            Value::Null => record::read_control(&fixed),
            v if v["error"].is_string() => Err(v["error"].as_str().unwrap_or("").to_string()),
            v => Ok(record::Control { stopped: v["stopped"] == true, stopped_at: v["stoppedAt"].clone(), generation: v["generation"].as_u64().unwrap_or(0) }),
        };
        let stopped = super::attribute_with(&mut request, shifu_id.as_deref(), Some(&token), &fixed, start);
        request["grantTokens"] = json!([token]);
        let stopped_refusal = stopped && record::guarded(request["method"].as_str().unwrap_or(""), &request["params"]);
        if !stopped_refusal && let Some(refusal) = super::grant_precheck(&request, &fixed, std::time::SystemTime::now()) {
            return Ok(record::Relay::new(fixed.clone()).refuse_with(request, refusal));
        }
        // Refused in `dispatch` without a relay: stopped, or the screen is locked.
        if !stopped_refusal && gate.screen_refusal(&request).is_none() { ensure(gate)?; }
        super::dispatch(request, gate, &fixed, stopped, call)
    })
}

/// The stop switch read now, as `Accept` wants it.
#[cfg(target_os = "macos")]
pub fn read_accept(fixed: std::path::PathBuf) -> Arc<Accept> {
    Arc::new(move || match super::record::read_control(&fixed) {
        Ok(c) => json!({"stopped":c.stopped,"stoppedAt":c.stopped_at,"generation":c.generation}),
        Err(e) => json!({"error":e}),
    })
}

/// `execute_gated` alone, without the record (tests).
#[cfg(test)]
fn plain_dispatch<'a>() -> Box<Dispatch<'a>> {
    Box::new(|request, _, gate, call| super::observation::execute_gated(request, gate, call))
}

/// Files a computer-use request from `shifu computer request`'s arguments (`request_access`).
pub type FileRequest<'a> = dyn Fn(&[String]) -> Result<Value, String> + 'a;

pub struct Server<'a> {
    /// The helper session in use; `rotate` replaces it.
    session: String,
    /// The connection's own session name, which each rotation extends with a counter.
    base_session: String,
    rotations: u32,
    /// Whether the request being handled reached the relay with something other than a handshake, so the helper may
    /// have cached a snapshot for it.
    dispatched: bool,
    /// The most reply bytes one batch may collect (`MAX_PENDING_OUTPUT`; smaller in tests).
    batch_budget: usize,
    /// Most bytes of replies the client may leave unread before the connection is ended (`MAX_PENDING_OUTPUT`).
    output_budget: usize,
    backend: Backend<'a>,
    tools: Vec<Tool>,
    /// What `serve`'s reader thread and the handler share.
    shared: Arc<Mutex<Shared>>,
    /// The request being handled.
    current: Option<String>,
    /// Reads the stop switch when a tool call is accepted (`Accept`).
    pub accept: Arc<Accept>,
    /// Files a request for apps with this connection's token (`request_access`, given `shifu computer request`'s
    /// arguments); `None` where there is nowhere to file it (tests).
    pub request_access: Option<Box<FileRequest<'a>>>,
    /// The switch as the call being handled was accepted: every request it sends carries it.
    accepted: Value,
    /// Whether the relay may keep the screenshot of the call just handled: decided by `call_tool`, confirmed to the
    /// relay (`Backend::acknowledge`) only once the reply carrying it has been written and flushed.
    pending_ack: Option<bool>,
}

/// Requests read but not answered yet, the ones among them the client cancelled (`notifications/cancelled`), and
/// whether the client has gone (its input closed). The reader thread marks these the moment messages arrive, so a
/// call still running (waiting for the person to be idle, say) sends nothing more to the helper.
#[derive(Default)]
struct Shared {
    pending: HashSet<String>,
    cancelled: HashSet<String>,
    closed: bool,
    /// Batches exist only in protocol 2025-03-26; set when that version is negotiated.
    batches: bool,
    /// Messages read and not handled yet; past `MAX_QUEUED` the reader refuses requests instead of queueing them.
    queued: usize,
    /// The stop switch as it was when each pending tool call was accepted (`Server::accept`), by request key.
    accepted: std::collections::HashMap<String, Value>,
}

impl Shared {
    /// Registers a message or batch before any of it is handled: its requests become pending, then its
    /// cancellations of pending requests are marked. A cancellation of anything else (a late one) is ignored.
    fn register(&mut self, message: &Value) {
        for member in members(message) { if let Some(key) = request_key(member) { self.pending.insert(key); } }
        self.mark_cancellations(message);
    }

    /// Marks the cancellations in a message of requests still pending, whether or not the message itself is queued.
    fn mark_cancellations(&mut self, message: &Value) {
        for member in members(message) {
            if let Some(key) = cancelled_id(member) && self.pending.contains(&key) { self.cancelled.insert(key); }
        }
    }

    /// Whether a call must not send anything more to the helper.
    fn stopped(&self, key: Option<&str>) -> bool { self.closed || key.is_some_and(|key| self.cancelled.contains(key)) }
}

fn members(message: &Value) -> Vec<&Value> {
    match message { Value::Array(batch) => batch.iter().collect(), one => vec![one] }
}

fn lock(shared: &Mutex<Shared>) -> std::sync::MutexGuard<'_, Shared> { shared.lock().unwrap_or_else(|e| e.into_inner()) }

/// The key of a request (a message with a method and a usable id).
fn request_key(message: &Value) -> Option<String> {
    let id = message.get("id")?;
    (message["method"].is_string() && matches!(id, Value::String(_) | Value::Number(_))).then(|| id.to_string())
}

fn cancelled_id(message: &Value) -> Option<String> {
    (message["method"] == "notifications/cancelled").then(|| message["params"]["requestId"].to_string())
}

/// A ping the reader answers itself, so a client checking liveness gets a reply while a long call runs.
fn ping_reply(message: &Value) -> Option<Value> {
    let id = message.get("id").filter(|id| matches!(id, Value::String(_) | Value::Number(_)))?;
    (message["method"] == "ping" && message["jsonrpc"] == "2.0").then(|| json!({"jsonrpc":"2.0","id":id,"result":{}}))
}

enum Incoming { Message(Result<Value, String>) }

fn parse(line: &[u8]) -> Option<Result<Value, String>> {
    if line.iter().all(u8::is_ascii_whitespace) { return None; }
    Some(serde_json::from_slice(line).map_err(|e| format!("parse error: {e}")))
}

/// Replies on their way to the writer thread. Sending never blocks; past `limit` bytes not yet written (a client not
/// reading its output) the connection is closed instead of growing without bound: nothing more goes to the helper,
/// and further replies are dropped.
/// A reply for the writer, with where to say whether it was written and flushed.
type Outgoing = (String, Option<std::sync::mpsc::Sender<bool>>);

#[derive(Clone)]
struct Outbox {
    sender: std::sync::mpsc::Sender<Outgoing>,
    pending: Arc<std::sync::atomic::AtomicUsize>,
    limit: usize,
    shared: Arc<Mutex<Shared>>,
    /// Set once a reply did not fit: from then on nothing more is sent, not even a ping, and `serve` ends the
    /// connection, so the client sees the transport close rather than a healthy server that lost a reply.
    overflowed: Arc<std::sync::atomic::AtomicBool>,
}

impl Outbox {
    fn new(shared: Arc<Mutex<Shared>>, limit: usize) -> (Self, std::sync::mpsc::Receiver<Outgoing>) {
        let (sender, receiver) = std::sync::mpsc::channel();
        (Self { sender, pending: Arc::default(), limit, shared, overflowed: Arc::default() }, receiver)
    }

    fn send(&self, reply: &Value) { self.queue(reply, None); }

    /// Sends a reply and gives a receiver that says whether the writer wrote and flushed it (false at once when it
    /// did not fit; disconnected when the writer stopped before reaching it).
    fn send_tracked(&self, reply: &Value) -> std::sync::mpsc::Receiver<bool> {
        let (done, written) = std::sync::mpsc::channel();
        self.queue(reply, Some(done));
        written
    }

    fn queue(&self, reply: &Value, done: Option<std::sync::mpsc::Sender<bool>>) {
        use std::sync::atomic::Ordering;
        let refuse = |done: Option<std::sync::mpsc::Sender<bool>>| if let Some(done) = done { let _ = done.send(false); };
        if self.overflowed.load(Ordering::SeqCst) { return refuse(done); }
        let text = serde_json::to_string(reply).unwrap_or_else(|e| error(Value::Null, -32603, e.to_string()).to_string());
        if self.pending.fetch_add(text.len(), Ordering::SeqCst) + text.len() > self.limit {
            self.pending.fetch_sub(text.len(), Ordering::SeqCst);
            self.overflowed.store(true, Ordering::SeqCst);
            lock(&self.shared).closed = true;
            return refuse(done);
        }
        if self.sender.send((text, done)).is_err() { lock(&self.shared).closed = true; }
    }
}

/// Writes replies as they come; a client gone from the other end of the output counts as closed.
fn write_replies(replies: std::sync::mpsc::Receiver<Outgoing>, pending: Arc<std::sync::atomic::AtomicUsize>, mut output: impl Write, shared: Arc<Mutex<Shared>>) -> std::io::Result<()> {
    for (text, done) in replies {
        let written = writeln!(output, "{text}").and_then(|()| output.flush());
        if let Some(done) = done { let _ = done.send(written.is_ok()); }
        if let Err(e) = written {
            lock(&shared).closed = true;
            return Err(e);
        }
        pending.fetch_sub(text.len(), std::sync::atomic::Ordering::SeqCst);
    }
    Ok(())
}

/// Reads messages into `lines` until the input ends, then marks the connection closed: from then on nothing more
/// is sent to the helper, so an action the client abandoned cannot happen later. Its own replies (pings, busy) go to
/// the writer thread, so a client not reading its output cannot keep this thread from seeing a cancellation.
fn read_messages(mut input: impl BufRead, lines: std::sync::mpsc::Sender<Incoming>, shared: Arc<Mutex<Shared>>, replies: Outbox,
    accept: Arc<Accept>) -> std::io::Result<()> {
    let send = |reply: Value| replies.send(&reply);
    let result = (|| loop {
        let mut line = Vec::new();
        let read = std::io::Read::take(&mut input, MAX_LINE as u64 + 1).read_until(b'\n', &mut line)?;
        if read == 0 { return Ok(()); }
        let incoming = if line.len() > MAX_LINE && line.last() != Some(&b'\n') {
            // Drop the rest of the oversized line, then carry on with the next message.
            loop {
                let mut rest = Vec::new();
                let n = std::io::Read::take(&mut input, MAX_LINE as u64).read_until(b'\n', &mut rest)?;
                if n == 0 || rest.last() == Some(&b'\n') { break; }
            }
            // Answered here, through the bounded outbox, never queued: bad input cannot pile up behind a waiting call.
            send(error(Value::Null, -32700, format!("message over {MAX_LINE} bytes")));
            continue;
        } else {
            let Some(message) = parse(&line) else { continue };
            let message = match message {
                Err(e) => { send(error(Value::Null, -32700, e)); continue; }
                Ok(message) => Ok(message),
            };
            if let Ok(message) = &message {
                if let Some(reply) = ping_reply(message) { send(reply); continue; }
                // A tool call is bound to the stop switch as it is now, when it is accepted: a Stop (even one
                // followed by a Resume) while it waits behind another call cancels it.
                let calls: Vec<String> = members(message).into_iter().filter(|m| m["method"] == "tools/call").filter_map(request_key).collect();
                let control = (!calls.is_empty()).then(|| accept());
                let mut state = lock(&shared);
                if state.queued >= MAX_QUEUED {
                    if message.is_array() && !state.batches {
                        // Not a batch this protocol knows: refused whole, and none of its members counts.
                        drop(state);
                        send(error(Value::Null, -32600, "batches are not part of the negotiated protocol version"));
                        continue;
                    }
                    // A full queue never keeps a cancellation from stopping the call it names.
                    state.mark_cancellations(message);
                    drop(state);
                    // Every request gets its busy error (in an array for a batch); notifications get none.
                    let busy: Vec<Value> = members(message).into_iter().filter_map(|m| m.get("id").filter(|_| m.is_object()))
                        .map(|id| error(id.clone(), -32000, format!("server busy: {MAX_QUEUED} messages already waiting"))).collect();
                    match (message.is_array(), busy.first()) {
                        (true, Some(_)) => send(Value::Array(busy)),
                        (false, Some(reply)) => send(reply.clone()),
                        (_, None) => {}
                    }
                    continue;
                }
                if state.batches || !message.is_array() {
                    state.register(message);
                    if let Some(control) = control { for key in calls { state.accepted.insert(key, control.clone()); } }
                }
            }
            lock(&shared).queued += 1;
            Incoming::Message(message)
        };
        if lines.send(incoming).is_err() { return Ok(()); }
    })();
    lock(&shared).closed = true;
    result
}

fn error(id: Value, code: i64, message: impl Into<String>) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message.into()}})
}

impl<'a> Server<'a> {
    pub fn new(session: String, backend: Backend<'a>) -> Self {
        Self { base_session: session.clone(), session, rotations: 0, dispatched: false, batch_budget: MAX_PENDING_OUTPUT, output_budget: MAX_PENDING_OUTPUT,
            backend, tools: tools(), shared: Arc::default(), current: None,
            accept: Arc::new(|| Value::Null), accepted: Value::Null, pending_ack: None, request_access: None }
    }

    /// Moves the connection to a fresh helper session. The helper keeps element snapshots per session, so after a
    /// reply that withheld a window, or an observation the client never received (cancelled, or dropped), none of the
    /// indexes the client could hold resolve any more: an indexed action, carrying the snapshot_id MCP requires, fails
    /// in the helper (`observe_first`, asking to read the window again) until the client observes again.
    fn rotate(&mut self) {
        self.rotations += 1;
        self.session = format!("{}.r{}", self.base_session, self.rotations);
    }

    /// Reads messages until the input ends; answers each request on its own line. A separate thread reads, so a
    /// cancellation, a closed input or a ping is seen while an earlier call is still running. Calls run one at a time.
    pub fn serve(&mut self, input: impl BufRead + Send + 'static, output: impl Write + Send + 'static) -> std::io::Result<()> {
        let (replies, outgoing) = Outbox::new(self.shared.clone(), self.output_budget);
        let overflowed = replies.overflowed.clone();
        let budget = self.output_budget;
        let over_budget = move || std::io::Error::other(format!("the client left over {budget} bytes of replies unread; closing the connection"));
        let (shared, pending) = (self.shared.clone(), replies.pending.clone());
        let writer = std::thread::spawn(move || write_replies(outgoing, pending, output, shared));
        let (sender, receiver) = std::sync::mpsc::channel();
        let (shared, reader_replies) = (self.shared.clone(), replies.clone());
        let accept = self.accept.clone();
        let reader = std::thread::spawn(move || read_messages(input, sender, shared, reader_replies, accept));
        loop {
            // Past the output budget the connection ends here, without waiting for the reader (blocked on input)
            // or the writer (blocked on a client that does not read): `run` returns and the process exits.
            if overflowed.load(std::sync::atomic::Ordering::SeqCst) { return Err(over_budget()); }
            let incoming = match receiver.recv_timeout(std::time::Duration::from_millis(50)) {
                Ok(incoming) => incoming,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            };
            let reply = match incoming {
                Incoming::Message(message) => {
                    lock(&self.shared).queued -= 1;
                    self.handle_parsed(message)
                }
            };
            match (reply, self.pending_ack.take()) {
                // The relay keeps the screenshot only once the reply carrying it is written and flushed. Its own
                // wait for this answer is a few seconds; a writer slower than that counts as not delivered.
                (Some(reply), Some(true)) => {
                    let written = replies.send_tracked(&reply).recv_timeout(ACK_WAIT).unwrap_or(false);
                    (self.backend.acknowledge)(written);
                }
                (reply, ack) => {
                    if ack.is_some() { (self.backend.acknowledge)(false); }
                    if let Some(reply) = reply { replies.send(&reply); }
                }
            }
        }
        if overflowed.load(std::sync::atomic::Ordering::SeqCst) { return Err(over_budget()); }
        drop(replies);
        let read = reader.join().unwrap_or(Ok(()));
        writer.join().unwrap_or(Ok(())).and(read)
    }

    /// The reply to one line, or `None` for a notification, a response, or a blank line.
    #[cfg(test)]
    fn handle(&mut self, line: &[u8]) -> Option<Value> {
        let message = parse(line)?;
        if let Ok(message) = &message {
            let mut state = lock(&self.shared);
            if state.batches || !message.is_array() { state.register(message); }
        }
        let reply = self.handle_parsed(message);
        // No writer here: a reply returned counts as delivered.
        if let Some(ack) = self.pending_ack.take() { (self.backend.acknowledge)(ack && reply.is_some()); }
        reply
    }

    /// The reply to one parsed message or batch, already registered.
    fn handle_parsed(&mut self, message: Result<Value, String>) -> Option<Value> {
        let message = match message {
            Ok(m) => m,
            Err(e) => return Some(error(Value::Null, -32700, e)),
        };
        match message {
            // Only protocol 2025-03-26 has batches; later versions removed them, so the whole array is refused.
            Value::Array(_) if !lock(&self.shared).batches => {
                Some(error(Value::Null, -32600, "batches are not part of the negotiated protocol version"))
            }
            // Batch members would act on observations the client sees only when the whole batch is answered, so a
            // batch may hold only calls that change nothing on screen; any other tool refuses the batch before it runs.
            Value::Array(batch) if batch.iter().any(|m| m["method"] == "tools/call" && !batchable(&m["params"])) => {
                let mut shared = lock(&self.shared);
                for key in batch.iter().filter_map(request_key) { shared.pending.remove(&key); shared.cancelled.remove(&key); shared.accepted.remove(&key); }
                Some(error(Value::Null, -32600, format!("a batch may only call {}, and none that may take the foreground (restore_window, keep_foreground, foreground_fallback); send the rest one at a time", BATCHABLE.join(", "))))
            }
            // Answer each request in one array, in order.
            Value::Array(batch) if !batch.is_empty() => {
                // Replies are counted as they are collected. Once they would pass the budget, that reply is dropped
                // (and the session rotated, since the client will not see it) and the rest of the batch is not run.
                let (mut replies, mut used, mut over) = (Vec::new(), 0, false);
                for member in batch {
                    if over {
                        if let Some(key) = request_key(&member) {
                            let mut shared = lock(&self.shared);
                            shared.pending.remove(&key);
                            shared.cancelled.remove(&key);
                            shared.accepted.remove(&key);
                            replies.push(error(member["id"].clone(), -32000, "not run: the batch's replies are over the output budget"));
                        }
                        continue;
                    }
                    let reply = self.handle_message(member);
                    // The next member's request ends this one's wait at the relay: a batch keeps no screenshots.
                    if self.pending_ack.take().is_some() { (self.backend.acknowledge)(false); }
                    let Some(reply) = reply else { continue };
                    let size = serde_json::to_string(&reply).map_or(0, |t| t.len());
                    if used + size > self.batch_budget {
                        over = true;
                        self.rotate();
                        replies.push(error(reply["id"].clone(), -32000, "reply dropped: the batch's replies are over the output budget"));
                    } else {
                        used += size;
                        replies.push(reply);
                    }
                }
                (!replies.is_empty()).then_some(Value::Array(replies))
            }
            message => self.handle_message(message),
        }
    }

    /// A cancelled request gets no reply (MCP), whether it was cancelled while queued or while running; either way
    /// it stops being pending here.
    fn handle_message(&mut self, message: Value) -> Option<Value> {
        let key = request_key(&message);
        self.dispatched = false;
        let reply = self.reply(&message, key.as_deref());
        let Some(key) = key else { return reply };
        let cancelled = {
            let mut shared = lock(&self.shared);
            shared.pending.remove(&key);
            shared.accepted.remove(&key);
            shared.cancelled.remove(&key)
        };
        if !cancelled { return reply; }
        // The client will never see what this call observed: whatever the helper cached for it is no baseline.
        if self.dispatched { self.rotate(); }
        None
    }

    fn reply(&mut self, message: &Value, key: Option<&str>) -> Option<Value> {
        let Some(object) = message.as_object() else {
            return Some(error(Value::Null, -32600, "expected a JSON-RPC message object"));
        };
        let id = object.get("id").cloned();
        let Some(method) = object.get("method").and_then(Value::as_str) else {
            // A response to something we never send needs no answer; anything else without a method is invalid.
            if object.contains_key("result") || object.contains_key("error") { return None; }
            let id = id.filter(|id| matches!(id, Value::String(_) | Value::Number(_))).unwrap_or(Value::Null);
            return Some(error(id, -32600, "missing method"));
        };
        // A notification: nothing to answer (cancellations were marked when the message was read).
        let id = id?;
        if !matches!(id, Value::String(_) | Value::Number(_)) { return Some(error(Value::Null, -32600, "id must be a string or a number")); }
        if object.get("jsonrpc").and_then(Value::as_str) != Some("2.0") { return Some(error(id, -32600, "jsonrpc must be \"2.0\"")); }
        if key.is_some_and(|key| lock(&self.shared).cancelled.contains(key)) { return None; }
        let params = object.get("params").cloned().unwrap_or(Value::Null);
        self.current = key.map(str::to_string);
        // As accepted by the reader; a call handled without it (tests) reads the switch now.
        let accepted = key.and_then(|key| lock(&self.shared).accepted.remove(key));
        self.accepted = match accepted { Some(state) => state, None if method == "tools/call" => (self.accept)(), None => Value::Null };
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.dispatch(method, &params)));
        self.current = None;
        Some(match outcome {
            Ok(Ok(result)) => json!({"jsonrpc":"2.0","id":id,"result":result}),
            Ok(Err((code, message))) => error(id, code, message),
            Err(_) => error(id, -32603, "internal error"),
        })
    }

    fn dispatch(&mut self, method: &str, params: &Value) -> Result<Value, (i64, String)> {
        match method {
            "initialize" => {
                let asked = params["protocolVersion"].as_str();
                let version = asked.filter(|v| PROTOCOL_VERSIONS.contains(v)).unwrap_or(PROTOCOL_VERSIONS[0]);
                lock(&self.shared).batches = version == "2025-03-26";
                Ok(json!({
                    "protocolVersion": version,
                    "capabilities": {"tools": {"listChanged": false}},
                    "serverInfo": {"name": "shifu-computer", "title": "Shifu Computer Use", "version": env!("CARGO_PKG_VERSION")},
                    "instructions": "Operate native macOS app windows on the person's Mac, quietly in the background. Call guide once first; then list_apps, list_windows, get_window_state, and act on the element indexes it returns, one action at a time. Prefer an app's own API or CLI, and shifu browser for web page content.",
                }))
            }
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({"tools": self.tools.iter().map(Tool::describe).collect::<Vec<_>>()})),
            "tools/call" => {
                let name = params["name"].as_str().ok_or((-32602, "tools/call needs a tool name".to_string()))?;
                let index = self.tools.iter().position(|t| t.name == name).ok_or_else(|| (-32602, format!("unknown tool {name}")))?;
                Ok(self.call_tool(index, &params["arguments"]))
            }
            _ => Err((-32601, format!("method not found: {method}"))),
        }
    }

    fn call_tool(&mut self, index: usize, arguments: &Value) -> Value {
        let tool = &self.tools[index];
        match tool.name {
            "guide" => {
                if !no_arguments(arguments) { return json_result(&failure("invalid_arguments", "guide takes no arguments"), Vec::new()); }
                let text = format!("{}{}\n\n{}", crate::lang::tr(MCP_NOTE, MCP_NOTE_EN), self.session, mcp_guide(crate::lang::english()));
                return json!({"content":[{"type":"text","text":text}],"isError":false});
            }
            "request_access" => {
                let args = match tool.cli_args(arguments) { Ok(args) => args, Err(e) => return json_result(&failure("invalid_arguments", &e), Vec::new()) };
                let response = match &self.request_access {
                    Some(file) => file(&args[1..]).unwrap_or_else(|e| failure("invalid_arguments", &e)),
                    None => failure("feature_unsupported", "requests cannot be filed from this connection"),
                };
                return json_result(&response, Vec::new());
            }
            "doctor" => {
                if !no_arguments(arguments) { return json_result(&failure("invalid_arguments", "doctor takes no arguments"), Vec::new()); }
                // The probe starts a helper instance: not for a client that has gone or given up.
                if lock(&self.shared).stopped(self.current.as_deref()) { return json_result(&super::observation::not_sent(), Vec::new()); }
                let response = (self.backend.doctor)().unwrap_or_else(|e| failure("call_failed", &e));
                return json_result(&response, Vec::new());
            }
            _ => {}
        }
        let mut args = match tool.cli_args(arguments) {
            Ok(args) => args,
            Err(e) => return json_result(&failure("invalid_arguments", &e), Vec::new()),
        };
        // Screenshots inline in the model's context, so they get a size a model can use unless the caller chose.
        let chose = |name: &str| arguments.get(name).is_some_and(|v| !v.is_null() && *v != false);
        let default_edge = tool.window && !chose("no_screenshot") && !chose("screenshot_max_edge") && !chose("screenshot_scale");
        if default_edge { args.extend(["--screenshot-max-edge".into(), DEFAULT_MAX_EDGE.to_string()]); }
        let window_tool = tool.window;
        let zoom = tool.name == "zoom";
        // The window asked for, as the request sent to the helper names it (so 42.0 counts as 42).
        let normalized = super::request(&args, &self.session);
        let requested_window = normalized.as_ref().ok().and_then(|r| r["params"]["windowId"].as_u64());
        if tool.indexed() && ["element_index", "from_element_index", "to_element_index"].iter().any(|k| arguments.get(*k).is_some_and(|v| !v.is_null()))
            && arguments.get("snapshot_id").is_none_or(Value::is_null) {
            return json_result(&failure("invalid_arguments", "an element index needs snapshot_id: the result.snapshot.id of the get_window_state (or action) reply the index was read from"), Vec::new());
        }
        // Actions need a helper whose receipt names the window that received the input (not the read-back's) and
        // that binds indexes to a snapshot: otherwise another window's contents could be shown as the target. Checked
        // in the action's own dispatch, so a refusal is recorded once, as this action.
        let requires = window_tool && tool.name != "get_window_state";
        let mut response = self.run(&args, requires).unwrap_or_else(|failed| failed);
        // An older helper without screenshot options refuses before anything is sent: ask again without our default.
        if default_edge && response["result"]["unsupported"] == "observation.screenshotOptions" {
            args.truncate(args.len() - 2);
            response = self.run(&args, requires).unwrap_or_else(|failed| failed);
        }
        let withheld = withhold_other_window(&mut response, requested_window, zoom);
        // Reading or acting on a window may refresh the helper's snapshot for this session (an action reads the
        // window before checking its target, even when it then fails). Unless the client gets that snapshot now,
        // in full, the session moves on so no index it holds can resolve against a tree it never saw.
        if window_tool && self.dispatched && !response["result"]["snapshot"]["treeText"].is_string() { self.rotate(); }
        // What the relay waits to have confirmed (`runtime::deliver`): a reply with a screenshot, or an action's.
        let confirm = !response["result"]["screenshot"]["data"].is_null() || response["result"]["action"].is_object();
        let saved = (self.backend.persist)(&mut response);
        let image = inline_screenshot(&mut response);
        // The relay keeps the screenshot in its record only if the client gets it: not when it was withheld, could
        // not be saved, or the call was cancelled (its reply is dropped); otherwise once the reply is written.
        let deliverable = saved && !withheld && !lock(&self.shared).stopped(self.current.as_deref());
        if confirm && deliverable { self.pending_ack = Some(true); } else { (self.backend.acknowledge)(false); }
        json_result(&response, image.into_iter().collect())
    }

    /// The CLI's path for one command; `Err` holds a failure response for a request that was refused or not answered.
    fn run(&mut self, args: &[String], requires: bool) -> Result<Value, Value> {
        let mut request = super::request(args, &self.session).map_err(|e| failure("invalid_arguments", &e))?;
        if requires {
            request["requires"] = json!([
                ["actions", "dispatchTargetWindowId", "MCP actions: naming the window that received the input"],
                ["actions", "snapshotBinding", "MCP actions: binding element indexes to a snapshot"],
            ]);
        }
        let mut gate = (self.backend.gate)().map_err(|e| failure("call_failed", &e))?;
        // A cancelled call or a closed connection stops waiting for the person, so what is queued behind goes ahead.
        let (shared, key) = (self.shared.clone(), self.current.clone());
        gate.stop = Box::new(move || lock(&shared).stopped(key.as_deref()));
        let (call, dispatched, dispatch, accepted) = (&mut self.backend.call, &mut self.dispatched, &self.backend.dispatch, &self.accepted);
        let mut guarded = |request: Value, gate: &Gate| {
            // Looked at here too, so that no relay is started for a caller that has given up.
            if (gate.stop)() { return Ok(super::observation::not_sent()); }
            // Neither the handshake nor the typing question reads a window, so neither leaves a snapshot behind.
            if request["method"] != "handshake" && request["method"] != "typingState" { *dispatched = true; }
            call(request, gate)
        };
        dispatch(request, accepted, &gate, &mut guarded).map_err(|e| failure("call_failed", &e))
    }
}

/// For the walk over every way to the helper (`runtime/walk.rs`).
#[cfg(test)]
impl Server<'_> {
    /// One tool call; no answer when the client cancelled it.
    pub(super) fn tool(&mut self, id: u64, name: &str, arguments: Value) -> Option<Value> {
        lock(&self.shared).closed = false;
        let line = json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":name,"arguments":arguments}}).to_string();
        let reply = self.handle(line.as_bytes())?;
        Some(serde_json::from_str(reply["result"]["content"][0]["text"].as_str().unwrap()).unwrap())
    }

    /// The client giving up on the call with this id: cancelling it, or closing its end, after which it still reads.
    pub(super) fn gives_up(&self) -> impl Fn(u64) + Send + 'static {
        let shared = self.shared.clone();
        move |id| if id.is_multiple_of(2) { lock(&shared).closed = true } else { lock(&shared).cancelled.insert(id.to_string()); }
    }
}

/// Omitted, `null` or `{}`: what a tool without parameters accepts.
fn no_arguments(arguments: &Value) -> bool { arguments.is_null() || arguments.as_object().is_some_and(|a| a.is_empty()) }

fn failure(code: &str, message: &str) -> Value { json!({"ok":false,"error":{"code":code,"message":message}}) }

fn json_result(response: &Value, extra: Vec<Value>) -> Value {
    let text = serde_json::to_string_pretty(response).unwrap_or_else(|e| e.to_string());
    let mut content = vec![json!({"type":"text","text":text})];
    content.extend(extra);
    json!({"content":content,"isError":response["ok"] != true})
}

/// After an action whose target window closed, the helper may read back another window of the same app. Before
/// anything is formatted, that window's contents (tree, title, screenshot) are dropped: the reply keeps the action
/// receipt and both window IDs, so the model knows to observe again, but sees nothing of a window it did not act on.
/// The reply is rebuilt from an allowlist (the action receipt, the snapshot ID, the two window IDs, the error code,
/// the postcondition and recovery states) whenever it holds an observation not proven to be of the target window:
/// nothing else is copied, so no tree, title, screenshot or window record of another window gets through. Returns
/// whether it did, so the connection can ask for a fresh observation before the next action.
/// `zoom`: the response is a zoom's, an image of the window in `result.window` with no snapshot.
fn withhold_other_window(response: &mut Value, requested: Option<u64>, zoom: bool) -> bool {
    let result = &response["result"];
    // Of a postcondition, only the checks say anything about a window: without them (nothing was read) the reason is kept.
    let observation = ["snapshot", "screenshot", "observationError"].iter().any(|key| !result[key].is_null()) || !result["postcondition"]["checks"].is_null();
    if !observation { return false; }
    let acted = !result["action"].is_null();
    let target = result["action"]["targetWindowId"].as_u64();
    // The window shown: the snapshot's, or for a zoom (an image, no snapshot) the window it cropped. No other tool's
    // top-level window ID vouches for a screenshot.
    let observed = if zoom { result["window"]["id"].as_u64() } else { result["snapshot"]["window"]["id"].as_u64() };
    // The window asked for, when the caller named one; otherwise the one the helper says received the input.
    let shown_is_target = match (requested, acted) {
        (Some(window), true) => target == Some(window) && observed == Some(window),
        (Some(window), false) => observed == Some(window),
        (None, true) => target.is_some() && observed == target,
        (None, false) => true,
    };
    if shown_is_target { return false; }
    let mut kept = json!({
        "action": result["action"].clone(),
        "withheld": {"reason":"other_window","requestedWindowId":requested,"targetWindowId":target,"observedWindowId":observed,
            "message":"The read-back is not of the window the action targeted (it may have closed), so nothing of it is shown. Observe again with get_window_state before the next action on this app."},
    });
    if !result["snapshot"].is_null() { kept["snapshot"] = json!({"id":result["snapshot"]["id"],"window":{"id":observed}}); }
    for (key, field) in [("postcondition", "state"), ("recovery", "nextStep"), ("recovery", "automaticRetry"), ("recovery", "actionReported")] {
        if !result[key][field].is_null() { kept[key][field] = result[key][field].clone(); }
    }
    let mut rebuilt = json!({"ok":response["ok"],"result":kept});
    if !response["error"]["code"].is_null() { rebuilt["error"] = json!({"code":response["error"]["code"]}); }
    *response = rebuilt;
    true
}

/// The saved screenshot as MCP image content, when it is small enough. Either way `result.screenshot.inline` says
/// what happened, so a model without the image knows to open the path.
fn inline_screenshot(response: &mut Value) -> Option<Value> {
    // Read before indexing mutably: `IndexMut` would add `result.screenshot: null` to a response without one.
    let path = response.get("result")?.get("screenshot")?.get("path")?.as_str()?.to_string();
    let shot = &mut response["result"]["screenshot"];
    let mime = match shot["format"].as_str() {
        Some("jpeg") => "image/jpeg",
        Some("png") | None if !path.ends_with(".jpg") => "image/png",
        _ => "image/jpeg",
    };
    let (inline, image) = match std::fs::metadata(&path) {
        Err(e) => (json!({"state":"skipped","reason":"unreadable","message":e.to_string()}), None),
        Ok(meta) if meta.len() > MAX_INLINE_IMAGE => {
            (json!({"state":"skipped","reason":"too_large","bytes":meta.len(),"limit":MAX_INLINE_IMAGE}), None)
        }
        Ok(_) => match std::fs::read(Path::new(&path)) {
            Err(e) => (json!({"state":"skipped","reason":"unreadable","message":e.to_string()}), None),
            Ok(bytes) if bytes.len() as u64 > MAX_INLINE_IMAGE => {
                (json!({"state":"skipped","reason":"too_large","bytes":bytes.len(),"limit":MAX_INLINE_IMAGE}), None)
            }
            Ok(bytes) => (json!({"state":"attached","mimeType":mime,"bytes":bytes.len()}),
                Some(json!({"type":"image","data":encode_base64(&bytes),"mimeType":mime}))),
        },
    };
    shot["inline"] = inline;
    image
}

/// Standard base64 with `=` padding, as MCP image content carries it.
pub fn encode_base64(bytes: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |n, (i, b)| n | (*b as u32) << (16 - 8 * i));
        for i in 0..4 {
            out.push(if i <= chunk.len() { ABC[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

/// `shifu computer mcp`: serves stdin/stdout until the client closes the connection.
#[cfg(target_os = "macos")]
pub fn run(args: &[String]) -> Result<(), String> {
    use super::runtime;
    if !args.is_empty() {
        return Err(crate::lang::tr("computer mcp 不接受参数；由 MCP 客户端通过标准输入输出启动", "computer mcp takes no arguments; an MCP client starts it over standard input and output").into());
    }
    let session = session_name(std::env::var("SHIFU_ID").ok().as_deref());
    // The conversation's launch secret when Shifu started this client; otherwise one for this connection, kept in
    // memory only, for as long as it lasts: what request_access asks for and every call presents.
    let (token, standalone) = match super::grants::env_token() { Some(token) => (token, false), None => (super::grants::new_token()?, true) };
    let fixed = super::record::fixed_dir()?;
    let backend = Backend {
        call: Box::new(runtime::call),
        gate: Box::new(|| super::foreground::Gate::from_environment(runtime::home()?)),
        persist: Box::new(runtime::persist_screenshot),
        acknowledge: Box::new(runtime::acknowledge),
        doctor: Box::new(runtime::doctor),
        dispatch: record_dispatch(fixed.clone(), std::env::var("SHIFU_ID").ok(), token.clone(), Box::new(runtime::ensure_current_relay)),
    };
    let mut server = Server::new(session.clone(), backend);
    server.accept = read_accept(fixed.clone());
    server.request_access = Some(Box::new(move |args| super::file_request(&fixed, args, &token, standalone.then_some(session.as_str()))));
    server.serve(std::io::BufReader::new(std::io::stdin()), std::io::stdout()).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::foreground::{self, Mode};
    use std::cell::RefCell;
    use std::path::PathBuf;
    use std::rc::Rc;

    /// A fake relay: records every request and answers each with `answer`. A handshake that `answer` leaves without
    /// `supports` gets a current helper's.
    fn server<'a>(log: Rc<RefCell<Vec<Value>>>, answer: impl Fn(&Value) -> Value + 'a, shots: PathBuf) -> Server<'a> {
        let backend = Backend {
            call: Box::new(move |request, _| {
                log.borrow_mut().push(request.clone());
                let answer = answer(&request);
                if answer["result"]["supports"].is_null() && let Some(current) = supports_everything(&request) { return Ok(current); }
                Ok(answer)
            }),
            gate: Box::new(|| Ok(foreground::test_gate(Mode::WhenIdle, vec![f64::MAX]))),
            persist: Box::new(move |response| {
                let Some(data) = response["result"]["screenshot"]["data"].as_str() else { return true };
                let ext = if response["result"]["screenshot"]["format"] == "jpeg" { "jpg" } else { "png" };
                std::fs::create_dir_all(&shots).unwrap();
                let path = shots.join(format!("shot.{ext}"));
                std::fs::write(&path, data).unwrap();
                let shot = response["result"]["screenshot"].as_object_mut().unwrap();
                shot.remove("data");
                shot.insert("path".into(), json!(path));
                true
            }),
            acknowledge: Box::new(|_| {}),
            doctor: Box::new(|| Ok(json!({"ok":true,"result":{"installed":true}}))),
            dispatch: plain_dispatch(),
        };
        Server::new("mcp-test".into(), backend)
    }

    fn temp(name: &str) -> PathBuf {
        let dir = crate::test_common::test_dir::root().join(format!("shifu-mcp-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn supports_everything(request: &Value) -> Option<Value> {
        (request["method"] == "handshake").then(|| json!({"id":1,"ok":true,"result":{"supports":{
            "observation":{"screenshotOptions":true,"enabledElements":true},
            "input":{"backgroundOnly":true,"foregroundRestore":true},
            "windows":{"offscreenDiscovery":true},
            "actions":{"typeTextElement":true,"dispatchTargetWindowId":true,"snapshotBinding":true}}}}))
    }

    fn call(server: &mut Server, id: u64, name: &str, arguments: Value) -> Value {
        let line = json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":name,"arguments":arguments}}).to_string();
        let reply = server.handle(line.as_bytes()).unwrap();
        assert_eq!(reply["id"], id, "{reply}");
        reply["result"].clone()
    }

    fn body(result: &Value) -> Value { serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap() }

    /// The snapshot ID a tool result reports.
    fn sid(result: &Value) -> Value { body(result)["result"]["snapshot"]["id"].clone() }

    /// Output the test can read while the server still runs.
    #[derive(Clone, Default)]
    struct Sink(Arc<Mutex<Vec<u8>>>);

    impl Write for Sink {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> { self.0.lock().unwrap().extend_from_slice(bytes); Ok(bytes.len()) }
        fn flush(&mut self) -> std::io::Result<()> { Ok(()) }
    }

    impl Sink {
        fn replies(&self) -> Vec<Value> {
            String::from_utf8(self.0.lock().unwrap().clone()).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect()
        }
    }

    /// Input that stays open, as a connected client's does, until `sink` holds `replies` replies.
    struct OpenUntil { data: std::io::Cursor<Vec<u8>>, sink: Sink, replies: usize }

    impl std::io::Read for OpenUntil {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let n = self.data.read(buf)?;
            let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while n == 0 && self.sink.replies().len() < self.replies && std::time::Instant::now() < until {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            Ok(n)
        }
    }

    fn open_until(messages: &[Value], sink: &Sink, replies: usize) -> std::io::BufReader<OpenUntil> {
        let data = messages.iter().map(|m| format!("{m}\n")).collect::<String>().into_bytes();
        std::io::BufReader::new(OpenUntil { data: std::io::Cursor::new(data), sink: sink.clone(), replies })
    }

    /// A backend whose gate waits (as for the person to be idle) until `ready` says so, then lets the call through.
    fn waiting_backend<'a>(log: Rc<RefCell<Vec<Value>>>, ready: impl Fn() -> bool + 'a) -> Backend<'a> {
        Backend {
            call: Box::new(move |r, _| { log.borrow_mut().push(r.clone()); Ok(json!({"id":1,"ok":true,"result":{}})) }),
            gate: Box::new(move || {
                let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
                while !ready() && std::time::Instant::now() < until { std::thread::sleep(std::time::Duration::from_millis(5)); }
                Ok(foreground::test_gate(Mode::WhenIdle, vec![f64::MAX]))
            }),
            persist: Box::new(|_| true),
            acknowledge: Box::new(|_| {}),
            dispatch: plain_dispatch(),
            doctor: Box::new(|| Ok(json!({}))),
        }
    }

    #[test]
    fn an_action_still_waiting_when_the_client_disconnects_is_never_sent() {
        let log: Rc<RefCell<Vec<Value>>> = Rc::default();
        let shared: Arc<Mutex<Shared>> = Arc::default();
        let seen = shared.clone();
        let mut s = Server::new("mcp-test".into(), waiting_backend(log.clone(), move || lock(&seen).closed));
        s.shared = shared;
        let click = |id: u64| json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":"click","arguments":{"app":"x","element_index":1,"snapshot_id":"s","no_screenshot":true}}});
        let input = [click(1), click(2)].iter().map(|m| format!("{m}\n")).collect::<String>();
        let out = Sink::default();
        // The input ends (the client went away) while the first click waits.
        s.serve(std::io::Cursor::new(input.into_bytes()), out.clone()).unwrap();
        assert!(log.borrow().is_empty(), "sent after disconnect: {:?}", log.borrow());
        for reply in out.replies() { assert_eq!(reply["result"]["isError"], true, "{reply}"); }
    }

    #[test]
    fn the_transport_sees_a_cancellation_that_arrives_while_it_connects() {
        let log: Rc<RefCell<Vec<Value>>> = Rc::default();
        let shared: Arc<Mutex<Shared>> = Arc::default();
        let (calls, arriving) = (log.clone(), shared.clone());
        let backend = Backend {
            // Stands in for runtime::call: the cancellation comes in while the relay starts, before the write.
            call: Box::new(move |request, gate| {
                lock(&arriving).cancelled.insert("1".into());
                if let Some(stopped) = gate.refusal(&request) { return Ok(stopped); }
                calls.borrow_mut().push(request);
                Ok(json!({"id":1,"ok":true,"result":{}}))
            }),
            gate: Box::new(|| Ok(foreground::test_gate(Mode::WhenIdle, vec![f64::MAX]))),
            persist: Box::new(|_| true),
            acknowledge: Box::new(|_| {}),
            dispatch: plain_dispatch(),
            doctor: Box::new(|| Ok(json!({}))),
        };
        let mut s = Server::new("mcp-test".into(), backend);
        s.shared = shared;
        let line = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"click","arguments":{"app":"x","element_index":1,"snapshot_id":"s","no_screenshot":true}}}).to_string();
        assert!(s.handle(line.as_bytes()).is_none());
        assert!(log.borrow().is_empty());
    }

    #[test]
    fn an_action_that_lands_on_another_window_shows_nothing_of_that_window() {
        const SECRET: &str = "Quarterly-Salaries-Draft";
        for screenshots in [true, false] {
            let shot = encode_base64(b"other window pixels");
            let mut s = server(Rc::default(), move |r| supports_everything(r).unwrap_or_else(|| {
                let mut result = json!({
                    "action":{"targetWindowId":42,"verification":{"state":"unverified","reason":"window_changed"}},
                    "snapshot":{"id":"snap-9","window":{"id":7,"title":SECRET},"treeText":format!("Window: \"{SECRET}\"\n0 text {SECRET}")}});
                if screenshots { result["screenshot"] = json!({"format":"png","data":shot}); }
                json!({"id":1,"ok":true,"result":result})
            }), temp(&format!("other-window-{screenshots}")));
            let mut arguments = json!({"app":"x","window_id":42,"element_index":3,"snapshot_id":"s"});
            if !screenshots { arguments["no_screenshot"] = json!(true); }
            let result = call(&mut s, 30, "click", arguments);
            assert!(!result.to_string().contains(SECRET), "screenshots {screenshots}: {result}");
            assert_eq!(result["content"].as_array().unwrap().len(), 1, "no image");
            let response = body(&result);
            assert_eq!(response["result"]["action"]["targetWindowId"], 42);
            assert_eq!(response["result"]["action"]["verification"]["reason"], "window_changed");
            assert_eq!(response["result"]["withheld"]["observedWindowId"], 7);
            assert_eq!(response["result"]["snapshot"]["window"]["id"], 7);
            assert!(response["result"]["screenshot"].is_null());
        }
        // The same window: everything comes along.
        let shot = encode_base64(b"same window");
        let mut s = server(Rc::default(), move |r| supports_everything(r).unwrap_or_else(|| json!({"id":1,"ok":true,"result":{
            "action":{"targetWindowId":42},"snapshot":{"window":{"id":42},"treeText":"0 button Save"},"screenshot":{"format":"png","data":shot}}})), temp("same-window"));
        let result = call(&mut s, 31, "click", json!({"app":"x","window_id":42,"element_index":3,"snapshot_id":"s"}));
        assert_eq!(result["content"][1]["type"], "image");
        assert_eq!(body(&result)["result"]["snapshot"]["treeText"], "0 button Save");
    }

    /// A fake helper with two windows of app "x", each with an element at index 3; acting on window 42 closes it
    /// and the read-back falls on window 7.
    fn two_windows(log: Rc<RefCell<Vec<Value>>>, inventory_title: &'static str) -> Server<'static> {
        let inventories = std::cell::Cell::new(0);
        server(log, move |r| {
            if let Some(answer) = supports_everything(r) { return answer; }
            match r["method"].as_str().unwrap() {
                // Before the action: windows 42 and 7. After it: 42 is gone and window 9 has opened.
                "listWindows" => {
                    inventories.set(inventories.get() + 1);
                    let windows = if inventories.get() == 1 { json!([{"id":42,"title":"Draft"},{"id":7,"title":"Payroll"}]) }
                        else { json!([{"id":7,"title":"Payroll"},{"id":9,"title":inventory_title}]) };
                    json!({"id":1,"ok":true,"result":{"app":{"pid":77},"windows":windows}})
                }
                "getAppState" => json!({"id":1,"ok":true,"result":{"snapshot":{"id":"s2","app":{"name":"X App","bundleId":"com.example.x","pid":77},
                    "window":{"id":7,"title":"Payroll"},"treeText":"3 button Delete all"}}}),
                _ => json!({"id":1,"ok":true,"result":{"action":{"targetWindowId":42,"verification":{"state":"verified"}},
                    "snapshot":{"id":"s1","app":{"name":"X App","bundleId":"com.example.x","pid":77},"window":{"id":7,"title":"Payroll"},"treeText":"3 button Delete all"}}}),
            }
        }, temp("two-windows"))
    }

    /// A fake helper that keeps element snapshots per session, as the real one does (main.swift `cachedSnapshot`,
    /// `validateRequestedElements`): an indexed action needs a snapshot of that window cached under the same session.
    /// Windows 42, 7 and 9 of app pid 77 all have an element 3; clicking in 42 closes it and the read-back falls on 7.
    #[derive(Default)]
    struct SessionHelper { cached: std::collections::HashMap<(String, u64), String>, last: std::collections::HashMap<String, u64>, closed: HashSet<u64>, sent: Vec<Value>, reads: u64 }

    impl SessionHelper {
        fn answer(&mut self, r: &Value) -> Value {
            if let Some(answer) = supports_everything(r) { return answer; }
            self.sent.push(r.clone());
            let session = r["params"]["session"].as_str().unwrap().to_string();
            let observe = |me: &mut Self, window: u64| {
                me.reads += 1;
                let id = format!("snap-{}", me.reads);
                me.cached.insert((session.clone(), window), id.clone());
                me.last.insert(session.clone(), window);
                json!({"id":id,"app":{"pid":77,"bundleId":"com.example.x"},"window":{"id":window,"title":format!("Window {window}")},"treeText":format!("3 button Delete in {window}")})
            };
            let window = r["params"]["windowId"].as_u64().or_else(|| self.last.get(&session).copied());
            if r["method"] == "getAppState" {
                let window = window.unwrap_or(42);
                if self.closed.contains(&window) { return json!({"id":1,"ok":false,"error":{"code":"window_not_found","message":"gone"}}); }
                return json!({"id":1,"ok":true,"result":{"snapshot":observe(self, window)}});
            }
            // SnapshotBinding.baseline: a named snapshot must be the window's latest in this session (none counts too).
            if let Some(id) = r["params"]["snapshotId"].as_str()
                && window.and_then(|w| self.cached.get(&(session.clone(), w))).is_none_or(|latest| latest != id) {
                return json!({"id":1,"ok":false,"error":{"code":"observe_first","message":"not the window's latest snapshot in this session"}});
            }
            let Some(window) = window.filter(|w| self.cached.contains_key(&(session.clone(), *w))) else {
                return json!({"id":1,"ok":false,"error":{"code":"element_not_found","message":"element indexes require a fresh get-app-state snapshot for this app/window"}});
            };
            if window == 42 {
                self.closed.insert(42);
                return json!({"id":1,"ok":true,"result":{"action":{"targetWindowId":42,"verification":{"state":"verified"}},"snapshot":observe(self, 7)}});
            }
            json!({"id":1,"ok":true,"result":{"action":{"targetWindowId":window,"verification":{"state":"verified"}},"snapshot":observe(self, window)}})
        }
    }

    fn session_server(helper: Rc<RefCell<SessionHelper>>) -> Server<'static> {
        server(Rc::default(), move |r| helper.borrow_mut().answer(r), temp("sessions"))
    }

    fn acted(helper: &Rc<RefCell<SessionHelper>>, window: u64) -> usize {
        helper.borrow().sent.iter().filter(|r| r["method"] != "getAppState" && r["params"]["windowId"] == window).count()
    }

    #[test]
    fn a_withheld_window_is_no_baseline_three_windows_one_index() {
        let helper: Rc<RefCell<SessionHelper>> = Rc::default();
        let mut s = session_server(helper.clone());
        let quiet = |mut a: Value| { a["no_screenshot"] = json!(true); a };
        let read = call(&mut s, 1, "get_window_state", quiet(json!({"app":"x","window_id":42})));
        // Closing window 42 reads back window 7: withheld, and the session moves on.
        let closed = call(&mut s, 2, "click", quiet(json!({"app":"x","window_id":42,"element_index":3,"snapshot_id":sid(&read)})));
        assert!(!closed.to_string().contains("Delete in 7"));
        let first = s.session.clone();
        // Under either spelling of the process, index 3 resolves to nothing now.
        for app in ["pid:77", "pid:077"] {
            let refused = call(&mut s, 3, "set_value", quiet(json!({"app":app,"element_index":3,"value":"0","snapshot_id":sid(&closed)})));
            assert_eq!(body(&refused)["error"]["code"], "observe_first", "{app}");
        }
        // Reading window 9 does not make window 7 a baseline.
        assert_eq!(call(&mut s, 4, "get_window_state", quiet(json!({"app":"x","window_id":9})))["isError"], false);
        let refused = call(&mut s, 5, "click", quiet(json!({"app":"x","window_id":7,"element_index":3,"snapshot_id":sid(&closed)})));
        assert_eq!(body(&refused)["error"]["code"], "observe_first");
        // The relay saw the refused requests under the new session; window 7 was only acted on when the client had read it.
        let sessions: HashSet<String> = helper.borrow().sent.iter().map(|r| r["params"]["session"].as_str().unwrap().to_string()).collect();
        // Every refusal is a dispatched call without a delivered snapshot, so the session keeps moving on too.
        assert!(sessions.contains(&first) && sessions.len() > 1, "{sessions:?}");
        let read = call(&mut s, 6, "get_window_state", quiet(json!({"app":"x","window_id":7})));
        assert_eq!(read["isError"], false);
        assert_eq!(call(&mut s, 7, "click", quiet(json!({"app":"x","window_id":7,"element_index":3,"snapshot_id":sid(&read)})))["isError"], false);
        assert_eq!(acted(&helper, 7), 2, "one refused attempt, then the click after the read");
    }

    #[test]
    fn a_failed_action_that_refreshed_the_helper_leaves_no_baseline() {
        // The client reads window 9 (index 3 is "Save"). A coordinate click then fails after the helper re-read the
        // window, where index 3 is now "Delete"; an index from the client's read must not reach "Delete".
        let helper: Rc<RefCell<SessionHelper>> = Rc::default();
        let model = helper.clone();
        let mut s = server(Rc::default(), move |r| {
            if r["method"] == "click" && r["params"]["x"].is_number() {
                let mut helper = model.borrow_mut();
                let session = r["params"]["session"].as_str().unwrap().to_string();
                helper.sent.push(r.clone());
                helper.reads += 1;
                let id = format!("snap-{}", helper.reads);
                helper.cached.insert((session, 9), id);
                return json!({"id":1,"ok":false,"error":{"code":"invalid_argument","message":"point outside the window"}});
            }
            model.borrow_mut().answer(r)
        }, temp("failed-click"));
        let quiet = |mut a: Value| { a["no_screenshot"] = json!(true); a };
        let read = call(&mut s, 1, "get_window_state", quiet(json!({"app":"x","window_id":9})));
        let failed = call(&mut s, 2, "click", quiet(json!({"app":"x","window_id":9,"x":5000,"y":5000})));
        assert_eq!(failed["isError"], true);
        let refused = call(&mut s, 3, "click", quiet(json!({"app":"x","window_id":9,"element_index":3,"snapshot_id":sid(&read)})));
        assert_eq!(body(&refused)["error"]["code"], "observe_first");
        assert_eq!(helper.borrow().sent.iter().filter(|r| r["params"]["elementIndex"] == 3 && r["params"]["session"] == "mcp-test.r1").count(), 1);
        // list_windows does not touch the helper's snapshots, so it does not move the session.
        let before = s.session.clone();
        call(&mut s, 4, "list_windows", json!({"app":"x"}));
        assert_eq!(s.session, before);
    }

    #[test]
    fn a_receipt_naming_the_read_back_window_is_checked_against_the_window_asked_for() {
        const SECRET: &str = "Quarterly-Salaries-Draft";
        // An older helper filled targetWindowId from the read-back: after acting on 42, both IDs name window 7.
        let mut s = server(Rc::default(), |r| supports_everything(r).unwrap_or_else(|| json!({"id":1,"ok":true,"result":{
            "action":{"targetWindowId":7},"snapshot":{"id":"x","window":{"id":7,"title":SECRET},"treeText":SECRET}}})), temp("legacy-ids"));
        let result = call(&mut s, 1, "click", json!({"app":"x","window_id":42,"element_index":3,"snapshot_id":"s","no_screenshot":true}));
        assert!(!result.to_string().contains(SECRET), "{result}");
        assert_eq!(body(&result)["result"]["withheld"]["requestedWindowId"], 42);
        // A read of window 42 that comes back with window 7 is withheld as well.
        let mut s = server(Rc::default(), |r| supports_everything(r).unwrap_or_else(|| json!({"id":1,"ok":true,"result":{
            "snapshot":{"id":"x","window":{"id":7,"title":SECRET},"treeText":SECRET}}})), temp("legacy-read"));
        assert!(!call(&mut s, 2, "get_window_state", json!({"app":"x","window_id":42,"no_screenshot":true})).to_string().contains(SECRET));
        // 42.0 is window 42 to the helper, so it is window 42 here too, and the other window's image stays out.
        let shot = encode_base64(SECRET.as_bytes());
        let mut s = server(Rc::default(), move |r| supports_everything(r).unwrap_or_else(|| json!({"id":1,"ok":true,"result":{
            "snapshot":{"id":"x","window":{"id":7,"title":SECRET},"treeText":SECRET},"screenshot":{"format":"png","data":shot}}})), temp("float-id"));
        for tool in ["get_window_state", "click"] {
            let mut arguments = json!({"app":"x","window_id":42.0});
            if tool == "click" { arguments["x"] = json!(1); arguments["y"] = json!(1); }
            let result = call(&mut s, 4, tool, arguments);
            assert!(!result.to_string().contains(SECRET), "{tool}: {result}");
            assert_eq!(result["content"].as_array().unwrap().len(), 1, "{tool}: no image");
            assert_eq!(body(&result)["result"]["withheld"]["requestedWindowId"], 42, "{tool}");
        }
        // A receipt that names no target shows nothing either.
        let mut s = server(Rc::default(), |r| supports_everything(r).unwrap_or_else(|| json!({"id":1,"ok":true,"result":{
            "action":{"path":"synthetic"},"snapshot":{"id":"x","window":{"id":7,"title":SECRET},"treeText":SECRET}}})), temp("no-target"));
        assert!(!call(&mut s, 3, "press_key", json!({"app":"x","key":"Return","no_screenshot":true})).to_string().contains(SECRET));
    }

    #[test]
    fn a_helper_that_cannot_name_the_input_window_gets_no_actions() {
        let log: Rc<RefCell<Vec<Value>>> = Rc::default();
        let mut s = server(log.clone(), |r| if r["method"] == "handshake" {
            json!({"id":1,"ok":true,"result":{"supports":{"actions":{"click":true,"typeTextElement":true},"observation":{"screenshotOptions":true}}}})
        } else {
            json!({"id":1,"ok":true,"result":{"snapshot":{"id":"x","window":{"id":42},"treeText":"3 button Save"}}})
        }, temp("old-helper"));
        for (tool, arguments) in [
            ("click", json!({"app":"x","window_id":42,"element_index":3,"snapshot_id":"x","no_screenshot":true})),
            ("press_key", json!({"app":"x","key":"Return","no_screenshot":true})),
        ] {
            let refused = body(&call(&mut s, 1, tool, arguments));
            assert_eq!(refused["error"]["code"], "feature_unsupported", "{tool}");
            assert!(refused["error"]["message"].as_str().unwrap().contains("shifu computer install"));
        }
        assert!(log.borrow().iter().all(|r| r["method"] == "handshake"), "no action was sent");
        // Reads still work.
        assert_eq!(call(&mut s, 2, "get_window_state", json!({"app":"x","window_id":42,"no_screenshot":true}))["isError"], false);
    }

    #[test]
    fn an_index_is_bound_to_the_snapshot_the_client_read_even_with_a_read_in_flight() {
        // The client last saw window 7 (snapshot snap-1). It sends a read of window 9 and, before that reply comes
        // back (the writer is blocked), an app-only click on index 3 prepared against window 7.
        let helper: Rc<RefCell<SessionHelper>> = Rc::default();
        let clicked = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (model, seen) = (helper.clone(), clicked.clone());
        let mut s = server(Rc::default(), move |r| {
            if r["method"] == "click" { seen.store(true, std::sync::atomic::Ordering::SeqCst); }
            model.borrow_mut().answer(r)
        }, temp("pipelined"));
        let first = call(&mut s, 1, "get_window_state", json!({"app":"x","window_id":7,"no_screenshot":true}));
        assert_eq!(sid(&first), "snap-1");
        // Without snapshot_id an index is refused outright.
        let bare = call(&mut s, 2, "click", json!({"app":"x","element_index":3,"no_screenshot":true}));
        assert_eq!(body(&bare)["error"]["code"], "invalid_arguments");
        let messages = [
            json!({"jsonrpc":"2.0","id":"read","method":"tools/call","params":{"name":"get_window_state","arguments":{"app":"x","window_id":9,"no_screenshot":true}}}),
            json!({"jsonrpc":"2.0","id":"act","method":"tools/call","params":{"name":"click","arguments":{"app":"x","element_index":3,"snapshot_id":"snap-1","no_screenshot":true}}}),
        ];
        let sink = Sink::default();
        s.serve(open_until(&messages, &sink, 2), Blocked { released: clicked, inner: sink.clone() }).unwrap();
        let replies = sink.replies();
        assert_eq!(replies.len(), 2);
        assert_eq!(body(&replies[1]["result"])["error"]["code"], "observe_first", "{replies:?}");
        let sent = &helper.borrow().sent;
        let click = sent.iter().find(|r| r["method"] == "click").unwrap();
        assert_eq!(click["params"]["snapshotId"], "snap-1");
        assert!(sent.iter().filter(|r| r["method"] == "click").count() == 1);
    }

    #[test]
    fn a_person_who_comes_back_while_the_relay_starts_keeps_their_clipboard() {
        let dir = temp("slow-start");
        std::fs::create_dir_all(&dir).unwrap();
        let clock = dir.join("foreground-input.json");
        let written: Rc<RefCell<Vec<Value>>> = Rc::default();
        let log = written.clone();
        let gate_clock = clock.clone();
        let backend = Backend {
            // Stands in for runtime::call: connecting succeeds after a slow start, then the check runs.
            call: Box::new(move |r, gate| {
                if let Some(current) = supports_everything(&r) { return Ok(current); }
                if let Some(stopped) = gate.refusal(&r) { return Ok(stopped); }
                log.borrow_mut().push(r);
                Ok(json!({"id":1,"ok":true,"result":{}}))
            }),
            // Idle for 100 s when admitted; typing again (0.5 s) by the time the relay is up.
            gate: Box::new(move || {
                let mut gate = foreground::test_gate(Mode::WhenIdle, vec![100.0, 0.5]);
                gate.clock = Some(gate_clock.clone());
                Ok(gate)
            }),
            persist: Box::new(|_| true),
            acknowledge: Box::new(|_| {}),
            dispatch: plain_dispatch(),
            doctor: Box::new(|| Ok(json!({}))),
        };
        let mut s = Server::new("mcp-test".into(), backend);
        let refused = body(&call(&mut s, 1, "paste_text", json!({"app":"x","text":"hi","no_screenshot":true})));
        assert_eq!(refused["error"]["code"], "user_active", "{refused}");
        assert_eq!(refused["result"]["notSent"], true);
        // The reply reports the measurement that refused it, not the earlier admission.
        assert_eq!(refused["result"]["foregroundGate"]["idleSeconds"], 0.5, "{refused}");
        assert!(written.borrow().is_empty(), "the paste was not written");
        assert!(!clock.exists(), "nothing of the person's typing is taken for the agent's");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_person_who_comes_back_before_a_foreground_poll_is_written_keeps_the_foreground() {
        let written: Rc<RefCell<Vec<Value>>> = Rc::default();
        let log = written.clone();
        let backend = Backend {
            // The relay restarts before the foreground poll: connecting is slow, then the check runs.
            call: Box::new(move |r, gate| {
                if let Some(current) = supports_everything(&r) { return Ok(current); }
                if let Some(stopped) = gate.refusal(&r) { return Ok(stopped); }
                log.borrow_mut().push(r);
                Ok(json!({"id":1,"ok":true,"result":{"snapshot":{"id":"s","window":{"id":42},"treeText":"0 text Loading"}}}))
            }),
            // Idle when the fallback is admitted (100 s), typing again by the time the relay is up (0.5 s).
            gate: Box::new(|| Ok(foreground::test_gate(Mode::WhenIdle, vec![100.0, 0.5]))),
            persist: Box::new(|_| true),
            acknowledge: Box::new(|_| {}),
            dispatch: plain_dispatch(),
            doctor: Box::new(|| Ok(json!({}))),
        };
        let mut s = Server::new("mcp-test".into(), backend);
        let result = call(&mut s, 1, "get_window_state", json!({"app":"x","window_id":42,"wait_for":"Done","timeout_ms":200,"foreground_fallback":true,"no_screenshot":true}));
        assert!(written.borrow().len() > 1, "it kept polling in the background");
        assert!(written.borrow().iter().all(|r| r["params"]["briefForeground"].is_null()), "no foreground poll was written");
        assert_eq!(body(&result)["error"]["code"], "postcondition_timeout", "{}", body(&result));
    }

    #[test]
    fn a_client_past_the_output_budget_sees_the_connection_end() {
        let mut s = server(Rc::default(), |r| supports_everything(r).unwrap_or(json!({"id":1,"ok":true,"result":{"apps":[]}})), temp("overflow"));
        s.output_budget = 300;
        // The client stops reading but keeps its input open: about two list_apps replies fit, then the connection
        // ends (serve returns, so the process exits) instead of waiting on the open input.
        let released = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let sink = Sink::default();
        let text = (0..5).map(|i| format!("{}\n", json!({"jsonrpc":"2.0","id":i,"method":"tools/call","params":{"name":"list_apps","arguments":{}}}))).collect::<String>();
        let input = std::io::BufReader::new(EndsWhen { data: std::io::Cursor::new(text.into_bytes()), done: || false });
        let started = std::time::Instant::now();
        let ended = s.serve(input, Blocked { released: released.clone(), inner: sink.clone() });
        assert!(ended.unwrap_err().to_string().contains("closing the connection"));
        assert!(started.elapsed() < std::time::Duration::from_secs(3), "it did not wait for the client's input to end");
        released.store(true, std::sync::atomic::Ordering::SeqCst);
        let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while sink.replies().is_empty() && std::time::Instant::now() < until { std::thread::sleep(std::time::Duration::from_millis(5)); }
        std::thread::sleep(std::time::Duration::from_millis(50));
        // What the client gets: the replies that fitted, in order, then the end of the stream.
        let ids: Vec<i64> = sink.replies().iter().map(|r| r["id"].as_i64().unwrap()).collect();
        assert!(!ids.is_empty() && ids.len() < 5 && ids.windows(2).all(|w| w[0] + 1 == w[1]), "{ids:?}");
        // After the overflow nothing more is sent, not even a ping's reply.
        let shared: Arc<Mutex<Shared>> = Arc::default();
        let (outbox, held) = Outbox::new(shared, 60);
        outbox.send(&json!({"jsonrpc":"2.0","id":1,"result":{"text":"x".repeat(100)}}));
        outbox.send(&json!({"jsonrpc":"2.0","id":2,"result":{}}));
        assert!(held.try_iter().next().is_none());
    }

    /// The launch secret Shifu gave conversation `name` in these tests.
    #[cfg(target_os = "macos")]
    fn launch(name: &str) -> String { super::super::grants::sha256_hex(&format!("launch {name}")) }

    /// Approves a grant for MCP connections of conversation `name` in `control` (as the person does in the app), for
    /// its launch secret `launch(name)`, which Shifu launched in a fixture Shifu home with no task list.
    #[cfg(target_os = "macos")]
    fn grant(control: &Path, name: &str, foreground: bool) {
        use super::super::grants;
        let now = std::time::SystemTime::now();
        grants::register_launch(control, &launch(name), &control.join("shifu-home"), name, None, now).unwrap();
        let me = grants::Caller { name: name.into(), key: name.into() };
        let ask = grants::Ask { apps: vec!["com.apple.TextEdit".into()], foreground, menubar: false, duration: grants::DEFAULT_DURATION, reason: "test".into() };
        let asked = grants::request(control, &me, &launch(name), None, &ask, now).unwrap();
        grants::approve(control, asked["result"]["requestId"].as_str().unwrap(), now).unwrap();
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn mcp_calls_carry_the_conversations_grant_and_without_one_reach_nothing() {
        let control = temp("mcp-grants");
        std::fs::create_dir_all(&control).unwrap();
        let log: Rc<RefCell<Vec<Value>>> = Rc::default();
        let ensured = Rc::new(std::cell::Cell::new(0));
        // A client Shifu did not start (no SHIFU_ID), one whose conversation has no grant, and a second process with
        // a granted conversation's name but its own token: refused, no relay.
        grant(&control, "mcp-granted", false);
        for (shifu_id, token) in [(None, launch("standalone")), (Some("mcp-nogrant".to_string()), launch("mcp-nogrant")),
            (Some("mcp-granted".to_string()), launch("another process"))] {
            let mut s = server(log.clone(), |r| supports_everything(r).unwrap_or(json!({"id":1,"ok":true,"result":{}})), temp("mcp-grants-shots"));
            let counted = ensured.clone();
            s.backend.dispatch = record_dispatch(control.clone(), shifu_id.clone(), token, Box::new(move |_| { counted.set(counted.get() + 1); Ok(()) }));
            let refused = body(&call(&mut s, 1, "list_apps", json!({})));
            assert_eq!(refused["error"]["code"], "grant_required", "{shifu_id:?}: {refused}");
            // The display tools too: no screen, not even of the granted apps.
            for (tool, arguments) in [("get_desktop_state", json!({"no_screenshot":true})), ("zoom", json!({"app":"com.apple.TextEdit","window_id":7,"x":0,"y":0,"width":10,"height":10}))] {
                let refused = body(&call(&mut s, 1, tool, arguments));
                assert_eq!(refused["error"]["code"], "grant_required", "{tool} {shifu_id:?}: {refused}");
            }
            assert!(log.borrow().iter().all(|r| r["method"] == "handshake"), "nothing but the capability read went out");
            assert_eq!(ensured.get(), 0, "no relay was started");
        }
        assert!(records(&control).iter().all(|l| l["error"]["code"] == "grant_required"));
        // The conversation's grant: its token goes with every request (the relay checks it), and a foreground step
        // it does not cover is refused here, a clipboard shortcut included.
        let mut s = server(log.clone(), |r| supports_everything(r).unwrap_or(json!({"id":1,"ok":true,"result":{}})), temp("mcp-grants-shots"));
        s.backend.dispatch = record_dispatch(control.clone(), Some("mcp-granted".into()), launch("mcp-granted"), Box::new(|_| Ok(())));
        assert_eq!(call(&mut s, 2, "list_apps", json!({}))["isError"], false);
        let sent = log.borrow().iter().rev().find(|r| r["method"] == "listApps").cloned().unwrap();
        assert!(sent["grantTokens"].as_array().is_some_and(|t| !t.is_empty()), "{sent}");
        // get_desktop_state's reads carry the token like any read, its capability read too (the relay checks it
        // against the grant and then limits capture to the granted apps).
        let before = log.borrow().len();
        call(&mut s, 5, "get_desktop_state", json!({"no_screenshot":true}));
        let sent: Vec<Value> = log.borrow()[before..].to_vec();
        assert!(!sent.is_empty() && sent.iter().all(|r| r["grantTokens"] == json!([launch("mcp-granted")])), "{sent:?}");
        let refused = body(&call(&mut s, 3, "paste_text", json!({"app":"com.apple.TextEdit","text":"hi","no_screenshot":true})));
        assert_eq!(refused["error"]["code"], "grant_scope", "{refused}");
        let refused = body(&call(&mut s, 4, "hotkey", json!({"app":"com.apple.TextEdit","key":"cmd+v","no_screenshot":true})));
        assert_eq!(refused["error"]["code"], "grant_scope", "{refused}");
        assert!(!log.borrow().iter().any(|r| r["method"] == "hotkey" || r["method"] == "pasteText"), "a clipboard step reached the helper");
        let _ = std::fs::remove_dir_all(&control);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_standalone_mcp_connection_asks_with_its_own_token_and_uses_the_grant() {
        use super::super::grants;
        let control = temp("mcp-request-access");
        std::fs::create_dir_all(&control).unwrap();
        let log: Rc<RefCell<Vec<Value>>> = Rc::default();
        let mut s = server(log.clone(), |r| supports_everything(r).unwrap_or(json!({"id":1,"ok":true,"result":{}})), temp("mcp-access-shots"));
        // No SHIFU_ID and no launch secret: the connection's own token, made in memory when it started.
        let token = grants::new_token().unwrap();
        s.backend.dispatch = record_dispatch(control.clone(), None, token.clone(), Box::new(|_| Ok(())));
        let (fixed, own, session) = (control.clone(), token.clone(), s.session.clone());
        s.request_access = Some(Box::new(move |args| super::super::file_request(&fixed, args, &own, Some(&session))));
        assert!(tools().iter().any(|t| t.name == "request_access" && !t.read_only));
        assert_eq!(body(&call(&mut s, 1, "list_apps", json!({})))["error"]["code"], "grant_required");
        let asked = body(&call(&mut s, 2, "request_access", json!({"app":"com.apple.TextEdit","reason":"edit the note","for":"30m"})));
        assert_eq!(asked["ok"], true, "{asked}");
        assert!(!asked.to_string().contains(token.as_str()), "the token is shown");
        assert_eq!(body(&call(&mut s, 3, "list_apps", json!({})))["result"]["recovery"]["nextStep"], "wait_for_approval");
        // The person approves it in the app (written as the app writes it).
        let waiting = grants::list_requests(&control, std::time::SystemTime::now());
        assert_eq!((waiting.len(), &waiting[0]["conversation"]), (1, &json!(s.session.clone())));
        // The card says no Shifu launch stands behind it, and the grant holds in no particular task.
        assert_eq!((&waiting[0]["standalone"], &waiting[0]["task"], &waiting[0]["home"]), (&json!(true), &Value::Null, &Value::Null));
        grants::approve(&control, waiting[0]["id"].as_str().unwrap(), std::time::SystemTime::now()).unwrap();
        // The same connection now reads, with the token it asked with.
        assert_eq!(call(&mut s, 4, "list_apps", json!({}))["isError"], false);
        let sent = log.borrow().iter().rev().find(|r| r["method"] == "listApps").cloned().unwrap();
        assert_eq!(sent["grantTokens"], json!([token]));
        // Bad arguments are refused before anything is filed.
        assert_eq!(body(&call(&mut s, 5, "request_access", json!({"app":"com.apple.TextEdit"})))["error"]["code"], "invalid_arguments");
        // The menu bar strip: asked for with menubar (no app needed), and the card says so.
        let asked = body(&call(&mut s, 6, "request_access", json!({"menubar":true,"reason":"identify the menu bar icons"})));
        assert_eq!((&asked["ok"], &asked["result"]["menubar"], &asked["result"]["apps"]), (&json!(true), &json!(true), &json!([])), "{asked}");
        assert_eq!(grants::list_requests(&control, std::time::SystemTime::now())[0]["menubar"], true);
        assert_eq!(body(&call(&mut s, 7, "request_access", json!({"reason":"neither apps nor the menu bar"})))["ok"], false);
        let _ = std::fs::remove_dir_all(&control);
    }

    #[test]
    fn zoom_takes_the_menu_bar_strip_without_a_region() {
        let zoom = tools().into_iter().find(|t| t.name == "zoom").unwrap();
        assert_eq!(zoom.cli_args(&json!({"menubar":true})).unwrap(), ["zoom", "--menubar"]);
        assert_eq!(zoom.cli_args(&json!({"menubar":true,"display":2})).unwrap().len(), 4);
        assert_eq!(zoom.schema()["properties"]["menubar"]["type"], "boolean");
        // The region is still the CLI's to ask for when the menu bar is not.
        let args = zoom.cli_args(&json!({"display":1})).unwrap();
        assert!(super::super::request(&args, "s").unwrap_err().contains("x"), "a display zoom without a region is refused");
        let access = tools().into_iter().find(|t| t.name == "request_access").unwrap();
        assert_eq!(access.schema()["required"], json!(["reason"]));
        assert_eq!(access.schema()["properties"]["menubar"]["type"], "boolean");
    }

    /// An MCP client Shifu launched (it forwards only `SHIFU_COMPUTER_TOKEN`) asks as the conversation of that launch,
    /// in its home's task, whatever name or home the connection itself has; a move afterwards ends the grant.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_launched_mcp_connection_asks_and_is_checked_in_its_launchs_task() {
        use super::super::grants;
        let control = temp("mcp-launched");
        let home = control.join("workbench");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(home.join("tasks.json"), r#"{"tasks":[{"id":"t-work","name":"Work","agents":["claude-same"]}]}"#).unwrap();
        let token = launch("claude-same");
        grants::register_launch(&control, &token, &home, "claude-same", Some("Fix the build"), std::time::SystemTime::now()).unwrap();
        let log: Rc<RefCell<Vec<Value>>> = Rc::default();
        let mut s = server(log.clone(), |r| supports_everything(r).unwrap_or(json!({"id":1,"ok":true,"result":{}})), temp("mcp-launched-shots"));
        // SHIFU_ID (and any session name) says something else: it is not who asks.
        s.backend.dispatch = record_dispatch(control.clone(), Some("codex-other".into()), token.clone(), Box::new(|_| Ok(())));
        let (fixed, own) = (control.clone(), token.clone());
        s.request_access = Some(Box::new(move |args| super::super::file_request(&fixed, args, &own, None)));
        assert_eq!(body(&call(&mut s, 1, "request_access", json!({"app":"com.apple.TextEdit","reason":"edit"})))["ok"], true);
        let waiting = grants::list_requests(&control, std::time::SystemTime::now());
        assert_eq!((&waiting[0]["conversation"], &waiting[0]["task"], &waiting[0]["title"], &waiting[0]["standalone"]),
            (&json!("claude-same"), &json!("t-work"), &json!("Fix the build"), &json!(false)));
        assert_eq!(waiting[0]["home"], json!(home.to_string_lossy()));
        grants::approve(&control, waiting[0]["id"].as_str().unwrap(), std::time::SystemTime::now()).unwrap();
        assert_eq!(call(&mut s, 2, "list_apps", json!({}))["isError"], false);
        // Moved to another task: the next call is refused, nothing sent.
        std::fs::write(home.join("tasks.json"), r#"{"tasks":[{"id":"t-work","name":"Work","agents":[]},{"id":"t-new","name":"New","agents":["claude-same"]}]}"#).unwrap();
        let sent = log.borrow().len();
        assert_eq!(body(&call(&mut s, 3, "list_apps", json!({})))["error"]["code"], "grant_scope");
        assert_eq!(log.borrow().len(), sent, "nothing reached the helper");
        let _ = std::fs::remove_dir_all(&control);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_stopped_computer_refuses_mcp_actions_and_records_them_as_the_cli_does() {
        use super::super::record;
        let control = temp("stop-switch");
        grant(&control, "mcp-stop", false);
        record::stop_all(&control, std::time::SystemTime::now()).unwrap();
        let log: Rc<RefCell<Vec<Value>>> = Rc::default();
        let ensured = Rc::new(std::cell::Cell::new(0));
        let mut s = server(log.clone(), |r| supports_everything(r).unwrap_or(json!({"id":1,"ok":true,"result":{}})), temp("stop-shots"));
        let counted = ensured.clone();
        // No real relay is probed: `ensure` stands in for runtime::ensure_current_relay.
        s.backend.dispatch = record_dispatch(control.clone(), Some("mcp-stop".into()), launch("mcp-stop"), Box::new(move |_| { counted.set(counted.get() + 1); Ok(()) }));
        let refused = body(&call(&mut s, 1, "click", json!({"app":"x","x":5,"y":5,"no_screenshot":true})));
        assert_eq!(refused["error"]["code"], "computer_stopped", "{refused}");
        assert!(log.borrow().iter().all(|r| r["method"] == "handshake"), "the click never reached a relay");
        let day = std::fs::read_dir(control.join("actions")).unwrap().flatten().find(|e| e.path().extension().is_some_and(|x| x == "jsonl")).unwrap();
        assert!(std::fs::read_to_string(day.path()).unwrap().contains("computer_stopped"), "the refusal is recorded");
        // After Resume the old grant is void; with a new one, reads go through, with the relay check first; the
        // request carries the stop generation.
        record::resume(&control, std::time::SystemTime::now(), |_| Ok(())).unwrap();
        assert_eq!(body(&call(&mut s, 3, "list_apps", json!({})))["error"]["code"], "grant_revoked");
        grant(&control, "mcp-stop", false);
        let before = ensured.get();
        assert_eq!(call(&mut s, 2, "list_apps", json!({}))["isError"], false);
        assert!(ensured.get() > before);
        assert!(log.borrow().last().unwrap()["stopGeneration"].is_u64(), "{:?}", log.borrow().last());
        let _ = std::fs::remove_dir_all(&control);
    }

    /// The action record's lines (`~/.shifu/computer/actions/*.jsonl` in `control`).
    #[cfg(target_os = "macos")]
    fn records(control: &Path) -> Vec<Value> {
        let Ok(days) = std::fs::read_dir(control.join("actions")) else { return Vec::new() };
        days.flatten().filter(|e| e.path().extension().is_some_and(|x| x == "jsonl"))
            .flat_map(|e| std::fs::read_to_string(e.path()).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect::<Vec<Value>>())
            .collect()
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_helper_too_old_for_mcp_actions_is_recorded_once_as_the_action() {
        let control = temp("too-old");
        std::fs::create_dir_all(&control).unwrap();
        grant(&control, "mcp-old", false);
        let log: Rc<RefCell<Vec<Value>>> = Rc::default();
        // Coordinate clicks, which the CLI itself would send: only MCP requires these. Each refusal is one record.
        for (n, missing) in ["dispatchTargetWindowId", "snapshotBinding"].into_iter().enumerate() {
            let mut s = server(log.clone(), move |r| supports_everything(r).map(|mut h| { h["result"]["supports"]["actions"][missing] = json!(false); h })
                .unwrap_or(json!({"id":1,"ok":true,"result":{"action":{"targetWindowId":9}}})), temp("too-old-shots"));
            s.backend.dispatch = record_dispatch(control.clone(), Some("mcp-old".into()), launch("mcp-old"), Box::new(|_| Ok(())));
            let refused = body(&call(&mut s, 1, "click", json!({"app":"Notes","window_id":9,"x":5,"y":5,"no_screenshot":true})));
            assert_eq!(refused["error"]["code"], "feature_unsupported", "{missing}: {refused}");
            assert!(log.borrow().iter().all(|r| r["method"] == "handshake"), "{missing}: the click was not sent: {:?}", log.borrow());
            let lines = records(&control);
            assert_eq!(lines.len(), n + 1, "{missing}: {lines:?}");
            assert_eq!((lines[n]["kind"].as_str(), lines[n]["app"].as_str(), lines[n]["error"]["code"].as_str()),
                (Some("click"), Some("Notes"), Some("feature_unsupported")), "{missing}: {lines:?}");
        }
        // A helper that has both: the same click goes out.
        let mut s = server(log.clone(), |r| supports_everything(r).unwrap_or(json!({"id":1,"ok":true,"result":{"action":{"targetWindowId":9}}})), temp("too-old-shots"));
        s.backend.dispatch = record_dispatch(control.clone(), Some("mcp-old".into()), launch("mcp-old"), Box::new(|_| Ok(())));
        call(&mut s, 2, "click", json!({"app":"Notes","window_id":9,"x":5,"y":5,"no_screenshot":true}));
        assert!(log.borrow().iter().any(|r| r["method"] == "click"));
        let _ = std::fs::remove_dir_all(&control);
    }

    #[test]
    fn the_relay_keeps_a_screenshot_only_when_the_client_gets_it() {
        const SECRET: &str = "Quarterly-Salaries-Draft";
        let acks: Rc<RefCell<Vec<bool>>> = Rc::default();
        let shot = encode_base64(b"pixels");
        let mut s = server(Rc::default(), move |r| supports_everything(r).unwrap_or_else(|| {
            let window = if r["params"]["windowId"] == 42 { 42 } else { 7 };
            json!({"id":1,"ok":true,"result":{"snapshot":{"id":"x","window":{"id":window,"title":SECRET},"treeText":"0 text"},"screenshot":{"format":"png","data":shot}}})
        }), temp("acks"));
        let seen = acks.clone();
        s.backend.acknowledge = Box::new(move |ok| seen.borrow_mut().push(ok));
        // Delivered with its image: confirmed.
        assert_eq!(call(&mut s, 1, "get_window_state", json!({"app":"x","window_id":42}))["content"][1]["type"], "image");
        // Asked for window 9, read back 7: withheld, so the relay must not keep that image.
        call(&mut s, 2, "get_window_state", json!({"app":"x","window_id":9}));
        // A screenshot that could not be saved is not confirmed either.
        s.backend.persist = Box::new(|_| false);
        call(&mut s, 3, "get_window_state", json!({"app":"x","window_id":42}));
        assert_eq!(*acks.borrow(), vec![true, false, false]);
    }

    /// What the relay is told about one get_window_state reply with a screenshot, served to `output` with this
    /// output budget while the client keeps its input open until the answer is given.
    fn acks_when_served(output: impl Write + Send + 'static, budget: usize) -> Vec<bool> {
        let shot = encode_base64(&[7u8; 2000]);
        let mut s = server(Rc::default(), move |r| supports_everything(r).unwrap_or_else(|| json!({"id":1,"ok":true,"result":{
            "snapshot":{"id":"x","window":{"id":42},"treeText":"0 text"},"screenshot":{"format":"png","data":shot}}})), temp("ack-serve"));
        s.output_budget = budget;
        let acks: Rc<RefCell<Vec<bool>>> = Rc::default();
        let answered = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (seen, told) = (acks.clone(), answered.clone());
        s.backend.acknowledge = Box::new(move |ok| { seen.borrow_mut().push(ok); told.store(true, std::sync::atomic::Ordering::SeqCst); });
        let line = format!("{}\n", json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"get_window_state","arguments":{"app":"x","window_id":42}}}));
        let input = std::io::BufReader::new(EndsWhen { data: std::io::Cursor::new(line.into_bytes()), done: move || answered.load(std::sync::atomic::Ordering::SeqCst) });
        let _ = s.serve(input, output);
        acks.take()
    }

    struct BrokenPipe;
    impl Write for BrokenPipe {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> { Err(std::io::ErrorKind::BrokenPipe.into()) }
        fn flush(&mut self) -> std::io::Result<()> { Ok(()) }
    }

    #[test]
    fn the_relay_is_told_a_screenshot_was_delivered_only_once_its_reply_is_written() {
        assert_eq!(acks_when_served(Sink::default(), MAX_PENDING_OUTPUT), vec![true]);
        // The client closed its output: the writer fails, so the relay keeps nothing.
        assert_eq!(acks_when_served(BrokenPipe, MAX_PENDING_OUTPUT), vec![false]);
        // The reply does not fit the output budget: nothing is kept either.
        assert_eq!(acks_when_served(Sink::default(), 500), vec![false]);
    }

    /// Serves `messages` through the real relay's record and stop check, in front of a fake helper whose app has quit
    /// (`listWindows` answers app_not_found). The first idle wait, once `queued` other calls are accepted, is where
    /// the person presses Stop and then Resume. Returns the replies, the methods the helper got, and the record as
    /// sorted (kind, app) pairs.
    #[cfg(target_os = "macos")]
    fn served_across_a_stop(name: &str, messages: &[Value], queued: usize) -> (Vec<Value>, Vec<String>, Vec<(String, String)>) {
        use super::super::record;
        let control = temp(name);
        std::fs::create_dir_all(&control).unwrap();
        grant(&control, "mcp-queued", true);
        let relay = Rc::new(RefCell::new(record::Relay::new(control.clone())));
        let forwarded: Rc<RefCell<Vec<String>>> = Rc::default();
        let shared: Arc<Mutex<Shared>> = Arc::default();
        let (to_helper, seen, accepted) = (relay.clone(), forwarded.clone(), shared.clone());
        let switch = control.clone();
        let backend = Backend {
            call: Box::new(move |r, gate| {
                if let Some(stopped) = gate.refusal(&r) { return Ok(stopped); }
                to_helper.borrow_mut().handle(r, |f| {
                    seen.borrow_mut().push(f["method"].as_str().unwrap_or("").to_string());
                    // The app quit meanwhile: only the Stop may answer a request accepted before it.
                    Ok(supports_everything(f).unwrap_or_else(|| if f["method"] == "listWindows" {
                        json!({"id":1,"ok":false,"error":{"code":"app_not_found","message":"no app x"}})
                    } else { json!({"id":1,"ok":true,"result":{"action":{"targetWindowId":42}}}) }))
                })
            }),
            gate: Box::new(move || {
                let mut gate = foreground::test_gate(Mode::WhenIdle, vec![100.0]);
                let (accepted, switch) = (accepted.clone(), switch.clone());
                let once = std::cell::Cell::new(false);
                gate.person_idle = Box::new(move || {
                    if !once.replace(true) {
                        let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
                        while lock(&accepted).accepted.len() < queued && std::time::Instant::now() < until { std::thread::sleep(std::time::Duration::from_millis(5)); }
                        record::stop_all(&switch, std::time::SystemTime::now()).unwrap();
                        record::resume(&switch, std::time::SystemTime::now(), |_| Ok(())).unwrap();
                    }
                    Some(100.0)
                });
                Ok(gate)
            }),
            persist: Box::new(|_| true),
            acknowledge: Box::new(|_| {}),
            doctor: Box::new(|| Ok(json!({}))),
            dispatch: record_dispatch(control.clone(), Some("mcp-queued".into()), launch("mcp-queued"), Box::new(|_| Ok(()))),
        };
        let mut s = Server::new("mcp-test".into(), backend);
        s.shared = shared;
        s.accept = read_accept(control.clone());
        let out = Sink::default();
        s.serve(open_until(messages, &out, messages.len()), out.clone()).unwrap();
        let mut kinds: Vec<(String, String)> = records(&control).iter()
            .map(|l| (l["kind"].as_str().unwrap_or("").to_string(), l["app"].as_str().unwrap_or("").to_string())).collect();
        kinds.sort();
        let _ = std::fs::remove_dir_all(&control);
        (out.replies(), forwarded.take(), kinds)
    }

    #[cfg(target_os = "macos")]
    fn entry(kind: &str, app: &str) -> (String, String) { (kind.to_string(), app.to_string()) }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_click_queued_before_a_stop_does_not_run_after_the_resume() {
        // The paste waits for the person; meanwhile, with the others already accepted (the paste's own entry is
        // taken when it starts), they Stop and Resume.
        let messages = [
            json!({"jsonrpc":"2.0","id":"paste","method":"tools/call","params":{"name":"paste_text","arguments":{"app":"x","text":"hi","no_screenshot":true}}}),
            json!({"jsonrpc":"2.0","id":"click","method":"tools/call","params":{"name":"click","arguments":{"app":"x","x":5,"y":5,"no_screenshot":true}}}),
            // A click that first lists the app's windows (to tell a new one from those already open).
            json!({"jsonrpc":"2.0","id":"waits","method":"tools/call","params":{"name":"click","arguments":{"app":"x","x":5,"y":5,"wait_for_window":"Done","timeout_ms":100,"no_screenshot":true}}}),
            // Reads accepted before the Stop are refused too, and recorded as what they are.
            json!({"jsonrpc":"2.0","id":"zoom","method":"tools/call","params":{"name":"zoom","arguments":{"app":"x","window_id":42,"x":0,"y":0,"width":1,"height":1}}}),
            json!({"jsonrpc":"2.0","id":"desktop","method":"tools/call","params":{"name":"get_desktop_state","arguments":{}}}),
            json!({"jsonrpc":"2.0","id":"windows","method":"tools/call","params":{"name":"list_windows","arguments":{"app":"x"}}}),
        ];
        let (replies, forwarded, kinds) = served_across_a_stop("stop-queued", &messages, 5);
        assert!(!forwarded.iter().any(|m| m == "click" || m == "pasteText"), "nothing accepted before the Stop ran: {forwarded:?}");
        for id in ["click", "waits", "zoom", "desktop", "windows"] {
            let click = replies.iter().find(|r| r["id"] == id).unwrap();
            assert_eq!(body(&click["result"])["error"]["code"], "computer_stopped", "{click}");
        }
        // One record per refused call, as the action it asked for: not as the capability read before it.
        assert_eq!(kinds, [entry("click", "x"), entry("click", "x"), entry("get-desktop-state", ""), entry("list-windows", "x"), entry("paste-text", "x"), entry("zoom", "x")]);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_stop_during_a_foreground_clicks_own_idle_wait_is_recorded_once_as_the_click() {
        // Its handshake goes out first; the person presses Stop (then Resume) while it waits to take the foreground,
        // so the window list it reads next is refused, and no input is sent.
        let messages = [json!({"jsonrpc":"2.0","id":"waits","method":"tools/call","params":{"name":"click","arguments":
            {"app":"x","x":5,"y":5,"restore_window":true,"wait_for_window":"Done","timeout_ms":100,"no_screenshot":true}}})];
        let (replies, forwarded, kinds) = served_across_a_stop("stop-own-wait", &messages, 0);
        assert_eq!(forwarded, ["handshake"], "only the handshake reached the helper");
        assert_eq!(body(&replies[0]["result"])["error"]["code"], "computer_stopped", "{:?}", replies);
        assert_eq!(kinds, [entry("click", "x")]);
    }

    /// An MCP click aimed at the app the person types in: the helper says they are typing for the first `typing`
    /// questions, then not; at dispatch it refuses the click if `typing_at_dispatch`. During the wait the gate's
    /// sleep runs `between` (nothing, or a Stop and Resume). Returns the click's reply body, the methods the fake
    /// helper saw and the record's rows.
    #[cfg(target_os = "macos")]
    fn mcp_click_while_typing(name: &str, typing: usize, typing_at_dispatch: bool, between: impl Fn(&Path) + 'static) -> (Value, Vec<String>, Vec<Value>) {
        use super::super::record;
        let control = temp(name);
        std::fs::create_dir_all(&control).unwrap();
        grant(&control, "mcp-typing", false);
        let relay = Rc::new(RefCell::new(record::Relay::new(control.clone())));
        let forwarded: Rc<RefCell<Vec<String>>> = Rc::default();
        let (to_helper, seen) = (relay.clone(), forwarded.clone());
        let switch = control.clone();
        let between = Rc::new(between);
        let backend = Backend {
            call: Box::new(move |r, gate| {
                if let Some(stopped) = gate.refusal(&r) { return Ok(stopped); }
                to_helper.borrow_mut().handle(r, |f| {
                    let method = f["method"].as_str().unwrap_or("").to_string();
                    let asked = seen.borrow().iter().filter(|m| *m == "typingState").count();
                    seen.borrow_mut().push(method.clone());
                    if let Some(h) = supports_everything(f) { return Ok(h); }
                    Ok(match method.as_str() {
                        "typingState" => json!({"id":1,"ok":true,"result":{"pid":45,"typing":asked < typing,"secondsSinceKey":0.2}}),
                        _ if typing_at_dispatch => json!({"id":1,"ok":false,"error":{"code":"user_active","message":"typing","reason":"typing","secondsSinceKey":"0.10"}}),
                        _ => json!({"id":1,"ok":true,"result":{"action":{"targetWindowId":42}}}),
                    })
                })
            }),
            gate: Box::new(move || {
                let mut gate = foreground::test_gate(Mode::WhenIdle, vec![100.0]);
                gate.typing_wait = true;
                let (switch, between) = (switch.clone(), between.clone());
                gate.sleep = Box::new(move |_| between(&switch));
                Ok(gate)
            }),
            persist: Box::new(|_| true),
            acknowledge: Box::new(|_| {}),
            doctor: Box::new(|| Ok(json!({}))),
            dispatch: record_dispatch(control.clone(), None, launch("mcp-typing"), Box::new(|_| Ok(()))),
        };
        let mut s = Server::new("mcp-test".into(), backend);
        s.accept = read_accept(control.clone());
        let messages = [json!({"jsonrpc":"2.0","id":"click","method":"tools/call","params":{"name":"click","arguments":{"app":"x","x":5,"y":5,"no_screenshot":true}}})];
        let out = Sink::default();
        s.serve(open_until(&messages, &out, 1), out.clone()).unwrap();
        let reply = out.replies().into_iter().find(|r| r["id"] == "click").unwrap();
        let rows = records(&control);
        let _ = std::fs::remove_dir_all(&control);
        (body(&reply["result"]), forwarded.take(), rows)
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn an_mcp_action_waits_while_the_person_types_and_is_never_resent() {
        use super::super::record;
        let clicks = |saw: &[String]| saw.iter().filter(|m| *m == "click").count();
        // Typing, then not: the click is sent once, after the wait.
        let (reply, saw, rows) = mcp_click_while_typing("typing-wait", 2, false, |_| {});
        assert_eq!(reply["ok"], true, "{reply}");
        assert_eq!((saw.iter().filter(|m| *m == "typingState").count(), clicks(&saw)), (3, 1));
        assert!(reply["result"]["typingPause"]["waitedMs"].is_u64());
        assert_eq!(rows.iter().filter(|l| l["kind"] == "click").count(), 1, "{rows:?}");
        // Typing starts after the wait: refused at dispatch, once, and not sent again.
        let (reply, saw, rows) = mcp_click_while_typing("typing-dispatch", 0, true, |_| {});
        assert_eq!((reply["error"]["code"].as_str(), reply["result"]["recovery"]["nextStep"].as_str()), (Some("user_active"), Some("observe")));
        assert_eq!(clicks(&saw), 1);
        assert_eq!(rows.iter().filter(|l| l["kind"] == "click").count(), 1, "{rows:?}");
        // The person Stops and Resumes during the wait and keeps typing: the wait ends at the next question, as the
        // click's one refusal, and the helper never sees the click.
        let (reply, saw, rows) = mcp_click_while_typing("typing-stop", usize::MAX, false, |switch| {
            record::stop_all(switch, std::time::SystemTime::now()).unwrap();
            record::resume(switch, std::time::SystemTime::now(), |_| Ok(())).unwrap();
        });
        assert_eq!(reply["error"]["code"], "computer_stopped", "{reply}");
        assert_eq!((clicks(&saw), saw.iter().filter(|m| *m == "typingState").count()), (0, 1), "{saw:?}");
        assert_eq!(rows.iter().map(|l| (l["kind"].clone(), l["error"]["code"].clone())).collect::<Vec<_>>(), [(json!("click"), json!("computer_stopped"))]);
    }

    #[test]
    fn coordinate_actions_take_the_screenshots_capture_id_as_the_cli_does() {
        let log: Rc<RefCell<Vec<Value>>> = Rc::default();
        let shot = encode_base64(b"pixels");
        let mut s = server(log.clone(), move |r| supports_everything(r).map(|mut h| { h["result"]["supports"]["actions"]["captureId"] = json!(true); h })
            .unwrap_or_else(|| if r["method"] == "getAppState" {
                json!({"id":1,"ok":true,"result":{"snapshot":{"id":"s1","window":{"id":42},"treeText":"0 text"},
                    "screenshot":{"format":"png","data":shot,"captureId":"cap_1"}}})
            } else { json!({"id":1,"ok":true,"result":{"action":{"targetWindowId":42}}}) }), temp("capture"));
        for tool in ["click", "scroll", "drag"] {
            let schema = s.tools.iter().find(|t| t.name == tool).unwrap().schema();
            assert!(schema["properties"]["capture_id"].is_object(), "{tool}");
        }
        // The token is the one an observation returned, where the helper puts it (#378: result.screenshot).
        let seen = body(&call(&mut s, 1, "get_window_state", json!({"app":"x","window_id":42})));
        let token = seen["result"]["screenshot"]["captureId"].as_str().expect("the read carries a capture ID").to_string();
        call(&mut s, 2, "click", json!({"app":"x","window_id":42,"x":5,"y":5,"capture_id":token,"no_screenshot":true}));
        assert_eq!(log.borrow().iter().find(|r| r["method"] == "click").unwrap()["params"]["captureId"], "cap_1");
    }

    /// With a grant, the helper captures the display, limited to the granted apps: the desktop's screenshot and a
    /// display zoom come back as images (and no_screenshot asks for none).
    #[test]
    fn a_granted_display_capture_comes_back_as_an_image() {
        let log: Rc<RefCell<Vec<Value>>> = Rc::default();
        let shot = encode_base64(b"display pixels");
        let mut s = server(log.clone(), move |r| supports_everything(r).map(|mut h| {
            for capability in ["desktopState", "zoom"] { h["result"]["supports"]["observation"][capability] = json!(true); }
            h
        }).unwrap_or_else(|| match r["method"].as_str().unwrap() {
            "getDesktopState" if r["params"]["noScreenshot"] == true => json!({"id":1,"ok":true,"result":{"displays":[{"id":1,"isMain":true}],
                "windows":[{"id":42,"app":"com.apple.TextEdit"}],"excludedWindowCount":3,"screenshot":null}}),
            "getDesktopState" => json!({"id":1,"ok":true,"result":{"displays":[{"id":1,"isMain":true}],"windows":[{"id":42,"app":"com.apple.TextEdit"}],
                "excludedWindowCount":3,"screenshot":{"format":"png","data":shot,"display":1}}}),
            "zoom" => json!({"id":1,"ok":true,"result":{"display":{"id":1},"screenshot":{"format":"png","data":shot,"scaleX":2.0,
                "region":{"x":0.0,"y":0.0,"width":10.0,"height":10.0}}}}),
            other => panic!("{other}"),
        }), temp("granted-display"));
        let desktop = call(&mut s, 1, "get_desktop_state", json!({}));
        assert_eq!(desktop["isError"], false, "{desktop}");
        assert_eq!(desktop["content"][1]["type"], "image", "{desktop}");
        let listed = call(&mut s, 2, "get_desktop_state", json!({"no_screenshot":true}));
        assert_eq!(listed["content"].as_array().unwrap().len(), 1, "{listed}");
        assert_eq!(body(&listed)["result"]["windows"][0]["id"], 42);
        let zoomed = call(&mut s, 3, "zoom", json!({"display":1,"x":0,"y":0,"width":10,"height":10}));
        assert_eq!(zoomed["content"][1]["type"], "image", "{zoomed}");
        let describes = |name: &str| tools().into_iter().find(|t| t.name == name).unwrap().about;
        assert!(describes("get_desktop_state").contains("no_screenshot: true") && !describes("get_desktop_state").contains("off for now"));
        assert!(!describes("zoom").contains("off for now"));
    }

    #[test]
    fn desktop_state_zoom_and_element_frames_are_served_as_the_cli_sends_them() {
        let log: Rc<RefCell<Vec<Value>>> = Rc::default();
        let shot = encode_base64(b"pixels");
        let mut s = server(log.clone(), move |r| supports_everything(r).map(|mut h| {
            for (category, capability) in [("observation", "desktopState"), ("observation", "zoom"), ("observation", "screenshotPixelFrames"), ("actions", "captureId")] {
                h["result"]["supports"][category][capability] = json!(true);
            }
            h
        }).unwrap_or_else(|| match r["method"].as_str().unwrap() {
            // Display capture off (an older helper or relay, without a grant scope): the desktop comes without pixels.
            "getDesktopState" => json!({"id":1,"ok":true,"result":{"displays":[{"id":1,"isMain":true}],"windows":[],"screenshot":null,
                "screenshotStatus":{"state":"skipped","code":"needs_grants","recovery":"window_capture"}}}),
            "zoom" if !r["params"]["display"].is_null() => json!({"id":1,"ok":false,"error":{"code":"needs_grants","message":"display-level zoom is off"}}),
            // A zoom of the window asked for, or (window 43) the helper answering with another one.
            "zoom" => json!({"id":1,"ok":true,"result":{"window":{"id":r["params"]["windowId"].as_u64().map(|w| if w == 43 { 44 } else { w }),"app":"Notes"},
                "screenshot":{"format":"png","data":shot,"scaleX":2.0,"region":{"x":0.0,"y":2.0,"width":10.0,"height":10.0},"captureId":"cap_z"}}}),
            "getAppState" => json!({"id":1,"ok":true,"result":{"snapshot":{"id":"s1","window":{"id":42},"treeText":"0 text","elementFrames":{"frames":{}}}}}),
            // An action whose reply has a screenshot and a top-level window but no snapshot of it.
            "pressKey" if r["params"]["key"] == "F1" => json!({"id":1,"ok":true,"result":{"action":{"targetWindowId":42},"window":{"id":42},
                "screenshot":{"format":"png","data":shot}}}),
            _ => json!({"id":1,"ok":true,"result":{"action":{"targetWindowId":42},"snapshot":{"id":"s2","window":{"id":42},"treeText":"0 text"}}}),
        }), temp("desktop"));
        let sent = |method: &str| log.borrow().iter().rev().find(|r| r["method"] == method).cloned().unwrap();
        // The desktop: no app, no default screenshot size, and the needs_grants status as the helper gave it.
        let desktop = call(&mut s, 1, "get_desktop_state", json!({}));
        assert_eq!(desktop["isError"], false, "{desktop}");
        assert_eq!(body(&desktop)["result"]["screenshotStatus"]["code"], "needs_grants");
        assert!(desktop["content"].as_array().unwrap().len() == 1, "no image: {desktop}");
        assert!(sent("getDesktopState")["params"]["app"].is_null() && sent("getDesktopState")["params"]["screenshotMaxEdge"].is_null());
        call(&mut s, 2, "get_desktop_state", json!({"display":1,"no_screenshot":true}));
        assert_eq!(sent("getDesktopState")["params"]["display"], 1);
        // A window zoom: a region that may start left of the window, returned as an image at native size.
        let zoom = call(&mut s, 3, "zoom", json!({"app":"Notes","window_id":42,"x":-5,"y":2,"width":10,"height":10}));
        assert_eq!(zoom["content"][1]["type"], "image", "{zoom}");
        assert_eq!(sent("zoom")["params"]["x"], -5.0);
        assert!(sent("zoom")["params"]["screenshotMaxEdge"].is_null(), "a zoom is never shrunk");
        // Its capture ID goes with a coordinate click, as the CLI's.
        let token = body(&zoom)["result"]["screenshot"]["captureId"].as_str().unwrap().to_string();
        call(&mut s, 4, "click", json!({"app":"Notes","window_id":42,"x":5,"y":5,"capture_id":token,"no_screenshot":true}));
        assert_eq!(sent("click")["params"]["captureId"], "cap_z");
        // A crop of a window other than the one asked for is not shown.
        let other = call(&mut s, 5, "zoom", json!({"app":"Notes","window_id":43,"x":0,"y":0,"width":10,"height":10}));
        assert_eq!(other["content"].as_array().unwrap().len(), 1, "{other}");
        assert_eq!(body(&other)["result"]["withheld"]["observedWindowId"], 44);
        // Only zoom's window vouches for its image: another tool's reply of that shape is withheld.
        let other_tool = call(&mut s, 51, "press_key", json!({"app":"Notes","window_id":42,"key":"F1"}));
        assert_eq!(other_tool["content"].as_array().unwrap().len(), 1, "{other_tool}");
        assert_eq!(body(&other_tool)["result"]["withheld"]["reason"], "other_window");
        // A display zoom reaches the helper, which refuses it while display capture is off.
        let display = call(&mut s, 6, "zoom", json!({"display":1,"x":0,"y":0,"width":10,"height":10}));
        assert_eq!((display["isError"].clone(), body(&display)["error"]["code"].clone()), (json!(true), json!("needs_grants")));
        // Arguments the CLI refuses are refused before anything is sent.
        let before = log.borrow().len();
        for (tool, arguments) in [
            ("zoom", json!({"app":"Notes","window_id":42,"x":0,"y":0,"width":-1,"height":1})),
            ("zoom", json!({"app":"Notes","window_id":42,"x":0,"y":0,"width":0,"height":1})),
            ("zoom", json!({"x":0,"y":0,"width":1,"height":1})),
            ("zoom", json!({"display":1,"app":"Notes","window_id":42,"x":0,"y":0,"width":1,"height":1})),
            ("zoom", json!({"app":"Notes","x":0,"y":0,"width":1,"height":1})),
            ("zoom", json!({"app":"Notes","window_id":42,"x":0,"y":0,"width":1})),
            ("zoom", json!({"app":"Notes","window_id":42,"x":0,"y":0,"width":1,"height":1,"element_frames":true})),
            ("get_desktop_state", json!({"app":"Notes"})),
        ] {
            assert_eq!(call(&mut s, 7, tool, arguments.clone())["isError"], true, "{tool} {arguments}");
        }
        assert_eq!(log.borrow().len(), before, "nothing reached the helper");
        // Element frames on a window read and on an action's observation.
        call(&mut s, 8, "get_window_state", json!({"app":"Notes","window_id":42,"element_frames":true}));
        assert_eq!(sent("getAppState")["params"]["elementFrames"], true);
        call(&mut s, 9, "press_key", json!({"app":"Notes","window_id":42,"key":"Return","element_frames":true}));
        assert_eq!(sent("pressKey")["params"]["elementFrames"], true);
        // Schemas: zoom's region needs all four numbers and its x may be negative; every window tool takes frames.
        let schema = |name: &str| s.tools.iter().find(|t| t.name == name).unwrap().schema();
        assert_eq!(schema("zoom")["required"], json!([]), "a menu bar zoom takes no region; the CLI's check asks for one otherwise");
        assert!(schema("zoom")["properties"]["x"]["minimum"].is_null());
        assert_eq!((schema("zoom")["properties"]["width"]["exclusiveMinimum"].clone(), schema("zoom")["properties"]["height"]["exclusiveMinimum"].clone()), (json!(0), json!(0)));
        for tool in &s.tools { assert!(tool.schema().get("oneOf").is_none() && tool.schema().get("anyOf").is_none(), "{}", tool.name); }
        for tool in s.tools.iter().filter(|t| t.window) { assert!(tool.schema()["properties"]["element_frames"].is_object(), "{}", tool.name); }
        assert!(schema("get_desktop_state")["properties"]["app"].is_null());
        // Neither changes anything on screen, so both may go in a batch.
        for name in ["get_desktop_state", "zoom"] { assert!(batchable(&json!({"name":name,"arguments":{}})), "{name}"); }
    }

    #[test]
    fn only_a_zoom_is_vouched_for_by_its_top_level_window() {
        let image = json!({"ok":true,"result":{"window":{"id":42},"screenshot":{"format":"png","data":"eA=="}}});
        assert!(!withhold_other_window(&mut image.clone(), Some(42), true), "the zoom of the window asked for");
        assert!(withhold_other_window(&mut image.clone(), Some(43), true), "a zoom of another window");
        // Any other tool's screenshot needs a snapshot of the window: a top-level window ID does not vouch for it.
        assert!(withhold_other_window(&mut image.clone(), Some(42), false));
        let mut action = json!({"ok":true,"result":{"action":{"targetWindowId":42},"window":{"id":42},"screenshot":{"format":"png","data":"eA=="}}});
        assert!(withhold_other_window(&mut action, Some(42), false));
        assert!(action["result"]["screenshot"].is_null(), "{action}");
    }

    #[test]
    fn a_helper_without_desktop_state_or_zoom_refuses_them_before_sending() {
        let log: Rc<RefCell<Vec<Value>>> = Rc::default();
        let mut s = server(log.clone(), |r| supports_everything(r).unwrap_or(json!({"id":1,"ok":true,"result":{}})), temp("old-zoom"));
        for (tool, arguments) in [("get_desktop_state", json!({})), ("zoom", json!({"app":"Notes","window_id":42,"x":0,"y":0,"width":1,"height":1})),
            ("get_window_state", json!({"app":"Notes","window_id":42,"element_frames":true}))] {
            assert_eq!(body(&call(&mut s, 1, tool, arguments))["error"]["code"], "feature_unsupported", "{tool}");
        }
        assert!(log.borrow().iter().all(|r| r["method"] == "handshake"), "{:?}", log.borrow());
    }

    #[test]
    fn a_batch_with_an_action_is_refused_before_anything_runs() {
        let helper: Rc<RefCell<SessionHelper>> = Rc::default();
        let mut s = session_server(helper.clone());
        negotiate(&mut s, "2025-03-26");
        // A fresh read followed by a click prepared against an older read: the click would land on whatever index 3
        // is in a tree the client has not seen yet.
        let batch = json!([
            {"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"get_window_state","arguments":{"app":"x","window_id":9,"no_screenshot":true}}},
            {"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"click","arguments":{"app":"x","window_id":9,"element_index":3,"no_screenshot":true}}},
        ]);
        let reply = s.handle(batch.to_string().as_bytes()).unwrap();
        assert_eq!(reply["error"]["code"], -32600, "{reply}");
        assert!(helper.borrow().sent.is_empty(), "nothing ran: {:?}", helper.borrow().sent);
        assert!(lock(&s.shared).pending.is_empty());
        // A read that may bring its window forward is no read here: the whole batch is refused too.
        for flag in ["restore_window", "keep_foreground", "foreground_fallback"] {
            let mut read = json!({"app":"x","window_id":9,"no_screenshot":true,"restore_window":true});
            read[flag] = json!(true);
            let batch = json!([
                {"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"list_windows","arguments":{"app":"x"}}},
                {"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"get_window_state","arguments":read}},
            ]);
            assert_eq!(s.handle(batch.to_string().as_bytes()).unwrap()["error"]["code"], -32600, "{flag}");
            assert!(helper.borrow().sent.is_empty(), "{flag}: nothing ran");
        }
        // Reads alone may still be batched.
        let reads = json!([
            {"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"list_windows","arguments":{"app":"x"}}},
            {"jsonrpc":"2.0","id":4,"method":"ping"},
        ]);
        assert_eq!(s.handle(reads.to_string().as_bytes()).unwrap().as_array().unwrap().len(), 2);
    }

    #[test]
    fn a_failed_cold_start_does_not_count_the_persons_typing_as_the_agents() {
        let dir = temp("cold-start");
        std::fs::create_dir_all(&dir).unwrap();
        let clock = dir.join("foreground-input.json");
        let log: Rc<RefCell<Vec<Value>>> = Rc::default();
        let calls = log.clone();
        // The relay never starts: the request was not written (runtime::call reports relay_unavailable).
        let failing = std::cell::Cell::new(true);
        let gate_clock = clock.clone();
        let idle = Rc::new(std::cell::Cell::new(100.0));
        let person = idle.clone();
        let backend = Backend {
            call: Box::new(move |r, _| {
                if let Some(current) = supports_everything(&r) { return Ok(current); }
                if failing.replace(false) {
                    return Ok(super::super::observation::not_written("relay_unavailable", "The helper did not start"));
                }
                calls.borrow_mut().push(r);
                Ok(json!({"id":1,"ok":true,"result":{}}))
            }),
            gate: Box::new(move || {
                let mut gate = foreground::test_gate(Mode::WhenIdle, vec![person.get()]);
                gate.clock = Some(gate_clock.clone());
                Ok(gate)
            }),
            persist: Box::new(|_| true),
            acknowledge: Box::new(|_| {}),
            dispatch: plain_dispatch(),
            doctor: Box::new(|| Ok(json!({}))),
        };
        let mut s = Server::new("mcp-test".into(), backend);
        let paste = json!({"app":"x","text":"hi","idle_wait_ms":0,"no_screenshot":true});
        assert_eq!(body(&call(&mut s, 1, "paste_text", paste.clone()))["error"]["code"], "relay_unavailable");
        assert!(!clock.exists(), "a request never written made no input of the agent's");
        // While the relay was starting, the person typed half a second ago: the next paste must wait for them.
        idle.set(0.5);
        assert_eq!(body(&call(&mut s, 2, "paste_text", paste))["error"]["code"], "user_active");
        assert!(log.borrow().iter().all(|r| r["method"] != "pasteText"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_doctor_queued_behind_a_disconnect_does_not_start_the_probe() {
        let probes = Rc::new(std::cell::Cell::new(0));
        let counted = probes.clone();
        let shared: Arc<Mutex<Shared>> = Arc::default();
        let seen = shared.clone();
        let mut s = Server::new("mcp-test".into(), Backend {
            call: Box::new(|_, _| Ok(json!({"id":1,"ok":true,"result":{}}))),
            // The first call waits until the client has gone.
            gate: Box::new(move || {
                let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
                while !lock(&seen).closed && std::time::Instant::now() < until { std::thread::sleep(std::time::Duration::from_millis(5)); }
                Ok(foreground::test_gate(Mode::WhenIdle, vec![f64::MAX]))
            }),
            persist: Box::new(|_| true),
            acknowledge: Box::new(|_| {}),
            dispatch: plain_dispatch(),
            doctor: Box::new(move || { counted.set(counted.get() + 1); Ok(json!({"ok":true})) }),
        });
        s.shared = shared;
        let input = [
            json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"list_apps","arguments":{}}}),
            json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"doctor","arguments":{}}}),
        ].iter().map(|m| format!("{m}\n")).collect::<String>();
        s.serve(std::io::Cursor::new(input.into_bytes()), Sink::default()).unwrap();
        assert_eq!(probes.get(), 0);
    }

    #[test]
    fn bad_lines_are_answered_by_the_reader_and_never_queued() {
        let shared: Arc<Mutex<Shared>> = Arc::default();
        let input = format!("{}\n{{bad\n{}\n", "x".repeat(MAX_LINE + 5), "garbage");
        let (replies, queued) = read_alone(input, &shared);
        assert_eq!(queued, 0);
        assert_eq!(replies.len(), 3);
        assert!(replies.iter().all(|r| r["error"]["code"] == -32700));
        assert_eq!(lock(&shared).queued, 0);
    }

    #[test]
    fn a_read_cancelled_after_dispatch_leaves_no_baseline_for_the_action_queued_behind_it() {
        let helper: Rc<RefCell<SessionHelper>> = Rc::default();
        let shared: Arc<Mutex<Shared>> = Arc::default();
        let dispatched = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (model, seen, reading) = (helper.clone(), shared.clone(), dispatched.clone());
        let backend = Backend {
            call: Box::new(move |r, _| {
                if r["method"] == "getAppState" {
                    // The helper is reading when the cancellation comes in; it finishes the read anyway.
                    reading.store(true, std::sync::atomic::Ordering::SeqCst);
                    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
                    while lock(&seen).cancelled.is_empty() && std::time::Instant::now() < until { std::thread::sleep(std::time::Duration::from_millis(5)); }
                }
                Ok(model.borrow_mut().answer(&r))
            }),
            gate: Box::new(|| Ok(foreground::test_gate(Mode::WhenIdle, vec![f64::MAX]))),
            persist: Box::new(|_| true),
            acknowledge: Box::new(|_| {}),
            dispatch: plain_dispatch(),
            doctor: Box::new(|| Ok(json!({}))),
        };
        let mut s = Server::new("mcp-test".into(), backend);
        s.shared = shared;
        let read = json!({"jsonrpc":"2.0","id":"read","method":"tools/call","params":{"name":"get_window_state","arguments":{"app":"x","window_id":7,"no_screenshot":true}}});
        let rest = [
            json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":"read"}}),
            json!({"jsonrpc":"2.0","id":"act","method":"tools/call","params":{"name":"click","arguments":{"app":"x","window_id":7,"element_index":3,"snapshot_id":"snap-1","no_screenshot":true}}}),
        ];
        let out = Sink::default();
        // The client sends the cancellation and the next action only once the read has reached the helper.
        let first = std::io::Cursor::new(format!("{read}\n").into_bytes());
        let second = std::io::Cursor::new(rest.iter().map(|m| format!("{m}\n")).collect::<String>().into_bytes());
        let (written, ready) = (out.clone(), dispatched.clone());
        let input = std::io::BufReader::new(EndsWhen {
            data: std::io::Read::chain(first, Staged { inner: second, ready }),
            done: move || !written.replies().is_empty(),
        });
        s.serve(input, out.clone()).unwrap();
        let replies = out.replies();
        assert_eq!(replies.len(), 1, "the cancelled read gets no reply: {replies:?}");
        assert_eq!(replies[0]["id"], "act");
        assert_eq!(body(&replies[0]["result"])["error"]["code"], "observe_first");
        assert_eq!(acted(&helper, 7), 1, "the click was refused by the helper, not performed");
        let sent = &helper.borrow().sent;
        assert_ne!(sent[0]["params"]["session"], sent[1]["params"]["session"]);
    }

    #[test]
    fn a_batch_stops_collecting_replies_at_its_output_budget() {
        let helper: Rc<RefCell<SessionHelper>> = Rc::default();
        let mut s = session_server(helper.clone());
        negotiate(&mut s, "2025-03-26");
        let read = |id: u64| json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":"get_window_state","arguments":{"app":"x","window_id":9,"no_screenshot":true}}});
        let one = s.handle(read(0).to_string().as_bytes()).unwrap().to_string().len();
        // Room for one reply and a half.
        s.batch_budget = one + one / 2;
        let before = s.session.clone();
        let replies = s.handle(json!([read(1), read(2), read(3)]).to_string().as_bytes()).unwrap();
        let replies = replies.as_array().unwrap();
        assert_eq!(replies.len(), 3);
        assert!(replies[0]["result"].is_object());
        assert_eq!(replies[1]["error"]["code"], -32000);
        assert_eq!(replies[2]["error"]["code"], -32000);
        assert_eq!(helper.borrow().sent.len(), 3, "the third read was never run");
        assert_ne!(s.session, before, "the dropped reply's observation is no baseline");
        assert!(lock(&s.shared).pending.is_empty());
    }

    /// The screen locks once the click has gone: there is no read-back to withhold, so the reply keeps saying why.
    #[test]
    fn a_click_that_could_not_be_observed_says_why() {
        let locked = Rc::new(std::cell::Cell::new(false));
        let (locks, probe) = (locked.clone(), locked);
        let mut s = Server::new("mcp-test".into(), Backend {
            call: Box::new(move |r, gate| {
                if let Some(refusal) = gate.refusal(&r) { return Ok(refusal); }
                if let Some(current) = supports_everything(&r) { return Ok(current); }
                assert_eq!(r["method"], "click");
                locks.set(true);
                Ok(json!({"id":1,"ok":true,"result":{"action":{"targetWindowId":42},"snapshot":{"id":"s","window":{"id":42},"treeText":"1 button Busy"}}}))
            }),
            gate: Box::new(move || { let probe = probe.clone(); Ok(Gate { screen_locked: Box::new(move || Some(probe.get())), ..foreground::test_gate(Mode::WhenIdle, vec![f64::MAX]) }) }),
            persist: Box::new(|_| true),
            acknowledge: Box::new(|_| {}),
            dispatch: plain_dispatch(),
            doctor: Box::new(|| Ok(json!({}))),
        });
        let before = s.session.clone();
        let response = body(&call(&mut s, 1, "click", json!({"app":"x","window_id":42,"element_index":3,"snapshot_id":"s","wait_for":"Done","timeout_ms":50,"no_screenshot":true})));
        assert_eq!((&response["error"]["code"], &response["error"]["reason"], &response["result"]["action"]["targetWindowId"]), (&json!("observation_failed"), &json!("screen_locked"), &json!(42)), "{response}");
        assert!(response["error"]["message"].as_str().unwrap().contains("动作已经发出") && response["result"]["withheld"].is_null(), "{response}");
        assert_ne!(s.session, before, "the click's own snapshot was not shown");
    }

    #[test]
    fn a_withheld_reply_carries_nothing_but_the_allowlist() {
        const PRIVATE: &str = "Divorce-Settlement-Final.docx";
        let log: Rc<RefCell<Vec<Value>>> = Rc::default();
        // The caller waits for a short title fragment; the inventory knows the full, private title.
        let mut s = two_windows(log, PRIVATE);
        let reply = call(&mut s, 50, "click", json!({"app":"x","window_id":42,"element_index":3,"snapshot_id":"s","wait_for_window":"Divorce","timeout_ms":100,"no_screenshot":true}));
        let text = reply.to_string();
        assert!(!text.contains(PRIVATE) && !text.contains("Payroll") && !text.contains("Delete all"), "{text}");
        let response = body(&reply);
        let result = response["result"].as_object().unwrap();
        for key in result.keys() { assert!(["action", "withheld", "snapshot", "postcondition", "recovery"].contains(&key.as_str()), "{key}"); }
        assert_eq!(response["result"]["withheld"]["targetWindowId"], 42);
        assert_eq!(response["result"]["withheld"]["observedWindowId"], 7);
        assert_eq!(response["result"]["action"]["verification"]["state"], "verified");
        assert!(response["result"]["postcondition"]["state"].is_string());
        assert!(response["result"]["postcondition"]["checks"].is_null());
    }

    #[test]
    fn a_full_queue_does_not_swallow_the_cancellation_of_a_waiting_paste() {
        let log: Rc<RefCell<Vec<Value>>> = Rc::default();
        let shared: Arc<Mutex<Shared>> = Arc::default();
        let seen = shared.clone();
        // The paste waits (as for the person to be idle) until its cancellation is marked, or 10 seconds.
        let mut s = Server::new("mcp-test".into(), waiting_backend(log.clone(), move || !lock(&seen).cancelled.is_empty()));
        s.shared = shared;
        let mut input = vec![json!({"jsonrpc":"2.0","id":"paste","method":"tools/call","params":{"name":"paste_text","arguments":{"app":"x","text":"secret","no_screenshot":true}}})];
        input.extend((0..MAX_QUEUED + 2).map(|i| json!({"jsonrpc":"2.0","id":i,"method":"tools/list"})));
        input.push(json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":"paste"}}));
        let out = Sink::default();
        // The client stays connected, so only the cancellation can stop the paste.
        s.serve(open_until(&input, &out, MAX_QUEUED + 2), out.clone()).unwrap();
        assert!(log.borrow().iter().all(|r| r["method"] != "pasteText"), "the relay got the paste: {:?}", log.borrow());
        assert!(out.replies().iter().any(|r| r["error"]["code"] == -32000), "the queue was full");
        assert!(out.replies().iter().all(|r| r["id"] != "paste"));
    }

    #[test]
    fn a_request_abandoned_before_the_write_leaves_the_foreground_record_alone() {
        let dir = temp("clock");
        std::fs::create_dir_all(&dir).unwrap();
        let clock = dir.join("foreground-input.json");
        let shared: Arc<Mutex<Shared>> = Arc::default();
        let arriving = shared.clone();
        let gate_clock = clock.clone();
        let backend = Backend {
            // runtime::call: the cancellation arrives while the relay starts, so the paste is never written.
            call: Box::new(move |r, gate| {
                lock(&arriving).cancelled.insert("1".into());
                gate.refusal(&r).ok_or("not stopped".to_string())
            }),
            gate: Box::new(move || {
                // A finite idle time, so an admitted request carries one that could be remembered.
                let mut gate = foreground::test_gate(Mode::WhenIdle, vec![100.0]);
                gate.clock = Some(gate_clock.clone());
                Ok(gate)
            }),
            persist: Box::new(|_| true),
            acknowledge: Box::new(|_| {}),
            dispatch: plain_dispatch(),
            doctor: Box::new(|| Ok(json!({}))),
        };
        let mut s = Server::new("mcp-test".into(), backend);
        s.shared = shared;
        s.current = Some("1".into());
        let response = s.run(&["paste-text".into(), "--app".into(), "x".into(), "--text".into(), "hi".into()], false).unwrap();
        assert_eq!(response["error"]["code"], super::super::observation::NOT_SENT);
        assert!(!clock.exists(), "the person's next input would count as the agent's");
        // A request that was sent is remembered as before.
        let mut sent = Server::new("mcp-test".into(), Backend {
            call: Box::new(|_, _| Ok(json!({"id":1,"ok":true,"result":{}}))),
            gate: Box::new({ let clock = clock.clone(); move || { let mut g = foreground::test_gate(Mode::WhenIdle, vec![100.0]); g.clock = Some(clock.clone()); Ok(g) } }),
            persist: Box::new(|_| true),
            acknowledge: Box::new(|_| {}),
            dispatch: plain_dispatch(),
            doctor: Box::new(|| Ok(json!({}))),
        });
        sent.run(&["paste-text".into(), "--app".into(), "x".into(), "--text".into(), "hi".into()], false).unwrap();
        assert!(clock.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_ping_is_answered_while_a_call_waits() {
        let out = Sink::default();
        let watched = out.clone();
        let answered = Rc::new(std::cell::Cell::new(false));
        let flag = answered.clone();
        let backend = waiting_backend(Rc::default(), move || {
            let seen = watched.replies().iter().any(|r| r["id"] == "live");
            if seen { flag.set(true); }
            seen
        });
        let mut s = Server::new("mcp-test".into(), backend);
        let input = [
            json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"list_windows","arguments":{"app":"x"}}}),
            json!({"jsonrpc":"2.0","id":"live","method":"ping"}),
        ];
        s.serve(open_until(&input, &out, 2), out.clone()).unwrap();
        assert!(answered.get(), "the ping waited behind the call");
        let replies = out.replies();
        assert_eq!(replies[0], json!({"jsonrpc":"2.0","id":"live","result":{}}));
        assert_eq!(replies[1]["id"], 1);
    }

    #[test]
    fn initialize_negotiates_the_protocol_version() {
        let mut s = server(Rc::default(), |_| json!({}), temp("init"));
        let ask = |s: &mut Server, version: &str| {
            let line = json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":version,"capabilities":{},"clientInfo":{"name":"t","version":"0"}}}).to_string();
            s.handle(line.as_bytes()).unwrap()["result"].clone()
        };
        assert_eq!(ask(&mut s, "2025-06-18")["protocolVersion"], "2025-06-18");
        assert_eq!(ask(&mut s, "2024-11-05")["protocolVersion"], "2024-11-05");
        let unknown = ask(&mut s, "1999-01-01");
        assert_eq!(unknown["protocolVersion"], PROTOCOL_VERSIONS[0]);
        assert_eq!(unknown["capabilities"]["tools"]["listChanged"], false);
        assert_eq!(unknown["serverInfo"]["name"], "shifu-computer");
        // The initialized notification and other notifications get no reply; ping gets an empty result.
        assert!(s.handle(br#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#).is_none());
        assert!(s.handle(br#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":3}}"#).is_none());
        assert_eq!(s.handle(br#"{"jsonrpc":"2.0","id":"p","method":"ping"}"#).unwrap(), json!({"jsonrpc":"2.0","id":"p","result":{}}));
    }

    #[test]
    fn tools_list_has_the_tools_and_sane_schemas() {
        let mut s = server(Rc::default(), |_| json!({}), temp("list"));
        let reply = s.handle(br#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#).unwrap();
        let tools = reply["result"]["tools"].as_array().unwrap();
        let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
        for expected in ["guide", "capabilities", "list_apps", "list_windows", "get_window_state", "click", "set_value",
            "type_text", "paste_text", "press_key", "hotkey", "scroll", "drag", "perform_secondary_action"] {
            assert!(names.contains(&expected), "{expected} missing from {names:?}");
        }
        for side_effect in ["install", "permissions", "stop"] { assert!(!names.contains(&side_effect)); }
        for tool in tools {
            assert!(!tool["description"].as_str().unwrap().is_empty());
            let schema = &tool["inputSchema"];
            assert_eq!(schema["type"], "object");
            let properties = schema["properties"].as_object().unwrap();
            for required in schema["required"].as_array().unwrap() {
                assert!(properties.contains_key(required.as_str().unwrap()), "{}: {required}", tool["name"]);
            }
            for (name, property) in properties {
                assert!(property["description"].as_str().is_some_and(|d| !d.is_empty()), "{}.{name}", tool["name"]);
                assert!(matches!(property["type"].as_str(), Some("string" | "integer" | "number" | "boolean")));
                // No session argument: each connection keeps to its own.
                assert_ne!(name, "session");
            }
        }
        let hint = |name: &str| tools.iter().find(|t| t["name"] == name).unwrap()["annotations"]["readOnlyHint"].clone();
        for read_only in ["guide", "doctor", "capabilities", "list_apps", "list_windows"] { assert_eq!(hint(read_only), true, "{read_only}"); }
        // restore_window can bring a window to the front, so reading a window is not advertised as read-only.
        assert_eq!(hint("get_window_state"), false);
        let read = tools.iter().find(|t| t["name"] == "get_window_state").unwrap();
        assert!(read["inputSchema"]["properties"]["wait_for"].is_object());
        assert!(read["inputSchema"]["properties"]["full_tree"].is_null());
        let click = tools.iter().find(|t| t["name"] == "click").unwrap();
        assert_eq!(click["annotations"]["readOnlyHint"], false);
        assert!(click["inputSchema"]["properties"]["full_tree"].is_object());
    }

    #[test]
    fn a_tool_call_goes_through_the_cli_request_with_this_connections_session() {
        let log: Rc<RefCell<Vec<Value>>> = Rc::default();
        let mut s = server(log.clone(), |r| supports_everything(r).unwrap_or_else(|| json!({"id":1,"ok":true,"result":{"action":{"verification":{"state":"verified"}}}})), temp("click"));
        let result = call(&mut s, 3, "click", json!({"app":"com.apple.TextEdit","window_id":42,"element_index":7,"snapshot_id":"s","full_tree":true,"background_only":false}));
        assert_eq!(result["isError"], false, "{result}");
        assert_eq!(body(&result)["result"]["action"]["verification"]["state"], "verified");
        let sent = log.borrow();
        let click = sent.iter().find(|r| r["method"] == "click").unwrap();
        assert_eq!(click["params"]["session"], "mcp-test");
        assert_eq!(click["params"]["windowId"], 42);
        assert_eq!(click["params"]["elementIndex"], 7);
        assert_eq!(click["params"]["fullTree"], true);
        assert_eq!(click["params"]["screenshotMaxEdge"], DEFAULT_MAX_EDGE);
        assert!(click["params"]["backgroundOnly"].is_null());
    }

    #[test]
    fn background_only_is_refused_before_anything_is_sent_as_in_the_cli() {
        let log: Rc<RefCell<Vec<Value>>> = Rc::default();
        let mut s = server(log.clone(), |_| json!({"id":1,"ok":true,"result":{}}), temp("strict"));
        let result = call(&mut s, 4, "click", json!({"app":"x","element_index":1,"snapshot_id":"s","background_only":true}));
        assert_eq!(result["isError"], true);
        assert!(body(&result)["error"]["message"].as_str().unwrap().contains("background-only"));
        assert!(log.borrow().is_empty());
    }

    #[test]
    fn foreground_steps_wait_for_the_person_like_the_cli() {
        let log: Rc<RefCell<Vec<Value>>> = Rc::default();
        let calls = log.clone();
        let backend = Backend {
            call: Box::new(move |r, _| { calls.borrow_mut().push(r.clone()); Ok(supports_everything(&r).unwrap_or(json!({"id":1,"ok":true,"result":{}}))) }),
            gate: Box::new(|| Ok(foreground::test_gate(Mode::WhenIdle, vec![0.0]))),
            persist: Box::new(|_| true),
            acknowledge: Box::new(|_| {}),
            dispatch: plain_dispatch(),
            doctor: Box::new(|| Ok(json!({}))),
        };
        let mut s = Server::new("mcp-test".into(), backend);
        let result = call(&mut s, 5, "paste_text", json!({"app":"x","text":"hi","idle_wait_ms":0,"no_screenshot":true}));
        assert_eq!(result["isError"], true);
        assert_eq!(body(&result)["error"]["code"], "user_active");
        assert!(log.borrow().iter().all(|r| r["method"] != "pasteText"));
    }

    #[test]
    fn a_screenshot_comes_back_as_an_image_and_its_path() {
        let png = vec![0x89u8, b'P', b'N', b'G', 1, 2, 3];
        let encoded = encode_base64(&png);
        let mut s = server(Rc::default(), move |r| supports_everything(r).unwrap_or_else(||
            json!({"id":1,"ok":true,"result":{"snapshot":{"treeText":"1 button Save"},"screenshot":{"format":"png","data":encoded,"width":3,"height":2}}})), temp("shot"));
        let result = call(&mut s, 6, "get_window_state", json!({"app":"x"}));
        assert_eq!(result["isError"], false);
        let image = &result["content"][1];
        assert_eq!(image["type"], "image");
        assert_eq!(image["mimeType"], "image/png");
        let shot = &body(&result)["result"]["screenshot"];
        assert!(shot["data"].is_null());
        assert_eq!(shot["inline"]["state"], "attached");
        let saved = std::fs::read(shot["path"].as_str().unwrap()).unwrap();
        assert_eq!(image["data"], encode_base64(&saved));
    }

    #[test]
    fn a_screenshot_over_the_cap_is_not_inlined() {
        let dir = temp("big");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("big.jpg");
        std::fs::write(&path, vec![0u8; MAX_INLINE_IMAGE as usize + 1]).unwrap();
        let mut response = json!({"ok":true,"result":{"screenshot":{"format":"jpeg","path":path}}});
        assert!(inline_screenshot(&mut response).is_none());
        assert_eq!(response["result"]["screenshot"]["inline"]["reason"], "too_large");
        std::fs::write(&path, b"jpeg bytes").unwrap();
        let image = inline_screenshot(&mut response).unwrap();
        assert_eq!(image["mimeType"], "image/jpeg");
        assert_eq!(image["data"], encode_base64(b"jpeg bytes"));
        let mut gone = json!({"ok":true,"result":{"screenshot":{"format":"png","path":dir.join("missing.png")}}});
        assert!(inline_screenshot(&mut gone).is_none());
        assert_eq!(gone["result"]["screenshot"]["inline"]["reason"], "unreadable");
        // A response without a screenshot is left exactly as it was.
        for untouched in [json!({"ok":false,"error":{"code":"x"}}), json!({"ok":true,"result":{"apps":[]}}), json!({"ok":true,"result":{"screenshot":null}})] {
            let mut response = untouched.clone();
            assert!(inline_screenshot(&mut response).is_none());
            assert_eq!(response, untouched);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_default_screenshot_size_yields_to_the_callers_and_to_an_old_helper() {
        let log: Rc<RefCell<Vec<Value>>> = Rc::default();
        let mut s = server(log.clone(), |r| supports_everything(r).unwrap_or(json!({"id":1,"ok":true,"result":{}})), temp("edge"));
        call(&mut s, 7, "get_window_state", json!({"app":"x","no_screenshot":true}));
        call(&mut s, 8, "get_window_state", json!({"app":"x","screenshot_max_edge":800}));
        call(&mut s, 9, "list_windows", json!({"app":"x"}));
        // Typing the words "--no-screenshot" is text, not the option: the default size still applies.
        call(&mut s, 70, "type_text", json!({"app":"x","text":"--no-screenshot"}));
        call(&mut s, 71, "get_window_state", json!({"app":"x","no_screenshot":false}));
        call(&mut s, 72, "get_window_state", json!({"app":"x","screenshot_scale":1}));
        let sent = log.borrow().clone();
        let reads: Vec<&Value> = sent.iter().filter(|r| r["method"] != "handshake").collect();
        assert!(reads[0]["params"]["screenshotMaxEdge"].is_null());
        assert_eq!(reads[1]["params"]["screenshotMaxEdge"], 800);
        assert!(reads[2]["params"]["screenshotMaxEdge"].is_null());
        assert_eq!(reads[3]["params"]["text"], "--no-screenshot");
        assert_eq!(reads[3]["params"]["screenshotMaxEdge"], DEFAULT_MAX_EDGE);
        assert_eq!(reads[4]["params"]["screenshotMaxEdge"], DEFAULT_MAX_EDGE);
        // A scale is the caller's choice of size: no default cap on top of it.
        assert_eq!(reads[5]["params"]["screenshotScale"], 1.0);
        assert!(reads[5]["params"]["screenshotMaxEdge"].is_null());
        // A helper without screenshot options: the request goes again without the default, never twice to the window.
        let old: Rc<RefCell<Vec<Value>>> = Rc::default();
        let mut s = server(old.clone(), |r| if r["method"] == "handshake" { json!({"id":1,"ok":true,"result":{"supports":{}}}) } else { json!({"id":1,"ok":true,"result":{}}) }, temp("old"));
        let result = call(&mut s, 10, "get_window_state", json!({"app":"x"}));
        assert_eq!(result["isError"], false, "{result}");
        let reads: Vec<Value> = old.borrow().iter().filter(|r| r["method"] == "getAppState").cloned().collect();
        assert_eq!(reads.len(), 1);
        assert!(reads[0]["params"]["screenshotMaxEdge"].is_null());
    }

    #[test]
    fn errors_are_tool_results_not_protocol_failures() {
        let mut s = server(Rc::default(), |_| json!({"id":1,"ok":false,"error":{"code":"permission_denied","message":"no"}}), temp("errors"));
        for (arguments, expected) in [
            (json!({"element_index":1}), "needs app"),
            (json!({"app":"x","element_index":-1}), "non-negative integer"),
            (json!({"app":"x","element_index":"1"}), "non-negative integer"),
            (json!({"app":"x","session":"default"}), "unknown argument session"),
            (json!("x"), "must be an object"),
        ] {
            let result = call(&mut s, 11, "click", arguments.clone());
            assert_eq!(result["isError"], true, "{arguments}");
            assert!(body(&result)["error"]["message"].as_str().unwrap().contains(expected), "{arguments}: {result}");
        }
        // The helper's own failure comes back whole, marked as an error.
        let result = call(&mut s, 12, "list_apps", json!({}));
        assert_eq!(result["isError"], true);
        assert_eq!(body(&result)["error"]["code"], "permission_denied");
        // A relay that cannot be reached is a tool error too.
        let backend = Backend {
            call: Box::new(|_, _| Err("helper disconnected".into())),
            gate: Box::new(|| Ok(foreground::test_gate(Mode::WhenIdle, vec![f64::MAX]))),
            persist: Box::new(|_| true),
            acknowledge: Box::new(|_| {}),
            dispatch: plain_dispatch(),
            doctor: Box::new(|| Err("no helper".into())),
        };
        let mut s = Server::new("mcp-test".into(), backend);
        let result = call(&mut s, 13, "list_apps", json!({}));
        assert_eq!(result["isError"], true);
        assert!(body(&result)["error"]["message"].as_str().unwrap().contains("disconnected"));
        assert_eq!(call(&mut s, 14, "doctor", json!({}))["isError"], true);
        // Tools without parameters take nothing, {} or null, and nothing else.
        let mut s = server(Rc::default(), |_| json!({}), temp("noargs"));
        for name in ["guide", "doctor"] {
            assert_eq!(call(&mut s, 15, name, json!({}))["isError"], false);
            assert_eq!(call(&mut s, 16, name, Value::Null)["isError"], false);
            for bad in [json!("bad"), json!([1]), json!({"x":1}), json!(3)] {
                assert_eq!(call(&mut s, 17, name, bad.clone())["isError"], true, "{name} {bad}");
            }
        }
    }

    #[test]
    fn malformed_messages_get_json_rpc_errors_and_the_server_keeps_going() {
        let mut s = server(Rc::default(), |_| json!({}), temp("malformed"));
        let code = |s: &mut Server, line: &[u8]| s.handle(line).unwrap()["error"]["code"].as_i64().unwrap();
        assert_eq!(code(&mut s, b"{not json"), -32700);
        assert_eq!(code(&mut s, b"[]"), -32600);
        assert_eq!(s.handle(b"[1,2]").unwrap()["error"]["code"], -32600);
        assert_eq!(code(&mut s, br#"{"jsonrpc":"2.0","id":1}"#), -32600);
        assert_eq!(s.handle(b"{}").unwrap(), json!({"jsonrpc":"2.0","id":null,"error":{"code":-32600,"message":"missing method"}}));
        negotiate(&mut s, "2025-03-26");
        assert_eq!(s.handle(b"[1,2]").unwrap()[1]["error"]["code"], -32600);
        assert_eq!(s.handle(br#"[{"jsonrpc":"2.0","id":1,"method":"ping"},{}]"#).unwrap()[1]["error"]["code"], -32600);
        assert_eq!(code(&mut s, br#"{"jsonrpc":"1.0","id":1,"method":"ping"}"#), -32600);
        assert_eq!(code(&mut s, br#"{"jsonrpc":"2.0","id":{},"method":"ping"}"#), -32600);
        assert_eq!(code(&mut s, br#"{"jsonrpc":"2.0","id":1,"method":"resources/list"}"#), -32601);
        assert_eq!(code(&mut s, br#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"stop"}}"#), -32602);
        assert_eq!(code(&mut s, br#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{}}"#), -32602);
        assert!(s.handle(b"  \r\n").is_none());
        assert!(s.handle(br#"{"jsonrpc":"2.0","id":9,"result":{}}"#).is_none());

        let oversized = format!("{}\n", "x".repeat(MAX_LINE + 10));
        let input = format!("{oversized}{}\n\n{}\n", r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#, "\u{0}garbage");
        let out = Sink::default();
        s.serve(std::io::Cursor::new(input.into_bytes()), out.clone()).unwrap();
        // The reader answers the ping itself, so it may come before the errors.
        let replies = out.replies();
        assert_eq!(replies.len(), 3);
        assert_eq!(replies.iter().filter(|r| r["error"]["code"] == -32700).count(), 2);
        assert!(replies.contains(&json!({"jsonrpc":"2.0","id":1,"result":{}})));
    }

    #[test]
    fn serve_round_trips_a_whole_session_over_lines() {
        let mut s = server(Rc::default(), |r| supports_everything(r).unwrap_or(json!({"id":1,"ok":true,"result":{"apps":[]}})), temp("session"));
        let input = [
            json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"t","version":"0"}}}),
            json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
            json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
            json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"list_apps","arguments":{}}}),
            json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"guide"}}),
        ];
        let out = Sink::default();
        // The client stays connected until it has its four replies.
        s.serve(open_until(&input, &out, 4), out.clone()).unwrap();
        let replies = out.replies();
        assert_eq!(replies.iter().map(|r| r["id"].clone()).collect::<Vec<_>>(), vec![json!(1), json!(2), json!(3), json!(4)]);
        assert_eq!(replies[2]["result"]["isError"], false);
        let guide = replies[3]["result"]["content"][0]["text"].as_str().unwrap();
        assert!(guide.contains("mcp-test") && guide.contains("get_window_state"));
    }

    #[test]
    fn the_mcp_guide_does_not_send_callers_to_open_a_file_they_already_have() {
        for english in [false, true] {
            let guide = mcp_guide(english);
            for (cli, mcp) in GUIDE_FOR_MCP {
                let source = if english { super::super::guide::GUIDE_EN } else { super::super::guide::GUIDE };
                // Each rewritten line is still in the CLI guide in that language (or in the other one).
                if source.contains(cli) { assert!(guide.contains(mcp) && !guide.contains(cli), "{cli}"); }
            }
            assert!(!guide.contains("必须用自己的图片读取工具") && !guide.contains("must open that path"));
            assert!(!guide.contains("grant_wait_timeout"), "request_access has no --wait");
        }
        for (cli, _) in GUIDE_FOR_MCP {
            assert!(super::super::guide::GUIDE.contains(cli) || super::super::guide::GUIDE_EN.contains(cli), "guide changed: {cli}");
        }
    }

    fn negotiate(s: &mut Server, version: &str) {
        let line = json!({"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":version,"capabilities":{},"clientInfo":{"name":"t","version":"0"}}}).to_string();
        assert_eq!(s.handle(line.as_bytes()).unwrap()["result"]["protocolVersion"], version);
    }

    #[test]
    fn batches_only_under_the_version_that_has_them() {
        let log: Rc<RefCell<Vec<Value>>> = Rc::default();
        let mut s = server(log.clone(), |_| json!({"id":1,"ok":true,"result":{}}), temp("batch-version"));
        let batch = br#"[{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"list_apps","arguments":{}}}]"#;
        assert_eq!(s.handle(batch).unwrap()["error"]["code"], -32600);
        negotiate(&mut s, "2025-11-25");
        assert_eq!(s.handle(batch).unwrap()["error"]["code"], -32600);
        assert!(log.borrow().is_empty());
        assert!(lock(&s.shared).pending.is_empty());
        negotiate(&mut s, "2025-03-26");
        assert_eq!(s.handle(batch).unwrap()[0]["id"], 1);
        assert_eq!(log.borrow().len(), 1);
    }

    /// Runs the reader alone over `input`: what it queued, and the replies it made itself.
    fn read_alone(input: String, shared: &Arc<Mutex<Shared>>) -> (Vec<Value>, usize) {
        let (sender, receiver) = std::sync::mpsc::channel();
        let (replies, written) = Outbox::new(shared.clone(), MAX_PENDING_OUTPUT);
        read_messages(std::io::Cursor::new(input.into_bytes()), sender, shared.clone(), replies, Arc::new(|| Value::Null)).unwrap();
        (written.try_iter().map(|(t, _)| serde_json::from_str(&t).unwrap()).collect(), receiver.try_iter().count())
    }

    #[test]
    fn a_client_that_stops_reading_is_disconnected_not_buffered_without_bound() {
        let shared: Arc<Mutex<Shared>> = Arc::default();
        // Nothing drains this outbox: a client that never reads. It holds about three pings' worth.
        let (replies, written) = Outbox::new(shared.clone(), 100);
        let pings: String = (0..50).map(|i| format!("{}\n", json!({"jsonrpc":"2.0","id":i,"method":"ping"}))).collect();
        let (sender, _receiver) = std::sync::mpsc::channel();
        // The reader goes through all of it without blocking, and the connection is closed.
        read_messages(std::io::Cursor::new(pings.into_bytes()), sender, shared.clone(), replies.clone(), Arc::new(|| Value::Null)).unwrap();
        assert!(lock(&shared).closed);
        let held: Vec<String> = written.try_iter().map(|(t, _)| t).collect();
        assert!(!held.is_empty() && held.iter().map(String::len).sum::<usize>() <= 100, "{held:?}");
        assert_eq!(replies.pending.load(std::sync::atomic::Ordering::SeqCst), held.iter().map(String::len).sum::<usize>());
    }

    #[test]
    fn a_pipelining_client_is_refused_past_the_queue_limit_not_buffered() {
        let shared: Arc<Mutex<Shared>> = Arc::default();
        lock(&shared).queued = MAX_QUEUED;
        let input = format!("{}\n{}\n", json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}), json!({"jsonrpc":"2.0","id":2,"method":"ping"}));
        let (replies, queued) = read_alone(input, &shared);
        assert_eq!(queued, 0, "nothing was queued");
        assert_eq!(replies[0]["error"]["code"], -32000);
        // Pings are still answered.
        assert_eq!(replies[1], json!({"jsonrpc":"2.0","id":2,"result":{}}));
        assert!(lock(&shared).closed);
        // Under a protocol without batches, an array at a full queue is refused whole and cancels nothing.
        lock(&shared).pending.insert("\"paste\"".into());
        let batch = json!([{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":"paste"}},{"jsonrpc":"2.0","id":"a","method":"tools/list"}]);
        let (replies, _) = read_alone(format!("{batch}\n"), &shared);
        assert_eq!(replies, vec![json!({"jsonrpc":"2.0","id":null,"error":{"code":-32600,"message":"batches are not part of the negotiated protocol version"}})]);
        assert!(lock(&shared).cancelled.is_empty());
        // With batches negotiated, a batch refused at a full queue gets one busy error per request, not silence.
        lock(&shared).batches = true;
        let batch = json!([{"jsonrpc":"2.0","id":"a","method":"tools/list"},{"jsonrpc":"2.0","method":"notifications/initialized"},{"jsonrpc":"2.0","id":"b","method":"tools/list"}]);
        let (replies, _) = read_alone(format!("{batch}\n"), &shared);
        let refused = replies[0].as_array().unwrap();
        assert_eq!(refused.iter().map(|r| r["id"].clone()).collect::<Vec<_>>(), vec![json!("a"), json!("b")]);
        assert!(refused.iter().all(|r| r["error"]["code"] == -32000));
    }

    /// Output that does not take anything (a client not reading) until `released` is set, or 5 seconds pass.
    struct Blocked { released: Arc<std::sync::atomic::AtomicBool>, inner: Sink }

    impl Write for Blocked {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while !self.released.load(std::sync::atomic::Ordering::SeqCst) && std::time::Instant::now() < until {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            self.inner.write(bytes)
        }
        fn flush(&mut self) -> std::io::Result<()> { Ok(()) }
    }

    /// Input that ends once `done` says so (or after 10 seconds), as a client that stays connected until then.
    struct EndsWhen<R: std::io::Read, F: Fn() -> bool> { data: R, done: F }

    /// Input that holds back until `ready` is set (at most 10 seconds).
    struct Staged { inner: std::io::Cursor<Vec<u8>>, ready: Arc<std::sync::atomic::AtomicBool> }

    impl std::io::Read for Staged {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while !self.ready.load(std::sync::atomic::Ordering::SeqCst) && std::time::Instant::now() < until {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            self.inner.read(buf)
        }
    }

    impl<R: std::io::Read, F: Fn() -> bool> std::io::Read for EndsWhen<R, F> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let n = self.data.read(buf)?;
            let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while n == 0 && !(self.done)() && std::time::Instant::now() < until { std::thread::sleep(std::time::Duration::from_millis(5)); }
            Ok(n)
        }
    }

    #[test]
    fn a_client_that_does_not_read_its_output_can_still_cancel_a_waiting_paste() {
        let log: Rc<RefCell<Vec<Value>>> = Rc::default();
        let calls = log.clone();
        let shared: Arc<Mutex<Shared>> = Arc::default();
        let released = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (seen, release) = (shared.clone(), released.clone());
        let backend = Backend {
            call: Box::new(move |r, _| { calls.borrow_mut().push(r); Ok(json!({"id":1,"ok":true,"result":{}})) }),
            // The person is away after 2 seconds; until then the paste waits, unless it is cancelled first.
            gate: Box::new(move || {
                let until = std::time::Instant::now() + std::time::Duration::from_secs(2);
                while lock(&seen).cancelled.is_empty() && std::time::Instant::now() < until { std::thread::sleep(std::time::Duration::from_millis(5)); }
                release.store(true, std::sync::atomic::Ordering::SeqCst);
                Ok(foreground::test_gate(Mode::WhenIdle, vec![f64::MAX]))
            }),
            persist: Box::new(|_| true),
            acknowledge: Box::new(|_| {}),
            dispatch: plain_dispatch(),
            doctor: Box::new(|| Ok(json!({}))),
        };
        let mut s = Server::new("mcp-test".into(), backend);
        s.shared = shared.clone();
        let input = [
            json!({"jsonrpc":"2.0","id":"paste","method":"tools/call","params":{"name":"paste_text","arguments":{"app":"x","text":"secret","no_screenshot":true}}}),
            // Its reply cannot be written while the output is blocked.
            json!({"jsonrpc":"2.0","id":"p","method":"ping"}),
            json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":"paste"}}),
        ].iter().map(|m| format!("{m}\n")).collect::<String>();
        let handled = shared.clone();
        let input = std::io::BufReader::new(EndsWhen { data: std::io::Cursor::new(input.into_bytes()), done: move || lock(&handled).pending.is_empty() });
        let out = Sink::default();
        s.serve(input, Blocked { released, inner: out.clone() }).unwrap();
        assert!(log.borrow().iter().all(|r| r["method"] != "pasteText"), "the relay got the paste: {:?}", log.borrow());
        assert_eq!(out.replies(), vec![json!({"jsonrpc":"2.0","id":"p","result":{}})]);
    }

    #[test]
    fn a_batch_gets_one_array_of_replies_in_order() {
        let mut s = server(Rc::default(), |_| json!({}), temp("batch"));
        negotiate(&mut s, "2025-03-26");
        let replies = s.handle(br#"[{"jsonrpc":"2.0","id":1,"method":"ping"},{"jsonrpc":"2.0","method":"notifications/initialized"},{"jsonrpc":"2.0","id":"b","method":"ping"},{"jsonrpc":"2.0","id":3,"method":"nope"}]"#).unwrap();
        let replies = replies.as_array().unwrap();
        assert_eq!(replies.len(), 3);
        assert_eq!(replies[0], json!({"jsonrpc":"2.0","id":1,"result":{}}));
        assert_eq!(replies[1]["id"], "b");
        assert_eq!(replies[2]["error"]["code"], -32601);
        assert!(s.handle(br#"[{"jsonrpc":"2.0","method":"notifications/initialized"}]"#).is_none());
    }

    #[test]
    fn a_call_cancelled_while_it_waits_sends_nothing_more_and_gets_no_reply() {
        let log: Rc<RefCell<Vec<Value>>> = Rc::default();
        let calls = log.clone();
        let shared: Arc<Mutex<Shared>> = Arc::default();
        let seen = shared.clone();
        let backend = Backend {
            call: Box::new(move |r, _| { calls.borrow_mut().push(r.clone()); Ok(json!({"id":1,"ok":true,"result":{}})) }),
            // Stands in for the wait for the person to be idle: it lasts until the reader has seen the cancellation.
            gate: Box::new(move || {
                let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
                while lock(&seen).cancelled.is_empty() && std::time::Instant::now() < until {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                Ok(foreground::test_gate(Mode::WhenIdle, vec![f64::MAX]))
            }),
            persist: Box::new(|_| true),
            acknowledge: Box::new(|_| {}),
            dispatch: plain_dispatch(),
            doctor: Box::new(|| Ok(json!({}))),
        };
        let mut s = Server::new("mcp-test".into(), backend);
        s.shared = shared.clone();
        let input = [
            json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"paste_text","arguments":{"app":"x","text":"secret","no_screenshot":true}}}),
            json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":1,"reason":"user stopped"}}),
            json!({"jsonrpc":"2.0","id":2,"method":"ping"}),
        ];
        let out = Sink::default();
        s.serve(open_until(&input, &out, 1), out.clone()).unwrap();
        assert_eq!(out.replies(), vec![json!({"jsonrpc":"2.0","id":2,"result":{}})]);
        assert!(log.borrow().is_empty(), "{:?}", log.borrow());
        let state = lock(&shared);
        assert!(state.cancelled.is_empty() && state.pending.is_empty(), "nothing is remembered once handled");
        drop(state);
        // A late cancellation, of a request already answered, is not remembered.
        let mut s = server(Rc::default(), |_| json!({}), temp("late"));
        s.handle(br#"{"jsonrpc":"2.0","id":11,"method":"tools/list"}"#).unwrap();
        assert!(s.handle(br#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":11}}"#).is_none());
        assert!(lock(&s.shared).cancelled.is_empty());
        // A cancellation in the same batch, even with an escaped method name, stops its request too.
        let mut s = server(Rc::default(), |_| json!({}), temp("batch-cancel"));
        negotiate(&mut s, "2025-03-26");
        let batch = br#"[{"jsonrpc":"2.0","id":5,"method":"ping"},{"jsonrpc":"2.0","method":"notifications\/cancelled","params":{"requestId":5}},{"jsonrpc":"2.0","id":6,"method":"ping"}]"#;
        assert_eq!(s.handle(batch).unwrap(), json!([{"jsonrpc":"2.0","id":6,"result":{}}]));
        // A request cancelled before its turn is not run at all.
        let mut s = server(log.clone(), |_| json!({"id":1,"ok":true,"result":{}}), temp("queued"));
        lock(&s.shared).cancelled.insert("7".into());
        assert!(s.handle(br#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"list_apps","arguments":{}}}"#).is_none());
        assert!(log.borrow().is_empty());
    }

    #[test]
    fn a_cancelled_call_stops_waiting_for_the_person() {
        let log: Rc<RefCell<Vec<Value>>> = Rc::default();
        let calls = log.clone();
        let backend = Backend {
            call: Box::new(move |r, _| { calls.borrow_mut().push(r.clone()); Ok(json!({"id":1,"ok":true,"result":{}})) }),
            // The person never pauses: without the cancellation this would wait the whole budget.
            gate: Box::new(|| Ok(foreground::test_gate(Mode::WhenIdle, vec![0.0]))),
            persist: Box::new(|_| true),
            acknowledge: Box::new(|_| {}),
            dispatch: plain_dispatch(),
            doctor: Box::new(|| Ok(json!({}))),
        };
        let mut s = Server::new("mcp-test".into(), backend);
        lock(&s.shared).cancelled.insert("8".into());
        s.current = Some("8".into());
        let started = std::time::Instant::now();
        let response = s.run(&["paste-text".into(), "--app".into(), "x".into(), "--text".into(), "hi".into(), "--idle-wait-ms".into(), "600000".into()], false).unwrap();
        assert_eq!(response["error"]["code"], "cancelled");
        assert!(started.elapsed() < std::time::Duration::from_secs(5));
        assert!(log.borrow().is_empty());
    }

    #[test]
    fn each_connection_gets_its_own_session_even_within_one_conversation() {
        let prefix = format!("conv-42.mcp-{}-", std::process::id());
        let (a, b) = (session_name(Some("conv-42")), session_name(Some("conv-42")));
        assert!(a.starts_with(&prefix) && b.starts_with(&prefix), "{a} {b}");
        assert_ne!(a, b);
        let c = session_name(None);
        let d = session_name(Some("  "));
        assert!(c.starts_with(&format!("mcp-{}-", std::process::id())), "{c}");
        assert_ne!(c, d);
        assert_ne!(c, "default");
        assert_eq!(c.len(), format!("mcp-{}-", std::process::id()).len() + 12);
        // Two connections of the same conversation reach the relay under different sessions.
        let log: Rc<RefCell<Vec<Value>>> = Rc::default();
        for _ in 0..2 {
            let calls = log.clone();
            let mut s = Server::new(session_name(Some("conv-42")), Backend {
                call: Box::new(move |r, _| { calls.borrow_mut().push(r); Ok(json!({"id":1,"ok":true,"result":{"apps":[]}})) }),
                gate: Box::new(|| Ok(foreground::test_gate(Mode::WhenIdle, vec![f64::MAX]))),
                persist: Box::new(|_| true),
            acknowledge: Box::new(|_| {}),
            dispatch: plain_dispatch(),
                doctor: Box::new(|| Ok(json!({}))),
            });
            assert_eq!(call(&mut s, 1, "list_apps", json!({}))["isError"], false);
        }
        let sessions: Vec<String> = log.borrow().iter().map(|r| r["params"]["session"].as_str().unwrap().to_string()).collect();
        assert_eq!(sessions.len(), 2);
        assert_ne!(sessions[0], sessions[1]);
        assert!(sessions.iter().all(|s| s.starts_with("conv-42.mcp-")));
    }

    #[test]
    fn base64_matches_the_standard_alphabet_and_padding() {
        assert_eq!(encode_base64(b""), "");
        assert_eq!(encode_base64(b"h"), "aA==");
        assert_eq!(encode_base64(b"hi"), "aGk=");
        assert_eq!(encode_base64(b"hello"), "aGVsbG8=");
        assert_eq!(encode_base64(&[0xfb, 0xff]), "+/8=");
    }
}
