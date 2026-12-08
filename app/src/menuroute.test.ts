import { describe, expect, it, vi } from "vitest";
import { routeMenu } from "./menuroute";
import { getLanguage, handleLanguageMenu, initLanguage } from "./language";

describe("menu routing", () => {
  it("saves a Language choice even while the remote controller takes the workspace's shortcuts", async () => {
    initLanguage("en");
    const save = vi.fn(async () => true);
    const remote = vi.fn(() => true);
    const workspace = vi.fn();
    const restart = vi.fn();
    routeMenu("language-zh", { app: (p) => handleLanguageMenu(p, save, restart), remote, workspace });
    await vi.waitFor(() => expect(getLanguage()).toBe("zh"));
    expect(save).toHaveBeenCalledWith("zh");
    expect(remote).not.toHaveBeenCalled();
    expect(workspace).not.toHaveBeenCalled();
  });

  it("leaves every other item to the remote controller first, then the workspace", () => {
    const save = vi.fn(async () => true);
    const workspace = vi.fn();
    routeMenu("close", { app: (p) => handleLanguageMenu(p, save, vi.fn()), remote: () => true, workspace });
    expect(workspace).not.toHaveBeenCalled();
    routeMenu("close", { app: (p) => handleLanguageMenu(p, save, vi.fn()), remote: () => false, workspace });
    expect(workspace).toHaveBeenCalledWith("close");
    expect(save).not.toHaveBeenCalled();
  });

  it("reports a failed save and keeps the old choice", async () => {
    initLanguage("en");
    const failed = vi.fn();
    expect(handleLanguageMenu("language-zh", () => Promise.reject(new Error("settings.json is not valid JSON")), vi.fn(), failed)).toBe(true);
    await vi.waitFor(() => expect(failed).toHaveBeenCalled());
    expect(getLanguage()).toBe("en");
  });

  it("opens the Welcome Guide locally even while the remote controller is in front (#313)", () => {
    const remote = vi.fn(() => true);
    const leaveRemote = vi.fn();
    const workspace = vi.fn();
    routeMenu("welcome-guide", { app: () => false, remote, leaveRemote, workspace });
    expect(leaveRemote).toHaveBeenCalledOnce();
    expect(remote).not.toHaveBeenCalled();
    expect(workspace).toHaveBeenCalledWith("welcome-guide");
  });

  it("opens Team Mode… locally even while the remote controller is in front: it is about this Mac's tasks", () => {
    const remote = vi.fn(() => true);
    const leaveRemote = vi.fn();
    const workspace = vi.fn();
    routeMenu("team-mode", { app: () => false, remote, leaveRemote, workspace });
    expect(remote).not.toHaveBeenCalled();
    expect(leaveRemote).toHaveBeenCalledOnce();
    expect(workspace).toHaveBeenCalledWith("team-mode");
  });

  it("opens Computer Use locally even while the remote controller is in front: it is about this Mac", () => {
    const remote = vi.fn(() => true);
    const leaveRemote = vi.fn();
    const workspace = vi.fn();
    routeMenu("computer-watch", { app: () => false, remote, leaveRemote, workspace });
    expect(remote).not.toHaveBeenCalled();
    expect(leaveRemote).toHaveBeenCalled();
    expect(workspace).toHaveBeenCalledWith("computer-watch");
  });
});
