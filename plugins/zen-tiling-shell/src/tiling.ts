export const MAX_PANES = 4;
export const START_PANES = 2;
export const NEW_TAB_URL = "ardia://newtab";

export type Tiling = { panes: string[]; focus: number };
export type Action = "split" | "close" | "focusNext" | "focusPrevious";
export type TabLike = { id: string; windowId: string; active?: boolean };
export type Host = {
  tabs: () => TabLike[];
  active: () => TabLike | null;
  open: (url: string, windowId: string) => Promise<string | null>;
  activate: (tabId: string) => Promise<void>;
};
export type EventLike<T> = { on: (listener: (payload: T) => void) => unknown };
export type Events = {
  command: EventLike<{ command: string }>;
  opened: EventLike<TabLike>;
  updated: EventLike<TabLike>;
  closed: EventLike<{ id: string }>;
  activeChanged: EventLike<TabLike | null>;
};

const COMMANDS: Record<string, Action> = {
  "zen.split": "split",
  "zen.close": "close",
  "zen.focusNext": "focusNext",
  "zen.focusPrevious": "focusPrevious",
};

export function actionFor(command: string): Action | null {
  return Object.prototype.hasOwnProperty.call(COMMANDS, command) ? COMMANDS[command] : null;
}

export function empty(): Tiling {
  return { panes: [], focus: 0 };
}

function unique(ids: string[]): string[] {
  const seen = new Set<string>();
  const out: string[] = [];
  for (const id of ids) {
    if (typeof id !== "string" || id === "" || seen.has(id)) continue;
    seen.add(id);
    out.push(id);
  }
  return out;
}

function clampFocus(panes: string[], focus: number): number {
  if (panes.length === 0 || !Number.isFinite(focus)) return 0;
  return Math.min(Math.max(Math.trunc(focus), 0), panes.length - 1);
}

export function seed(active: string | null, tabs: string[], want: number = START_PANES): Tiling {
  const order = unique([...(active ? [active] : []), ...tabs]);
  const count = Number.isFinite(want) ? Math.min(Math.max(Math.trunc(want), 1), MAX_PANES) : 1;
  return { panes: order.slice(0, count), focus: 0 };
}

export function spare(tiling: Tiling, tabs: string[]): string | null {
  return unique(tabs).find((id) => !tiling.panes.includes(id)) ?? null;
}

export function split(tiling: Tiling, tab: string): Tiling {
  if (!tab || tiling.panes.includes(tab) || tiling.panes.length >= MAX_PANES) return tiling;
  const at = tiling.panes.length === 0 ? 0 : clampFocus(tiling.panes, tiling.focus) + 1;
  return { panes: [...tiling.panes.slice(0, at), tab, ...tiling.panes.slice(at)], focus: at };
}

export function closeAt(tiling: Tiling, index: number): Tiling {
  if (tiling.panes.length <= 1 || !Number.isInteger(index) || index < 0 || index >= tiling.panes.length) {
    return tiling;
  }
  const panes = tiling.panes.filter((_, at) => at !== index);
  const focus = tiling.focus > index ? tiling.focus - 1 : tiling.focus;
  return { panes, focus: clampFocus(panes, focus) };
}

export function close(tiling: Tiling): Tiling {
  return closeAt(tiling, clampFocus(tiling.panes, tiling.focus));
}

export function focusAt(tiling: Tiling, index: number): Tiling {
  if (!Number.isInteger(index) || index < 0 || index >= tiling.panes.length) return tiling;
  return { panes: tiling.panes, focus: index };
}

export function focusNext(tiling: Tiling): Tiling {
  const count = tiling.panes.length;
  if (count === 0) return tiling;
  return { panes: tiling.panes, focus: (clampFocus(tiling.panes, tiling.focus) + 1) % count };
}

export function focusPrevious(tiling: Tiling): Tiling {
  const count = tiling.panes.length;
  if (count === 0) return tiling;
  return { panes: tiling.panes, focus: (clampFocus(tiling.panes, tiling.focus) + count - 1) % count };
}

export function forget(tiling: Tiling, tab: string): Tiling {
  const index = tiling.panes.indexOf(tab);
  if (index < 0) return tiling;
  const panes = tiling.panes.filter((id) => id !== tab);
  const focus = tiling.focus > index ? tiling.focus - 1 : tiling.focus;
  return { panes, focus: clampFocus(panes, focus) };
}

export function show(tiling: Tiling, tab: string): Tiling {
  if (!tab) return tiling;
  const index = tiling.panes.indexOf(tab);
  if (index >= 0) return index === tiling.focus ? tiling : { panes: tiling.panes, focus: index };
  if (tiling.panes.length === 0) return { panes: [tab], focus: 0 };
  const focus = clampFocus(tiling.panes, tiling.focus);
  const panes = tiling.panes.map((id, at) => (at === focus ? tab : id));
  return { panes, focus };
}

export function adopt(tiling: Tiling, tabs: string[], active: string | null): Tiling {
  const live = new Set(unique(tabs));
  const panes = tiling.panes.filter((id) => live.has(id));
  if (panes.length === 0) return seed(active, [...live]);
  const kept = panes.length === tiling.panes.length ? tiling : { panes, focus: clampFocus(panes, tiling.focus) };
  return active && live.has(active) ? show(kept, active) : kept;
}

