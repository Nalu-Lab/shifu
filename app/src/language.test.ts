import { afterEach, describe, expect, it, vi } from "vitest";
import { setChinese } from "./i18n";
import { LANGUAGE_MENU, chooseLanguage, getLanguage, initLanguage, languageName, onLanguageChange, restartPending } from "./language";

afterEach(() => {
  setChinese(true);
  initLanguage("system");
});

describe("language switch", () => {
  it("maps the native menu's items to the stored choices", () => {
    expect(LANGUAGE_MENU).toEqual({ "language-system": "system", "language-en": "en", "language-zh": "zh" });
  });

  it("stores the choice and asks for a restart only when the window's language changes", async () => {
    setChinese(true);
    initLanguage("system");
    const save = vi.fn(async (choice: string) => choice !== "en");
    const heard = vi.fn();
    const stop = onLanguageChange(heard);
    expect(await chooseLanguage("en", save)).toBe(true);
    expect(save).toHaveBeenCalledWith("en");
    expect(getLanguage()).toBe("en");
    expect(restartPending()).toBe(true);
    expect(await chooseLanguage("zh", save)).toBe(false);
    expect(getLanguage()).toBe("zh");
    expect(restartPending()).toBe(false);
    expect(heard).toHaveBeenCalledTimes(2);
    stop();
  });

  it("keeps the old choice when saving fails", async () => {
    initLanguage("zh");
    await expect(chooseLanguage("en", () => Promise.reject(new Error("disk full")))).rejects.toThrow("disk full");
    expect(getLanguage()).toBe("zh");
  });

  it("names the languages in their own words and follow-the-Mac in the window's language", () => {
    setChinese(false);
    expect(["system", "en", "zh"].map((c) => languageName(c as "system"))).toEqual(["Follow the Mac", "English", "中文"]);
    setChinese(true);
    expect(languageName("system")).toBe("跟随 Mac");
  });
});
