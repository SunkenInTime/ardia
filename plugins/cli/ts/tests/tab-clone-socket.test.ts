import { afterAll, expect, test } from "bun:test";
import fs from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import "./libc-loaded.ts";
import { dispatch } from "../src/browse/commands/all.ts";
import { Ctx } from "../src/browse/commands/ctx.ts";
import { CLONE_WAIT, copyTarget } from "../src/browse/commands/tabs.ts";
import { Cancelled, withSignal } from "../src/browse/cdp/cancel.ts";
import { BrowseError, CdpError, CdpTimeout } from "../src/browse/daemon-errors.ts";
import { appTabMap } from "../src/browse/state/apptabs.ts";
import { State } from "../src/browse/state/state.ts";
import { FakeBrowser, frameTree } from "./m3/core-helpers.ts";

const SOURCE = "T-SOURCE";
const COPY = "T-COPY";
const dirs: string[] = [];
const servers: net.Server[] = [];

afterAll(() => {
  for (const server of servers) server.close();
  for (const dir of dirs) fs.rmSync(dir, { recursive: true, force: true });
});

type Call = { method: string; params: Record<string, unknown> | undefined };

async function controlServer(handler: (method: string, params: Record<string, unknown> | undefined) => unknown): Promise<{ dir: string; calls: Call[]; firstDisconnect: Promise<void> }> {
  const dir = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), "ardia-clone-ctrl-")));
  dirs.push(dir);
  const calls: Call[] = [];
  const server = net.createServer((socket) => {
    let buffer = "";
    socket.on("error", () => {});
    socket.on("data", (chunk) => {
      buffer += chunk.toString("utf8");
      for (let at = buffer.indexOf("\n"); at >= 0; at = buffer.indexOf("\n")) {
        const message = JSON.parse(buffer.slice(0, at)) as { id: number; method: string; params?: Record<string, unknown> };
        buffer = buffer.slice(at + 1);
        calls.push({ method: message.method, params: message.params });
        if (message.method === "hello") handler("hello", undefined);
        const result = message.method === "hello" ? { app: "Ardia", version: "0.2.53", protocol: 4 } : handler(message.method, message.params);
        const answer = (value: unknown) => socket.write(`${JSON.stringify({ id: message.id, result: value })}\n`);
        if (result instanceof Promise) void result.then(answer);
        else answer(result);
      }
    });
  });
  const firstDisconnect = new Promise<void>((resolve) => server.once("connection", (socket) => socket.once("close", () => resolve())));
  await new Promise<void>((resolve) => server.listen(path.join(dir, "ArdiaControl.sock"), resolve));
  servers.push(server);
  return { dir, calls, firstDisconnect };
}

function stateWith(browser: FakeBrowser, dataDir: string): State {
  const endpoint = { ws: "ws://fake", source: "ARDIA_PORT=9222", explicit: true, active: null, instance: "inst" };
  const state = new State(
    { session: "s-clone", key: "k1", owner: "k1", browseFd: null, dataDir, dataRoot: null, noAutoDialog: true, pinTab: false },
    async () => endpoint,
  );
  state.browser = browser as unknown as State["browser"];
  state.endpoint = endpoint;
  state.instance = "inst";
  state.current = SOURCE;
  state.hadTab = true;
  state.targetInfos.set(SOURCE, { targetId: SOURCE, type: "page", url: "https://mail.test/", title: "Mail" });
  return state;
}

function browserWith(targets: string[]): FakeBrowser {
  return new FakeBrowser((method) => {
    if (method === "Target.getTargets") return { targetInfos: targets.map((targetId) => ({ targetId, type: "page", url: "https://mail.test/", title: "Mail" })) };
    if (method === "Target.closeTarget") return { success: true };
    return undefined;
  });
}

const CLONED = { tabId: "tab-2", windowId: "w-1", url: "https://mail.test/", title: "Mail", background: true, sourceTabId: "tab-1", preserved: true, session: "cli-k1", untilDisconnect: false };

async function run(state: State, argv: string[]) {
  return dispatch(new Ctx(state, { no_changes: true }, "/", {}, null, "tab"), "tab", argv);
}

