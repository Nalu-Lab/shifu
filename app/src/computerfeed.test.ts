import { describe, expect, it } from "vitest";
import fixture from "../tests/fixtures/computer-actions.jsonl?raw";
import { ACTIVE_MS, REFUSAL_CODES, actingNow, durationText, groupByConversation, parseTime, reasonOf, toAction, toActions, toControl, toRequests } from "./computerfeed";

/** The fixture as the backend hands it over: lines that parse as JSON, as they are (computerwatch.rs `tail`). */
const lines = fixture.split("\n").filter(Boolean).flatMap((line) => {
  try { return [JSON.parse(line) as unknown]; } catch { return []; }
});
const at = (iso: string) => Date.parse(iso);
const release = { id: "t-release", agents: ["claude-r", "codex-r"] };

describe("the action record", () => {
  it("reads every action line and drops what is not one", () => {
    const { actions, dropped } = toActions(lines);
    expect(actions.map((a) => a.id)).toEqual(["a1", "a2", "r1", "r2", "r3", "r4", "r5", "b1", "b2", "c1", "a3"]);
    // The v2 line; the unparsable one never reaches the page (the backend counts it).
    expect(dropped).toBe(1);
    expect(toAction(null)).toBeNull();
    expect(toAction([1])).toBeNull();
    expect(toAction({ v: 1, at: "2026-12-07T10:00:00Z" })).toBeNull();
    expect(toAction({ v: 1, conversation: "x", at: "not a time" })).toBeNull();
  });

  it("tells verified, done, failed and refused apart", () => {
    const byId = Object.fromEntries(toActions(lines).actions.map((a) => [a.id, a]));
    expect(byId.a1.outcome).toBe("verified");
    expect(byId.a2).toMatchObject({ outcome: "done", verification: "unverified" });
    expect(byId.b1).toMatchObject({ outcome: "refused", error: "app_blocked" });
    expect(byId.a3).toMatchObject({ outcome: "refused", error: "computer_stopped" });
    expect(byId.c1).toMatchObject({ outcome: "failed", error: "timeout", before: "c1-before.png", after: null });
    expect(byId.b2).toMatchObject({ outcome: "verified", before: "b2-before.png", after: "b2-after.png" });
  });

  it("knows the relay's refusals from its failures", () => {
    const refusal = (code: string) => toAction({ v: 1, conversation: "c", at: 1, ok: false, error: { code } })!.outcome;
    // Every code PR C's relay, CLI and helper record for a request they did not carry out.
    for (const code of ["computer_stopped", "client_outdated", "app_blocked", "security_prompt_protected", "secure_field_protected",
      "sign_in_protected", "shifu_protected", "window_unchecked", "recipient_unknown", "user_active", "foreground_disabled",
      "feature_unsupported", "permission_denied", "pixel_fallback_needs_background", "needs_grants", "screen_locked", "future_protected"]) {
      expect(refusal(code), code).toBe("refused");
    }
    for (const code of ["timeout", "verification_failed", "transport_error", "postcondition_timeout", "stale_capture", "window_not_found",
      "unknown"]) expect(refusal(code), code).toBe("failed");
    // Each one is said in words; a code nobody knows yet is shown as written.
    for (const code of REFUSAL_CODES) expect(reasonOf(code), code).toBeTruthy();
    expect(reasonOf("future_protected")).toBeNull();
  });

  it("keeps only plain screenshot names", () => {
    const base = { v: 1, conversation: "c", at: 1 };
    expect(toAction({ ...base, before: "../secret.png", after: "/etc/x.png" })).toMatchObject({ before: null, after: null });
    expect(toAction({ ...base, before: ".hidden.png", after: "shot.gif" })).toMatchObject({ before: null, after: null });
    expect(toAction({ ...base, before: "ok_1-a.PNG", after: "b.jpeg" })).toMatchObject({ before: "ok_1-a.PNG", after: "b.jpeg" });
  });

  it("reads times as ISO text, seconds or milliseconds", () => {
    expect(parseTime("2026-12-07T10:00:00Z")).toBe(at("2026-12-07T10:00:00Z"));
    expect(parseTime(1796637600)).toBe(1796637600000);
    expect(parseTime(1796637600000)).toBe(1796637600000);
    expect(parseTime("1796637600")).toBe(1796637600000);
    expect([parseTime(null), parseTime(""), parseTime(-5), parseTime("soon")]).toEqual([null, null, null, null]);
    // Past what a Date holds: not a time, and the line is dropped rather than breaking the panel.
    expect(parseTime(1e20)).toBeNull();
    expect(toActions([{ v: 1, conversation: "c", at: 1e20 }, { v: 1, conversation: "c", at: 1 }])).toMatchObject({ dropped: 1 });
  });

  it("keeps the last line of a repeated id", () => {
    const { actions } = toActions([{ v: 1, id: "x", conversation: "c", at: 1, ok: false }, { v: 1, id: "x", conversation: "c", at: 2, ok: true }]);
    expect(actions).toHaveLength(1);
    expect(actions[0].ok).toBe(true);
  });

  it("groups by conversation, the latest to act first, each newest first", () => {
    const groups = groupByConversation(toActions(lines).actions);
    expect(groups.map((g) => g.conversation)).toEqual(["claude-r", "kimi-s", "codex-r"]);
    expect(groups[0].actions.map((a) => a.id)).toEqual(["a3", "a2", "a1"]);
    expect(groups[2].actions.map((a) => a.id)).toEqual(["b2", "b1", "r5", "r4", "r3", "r2", "r1"]);
  });
});

