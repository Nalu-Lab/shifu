import { afterEach, describe, it, expect, vi } from "vitest";
import { joinAgentPart, parsePairLink, parseSessionCatalog, RemoteChannel, REQUEST_TIMEOUT_MS } from "../remote/channel";

const host = "1".repeat(32);
const credential = { id: "2".repeat(32), key: "3".repeat(64), expires: 2000000000 };
const fragment = btoa(JSON.stringify(credential));

describe("remote controller pairing boundary", () => {
  it("accepts typed creation choices and rejects malformed project or agent data", () => {
    const catalog = {projects: [{path: "/work/项目", name: "项目"}], agents: [{kind: "codex", name: "Codex", installed: true}]};
    expect(parseSessionCatalog(catalog)).toEqual(catalog);
    for (const value of [null, {}, {projects: [null], agents: []}, {projects: [], agents: [{kind: "shell", name: "Shell", installed: true}]}, {projects: [], agents: [{kind: "codex", name: "Codex", installed: "yes"}]}]) expect(() => parseSessionCatalog(value)).toThrow();
  });
  it("reads the remote host and one-time credential from its pairing address", () => {
    const parsed = parsePairLink(`https://relay.example/h/${host}#pair=${fragment}`);
    expect(parsed.target).toEqual({relay: "https://relay.example", host});
    expect(parsed.credential).toEqual(credential);
  });

  it("rejects a bare server address, plaintext public endpoint and invalid credential", () => {
    for (const link of ["not a URL", "https://relay.example/", `http://relay.example/h/${host}#pair=${fragment}`, `https://relay.example/h/${host}?token=secret#pair=${fragment}`, `https://relay.example/h/${host}#pair=${btoa(JSON.stringify({id: "wrong", key: "wrong"}))}`]) {
      expect(() => parsePairLink(link)).toThrow();
    }
  });
});

describe("session list in parts", () => {
  it("joins parts in order and finishes on the last", () => {
    const first = joinAgentPart(undefined, {part: 0, more: true, agents: [{name: "a"}]});
    expect(first).toEqual({agents: [{name: "a"}], next: 1, done: false});
    expect(joinAgentPart(first!, {part: 1, more: false, agents: [{name: "b"}]})).toEqual({agents: [{name: "a"}, {name: "b"}], next: 2, done: true});
  });
  it("reads a remote that sends the whole list in one reply", () => {
    expect(joinAgentPart(undefined, {agents: [{name: "c"}]})).toEqual({agents: [{name: "c"}], next: 1, done: true});
  });
  it("refuses a missing part or a malformed one", () => {
    const first = joinAgentPart(undefined, {part: 0, more: true, agents: []});
    expect(joinAgentPart(first!, {part: 2, more: false, agents: []})).toBeNull();
    expect(joinAgentPart(undefined, {part: 0, more: false, agents: "x"})).toBeNull();
  });
});

describe("RemoteChannel.list", () => {
  class Offline extends RemoteChannel {
    async connect() {}
  }
  const channel = () => new Offline({relay: "https://relay.example", host}, credential, false, {save: async () => {}, remove: async () => {}}, () => {});
  afterEach(() => vi.useRealTimers());

  it("fails after the timeout when the remote never answers, and forgets the request", async () => {
    vi.useFakeTimers();
    const c = channel();
    c.authorized = true;
    c.socket = {readyState: WebSocket.OPEN, send: () => {}} as unknown as WebSocket;
    c.cipher = {ready: () => true, write: (b: Uint8Array) => b} as never;
    const listed = c.list();
    const settled = expect(listed).rejects.toThrow("远端响应超时");
    await vi.advanceTimersByTimeAsync(REQUEST_TIMEOUT_MS);
    await settled;
    expect(c.requests.size).toBe(0);
  });

  it("fails after the timeout while still connecting", async () => {
    vi.useFakeTimers();
    const listed = channel().list();
    const settled = expect(listed).rejects.toThrow("远端响应超时");
    await vi.advanceTimersByTimeAsync(REQUEST_TIMEOUT_MS);
    await settled;
  });

  it("rejects at once and forgets the request when sending fails", async () => {
    const c = channel();
    c.authorized = true;
    await expect(c.list()).rejects.toThrow("连接未就绪");
    expect(c.requests.size).toBe(0);
  });
});