test("a paired copy becomes the session's own tab, so tab close and cleanup treat it as opened here", async () => {
  const { dir, calls } = await controlServer((method) => {
    if (method === "tabs.clone") return CLONED;
    if (method === "windows") return [{ id: "w-1", tabs: [{ id: "tab-1", targetId: SOURCE }, { id: "tab-2", targetId: COPY }] }];
    return {};
  });
  const state = stateWith(browserWith([SOURCE, COPY]), dir);
  const result = await run(state, ["clone"]);
  expect(calls.find((call) => call.method === "tabs.clone")?.params).toEqual({ background: true, preserveState: true, session: "cli-k1" });
  expect(state.current).toBe(COPY);
  expect(state.opened.has(COPY)).toBe(true);
  expect(state.created.has(COPY)).toBe(true);
  expect(state.opened.has(SOURCE)).toBe(false);
  expect((result.data as Record<string, unknown>)["targetId"]).toBe(COPY);
  const closed = await run(state, ["close"]);
  expect((closed.data as Record<string, unknown>)["targetId"]).toBe(COPY);
  const borrowed = await run(state, ["close", SOURCE]).then(
    () => null,
    (thrown: unknown) => thrown,
  );
  expect((borrowed as BrowseError).code).toBe("borrowed_tab");
});

test("a copy this session can't reach is closed and reported as a failure, leaving the session where it was", async () => {
  const { dir, calls } = await controlServer((method) => {
    if (method === "tabs.clone") return CLONED;
    if (method === "windows") return [{ id: "w-1", tabs: [{ id: "tab-1", targetId: SOURCE }] }];
    if (method === "tabs.closeClone") return { tab: "tab-2", closed: true };
    return {};
  });
  const state = stateWith(browserWith([SOURCE]), dir);
  const error = await run(state, ["clone"]).then(
    () => null,
    (thrown: unknown) => thrown,
  );
  expect(error).toBeInstanceOf(BrowseError);
  expect((error as BrowseError).code).toBe("tab_clone_unpaired");
  expect((error as BrowseError).text).toContain("so the copy was closed");
  expect(calls.find((call) => call.method === "tabs.closeClone")?.params).toEqual({ tab: "tab-2", session: "cli-k1" });
  expect(state.current).toBe(SOURCE);
  expect(state.opened.size).toBe(0);
}, 15_000);

type Copy = { targetId: string | null; url?: string } | "unanswered" | null;

async function waitFor(copyAt: (seconds: number) => Copy, options: { preserved?: boolean; timeout?: number; driveable?: boolean } = {}) {
  let clock = 0;
  const { dir } = await controlServer((method) => {
    if (method !== "windows") return {};
    const copy = copyAt(clock);
    if (copy === "unanswered") {
      clock += 6;
      return null;
    }
    return [{ id: "w-1", tabs: [{ id: "tab-1", targetId: SOURCE }, ...(copy === null ? [] : [{ id: "tab-2", ...copy }])] }];
  });
  const state = stateWith(browserWith(options.driveable === false ? [SOURCE] : [SOURCE, COPY]), dir);
  return copyTarget(state, "tab-2", {
    preserved: options.preserved ?? false,
    timeout: options.timeout ?? 25,
    now: () => clock,
    pause: async (seconds) => {
      clock += Math.max(seconds, 0.5);
    },
  });
}

test("a copy that loads its page itself is waited for as long as the command may take", async () => {
  const arrived = await waitFor((at) => ({ targetId: at < 10 ? null : COPY }));
  expect(arrived).toEqual({ target: COPY, waited: 10, loading: false });
  const never = await waitFor(() => ({ targetId: null }), { timeout: 12 });
  expect(never).toEqual({ target: null, waited: 12, loading: true });
});