export function focusedTab(tiling: Tiling): string | null {
  return tiling.panes.length === 0 ? null : tiling.panes[clampFocus(tiling.panes, tiling.focus)];
}

export function same(a: Tiling, b: Tiling): boolean {
  return a.focus === b.focus && a.panes.length === b.panes.length && a.panes.every((id, at) => b.panes[at] === id);
}

export function columnsOf(count: number): number[][] {
  const n = Number.isFinite(count) ? Math.min(Math.max(Math.trunc(count), 0), MAX_PANES) : 0;
  if (n === 0) return [];
  if (n === 1) return [[0]];
  if (n === 2) return [[0], [1]];
  if (n === 3) return [[0], [1, 2]];
  return [[0, 2], [1, 3]];
}

export class Store {
  state: Tiling = empty();
  opening = false;
  listeners = new Set<(next: Tiling) => void>();
  view: ((next: Tiling) => void) | null = null;
  readonly windowId: string;

  constructor(windowId: string) {
    this.windowId = windowId;
  }

  subscribe(listener: (next: Tiling) => void): () => void {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  }

  bindView(listener: (next: Tiling) => void): () => void {
    this.view = listener;
    return () => {
      if (this.view === listener) this.view = null;
    };
  }

  listenerCount(): number {
    return this.listeners.size + (this.view ? 1 : 0);
  }

  set(next: Tiling): void {
    if (same(next, this.state)) return;
    this.state = next;
    for (const listener of [...this.listeners]) listener(next);
    if (this.view) this.view(next);
  }

  update(change: (tiling: Tiling) => Tiling): void {
    this.set(change(this.state));
  }
}

export class Shell {
  stores = new Map<string, Store>();
  wired = false;
}

export function shared(): Shell {
  const holder = globalThis as unknown as { __zenTiling?: Shell };
  if (!holder.__zenTiling) holder.__zenTiling = new Shell();
  return holder.__zenTiling;
}

export function windowTabs(host: Host, windowId: string): string[] {
  return host
    .tabs()
    .filter((tab) => tab.windowId === windowId)
    .map((tab) => tab.id);
}

export function activeIn(host: Host, windowId: string): string | null {
  const tabs = host.tabs().filter((tab) => tab.windowId === windowId);
  const marked = tabs.find((tab) => tab.active === true);
  if (marked) return marked.id;
  const here = host.active();
  return here && here.windowId === windowId ? here.id : null;
}

export function sync(store: Store, host: Host): void {
  store.update((tiling) => adopt(tiling, windowTabs(host, store.windowId), activeIn(host, store.windowId)));
}

export function syncAll(shell: Shell, host: Host): void {
  for (const store of shell.stores.values()) sync(store, host);
}

export function commit(store: Store, host: Host, change: (tiling: Tiling) => Tiling): void {
  const before = focusedTab(store.state);
  store.update(change);
  const after = focusedTab(store.state);
  if (after && after !== before) host.activate(after).catch(() => {});
}

export async function addPane(store: Store, host: Host): Promise<void> {
  if (store.state.panes.length >= MAX_PANES || store.opening) return;
  const free = spare(store.state, windowTabs(host, store.windowId));
  if (free) {
    commit(store, host, (tiling) => split(tiling, free));
    return;
  }
  store.opening = true;
  try {
    const next = await host.open(NEW_TAB_URL, store.windowId);
    if (next) commit(store, host, (tiling) => split(tiling, next));
  } finally {
    store.opening = false;
  }
}

export async function run(store: Store, host: Host, action: Action): Promise<void> {
  if (action === "split") await addPane(store, host);
  else if (action === "close") commit(store, host, close);
  else if (action === "focusNext") commit(store, host, focusNext);
  else commit(store, host, focusPrevious);
}

export function storeFor(shell: Shell, host: Host, windowId: string): Store {
  const known = shell.stores.get(windowId);
  if (known) return known;
  const store = new Store(windowId);
  shell.stores.set(windowId, store);
  sync(store, host);
  if (store.state.panes.length < START_PANES) addPane(store, host).catch(() => {});
  return store;
}

function syncWindow(shell: Shell, host: Host, windowId: string): void {
  const store = shell.stores.get(windowId);
  if (store) sync(store, host);
}

function prune(shell: Shell, host: Host): void {
  const open = new Set(host.tabs().map((tab) => tab.windowId));
  for (const windowId of [...shell.stores.keys()]) {
    if (!open.has(windowId)) shell.stores.delete(windowId);
  }
}

export function wire(shell: Shell, host: Host, events: Events): boolean {
  if (shell.wired) return false;
  shell.wired = true;
  events.command.on((event) => {
    const action = actionFor(event.command);
    const here = host.active();
    if (action && here) run(storeFor(shell, host, here.windowId), host, action).catch(() => {});
  });
  events.opened.on((tab) => syncWindow(shell, host, tab.windowId));
  events.updated.on(() => {
    syncAll(shell, host);
    prune(shell, host);
  });
  events.closed.on((event) => {
    for (const store of shell.stores.values()) {
      store.update((tiling) => forget(tiling, event.id));
      sync(store, host);
    }
    prune(shell, host);
  });
  events.activeChanged.on((tab) => {
    if (tab) syncWindow(shell, host, tab.windowId);
  });
  const here = host.active();
  if (here) storeFor(shell, host, here.windowId);
  return true;
}
