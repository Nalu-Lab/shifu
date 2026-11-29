/** The page follows the system language, as the menu does (`menu_in_chinese` in app/src-tauri/src/main.rs): Chinese
 *  on a Chinese Mac, English otherwise. Every Chinese text the page shows goes through `tr` (i18n.test.ts checks).
 *  The answer arrives early in `main()`, so text is picked when it is drawn, never at module load. Chinese until the
 *  backend answers, and in tests. */
let chinese = true;

export function setChinese(value: boolean): void {
  chinese = value;
}

export const isChinese = (): boolean => chinese;

export const tr = (zh: string, en: string): string => (chinese ? zh : en);