test("a copy with nothing left to load gets three seconds", async () => {
  expect(await waitFor((at) => ({ targetId: at < 10 ? null : COPY }), { preserved: true })).toEqual({ target: null, waited: CLONE_WAIT, loading: false });
  expect(await waitFor((at) => ({ targetId: at < 2 ? null : COPY }), { preserved: true, timeout: 1 })).toMatchObject({ target: COPY, waited: 2 });
  expect(await waitFor(() => null)).toEqual({ target: null, waited: CLONE_WAIT, loading: false });
  const failed = await waitFor(() => ({ targetId: null, url: "chrome-error://chromewebdata/" }));
  expect(failed).toEqual({ target: null, waited: CLONE_WAIT, loading: false });
  expect(await waitFor((at) => (at < 5 ? { targetId: null } : null))).toMatchObject({ target: null, waited: 4.5 + CLONE_WAIT });
  expect(await waitFor((at) => ({ targetId: at < 5 ? null : COPY }), { driveable: false })).toMatchObject({ target: null, waited: 4.5 + CLONE_WAIT });
});

test("the answer says that the page never came, after the time a page gets", async () => {
  const { dir, calls } = await controlServer((method) => {
    if (method === "tabs.clone") return { ...CLONED, preserved: false };
    if (method === "windows") return [{ id: "w-1", tabs: [{ id: "tab-1", targetId: SOURCE }, { id: "tab-2", targetId: null }] }];
    if (method === "tabs.closeClone") return { tab: "tab-2", closed: true };
    return {};
  });
  const state = stateWith(browserWith([SOURCE]), dir);
  const error = await dispatch(new Ctx(state, { no_changes: true, timeout_ms: 1000 }, "/", {}, null, "tab"), "tab", ["clone"]).then(
    () => null,
    (thrown: unknown) => thrown,
  );
  expect((error as BrowseError).code).toBe("tab_clone_unpaired");
  expect((error as BrowseError).text).toContain("the copy's page was still loading after 1s, so the copy was closed");
  expect(calls.filter((call) => call.method === "tabs.closeClone").length).toBe(1);
  expect(state.current).toBe(SOURCE);
});

for (const [when, closed] of [["while the copy loads", true], ["before Ardia answers", true], ["while the copy loads", false], ["before Ardia answers", false]] as const) {
  test(`a clone interrupted ${when} ${closed ? "closes its copy" : "says later that its copy is still open"}`, async () => {
    const stop = new AbortController();
    const { dir, calls } = await controlServer((method) => {
      if (method === (when === "before Ardia answers" ? "tabs.clone" : "windows")) stop.abort();
      if (method === "tabs.clone") return { ...CLONED, preserved: false };
      if (method === "windows") return [{ id: "w-1", tabs: [{ id: "tab-1", targetId: SOURCE }, { id: "tab-2", targetId: null }] }];
      if (method === "tabs.closeClone") return { tab: "tab-2", closed };
      return {};
    });
    const state = stateWith(browserWith([SOURCE]), dir);
    await expect(withSignal(stop.signal, () => run(state, ["clone"]))).rejects.toBeInstanceOf(Cancelled);
    const closes = () => calls.filter((call) => call.method === "tabs.closeClone").map((call) => call.params);
    for (let tries = 0; closes().length === 0 && tries < 200; tries += 1) await new Promise((resolve) => setTimeout(resolve, 10));
    expect(closes()).toEqual([{ tab: "tab-2", session: "cli-k1" }]);
    for (let tries = 0; !closed && !state.notice && tries < 200; tries += 1) await new Promise((resolve) => setTimeout(resolve, 10));
    if (closed) expect(state.notice || "").toBe("");
    else expect(state.notice).toContain("An interrupted `tab clone` made a copy, and the copy tab-2 is still open");
    expect(state.current).toBe(SOURCE);
  });
}

test("a clone interrupted before it is sent is never made", async () => {
  const stop = new AbortController();
  const { dir, calls, firstDisconnect } = await controlServer((method) => {
    if (method === "hello") stop.abort();
    return method === "tabs.clone" ? CLONED : {};
  });
  const state = stateWith(browserWith([SOURCE]), dir);
  await expect(withSignal(stop.signal, () => run(state, ["clone"]))).rejects.toBeInstanceOf(Cancelled);
  await firstDisconnect;
  expect(calls.map((call) => call.method)).toEqual(["hello"]);
});

