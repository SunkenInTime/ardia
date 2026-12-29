export const T0 = 1_795_624_452_665;
export const START_URL = "https://start.test/";

const KINDS = ["w", "t", "g", "s", "p"];

export async function loadOldApp(srcUrl) {
  const at = (path) => new URL(path, srcUrl).href;
  await import(at("test-native/index.ts"));
  const realNow = Date.now;
  let clock = T0;
  Date.now = () => clock;
  const { useBrowser } = await import(at("state/browser/store.ts"));
  const model = await import(at("state/browser/model.ts"));
  const { numberedTabs, sidebarEntries } = await import(at("state/sidebar/entries.ts"));
  const { parseEntry } = await import(at("state/sidebar/entryKey.ts"));
  const { lastTabOfWindow, leavesEmptyWindow } = await import(at("state/omnibox/newTabBarPolicy.ts"));
  const { innermostGroupOf } = await import(at("state/groups/groupNesting.ts"));
  const { canMoveGroup } = await import(at("state/pins/tabGrouping.ts"));
  const { isAsleep, hasPage, loadedPage } = await import(at("state/tabs/pageSession.ts"));
  const { useLifecycle } = await import(at("state/tabs/sleepingTabs.ts"));
  const { shownTabIds } = await import(at("state/tabs/shownTabs.ts"));
  const { withSharedFamily } = await import(at("state/pins/pinShare.ts"));
  const { splitOf, splitTabIdsOf, withPinnedPanes } = await import(at("state/splits/splits.ts"));
  const { resolveDrop } = await import(at("state/drag/drops.ts"));
  const { newWindowProfile } = await import(at("state/windows/small.ts"));
  const { focusedWindowOf } = await import(at("state/windows/ui.ts"));
  const S = () => useBrowser.getState();

  const visibleWith = (s, id) => {
    const shown = shownTabIds(s);
    const family = withSharedFamily(s, withPinnedPanes(s, [id]));
    return family.some((x) => shown.has(x) || (splitTabIdsOf(splitOf(s, x)) ?? []).some((pane) => shown.has(pane)));
  };
  const sleeping = (id) => !!useLifecycle.getState().discarded[id];

  function session() {
    const labels = Object.fromEntries(KINDS.map((k) => [k, new Map()]));
    const ids = Object.fromEntries(KINDS.map((k) => [k, new Map()]));
    const name = (kind, id) => (id == null ? null : (labels[kind].get(id) ?? `${kind}?`));
    const idOf = (kind, label) => (label == null ? undefined : ids[kind].get(label));
    const next = Object.fromEntries(KINDS.map((k) => [k, 0]));
    const assign = (kind, list) => {
      for (const id of list) {
        if (labels[kind].has(id)) continue;
        const label = `${kind}${next[kind]++}`;
        labels[kind].set(id, label);
        ids[kind].set(label, id);
      }
    };
    const reuse = (kind, id, label) => {
      labels[kind].set(id, label);
      ids[kind].set(label, id);
    };
    const lastKey = new Map();
    const labelNumber = (label) => Number(label.slice(1));
    const position = (s) => {
      const at = new Map();
      let i = 0;
      for (const w of s.windowOrder) for (const t of s.windows[w]?.tabIds ?? []) at.set(t, i++);
      return at;
    };
    const relabel = (before = {}) => {
      const s = S();
      assign("p", s.profileOrder);
      assign("w", s.windowOrder.filter((w) => s.windows[w]));
      const at = position(s);
      const rank = (list) => Math.min(...list.map((t) => at.get(t) ?? Infinity));
      const pinOf = (t) => (t.pin ? (t.pin.as === "row" ? "row" : "tile") : "");
      const tabs = Object.keys(s.tabs).sort((a, b) => (at.get(a) ?? Infinity) - (at.get(b) ?? Infinity));
      const keyOf = (id) => `${s.tabs[id].url}|${s.tabs[id].profileId}|${pinOf(s.tabs[id])}`;
      const dead = [...ids.t.entries()]
        .filter(([, id]) => !s.tabs[id])
        .map(([label]) => label)
        .sort((a, b) => labelNumber(a) - labelNumber(b));
      for (const id of tabs) {
        if (labels.t.has(id)) continue;
        const at = dead.findIndex((label) => lastKey.get(label) === keyOf(id));
        if (at >= 0) reuse("t", id, dead.splice(at, 1)[0]);
      }
      assign("t", tabs);
      for (const id of tabs) lastKey.set(labels.t.get(id), keyOf(id));
      const members = (list) => list.map((t) => labels.t.get(t) ?? "?").sort().join(",");
      const reviveAll = (kind, live, keyFor) => {
        const dead = [...ids[kind].entries()]
          .filter(([, id]) => !live[id])
          .map(([label]) => label)
          .sort((a, b) => labelNumber(a) - labelNumber(b));
        const order = Object.keys(live).sort((a, b) => rank(memberIds(kind, live[a])) - rank(memberIds(kind, live[b])));
        for (const id of order) {
          if (labels[kind].has(id)) continue;
          const found = dead.findIndex((label) => lastKey.get(label) === keyFor(id));
          if (found >= 0) reuse(kind, id, dead.splice(found, 1)[0]);
        }
        assign(kind, order);
        for (const id of order) lastKey.set(labels[kind].get(id), keyFor(id));
      };
      reviveAll("g", s.groups, (id) => `${!!s.groups[id].pinned}|${members(s.groups[id].tabIds)}`);
      reviveAll("s", s.splits, (id) => members(splitTabIdsOf(s.splits[id])));
    };
    const memberIds = (kind, value) => (kind === "g" ? value.tabIds : splitTabIdsOf(value));
    const commitShownPages = () => {
      const s = S();
      const shown = [];
      for (const w of s.windowOrder.map((id) => s.windows[id]).filter(Boolean)) {
        const active = model.activeTabId(s, w.id);
        if (!active) continue;
        shown.push(active, ...(splitTabIdsOf(splitOf(s, active)) ?? []));
      }
      const tabs = { ...s.tabs };
      let changed = false;
      for (const id of new Set(shown)) {
        const t = tabs[id];
        if (!t || !t.url || hasPage(t) || t.page.kind === "frozen") continue;
        tabs[id] = { ...t, page: loadedPage(model.navigationTo(t.url)) };
        changed = true;
      }
      if (changed) useBrowser.setState({ tabs });
    };
    const wake = () => {
      commitShownPages();
      const shown = shownTabIds(S());
      const discarded = useLifecycle.getState().discarded;
      const kept = Object.fromEntries(Object.keys(discarded).filter((id) => !shown.has(id) && S().tabs[id]).map((id) => [id, true]));
      if (Object.keys(kept).length !== Object.keys(discarded).length) useLifecycle.setState({ discarded: kept });
    };

    function probe(windowId, act) {
      const saved = S();
      const savedLife = useLifecycle.getState().discarded;
      let out;
      try {
        out = act();
      } catch (error) {
        out = `error:${error?.message ?? error}`;
      }
      useBrowser.setState(saved, true);
      useLifecycle.setState({ discarded: savedLife });
      return out;
    }

    const activeName = (windowId) => {
      const s = S();
      if (!s.windows[windowId]) return "window-closed";
      const id = model.activeTabId(s, windowId);
      return id ? (labels.t.get(id) ?? "new") : null;
    };

    function closeOutcome(windowId) {
      const s = S();
      const id = model.activeTabId(s, windowId);
      if (!id) return "none";
      if (lastTabOfWindow(s, id) && !leavesEmptyWindow(s, id)) return "window-closed";
      return probe(windowId, () => {
        S().closeTab(id);
        return activeName(windowId);
      });
    }

    const entryName = (entry) => {
      const { kind, id } = parseEntry(entry);
      if (kind === "group") return `group:${name("g", id)}`;
      if (kind === "split") return `split:${name("s", id)}`;
      return `tab:${name("t", id)}`;
    };

    function project() {
      const s = S();
      const tab = (id) => name("t", id);
      const windows = s.windowOrder
        .filter((w) => s.windows[w])
        .map((w) => {
          const win = s.windows[w];
          const numbered = numberedTabs(s, w);
          const pick = (n) => {
            const id = n === "last" ? numbered.at(-1) : numbered[n - 1];
            if (!id) return activeName(w);
            return probe(w, () => {
              S().activate(id);
              return activeName(w);
            });
          };
          const entries = sidebarEntries(s, w);
          return {
            id: name("w", w),
            kind: win.kind,
            profile: name("p", win.profileId),
            order: Object.fromEntries(
              [...new Set(win.tabIds.map((id) => s.tabs[id]?.profileId).filter(Boolean))]
                .map((p) => [name("p", p), win.tabIds.filter((id) => s.tabs[id]?.profileId === p).map(tab)])
                .sort(([a], [b]) => a.localeCompare(b, "en", { numeric: true })),
            ),
            view: model.viewTabIds(s, w).map(tab),
            active: activeName(w),
            actives: Object.fromEntries(Object.entries(win.activeTabIds).map(([p, t]) => [name("p", p), tab(t)]).sort()),
            next: probe(w, () => (S().cycle(w, 1), activeName(w))),
            prev: probe(w, () => (S().cycle(w, -1), activeName(w))),
            numbered: [1, 2, 3, 4, 5, 6, 7, 8, 9, "last"].map(pick),
            close: closeOutcome(w),
            entries: { tiles: entries.tiles.map(tab), pinned: entries.pinned.map(entryName), list: entries.list.map(entryName) },
          };
        });
      const tabs = Object.fromEntries(
        Object.values(s.tabs)
          .map((t) => [
            tab(t.id),
            {
              w: name("w", t.windowId),
              p: name("p", t.profileId),
              pin: t.pin ? (t.pin.as === "row" ? "row" : "tile") : null,
              group: name("g", innermostGroupOf(s.groups, t.id)?.id),
              asleep: isAsleep(t) || sleeping(t.id),
              live: t.liveItem ? t.liveItem.folderId : null,
              url: t.url,
            },
          ])
          .sort(([a], [b]) => a.localeCompare(b, "en", { numeric: true })),
      );
      const groups = Object.fromEntries(
        Object.values(s.groups)
          .map((g) => [name("g", g.id), { w: name("w", g.windowId), p: name("p", g.profileId), pinned: !!g.pinned, collapsed: !!g.collapsed, parent: name("g", g.parentId), tabs: g.tabIds.map(tab) }])
          .sort(([a], [b]) => a.localeCompare(b, "en", { numeric: true })),
      );
      const splits = Object.fromEntries(
        Object.values(s.splits)
          .map((v) => [name("s", v.id), { w: name("w", v.windowId), panes: splitTabIdsOf(v).map(tab) }])
          .sort(([a], [b]) => a.localeCompare(b, "en", { numeric: true })),
      );
      const profiles = s.profileOrder.map((p) => ({ id: name("p", p), shareTopApps: !!s.profiles[p]?.shareTopApps }));
      return { profiles, windows, tabs, groups, splits };
    }

    const tabsOf = (list) => (list ?? []).map((l) => idOf("t", l)).filter((id) => id && S().tabs[id]);
    const inWindowOrder = (list) => {
      const at = position(S());
      return [...list].sort((a, b) => (at.get(a) ?? Infinity) - (at.get(b) ?? Infinity));
    };

    function apply(op) {
      const s = S();
      const w = idOf("w", op.w);
      const t = idOf("t", op.t);
      const g = idOf("g", op.g);
      const p = idOf("p", op.p);
      const hasW = w && s.windows[w];
      const hasT = t && s.tabs[t];
      const hasG = g && s.groups[g];
      const hasP = p && s.profiles[p];
      switch (op.op) {
        case "openWindow":
          S().createWindow({ url: op.url, profileId: newWindowProfile(s, focusedWindowOf(s)) });
          return "ok";
        case "closeWindow":
          if (!hasW) return "skip";
          S().closeWindow(w);
          return "ok";
        case "newTab": {
          if (!hasW) return "skip";
          const opener = idOf("t", op.opener);
          S().newTab(w, { ...(op.url ? { url: op.url } : {}), background: !!op.bg, ...(opener && s.tabs[opener] ? { openerId: opener } : {}) });
          return "ok";
        }
        case "activate":
          if (!hasT) return "skip";
          S().activate(t);
          return "ok";
        case "navigate":
          if (!hasT) return "skip";
          S().navigate(t, op.url);
          if (useLifecycle.getState().discarded[t]) {
            const { [t]: _, ...kept } = useLifecycle.getState().discarded;
            useLifecycle.setState({ discarded: kept });
          }
          return "ok";
        case "close": {
          if (!hasT) return "skip";
          const win = s.windows[s.tabs[t].windowId];
          if (win && lastTabOfWindow(s, t) && !leavesEmptyWindow(s, t)) S().closeWindow(win.id);
          else S().closeTab(t);
          return "ok";
        }
        case "pin":
          if (!hasT) return "skip";
          if ((s.tabs[t].pin ? (s.tabs[t].pin.as === "row" ? "row" : "tile") : null) === (op.as ?? null)) return "skip";
          S().pinTabs([t], op.as != null, op.as === "row");
          return "ok";
        case "shareTopApps":
          if (!hasP) return "skip";
          S().updateProfile(p, { shareTopApps: op.on ? true : undefined });
          return "ok";
        case "group": {
          const ts = tabsOf(op.ts);
          if (!ts.length) return "skip";
          S().groupTabs(ts, { name: "", pinned: !!op.pinned });
          return "ok";
        }
        case "groupInside": {
          const ts = tabsOf(op.ts);
          if (!hasG || !ts.length) return "skip";
          S().groupTabs(ts, { name: "", pinned: false });
          return "ok";
        }
        case "newNestedGroup":
          if (!hasG) return "skip";
          S().newNestedGroup(g);
          return "ok";
        case "nestGroup": {
          if (!hasG) return "skip";
          const parent = idOf("g", op.parent);
          const before = idOf("t", op.before);
          const placement = { pinned: !!op.pinned, beforeId: before && s.tabs[before] ? before : null, parentId: parent && s.groups[parent] ? parent : null };
          if (op.parent && !placement.parentId) return "skip";
          if (op.before && !placement.beforeId) return "skip";
          if (!canMoveGroup(s.groups, g, placement)) return "skip";
          S().moveGroup(g, placement);
          return "ok";
        }
        case "addToGroup": {
          const ts = tabsOf(op.ts);
          if (!hasG || !ts.length) return "skip";
          S().addTabsToGroup(g, ts);
          return "ok";
        }
        case "leaveGroup": {
          const ts = tabsOf(op.ts);
          if (!ts.length) return "skip";
          S().removeTabsFromGroup(ts);
          return "ok";
        }
        case "ungroup":
          if (!hasG) return "skip";
          S().ungroup(g);
          return "ok";
        case "collapse":
          if (!hasG) return "skip";
          S().updateGroup(g, { collapsed: !!op.on });
          return "ok";
        case "pinGroup":
          if (!hasG) return "skip";
          S().updateGroup(g, { pinned: !!op.on });
          return "ok";
        case "closeGroup":
          if (!hasG) return "skip";
          S().closeGroup(g);
          return "ok";
        case "split": {
          const ts = tabsOf(op.ts);
          if (ts.length < 2) return "skip";
          S().createSplit(ts, "horizontal");
          return "ok";
        }
        case "unsplit": {
          const id = idOf("s", op.s);
          if (!id || !s.splits[id]) return "skip";
          S().separateSplit(id);
          return "ok";
        }
        case "leaveSplit":
          if (!hasT) return "skip";
          S().removeTabFromSplit(t);
          return "ok";
        case "moveTabs": {
          const ts = inWindowOrder(tabsOf(op.ts));
          const before = idOf("t", op.before);
          if (!ts.length || ts.includes(before) || ts.some((id) => splitOf(s, id)) || !movable(s, ts, before)) return "skip";
          S().placeTabs(ts, { pinned: false, beforeId: before ?? null });
          return "ok";
        }
        case "dropInProfile": {
          const ts = inWindowOrder(tabsOf(op.ts));
          if (!ts.length || !hasP || s.tabs[ts[0]].profileId === p) return "skip";
          const before = idOf("t", op.before);
          if (ts.includes(before)) return "skip";
          const beforeId = before && s.tabs[before] ? before : null;
          const spot =
            op.lane === "row"
              ? { zone: "pinnedRows", beforeId }
              : op.lane === "tile"
                ? { zone: "tiles", beforeId }
                : op.lane === "group" && hasG
                  ? { zone: "group", groupId: g, beforeId }
                  : { zone: "list", beforeId };
          if (op.lane === "group" && !hasG) return "skip";
          S().dropTabsInProfile(ts, p, resolveDrop(s, { kind: "tab" }, spot));
          return "ok";
        }
        case "moveToProfile":
          if (!hasT || !hasP) return "skip";
          S().moveTabToProfile(t, p);
          return "ok";
        case "createProfile":
          S().createProfile({ name: op.name ?? "P" });
          return "ok";
        case "switchProfile":
          if (!hasW || !hasP) return "skip";
          S().switchProfile(w, p);
          return "ok";
        case "live":
          if (!hasT) return "skip";
          S().updateTab(t, { liveItem: { folderId: op.folder, itemId: `item-${op.t}` } });
          return "ok";
        case "unlive":
          if (!hasT) return "skip";
          S().updateTab(t, { liveItem: undefined });
          return "ok";
        case "sleep": {
          if (!hasT) return "skip";
          if (visibleWith(s, t)) return "ok";
          if (model.inPinnedContainer(s, t)) {
            S().closeTabs([t]);
            return "ok";
          }
          useLifecycle.setState({ discarded: { ...useLifecycle.getState().discarded, [t]: true } });
          return "ok";
        }
        case "next":
        case "prev":
          if (!hasW) return "skip";
          S().cycle(w, op.op === "next" ? 1 : -1);
          return "ok";
        case "selectTab": {
          if (!hasW) return "skip";
          const rows = numberedTabs(s, w);
          const id = op.n === "last" ? rows.at(-1) : rows[op.n - 1];
          if (id) S().activate(id);
          return "ok";
        }
        default:
          throw new Error(`unmapped op ${op.op}`);
      }
    }

    function movable(s, ts, before) {
      const first = s.tabs[ts[0]];
      const listTab = (id) => {
        const tab = s.tabs[id];
        return !!tab && tab.windowId === first.windowId && tab.profileId === first.profileId && !tab.pin && !innermostGroupOf(s.groups, id);
      };
      return ts.every(listTab) && (before == null || listTab(before));
    }

    function start() {
      useLifecycle.setState({ discarded: {} });
      clock = T0;
      S().hydrate({});
      S().createWindow({ url: START_URL });
      relabel();
    }

    function step(op, index) {
      clock = T0 + (index + 1) * 1000;
      let status;
      try {
        status = apply(op);
      } catch (error) {
        status = `error:${error?.message ?? error}`;
      }
      wake();
      relabel();
      return status;
    }

    const labelsNow = () => {
      const live = Object.fromEntries(KINDS.map((k) => [k, [...ids[k].keys()].filter((l) => exists(k, ids[k].get(l)))]));
      const s = S();
      live.members = Object.fromEntries([...ids.g.keys()].filter((l) => s.groups[ids.g.get(l)]).map((l) => [l, s.groups[ids.g.get(l)].tabIds.map((id) => labels.t.get(id)).filter(Boolean)]));
      live.byWindow = s.windowOrder.filter((w) => s.windows[w]).map((w) => s.windows[w].tabIds.map((id) => labels.t.get(id)).filter(Boolean));
      return live;
    };
    function settle() {
      wake();
      relabel();
    }

    return { start, step, project, labels: labelsNow, settle, idOf, nameOf: name, state: S };
  }

  function exists(kind, id) {
    const s = S();
    if (kind === "w") return !!s.windows[id];
    if (kind === "t") return !!s.tabs[id];
    if (kind === "g") return !!s.groups[id];
    if (kind === "s") return !!s.splits[id];
    return !!s.profiles[id];
  }

  function run(ops) {
    const sess = session();
    sess.start();
    const steps = [{ op: "start", status: "ok", proj: sess.project() }];
    ops.forEach((op, i) => {
      const status = sess.step(op, i);
      steps.push({ op: op.op, status, proj: sess.project() });
    });
    return steps;
  }

  return { run, session, restoreClock: () => (Date.now = realNow), at };
}
