// The Rust wrapper sets SHIFU_UI_LANG to en or zh; unset keeps Chinese.
export const english = process.env.SHIFU_UI_LANG === 'en';
export const tr = (zh, en) => (english ? en : zh);