test("an interruption while an unreachable copy is closed doesn't leave it open or hide that it was closed", async () => {
  const stop = new AbortController();
  let closing = false;
  const { dir, calls } = await controlServer((method) => {
    if (method === "tabs.clone") return CLONED;
    if (method === "windows") return [{ id: "w-1", tabs: [{ id: "tab-1", targetId: SOURCE, container: "work" }] }];
    if (method === "tabs.closeClone") {
      closing = true;
      return { tab: "tab-2", closed: true };
    }
    if (method === "hello" && calls.filter((call) => call.method === "windows").length > 0) stop.abort();
    return {};
  });
  const state = stateWith(browserWith([SOURCE]), dir);
  const error = await withSignal(stop.signal, () =>
    dispatch(new Ctx(state, { no_changes: true, timeout_ms: 300 }, "/", {}, null, "tab"), "tab", ["clone"]),
  ).then(
    () => null,
    (thrown: unknown) => thrown,
  );
  expect(closing).toBe(true);
  expect((error as BrowseError).text).toContain("so the copy was closed");
});

test("a look-up Ardia doesn't answer doesn't end the wait for a copy last seen loading", async () => {
  let missed = false;
  const arrived = await waitFor((at) => {
    if (at < 2) return { targetId: null };
    if (missed) return { targetId: at < 12 ? null : COPY };
    missed = true;
    return "unanswered";
  });
  expect([missed, arrived]).toEqual([true, { target: COPY, waited: 12, loading: false }]);
});

test("a slow answer from Ardia doesn't take a clone past its limit", async () => {
  let asked = 0;
  const { dir, calls } = await controlServer((method) => {
    if (method === "tabs.clone") return { ...CLONED, preserved: false };
    if (method === "tabs.closeClone") return { tab: "tab-2", closed: true };
    if (method !== "windows") return {};
    const rows = [{ id: "w-1", tabs: [{ id: "tab-1", targetId: SOURCE }, { id: "tab-2", targetId: null }] }];
    asked += 1;
    return asked === 1 ? rows : new Promise((resolve) => setTimeout(() => resolve(rows), 5000));
  });
  const state = stateWith(browserWith([SOURCE]), dir);
  const began = performance.now();
  const error = await dispatch(new Ctx(state, { no_changes: true, timeout_ms: 1000 }, "/", {}, null, "tab"), "tab", ["clone"]).then(
    () => null,
    (thrown: unknown) => thrown,
  );
  expect(performance.now() - began).toBeLessThan(4000);
  expect((error as BrowseError).text).toContain("the copy's page was still loading after 1s, so the copy was closed");
  expect([asked, calls.filter((call) => call.method === "tabs.closeClone").length]).toEqual([2, 1]);
}, 15_000);

test("the two look-ups behind a tab list share one limit", async () => {
  const { dir } = await controlServer((method) => {
    if (method === "windows") return new Promise((resolve) => setTimeout(() => resolve([{ id: "w-1", tabs: [{ id: "tab-1", targetId: SOURCE }] }]), 2000));
    return new Promise(() => {});
  });
  const began = performance.now();
  expect([...(await appTabMap(stateWith(browserWith([SOURCE]), dir), 3))]).toEqual([[SOURCE, "tab-1"]]);
  expect(performance.now() - began).toBeLessThan(4400);
}, 15_000);

type Loading = {
  ready?: (asked: number) => string;
  text?: number;
  attach?: (attached: number) => number;
  copyInfo?: (listed: number) => { url: string; title: string };
  asking?: (asked: number, state: State) => void;
  listing?: (listed: number, state: State) => Error | undefined;
  content?: () => Promise<Record<string, unknown>>;
};