describe("who is acting now", () => {
  const { actions } = toActions(lines);

  it("is the task's newest action within the last few seconds", () => {
    const now = at("2026-12-07T10:00:08.500Z");
    const acting = actingNow(actions, release, now)!;
    expect(acting.latest.id).toBe("b2");
    expect(acting.conversations).toBe(2);
    expect(acting.until).toBe(at("2026-12-07T10:00:09Z") + ACTIVE_MS);
    // kimi-s acted later than codex-r but belongs to another task.
    expect(actingNow(actions, { id: "t-solo", agents: ["kimi-s"] }, at("2026-12-07T10:00:10Z"))!.latest.id).toBe("c1");
  });

  it("does not count a refusal as acting: nothing reached the screen", () => {
    // a3 (computer_stopped, 10:00:12) is the newest line, but b2 (10:00:09) is the newest action.
    expect(actingNow(actions, release, at("2026-12-07T10:00:13Z"))!.latest.id).toBe("b2");
    expect(actingNow(actions, release, at("2026-12-07T10:00:13Z"))!.conversations).toBe(1);
    // Only refusals lately: not acting.
    const refused = toActions([{ v: 1, id: "x", conversation: "claude-r", at: "2026-12-07T10:00:20Z", ok: false, error: { code: "computer_stopped" } },
      { v: 1, id: "y", conversation: "codex-r", at: "2026-12-07T10:00:21Z", ok: false, error: { code: "sign_in_protected" } }]).actions;
    expect(actingNow(refused, release, at("2026-12-07T10:00:22Z"))).toBeNull();
  });

  it("ends once the task has been quiet for the window", () => {
    expect(actingNow(actions, release, at("2026-12-07T10:00:09Z") + ACTIVE_MS)).toBeNull();
    expect(actingNow(actions, release, at("2026-12-07T10:00:09Z") + ACTIVE_MS - 1)).not.toBeNull();
    expect(actingNow(actions, null, at("2026-12-07T10:00:10Z"))).toBeNull();
  });

  it("counts a conversation of the task even when the line names no task", () => {
    const loose = toActions([{ v: 1, id: "z", conversation: "codex-r", at: "2026-12-07T10:00:20Z" }]).actions;
    expect(actingNow(loose, release, at("2026-12-07T10:00:21Z"))?.latest.id).toBe("z");
  });

  it("forgives a clock a little behind the relay's", () => {
    expect(actingNow(actions, release, at("2026-12-07T10:00:07Z"))?.latest.id).toBe("b2");
  });
});

