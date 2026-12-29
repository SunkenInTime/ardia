import { command } from "ardia/chrome";
import { activate, active, activeChanged, closed, list, open, opened, updated } from "ardia/tabs";
import type { Events, Host } from "./tiling";

export const host: Host = {
  tabs: () => list(),
  active: () => active(),
  open: (url: string, windowId: string) => open(url, { background: true, windowId }),
  activate: (tabId: string) => activate(tabId),
};

export const events: Events = { command, opened, updated, closed, activeChanged };
