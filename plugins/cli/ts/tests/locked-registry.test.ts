import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import "./libc-loaded.ts";
import { dispatch } from "../src/browse/commands/all.ts";
import { Ctx } from "../src/browse/commands/ctx.ts";
import { browseDir, closeFd, takeLock } from "../src/browse/paths.ts";
import { LOCK, lockBusy, Registry } from "../src/browse/state/registry.ts";
import { State } from "../src/browse/state/state.ts";
import { drain } from "../src/browse/state/temptabs.ts";
import { FakeBrowser } from "./m3/core-helpers.ts";

const INSTANCE = "instance";

describe("a tab registry another process keeps locked", () => {
  let root: string;
  let dir: number;
  let held: number[];

  beforeEach(() => {
    root = fs.mkdtempSync(path.join(os.tmpdir(), "ardia-locked-"));
    dir = browseDir(root);
    held = [];
  });

  afterEach(() => {
    for (const lock of held.splice(0)) closeFd(lock);
    closeFd(dir);
    fs.rmSync(root, { recursive: true, force: true });
  });

  function hold(name = LOCK): void {
    held.push(takeLock(name, dir) as number);
  }

  function free(): void {
    closeFd(held.pop() as number);
  }

  function session(key: string): Registry {
    hold(`${key}.lock`);
    const registry = new Registry(dir, key, key);
    registry.lockSeconds = 0.02;
    return registry;
  }

  function stored(): { using: Record<string, { target: string }>; closing: Record<string, unknown>; opened: Record<string, { key?: string }> } {
    const file = fs.readdirSync(path.join(root, "Browse")).find((name) => /^tabs-.*\.json$/u.test(name)) as string;
    return JSON.parse(fs.readFileSync(path.join(root, "Browse", file), "utf8"));
  }

  async function until(done: () => boolean): Promise<void> {
    const deadline = performance.now() + 5000;
    while (!done() && performance.now() < deadline) await Bun.sleep(20);
    expect(done()).toBe(true);
  }

  test("gets the session's tab as soon as the lock is free, so nobody else closes that tab", async () => {
    const [mine, other] = [session("mine"), session("other")];
    mine.noteUsing(INSTANCE, "FAILED");
    hold();
    mine.noteUsingSurely(INSTANCE, "BACK");
    await Bun.sleep(700);
    expect(stored().using["mine"]?.target).toBe("FAILED");
    free();
    await until(() => stored().using["mine"]?.target === "BACK");
    expect(other.reserveClose(INSTANCE, "BACK")).toBe(false);
    expect(other.reserveClose(INSTANCE, "FAILED")).toBe(true);
  });

  test("a tab picked after that isn't overwritten by the older one", async () => {
    const mine = session("mine");
    mine.noteUsing(INSTANCE, "FAILED");
    hold();
    mine.noteUsingSurely(INSTANCE, "BACK");
    free();
    mine.noteUsing(INSTANCE, "PICKED");
    await Bun.sleep(700);
    expect(stored().using["mine"]?.target).toBe("PICKED");
  });

  test("a close that failed can be tried again at once", () => {
    const mine = session("mine");
    expect(mine.reserveClose(INSTANCE, "TAB")).toBe(true);
    hold();
    mine.releaseClose(INSTANCE, "TAB");
    free();
    expect(mine.reserveClose(INSTANCE, "TAB")).toBe(true);
  });

  test("a close that worked isn't reported as failed, and is written down later", async () => {
    const mine = session("mine");
    mine.noteOpened(INSTANCE, "TAB");
    mine.reserveClose(INSTANCE, "TAB");
    hold();
    mine.finishClose(INSTANCE, "TAB");
    free();
    await until(() => stored().opened["TAB"] === undefined && stored().closing["TAB"] === undefined);
  });

  function state(browser: FakeBrowser): State {
    hold("mine.lock");
    const made = new State({ session: "mine", key: "mine", browseFd: dir, noAutoDialog: false, pinTab: false }, () => Promise.reject(new Error("unused")));
    made.browser = browser as never;
    made.instance = INSTANCE;
    made.endpoint = { ws: "ws://127.0.0.1:1/devtools/browser/x", source: "--port 1", explicit: true, active: null, instance: INSTANCE };
    made.targetInfos = new Map([["TARGET", { targetId: "TARGET", type: "page", url: "http://127.0.0.1/page.html", title: "Page" }]]);
    made.registry.lockSeconds = 0.02;
    return made;
  }

  test("a failed new tab keeps the page's error, and the session is on its old tab for everyone", async () => {
    const made = state(
      new FakeBrowser((method) => {
        if (method === "Target.createTarget") return { targetId: "MADE" };
        if (method !== "Page.navigate") return undefined;
        hold();
        return { errorText: "net::ERR_CONNECTION_REFUSED" };
      }),
    );
    made.current = "TARGET";
    await expect(dispatch(new Ctx(made, {}, "/", {}, null, "window"), "window", ["new", "http://127.0.0.1/next.html"])).rejects.toThrow("ERR_CONNECTION_REFUSED");
    expect(made.current).toBe("TARGET");
    expect(stored().using["mine"]?.target).toBe("MADE");
    made.mustCloseTask?.stop.abort();
    free();
    await until(() => stored().using["mine"]?.target === "TARGET");
  });

  test("tabs still waiting to be closed at shutdown are left to the next session", async () => {
    const made = state(new FakeBrowser());
    for (const target of ["ONE", "TWO"]) {
      made.mustClose.add(target);
      made.reservedCloses?.add(target);
    }
    const reserve = made.registry.reserveClose.bind(made.registry);
    made.registry.reserveClose = (instance, target) => {
      hold();
      try {
        return reserve(instance, target);
      } finally {
        free();
      }
    };
    await drain(made);
    expect(made.registry.temporaries(INSTANCE).sort()).toEqual(["ONE", "TWO"]);
    expect(made.mustClose.size).toBe(0);
  });

  for (const when of ["free", "locked until the shutdown ends"] as const) {
    test(`a tab another session uses isn't left for closing by a session that ends (registry ${when})`, async () => {
      const made = state(new FakeBrowser());
      const other = session("other");
      for (const target of ["SHARED", "MINE"]) {
        made.registry.noteOpened(INSTANCE, target);
        made.mustClose.add(target);
        made.reservedCloses?.add(target);
      }
      other.noteUsing(INSTANCE, "SHARED");
      if (when !== "free") hold();
      made.browser = null;
      await drain(made);
      if (when !== "free") free();
      made.registry.forget();
      expect(made.registry.temporaries(INSTANCE)).toEqual(["MINE"]);
      other.noteUsing(INSTANCE, "SHARED");
      expect(() => other.noteUsing(INSTANCE, "MINE")).toThrow("will close it");
      other.noteUsing(INSTANCE, "SHARED");
      expect(other.adoptOwned(INSTANCE)).toEqual(["SHARED"]);
    });
  }

  test("a tab in use changes hands in one step, whoever its record names", async () => {
    const made = state(new FakeBrowser());
    const [other, owner] = [session("other"), session("owner")];
    made.registry.noteOpened(INSTANCE, "MADE");
    owner.noteOpened(INSTANCE, "OWNED");
    for (const target of ["MADE", "LATE", "OWNED"]) {
      made.mustClose.clear();
      made.mustClose.add(target);
      made.reservedCloses?.add(target);
      other.noteUsing(INSTANCE, target);
      await drain(made);
      other.noteUsing(INSTANCE, null);
    }
    made.registry.forget();
    expect(Object.entries(stored().opened).map(([target, one]) => [target, one.key])).toEqual([["MADE", "other"], ["OWNED", "owner"], ["LATE", "other"]]);
  });

  test("a lock that frees up only at the very end of the shutdown still gets them written down", async () => {
    const made = state(new FakeBrowser());
    made.browser = null;
    for (const target of ["ONE", "TWO"]) made.mustClose.add(target);
    made.registry.noteUsing(INSTANCE, "TARGET");
    hold();
    await drain(made);
    expect(stored().opened).toEqual({});
    free();
    made.registry.forget();
    expect(Object.keys(stored().opened).sort()).toEqual(["ONE", "TWO"]);
    expect(stored().using).toEqual({});
  });

  test("only the lock itself counts as busy", () => {
    expect(lockBusy(new Error("lock_busy"))).toBe(false);
  });
});