describe("the switch", () => {
  it("reads control.json with the relay's defaults", () => {
    expect(toControl({ v: 1, stopped: true, stoppedAt: "2026-12-07T10:04:05Z", stopGeneration: 3, overlay: false })).toEqual({
      stopped: true, readable: true, stopGeneration: 3, stoppedAt: at("2026-12-07T10:04:05Z"), overlay: false,
    });
    expect(toControl({ stopped: false })).toEqual({ stopped: false, readable: true, stopGeneration: 0, stoppedAt: null, overlay: false });
    expect(toControl({ stopped: false, stopGeneration: null }).readable).toBe(true);
  });

  it("shows the agent cursor only when control.json says overlay: true", () => {
    expect(toControl({ stopped: false, overlay: true }).overlay).toBe(true);
    for (const overlay of [undefined, null, false, "true", 1, {}]) expect(toControl({ stopped: false, overlay }).overlay).toBe(false);
    expect(toControl(null).overlay).toBe(false);
  });

  it("counts a switch the relay would not believe as stopped, as the relay does", () => {
    for (const raw of [{}, null, undefined, { stopped: "yes" }, { stopped: null }, { stopped: false, stopGeneration: -1 },
      { stopped: false, stopGeneration: "3" }, { stopped: false, stopGeneration: 1.5 }]) {
      expect(toControl(raw as Record<string, unknown>), JSON.stringify(raw)).toMatchObject({ stopped: true, readable: false });
    }
    // The backend could not read it at all.
    expect(toControl({ stopped: false, stopGeneration: 2 }, "control.json: not a JSON object")).toMatchObject({ stopped: true, readable: false });
    expect(toControl({ stopGeneration: -1, stopped: true }).stopGeneration).toBe(0);
  });
});

describe("requests for apps (PR D)", () => {
  const good = { id: "1796637845000-0a1b2c3d", conversation: "claude-r", task: "t-release", apps: ["com.apple.TextEdit"],
    foreground: false, durationSeconds: 7200, reason: "check the build", createdAt: "2026-12-07T10:04:05Z" };

  it("keeps the requests it can show, oldest first, and drops what is not one", () => {
    const later = { ...good, id: "1796637900000-ffffffff", conversation: "codex-r", foreground: true, createdAt: "2026-12-07T10:05:00Z" };
    const requests = toRequests([later, good, null, [1], { ...good, id: "../x" }, { ...good, apps: [] }, { ...good, durationSeconds: 0 },
      { ...good, conversation: "" }, { ...good, createdAt: "never" }]);
    expect(requests.map((r) => r.conversation)).toEqual(["claude-r", "codex-r"]);
    expect(requests[0]).toMatchObject({ apps: ["com.apple.TextEdit"], foreground: false, task: "t-release", reason: "check the build" });
    expect(requests[1].foreground).toBe(true);
    expect(toRequests(undefined)).toEqual([]);
    // A conversation of another Shifu home keeps its home, so the card can tell two same-named ones apart.
    expect(requests[0].home).toBeNull();
    expect(toRequests([{ ...good, otherHome: "~/.shifu" }])[0].home).toBe("~/.shifu");
    // The title is the launch record's; a client Shifu did not start says so.
    expect(toRequests([{ ...good, title: "Fix the build" }])[0].title).toBe("Fix the build");
    expect(requests[0].standalone).toBe(false);
    expect(toRequests([{ ...good, standalone: true }])[0].standalone).toBe(true);
  });

  it("keeps a request for the menu bar, which may name no app", () => {
    expect(toRequests([good])[0].menubar).toBe(false);
    expect(toRequests([{ ...good, menubar: true }])[0]).toMatchObject({ menubar: true, apps: ["com.apple.TextEdit"] });
    expect(toRequests([{ ...good, apps: [], menubar: true }])[0]).toMatchObject({ menubar: true, apps: [] });
    // Neither apps nor the menu bar: not a request; only a real true counts.
    expect(toRequests([{ ...good, apps: [] }, { ...good, apps: [], menubar: "yes" }])).toEqual([]);
  });

  it("says how long a grant lasts", () => {
    expect(durationText(7200)).toMatch(/^(2 h|2 小时)$/);
    expect(durationText(1800)).toMatch(/^(30 min|30 分钟)$/);
    expect(durationText(5400)).toMatch(/^(1 h 30 min|1 小时 30 分)$/);
  });

  it("names the grant refusals", () => {
    for (const code of ["grant_required", "grant_scope", "grant_expired", "grant_revoked", "task_unknown"]) {
      expect(REFUSAL_CODES).toContain(code);
      expect(reasonOf(code)).toBeTruthy();
    }
  });
});
