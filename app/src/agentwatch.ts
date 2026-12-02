import type { AgentView } from "./format";

/** The watcher emits changes only. Catch up after startup, keeping any newer event delivered during the read. */
export async function watchAgents(
  listen: (receive: (agents: AgentView[]) => void) => Promise<unknown>,
  read: () => Promise<AgentView[]>,
  show: (agents: AgentView[]) => void,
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