async function cloneLoading(url: (asked: number) => string, options: Loading = {}) {
  let asked = 0;
  let listed = 0;
  let attached = 0;
  const { dir, calls } = await controlServer((method) => {
    if (method === "tabs.clone") return { ...CLONED, preserved: false };
    if (method === "windows") return [{ id: "w-1", tabs: [{ id: "tab-1", targetId: SOURCE }, { id: "tab-2", targetId: COPY }] }];
    if (method === "tabs.closeClone") return { tab: "tab-2", closed: true };
    return {};
  });
  const browser = new FakeBrowser((method, params) => {
    if (method === "Target.getTargets") {
      listed += 1;
      const failed = options.listing?.(listed, state);
      if (failed !== undefined) return failed;
      return {
        targetInfos: [
          { targetId: SOURCE, type: "page", url: CLONED.url, title: CLONED.title },
          { targetId: COPY, type: "page", url: CLONED.url, title: "", ...options.copyInfo?.(listed) },
        ],
      };
    }
    if (method === "Page.getFrameTree") {
      asked += 1;
      options.asking?.(asked, state);
      return frameTree("FRAME-MAIN", `LOADER-${asked <= 4 ? 1 : 2}`, url(asked));
    }
    if (method === "Target.attachToTarget") {
      attached += 1;
      const sessionId = `SESSION-${attached}`;
      return () => new Promise((resolve) => setTimeout(() => resolve({ sessionId }), options.attach?.(attached) ?? 0));
    }
    if (method !== "Runtime.callFunctionOn") return undefined;
    const code = String(params["functionDeclaration"]);
    if (code.includes("[document.readyState") && options.content !== undefined) return options.content;
    if (code.includes("[document.readyState")) return { result: { type: "object", value: [options.ready?.(asked) ?? "complete", options.text ?? 0] } };
    return code.includes("document.readyState") ? { result: { type: "string", value: options.ready?.(asked) ?? "complete" } } : undefined;
  });
  const limits: (number | null | undefined)[] = [];
  const send = browser.send.bind(browser);
  browser.send = (method, params, given) => {
    if (method === "Target.getTargets") limits.push(given?.timeout);
    return send(method, params, given);
  };
  const state: State = stateWith(browser, dir);
  const outcome = await dispatch(new Ctx(state, { no_changes: true, timeout_ms: 1500 }, "/", {}, null, "tab"), "tab", ["clone"]).then(
    (result) => ({ data: result.data as Record<string, unknown>, said: String(result.text), notice: result.notice, error: "" }),
    (thrown: unknown) => ({ data: null, said: "", notice: null, error: (thrown as BrowseError).text }),
  );
  return { ...outcome, asked, state, attaches: attached, limits, sent: browser.sent, closes: calls.filter((call) => call.method === "tabs.closeClone").length };
}

test("a copy Ardia already names is handed over only once its page is there", async () => {
  const done = await cloneLoading((asked) => (asked < 5 ? "about:blank" : "https://mail.test/"));
  expect(done.error).toBe("");
  expect(done.data?.["targetId"]).toBe(COPY);
  expect(done.asked).toBeGreaterThanOrEqual(5);
  expect([done.state.current, done.state.opened.has(COPY), done.closes]).toEqual([COPY, true, 0]);
});

test("a copy that stays blank, fails or never finishes is closed, not handed over", async () => {
  for (const [url, options, said] of [
    ["about:blank", {}, "the copy's page was still loading after 2s, so the copy was closed"],
    ["", {}, "the copy's page was still loading after 2s, so the copy was closed"],
    ["https://mail.test/", { ready: () => "loading" }, "the copy's page was still loading after 2s, so the copy was closed"],
    ["chrome-error://chromewebdata/", {}, "the copy's page failed to load, so the copy was closed"],
  ] as const) {
    const done = await cloneLoading(() => url, options);
    expect(done.error).toContain(said);
    expect([done.state.current, done.state.opened.size, done.state.pages.has(COPY), done.closes]).toEqual([SOURCE, 0, false, 1]);
  }
}, 20_000);

test("a copy that shows its content but keeps loading something is handed over, as open does", async () => {
  const done = await cloneLoading(() => "https://mail.test/", { ready: () => "interactive", text: 40 });
  expect(done.error).toBe("");
  expect(done.data?.["targetId"]).toBe(COPY);
  expect(done.data?.["stillLoading"]).toBe(true);
  expect(done.said).toContain("hadn't finished loading after 1.5 s");
  expect(done.state.loadNote).toBeNull();
});

