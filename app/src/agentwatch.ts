/** The watcher emits changes only. Catch up after startup, keeping any newer event delivered during the read. */
export async function watchAgents<T>(
  listen: (receive: (agents: T) => void) => Promise<unknown>,
  read: () => Promise<T>,
  show: (agents: T) => void,
): Promise<void> {
  let received = false;
  await listen(agents => {
    received = true;
    show(agents);
  });
  if (received) return;
  const snapshot = await read();
  if (!received) show(snapshot);
}
