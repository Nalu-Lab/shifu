// How the way terminal output reaches a WKWebView affects WebKit's memory and CPU (docs/design/performance.md, 2.4).
// An off-screen WKWebView (no window, never activated) receives N 16 KiB terminal-like chunks:
//   eval     one evaluateJavaScript per chunk with the data inlined, as Tauri's `emit` does today
//   channel  a tiny eval per chunk and the bytes fetched as an ArrayBuffer, as a Tauri Channel does for >= 1 KiB
//   pull     the page fetches batches of chunks itself (one call, many fetches)
// Then prints the WebContent process's CPU time and footprint, right away and after 15 s idle. Sizes are binary:
// MiB here, and `footprint` prints "MB" meaning MiB as well.
//   swiftc -O scripts/perf/webkit-delivery.swift -o /tmp/webkit-delivery && /tmp/webkit-delivery eval 20000
import Foundation
import WebKit

let mode = CommandLine.arguments.count > 1 ? CommandLine.arguments[1] : "eval"
let n = CommandLine.arguments.count > 2 ? Int(CommandLine.arguments[2])! : 5000
let unit = "\u{1b}[38;5;245m│\u{1b}[0m \u{1b}[1mRunning\u{1b}[0m cargo test -- 修改 src/pty.rs ─────── ok\r\n"
var chunk = ""
while chunk.utf8.count < 16 * 1024 { chunk += unit }
let chunkData = chunk.data(using: .utf8)!
/// What the page counts per chunk (JS string length, UTF-16 units): every result is checked against it.
let perChunk = chunk.utf16.count
func fail(_ why: String) -> Never { print("FAILED: " + why); exit(1) }
func jsonString(_ s: String) -> String {
  let d = try! JSONSerialization.data(withJSONObject: [s], options: [])
  let a = String(data: d, encoding: .utf8)!
  return String(a.dropFirst().dropLast())
}
let chunkJSON = jsonString(chunk)

final class Scheme: NSObject, WKURLSchemeHandler {
  func webView(_ w: WKWebView, start t: WKURLSchemeTask) {
    t.didReceive(URLResponse(url: t.request.url!, mimeType: "application/octet-stream", expectedContentLength: chunkData.count, textEncodingName: nil))
    t.didReceive(chunkData); t.didFinish()
  }
  func webView(_ w: WKWebView, stop t: WKURLSchemeTask) {}
}

func webContentPIDs() -> Set<Int32> {
  let p = Process(); p.executableURL = URL(fileURLWithPath: "/usr/bin/pgrep"); p.arguments = ["-f", "com.apple.WebKit.WebContent"]
  let pipe = Pipe(); p.standardOutput = pipe; try! p.run(); p.waitUntilExit()
  let s = String(data: pipe.fileHandleForReading.readDataToEndOfFile(), encoding: .utf8)!
  return Set(s.split(separator: "\n").compactMap { Int32($0) })
}
func sh(_ path: String, _ args: [String]) -> String {
  let p = Process(); p.executableURL = URL(fileURLWithPath: path); p.arguments = args
  let pipe = Pipe(); p.standardOutput = pipe; p.standardError = pipe; try! p.run(); p.waitUntilExit()
  return String(data: pipe.fileHandleForReading.readDataToEndOfFile(), encoding: .utf8)!
}

let before = webContentPIDs()
let config = WKWebViewConfiguration()
config.setURLSchemeHandler(Scheme(), forURLScheme: "bench")
let web = WKWebView(frame: NSRect(x: 0, y: 0, width: 800, height: 600), configuration: config)
let page = """
<html><body><script>
let total = 0, last = '';
// Like xterm: decode and keep a bounded amount (the last chunk), so retained data stays small.
window.__emit = (ev) => { total += ev.payload.data.length; last = ev.payload.data; };
const dec = new TextDecoder();
let chain = Promise.resolve();
window.__pullOne = (i) => { chain = chain.then(async () => { const b = await (await fetch('bench://x/' + i)).arrayBuffer(); const s = dec.decode(b); total += s.length; last = s; }); return 0; };
window.__pull = async (k) => { for (let i = 0; i < k; i++) { const b = await (await fetch('bench://x/' + i)).arrayBuffer(); const s = dec.decode(b); total += s.length; last = s; } return total; };
</script></body></html>
"""
web.loadHTMLString(page, baseURL: URL(string: "bench://x/"))

Task { @MainActor in
  try? await Task.sleep(nanoseconds: 1_500_000_000)
  // The renderer is a launchd child, not ours: take it only if exactly one WebContent appeared meanwhile, so a
  // renderer another app started at the same moment is never measured by mistake.
  let fresh = webContentPIDs().subtracting(before)
  guard fresh.count == 1, let pid = fresh.first else {
    fail("expected exactly one new WebContent process, found \(fresh.sorted()); run again when no other app starts one")
  }
  let t0 = Date()
  if mode == "eval" {
    for i in 0..<n {
      let js = "(function () { const fn = window['__emit']; fn && fn({event: 'pty-data', payload: {\"id\":\"pty-1\",\"data\":\(chunkJSON),\"seq\":\(i)}}, [1]) })()"
      do { _ = try await web.evaluateJavaScript(js) } catch { fail("eval \(i): \(error)") }
    }
  } else if mode == "channel" {
    // Tauri's Channel for payloads of 1 KiB or more: a tiny eval names the message, the page fetches its bytes.
    for i in 0..<n { _ = try? await web.evaluateJavaScript("window.__pullOne(\(i))") }
    let deadline = Date().addingTimeInterval(600)
    while true {
      let t = (try? await web.evaluateJavaScript("total")) as? Int ?? 0
      if t >= n * perChunk { break }
      if Date() > deadline { fail("channel: the page received \(t) of \(n * perChunk) characters in 10 minutes") }
      try? await Task.sleep(nanoseconds: 20_000_000)
    }
  } else if mode == "pull" {
    var done = 0
    while done < n {
      let k = min(500, n - done)
      let got: Any?
      do { got = try await web.callAsyncJavaScript("return await window.__pull(k)", arguments: ["k": k], contentWorld: .page) } catch { fail("pull after \(done) chunks: \(error)") }
      // A batch counts only once the page has really received it.
      guard let t = got as? Int, t == (done + k) * perChunk else { fail("pull: the page reports \(String(describing: got)) characters, expected \((done + k) * perChunk)") }
      done += k
    }
  } else {
    print("mode is eval, channel or pull"); exit(2)
  }
  let secs = Date().timeIntervalSince(t0)
  let mib = Double(n * chunkData.count) / 1048576
  print(String(format: "mode=%@ chunks=%d MiB=%.0f wall=%.2fs (%.1f ms/MiB)", mode, n, mib, secs, secs * 1000 / mib))
  print("WebContent cpu: " + sh("/bin/ps", ["-o", "time=", "-p", String(pid)]).trimmingCharacters(in: .whitespacesAndNewlines))
  let total = (try? await web.evaluateJavaScript("total")) as? Int ?? -1
  guard total == n * perChunk else { fail("the page received \(total) characters, expected \(n * perChunk)") }
  print("page received chars: \(total) (all \(n) chunks)")
  print(String(sh("/usr/bin/footprint", [String(pid)]).split(separator: "\n").prefix(2).last ?? ""))
  try? await Task.sleep(nanoseconds: 15_000_000_000)
  print("after 15 s idle: " + String(sh("/usr/bin/footprint", [String(pid)]).split(separator: "\n").prefix(2).last ?? ""))
  exit(0)
}
RunLoop.main.run()