test("a copy whose first page goes on to another one is handed over with the second", async () => {
  const done = await cloneLoading((asked) => (asked <= 4 ? "https://mail.test/start" : "https://mail.test/inbox"), { ready: (asked) => (asked <= 4 ? "loading" : "complete") });
  expect(done.error).toBe("");
  expect(done.data?.["targetId"]).toBe(COPY);
  expect(done.state.pages.get(COPY)?.url).toBe("https://mail.test/inbox");
});

test("the answer names the address the copy ended on, and says when it isn't the one it was cloned with", async () => {
  const moved = await cloneLoading(() => "https://mail.test/login?next=%2F", { copyInfo: () => ({ url: "https://mail.test/login?next=%2F", title: "Sign in" }) });
  expect(moved.data).toMatchObject({ url: "https://mail.test/login?next=%2F", title: "Sign in", requestedUrl: "https://mail.test/", redirected: true });
  expect(moved.said).toContain("\n  https://mail.test/login?next=%2F");
  expect(moved.notice).toBe("→ Redirected from https://mail.test/ to https://mail.test/login?next=%2F");
  const stayed = await cloneLoading(() => CLONED.url, { copyInfo: () => ({ url: CLONED.url, title: "Inbox" }) });
  expect(stayed.data).toMatchObject({ url: "https://mail.test/", title: "Mail" });
  expect([stayed.data?.["redirected"], stayed.data?.["requestedUrl"], stayed.notice]).toEqual([undefined, undefined, null]);
});

test("a clone interrupted while it reads where the copy ended up closes the copy", async () => {
  const done = await cloneLoading(() => "https://mail.test/login", { listing: (listed) => (listed === 2 ? new Cancelled() : undefined) });
  expect([done.data, done.closes, done.state.opened.size, done.state.current]).toEqual([null, 1, 0, SOURCE]);
});

test("a loaded copy is handed over although its new title can't be read, within the time left", async () => {
  for (const failed of [new CdpTimeout("Target.getTargets", 1), new CdpError("Target.getTargets", "Internal error")]) {
    const done = await cloneLoading(() => "https://mail.test/login", { listing: (listed) => (listed === 2 ? failed : undefined) });
    expect(done.error).toBe("");
    expect(done.data).toMatchObject({ targetId: COPY, url: "https://mail.test/login", redirected: true });
    expect([done.state.current, done.closes]).toEqual([COPY, 0]);
    expect(done.limits[1]).toBeGreaterThan(0);
    expect(done.limits[1]).toBeLessThanOrEqual(1.5);
  }
});

test("a page that moves on while its title is read doesn't mix two addresses in the answer", async () => {
  const url = "https://mail.test/login";
  const done = await cloneLoading(() => url, {
    listing: (listed, state) => {
      if (listed === 2) (state.pages.get(COPY) as { url: string }).url = CLONED.url;
      return undefined;
    },
    copyInfo: () => ({ url: CLONED.url, title: "Mail" }),
  });
  expect(done.data).toMatchObject({ url, title: "", redirected: true });
  expect(done.notice).toContain(`to ${url}`);
});

test("a later listing for another address leaves the clone title empty", async () => {
  const url = "https://mail.test/login?next=%2F#form";
  for (const later of ["https://mail.test/inbox", "https://mail.test/login?next=%2Finbox#form", "https://mail.test/login?next=%2F#help"]) {
    const done = await cloneLoading(() => url, {
      copyInfo: (listed) => (listed === 1 ? { url, title: "Sign in" } : { url: later, title: "Inbox" }),
    });
    expect(done.data).toMatchObject({ url, title: "", redirected: true });
  }
});

test("a title that can't be read isn't replaced by the one the first page had", async () => {
  const done = await cloneLoading(() => "https://mail.test/login", {
    copyInfo: () => ({ url: "https://mail.test/", title: "Redirecting" }),
    listing: (listed) => (listed === 2 ? new CdpTimeout("Target.getTargets", 1) : undefined),
  });
  expect(done.data).toMatchObject({ url: "https://mail.test/login", title: "", redirected: true });
});

