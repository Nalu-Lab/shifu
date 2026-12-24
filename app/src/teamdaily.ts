/** "Show Team mode and the daily analysis" (Appearance; Eddie, 2026-12-24: hide what nobody uses, remove nothing). Off,
 *  Shifu offers no way to turn on Team mode or to add the daily analysis; whatever of them is already on stays, works,
 *  and can still be turned off. The app decides it once from what is in use, and stores it (`shifu::launch`). */
let shown = false;
const listeners = new Set<() => void>();

/** Whether a control of either is there: with the switch off, only while what it controls is on (`inUse`). */
export const teamDailyOffered = (inUse = false): boolean => shown || inUse;

export function setTeamDailyShown(on: boolean): void {
  shown = on;
  listeners.forEach((listener) => listener());
}

/** For what can stay open beside Appearance; returns the unsubscribe. */
export function onTeamDailyChange(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}
