/** Where a native menu item goes. App-wide preferences (Shifu → Language) first: they belong to no workspace, so the
 *  remote controller, which keeps the menu's workspace shortcuts away from the hidden local workspace while it is
 *  in front (remotecontrol.ts), must not swallow them. Then the remote controller, then the local workspace. Help →
 *  Welcome Guide is about this Mac's Shifu wherever the user is: the remote controller steps aside and the local
 *  workspace shows it (#313). So is View → Computer Use Activity: it is about what agents do on this Mac. So is
 *  Shifu → Team Mode…: it turns Team mode on for this Mac's tasks. */
export const LOCAL_ALWAYS: readonly string[] = ["welcome-guide", "computer-watch", "team-mode"];

export function routeMenu(
  payload: string,
  to: { app: (payload: string) => boolean; remote: (payload: string) => boolean; leaveRemote?: () => void; workspace: (payload: string) => void },
): void {
  if (to.app(payload)) return;
  if (LOCAL_ALWAYS.includes(payload)) to.leaveRemote?.();
  else if (to.remote(payload)) return;
  to.workspace(payload);
}
