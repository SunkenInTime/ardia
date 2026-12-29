import { afterAll, beforeAll, describe, expect, setDefaultTimeout, test } from "bun:test";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import "./libc-loaded.ts";
import { Cancelled, withSignal } from "../src/browse/cdp/cancel.ts";
import { BrowseError } from "../src/browse/daemon-errors.ts";
import { browseDir, closeFd } from "../src/browse/paths.ts";
import { frontFor } from "../src/browse/commands/core.ts";
import { Ctx } from "../src/browse/commands/ctx.ts";
import { Input } from "../src/browse/input/input.ts";
import { comeForward, Front, keepShown, notePressing, passFront, withFront } from "../src/browse/state/front.ts";
import type { Page } from "../src/browse/state/page.ts";
import { FakeBrowser, stateWith } from "./m3/core-helpers.ts";
import { PROGRAM } from "./m3/daemon-helpers.ts";
import { browserPath, type Place, Rig } from "./old-calls/rig.ts";
import { type OneWindow, oneWindow } from "./one-window.ts";

setDefaultTimeout(60_000);

const tick = (ms = 2) => Bun.sleep(ms);

describe("sessions that show their tabs take turns in front", () => {
  let root: string;
  let dir: number;
  let window: { front: string };

  beforeAll(() => {
    root = fs.mkdtempSync(path.join(os.tmpdir(), "ardia-front-"));
    dir = browseDir(root);
  });

  afterAll(() => {
    closeFd(dir);
    fs.rmSync(root, { recursive: true, force: true });
  });

  const tab = (targetId: string, shownAt = 0) => {
    const page = { targetId, shownAt, hidden: async () => page.shownAt === 0 && window.front !== targetId };
    return page as unknown as Page;
  };
  const session = (all = true) =>
    new Front(all, dir, async (page) => {
      await tick();
      window.front = page.targetId;
    });

  async function press(front: Front, page: Page, seen: string[]): Promise<void> {
    await withFront(front, async () => {
      if (!(await comeForward(page))) throw new Error("not shown");
      for (let step = 0; step < 3; step += 1) {
        await tick();
        seen.push(window.front === page.targetId ? "front" : `behind ${window.front}`);
      }
    });
  }

  test("three sessions and two tabs of one session never take the front from each other", async () => {
    window = { front: "USER" };
    const seen: string[] = [];
    const work: Promise<void>[] = [];
    for (const name of ["A", "B", "C"]) {
      const front = session();
      for (const each of ["1", "2"]) {
        const page = tab(name + each);
        work.push((async () => { for (let round = 0; round < 4; round += 1) await press(front, page, seen); })());
      }
    }
    await Promise.all(work);
    expect(seen).toEqual(new Array(72).fill("front"));
  });

  test("a held button keeps the front until it is let go or the run ends", async () => {
    window = { front: "USER" };
    const mine = session();
    const page = tab("MINE");
    await withFront(mine, async () => {
      await comeForward(page);
      notePressing(page, true);
    });
    let theirs = false;
    const waiting = withFront(session(), async () => {
      await comeForward(tab("THEIRS"));
      theirs = true;
    });
    await tick(80);
    expect([theirs, window.front]).toEqual([false, "MINE"]);
    mine.close();
    await waiting;
    expect(window.front).toBe("THEIRS");
  });

  test("the front is passed on once the input is done, and one that stops waiting blocks nobody", async () => {
    window = { front: "USER" };
    const mine = session();
    let finish: () => void = () => {};
    const settling = withFront(mine, async () => {
      await comeForward(tab("MINE"));
      passFront();
      await new Promise<void>((resolve) => (finish = resolve));
    });
    const asked = performance.now();
    await press(session(), tab("NEXT"), []);
    expect(performance.now() - asked).toBeLessThan(5000);
    finish();
    await settling;
    let letGo: () => void = () => {};
    const holding = withFront(mine, async () => {
      await comeForward(tab("MINE"));
      await new Promise<void>((resolve) => (letGo = resolve));
    });
    await tick(20);
    const stop = new AbortController();
    const given = withSignal(stop.signal, () => press(mine, tab("GIVEN-UP"), []));
    const after = press(mine, tab("AFTER"), []);
    stop.abort();
    await expect(given).rejects.toBeInstanceOf(Cancelled);
    letGo();
    await holding;
    await after;
    expect(window.front).toBe("AFTER");
  });

  test("a tab that was seen in front a moment ago is looked at again", async () => {
    window = { front: "OTHER" };
    const still = new Front(true, dir, async () => {});
    await withFront(still, async () => expect(await comeForward(tab("SEEN", 1))).toBe(false));
  });

  test("a tab that closes with a key held down gives the front back at once", async () => {
    window = { front: "USER" };
    const mine = session();
    await withFront(mine, async () => {
      await comeForward(tab("MINE"));
      notePressing(tab("MINE"), true);
    });
    mine.letGo("MINE");
    const asked = performance.now();
    await press(session(), tab("NEXT"), []);
    expect(performance.now() - asked).toBeLessThan(5000);
    let finish: () => void = () => {};
    const using = withFront(mine, async () => {
      await comeForward(tab("ONE"));
      notePressing(tab("GONE"), true);
      mine.letGo("GONE");
      await new Promise<void>((resolve) => (finish = resolve));
    });
    await tick(20);
    const other = press(session(), tab("TWO"), []);
    await tick(60);
    expect(window.front).toBe("ONE");
    finish();
    await Promise.all([using, other]);
    expect(window.front).toBe("TWO");
  });

  test("a page that calls itself visible behind another tab still comes to the front", async () => {
    let active = false;
    const browser = new FakeBrowser((method, params) => {
      if (method === "Target.activateTarget") active = true;
      if (method === "Runtime.callFunctionOn") return { result: { type: "boolean", value: false } };
      if (method === "Target.getTargets" && params["filter"] !== undefined) return { targetInfos: [{ type: "tab", url: "http://127.0.0.1/page.html", embedderData: { tabActive: active } }] };
      return undefined;
    });
    const state = stateWith(browser);
    state.current = "TARGET";
    const page = await state.page();
    const activations = () => browser.methods().filter((method) => method === "Target.activateTarget").length;
    const front = frontFor(new Ctx(state, { show: true }, "/", {}, null, "click"));
    await withFront(front, async () => expect(await comeForward(page)).toBe(true));
    expect(activations()).toBe(1);
    await withFront(front, async () => expect(await comeForward(page)).toBe(true));
    expect(activations()).toBe(1);
  });

  test("a held key is let go when its tab can't come forward", async () => {
    const sent: string[] = [];
    const page = { targetId: "HELD", shownAt: 0, hidden: async () => true, send: async (method: string, params: { type: string }) => void sent.push(`${method} ${params.type}`) } as unknown as Page;
    const input = new Input(page);
    input.heldKeys.set("Shift", { key: "Shift", code: "ShiftLeft" });
    const front = new Front(true, dir, async () => {
      throw new Cancelled();
    });
    await expect(withFront(front, () => input.gesture("keyup", async () => undefined, { keepHeld: true }))).rejects.toBeInstanceOf(Cancelled);
    expect([sent, input.holding]).toEqual([["Input.dispatchKeyEvent keyUp"], false]);
  });

  test("without --show only a tab that was shown by name comes forward", async () => {
    window = { front: "USER" };
    const front = session(false);
    const page = tab("ASKED");
    await withFront(front, async () => {
      expect(await comeForward(page)).toBe(false);
      keepShown(page);
      expect(await comeForward(tab("OTHER"))).toBe(false);
    });
    expect(window.front).toBe("USER");
    await withFront(front, async () => expect(await comeForward(page)).toBe(true));
    expect(window.front).toBe("ASKED");
    expect(await comeForward(tab("OUTSIDE"))).toBe(false);
  });

  test("a tab Ardia won't show is asked for once per command and then reported as hidden", async () => {
    window = { front: "USER" };
    let asked = 0;
    const front = new Front(true, dir, async () => {
      asked += 1;
      throw new BrowseError("Ardia didn't show the tab");
    });
    await withFront(front, async () => {
      expect(await comeForward(tab("STUCK"))).toBe(false);
      expect(await comeForward(tab("STUCK"))).toBe(false);
    });
    expect(asked).toBe(1);
  });
});

