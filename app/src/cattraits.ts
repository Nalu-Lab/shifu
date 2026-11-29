import { tr } from "./i18n";

/** An option's label is read when the editor draws, so it follows the system language. */
const option = <V extends string>(value: V, zh: string, en: string) => ({ value, get label() { return tr(zh, en); } });

export const catOptions = {
  coat: [
    option("orange", "橘虎斑", "Orange Tabby"), option("calico", "三花", "Calico"),
    option("tuxedo", "黑白", "Tuxedo"), option("silver", "银灰", "Silver"),
    option("cream", "奶油", "Cream"), option("black", "玄黑", "Black"),
  ],
  ears: [
    option("pointed", "尖耳", "Pointed"), option("round", "圆耳", "Round"),
    option("folded", "折耳", "Folded"),
  ],
  tail: [
    option("short", "短尾", "Short"), option("medium", "中尾", "Medium"),
    option("long", "长尾", "Long"),
  ],
  eyes: [
    option("amber", "琥珀", "Amber"), option("green", "翠绿", "Green"),
    option("blue", "湖蓝", "Blue"), option("copper", "赤铜", "Copper"),
  ],
} as const;

export type CatAppearance = {
  [K in keyof typeof catOptions]: (typeof catOptions)[K][number]["value"];
};

export const defaultAppearance: CatAppearance = { coat: "orange", ears: "pointed", tail: "long", eyes: "green" };

function sample<T>(items: readonly T[]): T {
  return items[Math.floor(Math.random() * items.length)];
}

export function randomAppearance(previous?: CatAppearance): CatAppearance {
  const coats = catOptions.coat.filter(({ value }) => value !== previous?.coat);
  return {
    coat: sample(coats).value, ears: sample(catOptions.ears).value,
    tail: sample(catOptions.tail).value, eyes: sample(catOptions.eyes).value,
  };
}