test("a listing without an address keeps the last matching address and title together", async () => {
  const url = "https://mail.test/login";
  for (const title of ["Sign in", ""]) {
    const done = await cloneLoading(() => url, {
      copyInfo: (listed) => (listed === 1 ? { url, title } : { url: "", title: "Inbox" }),
    });
    expect(done.data).toMatchObject({ url, title, redirected: true });
    expect(done.state.targetInfos.get(COPY)).toMatchObject({ url, title });
  }
});

test("a failed title lookup can still use a title listed for the exact address", async () => {
  const url = "https://mail.test/login?next=%2F#form";
  const done = await cloneLoading(() => url, {
    copyInfo: () => ({ url, title: "Sign in" }),
    listing: (listed) => (listed === 2 ? new CdpTimeout("Target.getTargets", 1) : undefined),
  });
  expect(done.data).toMatchObject({ url, title: "Sign in", redirected: true });
});

test("a list of pages that fails once doesn't end a clone, and each one gets only the time left", async () => {
  const done = await cloneLoading(() => "https://mail.test/", { listing: (listed) => (listed === 1 ? new CdpTimeout("Target.getTargets", 1) : undefined) });
  expect([done.error, done.data?.["targetId"], done.closes]).toEqual(["", COPY, 0]);
  expect(done.limits.length).toBeGreaterThan(1);
  for (const limit of done.limits) expect(Number(limit)).toBeWithin(0.01, 1.51);
});

test("a page that doesn't answer the last look at it is given up a second after the limit", async () => {
  const began = performance.now();
  const done = await cloneLoading(() => "https://mail.test/", { ready: () => "interactive", content: () => new Promise((resolve) => setTimeout(() => resolve({}), 6000)) });
  expect(performance.now() - began).toBeLessThan(4500);
  expect([done.error.includes("still loading after 2s, so the copy was closed"), done.closes]).toEqual([true, 1]);
}, 15_000);

test("a copy that takes too long to attach is given up, and a late attach leaves nothing behind", async () => {
  const began = performance.now();
  const done = await cloneLoading(() => "https://mail.test/", { attach: () => 5000 });
  expect(performance.now() - began).toBeLessThan(4500);
  expect([done.error.includes("still loading after 2s, so the copy was closed"), done.closes]).toEqual([true, 1]);
  const detached = () => done.sent.filter((call) => call.method === "Target.detachFromTarget").map((call) => call.params["sessionId"]);
  for (let tries = 0; detached().length === 0 && tries < 500; tries += 1) await new Promise((resolve) => setTimeout(resolve, 10));
  expect(detached()).toEqual(["SESSION-1"]);
  expect([...done.state.sessions.keys()]).toEqual([]);
}, 20_000);

test("attaching to the copy again takes no longer than the clone has left", async () => {
  const began = performance.now();
  const done = await cloneLoading(() => "about:blank", {
    attach: (attached) => (attached === 1 ? 0 : 6000),
    asking: (asked, state) => {
      if (asked === 2) state.pages.get(COPY)?.detach();
    },
  });
  expect(performance.now() - began).toBeLessThan(4500);
  expect([done.error.includes("still loading after 2s, so the copy was closed"), done.attaches, done.closes]).toEqual([true, 2, 1]);
}, 15_000);

test("a copy whose connection Ardia ends while its page loads is attached again and handed over", async () => {
  const done = await cloneLoading((asked) => (asked < 5 ? "about:blank" : "https://mail.test/"), {
    asking: (asked, state) => {
      if (asked === 2) state.pages.get(COPY)?.detach();
    },
  });
  expect(done.error).toBe("");
  expect(done.data?.["targetId"]).toBe(COPY);
  expect([done.attaches, done.state.current, done.closes]).toEqual([2, COPY, 0]);
});

test("attaching to the copy counts towards the time its page gets", async () => {
  const began = performance.now();
  const done = await cloneLoading(() => "about:blank", { attach: () => 1200 });
  expect(done.error).toContain("still loading after 2s");
  expect(performance.now() - began).toBeLessThan(2600);
});