const chrome = browserPath();

describe.skipIf(chrome === undefined)("a real browser whose window shows one tab at a time", () => {
  let rig: Rig;
  let place: Place;
  let window: OneWindow;
  let site: ReturnType<typeof Bun.serve>;
  const asked = new Map<string, () => void>();
  const url = (name: string) => `http://127.0.0.1:${site.port}/${name}`;
  const browse = (session: string, words: string[], source?: string) => rig.run(PROGRAM, ["browse", "--port", String(window.port), "--session", session, ...words], place, source);

  beforeAll(async () => {
    rig = await Rig.open(chrome as string);
    place = await rig.place("front", "plain");
    window = oneWindow(place.port);
    site = Bun.serve({
      port: 0,
      hostname: "127.0.0.1",
      fetch(request) {
        const at = new URL(request.url).pathname;
        asked.get(at)?.();
        return new Response(`<!doctype html><title>${at}</title><button id=b onclick="this.textContent=Number(this.textContent)+1">0</button><input id=i>`, { headers: { "content-type": "text/html" } });
      },
    });
  });

  afterAll(async () => {
    await Promise.all(["a", "b", "c", "d"].map((session) => browse(session, ["close"]).catch(() => undefined)));
    window?.stop();
    await place?.done();
    site?.stop(true);
    rig?.close();
  });

  async function value(session: string, words: string[], source: string): Promise<unknown> {
    const answer = await browse(session, ["script", "--json", ...words], source);
    expect({ exit: answer.exit, err: answer.err, out: answer.exit === 0 ? "" : answer.out }).toEqual({ exit: 0, err: "", out: "" });
    return (JSON.parse(answer.out) as { data: { value: unknown } }).data.value;
  }

  const USE = "const use = async (p) => { await p.click('#b'); await p.click('#i'); await p.keyboard.type('hey'); return await p.locator('#b').text() + await p.evaluate(() => document.querySelector('#i').value); };";
  const SEEN = "(p) => p.evaluate(() => document.visibilityState)";

  test("tabs that parallel sessions open and attach get every click and key", async () => {
    await browse("d", ["open", url("d")]);
    const answers = await Promise.all([
      value("a", ["--show"], `${USE} const out = []; for (let i = 0; i < 2; i++) out.push(await withTab('${url("a")}' + i, use)); return out;`),
      value("b", ["--show"], `${USE} return await withTabs(['${url("b1")}', '${url("b2")}'], (pages) => Promise.all(pages.map(use)));`),
      value("c", ["--show"], `${USE} return [await use(await openTab('${url("c")}', { background: true }))];`),
      value("d", ["--show"], `${USE} return [await use(await attachTab('${url("d")}'))];`),
    ]);
    expect(answers).toEqual([["1hey", "1hey"], ["1hey", "1hey"], ["1hey"], ["1hey"]]);
    expect(window.lostInput).toEqual([]);
  });

  test("a tab is in front as soon as a script with --show opened or attached it", async () => {
    expect(await value("a", ["--show"], `return await withTab('${url("one")}', ${SEEN});`)).toBe("visible");
    const order = `const seen = ${SEEN}; const old = await openTab('${url("old")}'); const other = await openTab('${url("other")}'); const before = await seen(old); const same = await attachTab('${url("old")}'); return [before, await seen(same), await seen(other)];`;
    expect(await value("a", ["--show"], order)).toEqual(["hidden", "visible", "hidden"]);
  });

  test("show: true does it for one tab, and without it a tab stays in the background", async () => {
    const source = (options: string) => `return await withTab('${url("one")}', async (p) => { const seen = await (${SEEN})(p); await p.click('#b'); return seen + await p.locator('#b').text(); }, ${options});`;
    expect(await value("a", [], source("{ show: true }"))).toBe("visible1");
    const hidden = await browse("a", ["script", "--json"], source("{}"));
    expect([hidden.exit, hidden.out.includes("tab_hidden")]).toEqual([1, true]);
  });

  test("a tab a script closes with a key held down doesn't keep the front until the script ends", async () => {
    const closed = new Promise<void>((resolve) => asked.set("/closed", resolve));
    const ended: string[] = [];
    const holding = value("a", ["--show"], `const p = await openTab('${url("held")}'); await p.keyboard.down('Shift'); await closeTab(p); await openTab('${url("closed")}'); await sleep(10000); return 1;`).then(() => ended.push("a"));
    await closed;
    expect(await value("b", ["--show"], `${USE} return await withTab('${url("free")}', use);`)).toBe("1hey");
    ended.push("b");
    await holding;
    expect(ended).toEqual(["b", "a"]);
  });

  test("a batch and a single command with --show bring their tab forward too", async () => {
    await browse("a", ["open", url("batch")]);
    await browse("b", ["open", url("front"), "--show"]);
    const clicked = await browse("a", ["--show", "click", "#b"]);
    expect([clicked.exit, clicked.err]).toEqual([0, ""]);
    await browse("b", ["open", url("front"), "--show"]);
    const both = await browse("a", ["--show", "batch", "click #b", "get text #b"]);
    expect([both.exit, both.err]).toEqual([0, ""]);
    expect(both.out).toContain("2");
    expect(window.lostInput).toEqual([]);
  });
});
