import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

import {
  checkDesktopStubs,
  maskRust,
  parseItems,
  readBaselines,
  scanDesktopStubs,
  validateDesktopStubs,
} from "./desktop-stubs.mjs";

import { checkOpenIssues, closedIssueErrors, errorsAfterMerge, issuesClosedBy, trackedIssueRefs } from "../../scripts/parity-open-issues.mjs";

import {
  ALLOWED_DESKTOP_ONLY_REASONS,
  checkRepositoryParity,
  collectUnmetNeeds,
  DESKTOP_ONLY_CATCHALL_CEILINGS,
  extractCargoDependencies,
  extractCommandRefusals,
  extractDesktopCommands,
  extractDesktopSettings,
  extractMobileActions,
  extractMobileSettings,
  extractUnreadPhoneSettings,
  needErrors,
  readMatrix,
  readPhoneSources,
  refusalErrors,
  repositoryUnmetNeeds,
  resolveWorkspaceCrates,
  uncalledActionErrors,
  unreadSettingErrors,
  validateParity,
} from "./parity-check.mjs";

test("repository feature-matrix.json matches desktop settings, commands, mobile settings, and mobile actions", () => {
  const { errors, counts } = checkRepositoryParity();
  assert.deepEqual(errors, []);
  assert.ok(counts.features > 0);
  assert.ok(counts.settings > 0);
  assert.ok(counts.commands > 0);
  assert.ok(counts.mobileSettings > 0);
  assert.ok(counts.mobileActions > 0);
});

test("a phone can't share a command whose core action it only matches on and never calls", () => {
  const commands = { cleanUpTabs: { iphone: "shared", android: "shared", mobileAction: "RunAutoArchive" } };
  const called = { iphone: "if case .day = interval { run(.runAutoArchive(interval: day)) }", android: "apply(TabAction.RunAutoArchive(day))" };
  assert.deepEqual(uncalledActionErrors(commands, called), []);
  const matched = { iphone: "case .archive(ids: _), .runAutoArchive: true\ncase let .runAutoArchive(interval, inUse): true", android: "is\n TabAction.RunAutoArchive -> true" };
  assert.deepEqual(uncalledActionErrors(commands, matched), [
    'Command "cleanUpTabs" is shared on iphone, but no iphone code calls RunAutoArchive',
    'Command "cleanUpTabs" is shared on android, but no android code calls RunAutoArchive',
  ]);
  assert.deepEqual(uncalledActionErrors({ cleanUpTabs: { ...commands.cleanUpTabs, iphone: "tracked:#1", android: "tracked:#1" } }, matched), []);
});

test("iPhone parity ignores examples in Swift comments and strings", () => {
  const commands = { cleanUpTabs: { iphone: "shared", mobileAction: "RunAutoArchive" } };
  const call = "run(.runAutoArchive(interval: day))";
  for (const iphone of [
    "// runtime.applyMobile(.runAutoArchive(interval: day), nowMs: now)",
    "/* example /* old */ apply(.runAutoArchive(interval: day)) */",
    'let example = "run(.runAutoArchive(interval: day))"',
    'let example = #"use "apply(.runAutoArchive(interval: day))" here"#',
    'let example = """\n"applyMobile(.runAutoArchive(interval: day))"\n"""',
    'let example = "Example \\(format(")")) run(.runAutoArchive(interval: day))"',
    'let example = "try \\"run(.runAutoArchive(interval: day))\\""',
    'run("value".runAutoArchive(interval: day))',
  ]) {
    assert.deepEqual(uncalledActionErrors(commands, { iphone }), [
      'Command "cleanUpTabs" is shared on iphone, but no iphone code calls RunAutoArchive',
    ], iphone);
    assert.deepEqual(uncalledActionErrors(commands, { iphone: iphone + "\n" + call }), [], iphone);
  }
  for (const iphone of [
    "runtime.applyMobile(\n  /* cleanup */ .runAutoArchive(interval: day), nowMs: now)",
    'let result = "Did run? \\(run(.runAutoArchive(interval: day)))"',
    'let result = #"Did run? \\#(apply(.runAutoArchive(interval: day)))"#',
  ]) {
    assert.deepEqual(uncalledActionErrors(commands, { iphone }), [], iphone);
  }
});

test("Android parity finds wrapped and nested actions inside apply", () => {
  const commands = { cleanUpTabs: { android: "shared", mobileAction: "RunAutoArchive" } };
  for (const android of [
    "store.apply(\n    TabAction.RunAutoArchive(interval, tabsInUse()),\n)",
    "apply(if (privately) TabAction.CloseAll else TabAction.RunAutoArchive)",
    "apply(if (isPrivate(tab(id()))) TabAction.CloseAll else wrap(TabAction.RunAutoArchive(day)))",
    'store.apply(if (matches(")")) TabAction.RunAutoArchive(day) else TabAction.CloseAll)',
    "store.apply(when (a) { is TabAction.Other -> TabAction.RunAutoArchive(day) })",
    `store.apply(if (${"f(".repeat(8)}x${")".repeat(8)}) TabAction.RunAutoArchive(day) else a)`,
  ]) {
    assert.deepEqual(uncalledActionErrors(commands, { android }), [], android);
  }
});

test("Android parity ignores type checks, literals and actions outside apply", () => {
  const commands = { cleanUpTabs: { android: "shared", mobileAction: "RunAutoArchive" } };
  for (const android of [
    "store.apply(TabAction.Other(x()))\nwhen (a) { is TabAction.RunAutoArchive -> true }",
    "store.apply(TabAction.Other(x()))\nval next = TabAction.RunAutoArchive(day)",
    "store.apply(TabAction.Other(x())) { TabAction.RunAutoArchive(day) }",
    "store.apply(when (a) { is\n TabAction.RunAutoArchive -> TabAction.Other })",
    'store.apply(TabAction.Other("("))\nval next = TabAction.RunAutoArchive(day)',
    'store.apply(TabAction.Other("""a " ( b"""))\nval next = TabAction.RunAutoArchive(day)',
    'val example = "apply(TabAction.RunAutoArchive(day))"',
    "store.apply(/* TabAction.RunAutoArchive(day) */ TabAction.Other)",
  ]) {
    assert.deepEqual(uncalledActionErrors(commands, { android }), [
      'Command "cleanUpTabs" is shared on android, but no android code calls RunAutoArchive',
    ], android);
  }
});

test("a call in Android's share sheet doesn't prove the phone has the command", () => {
  const root = mkdtempSync(join(tmpdir(), "parity-share-sheet-"));
  try {
    const android = join(root, "apps/android/app/src/main/kotlin/com/ardia/android");
    mkdirSync(join(root, "apps/ios/ArdiaRuntime/Sources"), { recursive: true });
    mkdirSync(android, { recursive: true });
    writeFileSync(join(android, "Deck.kt"), "apply(TabAction.Close(id))");
    assert.throws(() => readPhoneSources(root), { code: "ENOENT" });
    mkdirSync(join(android, "share"));
    writeFileSync(join(android, "share/PhoneSpaces.kt"), "apply(TabAction.MoveToSpace(id, space))");
    assert.equal(readPhoneSources(root).android, "apply(TabAction.Close(id))");
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test("validateParity rejects unregistered desktop settings and commands", () => {
  const errors = validateParity({
    matrix: {
      version: 2,
      trackingIssue: 11724,
      features: {
        omnibox: {
          title: "Omnibox",
          core: "omnibox",
          macos: "shared",
          windows: "shared",
          linux: "shared",
          iphone: "shared",
          android: "shared",
        },
      },
      settings: {},
      commands: {},
    },
    desktopSettings: ["newFancySetting"],
    desktopCommands: ["newFancyCommand"],
    mobileSettings: [],
  });

  assert.ok(errors.some((e) => e.includes('Unregistered desktop setting "newFancySetting"')));
  assert.ok(errors.some((e) => e.includes('Unregistered desktop command "newFancyCommand"')));
});

test("validateParity rejects stale entries, invalid mobileKey, unverified mobile claims, and self-tracked issues", () => {
  const errors = validateParity({
    matrix: {
      version: 2,
      trackingIssue: 11724,
      features: {
        omnibox: {
          title: "Omnibox",
          core: "omnibox",
          macos: "desktop-only:not-allowed-on-desktop",
          windows: "desktop-only:not-allowed-on-desktop",
          linux: "desktop-only:not-allowed-on-desktop",
          iphone: "wip",
          android: "tracked:#11724",
        },
      },
      settings: {
        claimedWithoutKey: {
          macos: "shared",
          windows: "shared",
          linux: "shared",
          iphone: "shared",
          android: "shared",
        },
        removedSetting: {
          macos: "implemented",
          windows: "implemented",
          linux: "implemented",
          iphone: "implemented",
          android: "implemented",
          mobileKey: "does.not.exist",
        },
      },
      commands: {
        removedCommand: {
          macos: "implemented",
          windows: "implemented",
          linux: "implemented",
          iphone: "implemented",
          android: "implemented",
        },
      },
    },
    desktopSettings: ["claimedWithoutKey"],
    desktopCommands: [],
    mobileSettings: [],
  });

  assert.ok(errors.some((e) => e.includes('Setting "claimedWithoutKey" claims mobile parity without')));
  assert.ok(errors.some((e) => e.includes('Stale desktop setting "removedSetting"')));
  assert.ok(errors.some((e) => e.includes('unknown mobileKey "does.not.exist"')));
  assert.ok(errors.some((e) => e.includes('Stale desktop command "removedCommand"')));
  assert.ok(errors.some((e) => e.includes('Invalid windows status for feature "omnibox"')));
  assert.ok(errors.some((e) => e.includes('Invalid iphone status for feature "omnibox"')));
  assert.ok(errors.some((e) => e.includes('Invalid android status for feature "omnibox"')));
});

const osEntry = (overrides = {}) => ({
  macos: "implemented",
  windows: "implemented",
  linux: "implemented",
  iphone: "desktop-only:desktop-windowing",
  android: "desktop-only:desktop-windowing",
  ...overrides,
});

const checkSetting = (entry, unmetNeeds = null) =>
  validateParity({
    matrix: {
      version: 2,
      trackingIssue: 11724,
      features: { omnibox: { title: "Omnibox", core: "platform-native", ...osEntry() } },
      settings: { swipe: entry },
      commands: {},
    },
    desktopSettings: ["swipe"],
    desktopCommands: [],
    mobileSettings: [],
    unmetNeeds,
  });

test("every desktop OS needs its own honest status", () => {
  assert.deepEqual(checkSetting(osEntry()), []);
  assert.deepEqual(checkSetting(osEntry({ windows: "tracked:#7", linux: "not-applicable:webkit-engine-is-macos-only" })), []);
  for (const os of ["macos", "windows", "linux"]) {
    for (const status of [undefined, "silent-no-op", "partial", "tracked:#11724", "desktop-only:desktop-windowing", "not-applicable:because"]) {
      const errors = checkSetting(osEntry({ [os]: status }));
      assert.ok(errors.some((e) => e.includes(`Invalid ${os} status for setting "swipe"`)), `${os} ${status}`);
    }
  }
  assert.ok(checkSetting(osEntry({ macos: "not-applicable:webkit-engine-is-macos-only" })).some((e) => e.includes("Invalid macos status")));
  assert.ok(checkSetting(osEntry({ iphone: "not-applicable:webkit-engine-is-macos-only" })).some((e) => e.includes("Invalid iphone status")));
  assert.ok(checkSetting(osEntry({ desktop: "implemented" })).some((e) => e.includes('still uses "desktop"')));
  assert.ok(checkSetting(osEntry({ desktopGaps: {} })).some((e) => e.includes('still uses "desktopGaps"')));
});

test("a silent no-op fails: an OS can't claim an item whose engine op or adapter it refuses", () => {
  const unmet = collectUnmetNeeds({
    unsupportedOps: { linux: { "tab.callPage": {} }, windows: {} },
    stubModules: new Map([["app.page_swipe", { stubs: new Map([["install", 1]]) }]]),
  });
  const op = checkSetting(osEntry({ needs: ["op:tab.callPage"] }), unmet);
  assert.equal(op.length, 1);
  assert.match(op[0], /^Silent no-op: setting "swipe" claims "implemented" on linux, but op:tab\.callPage/);
  assert.deepEqual(checkSetting(osEntry({ needs: ["op:tab.callPage"], linux: "tracked:#7" }), unmet), []);
  const stub = checkSetting(osEntry({ needs: ["stub:app.page_swipe#install"] }), unmet);
  assert.deepEqual(stub.map((e) => e.match(/ on (\w+),/)[1]), ["windows", "linux"]);
  assert.ok(checkSetting(osEntry({ needs: ["op:tab.wired"] }), unmet)[0].includes("no desktop OS refuses or stubs any more"));
  assert.ok(checkSetting(osEntry({ needs: ["callPage"] }), unmet)[0].includes("invalid entry"));
  assert.ok(checkSetting(osEntry({ needs: [] }), unmet)[0].includes("non-empty array"));
});

test("claiming any repository item with unmet needs fails the real check", () => {
  const matrix = readMatrix();
  const unmet = repositoryUnmetNeeds();
  let checked = 0;
  for (const section of ["features", "settings", "commands"]) {
    for (const [id, entry] of Object.entries(matrix[section])) {
      for (const os of ["windows", "linux"]) {
        if (!entry.needs?.some((need) => unmet[os].has(need))) continue;
        const errors = needErrors(id, { ...entry, [os]: "implemented" }, unmet);
        assert.ok(errors.some((e) => e.startsWith("Silent no-op:") && e.includes(` on ${os},`)), `${id} ${os}`);
        checked += 1;
      }
    }
  }
  assert.ok(checked > 20);
});

test("tracked gaps must point at open issues", () => {
  const refs = trackedIssueRefs(fileURLToPath(new URL("../../", import.meta.url)));
  assert.ok(refs.size > 10);
  assert.ok([...refs.keys()].every((number) => Number.isInteger(number) && number > 0));
  const some = new Map([[1, ["a.json x"]], [2, ["b.json y"]], [3, ["c.json z"]]]);
  const errors = closedIssueErrors(some, new Map([[1, "OPEN"], [2, "CLOSED"]]));
  assert.equal(errors.length, 2);
  assert.match(errors[0], /#2 is closed.*b\.json y/);
  assert.match(errors[1], /#3 wasn't found.*c\.json z/);
});

test("an issue the pull request closes counts as closed, even when it leaves the tables alone", async () => {
  const refs = new Map([[1, ["a.json x"]], [2, ["b.json y"]], [3, ["c.json z"]]]);
  const states = new Map([[1, "OPEN"], [2, "CLOSED"], [3, "OPEN"]]);
  const named = (closing, tablesChanged) => errorsAfterMerge(refs, states, closing, { tablesChanged }).map((error) => error.split(" ")[0]);
  assert.deepEqual(named([1, 9], false), ["#1"]);
  assert.deepEqual(named([], false), []);
  assert.deepEqual(named([1], true), ["#1", "#2"]);
  const answering = (pullRequest) => ({ repository: "o/n", token: "t", request: async () => ({ status: 200, json: async () => ({ data: { repository: { pullRequest } } }) }) });
  assert.deepEqual(await issuesClosedBy(7, answering({ closingIssuesReferences: { nodes: [{ number: 1, repository: { nameWithOwner: "O/n" } }, { number: 4, repository: { nameWithOwner: "o/other" } }] } })), [1]);
  await assert.rejects(issuesClosedBy(7, answering(null)), /didn't find pull request #7/);

  const calls = [];
  const spyRequest = (closingNumbers, stateMap = { 1: "OPEN", 2: "CLOSED", 3: "OPEN" }) => async (_url, init) => {
    const query = JSON.parse(init.body).query;
    calls.push(query);
    if (query.includes("closingIssuesReferences")) {
      return { status: 200, json: async () => ({ data: { repository: { pullRequest: { closingIssuesReferences: { nodes: closingNumbers.map((number) => ({ number, repository: { nameWithOwner: "o/n" } })) } } } } }) };
    }
    const repository = {};
    for (const [, num] of query.matchAll(/i(\d+): issue\(number: \d+\)/g)) {
      repository[`i${num}`] = stateMap[Number(num)] ? { state: stateMap[Number(num)] } : null;
    }
    return { status: 200, json: async () => ({ data: { repository } }) };
  };

  calls.length = 0;
  assert.deepEqual(await checkOpenIssues({ refs, repository: "o/n", token: "t", pullRequest: 7, tablesChanged: false, request: spyRequest([99]) }), []);
  assert.equal(calls.length, 1);
  assert.match(calls[0], /closingIssuesReferences/);

  calls.length = 0;
  const overlapping = await checkOpenIssues({ refs, repository: "o/n", token: "t", pullRequest: 7, tablesChanged: false, request: spyRequest([1, 99]) });
  assert.equal(overlapping.length, 1);
  assert.match(overlapping[0], /^#1 is closed/);
  assert.equal(calls.length, 2);
  assert.match(calls[1], /i1: issue\(number: 1\)/);
  assert.doesNotMatch(calls[1], /i2: issue/);

  calls.length = 0;
  const changed = await checkOpenIssues({ refs, repository: "o/n", token: "t", pullRequest: 7, tablesChanged: true, request: spyRequest([1]) });
  assert.deepEqual(changed.map((error) => error.split(" ")[0]), ["#1", "#2"]);
  assert.equal(calls.length, 2);
});

test("a used-up GitHub limit is waited out instead of failing the pull request, and any other refusal still fails", async () => {
  const refs = new Map([[1, ["a.json x"]]]);
  let at = Date.UTC(2026, 11, 25, 14, 43);
  const waits = [];
  const clock = { now: () => at, sleep: async (ms) => { waits.push(ms); at += ms; }, random: () => 0, log: () => {} };
  const headers = new Headers({ "x-ratelimit-remaining": "0", "x-ratelimit-reset": String(at / 1000 + 900) });
  const limited = { status: 200, headers, json: async () => ({ errors: [{ type: "RATE_LIMIT", code: "graphql_rate_limit", message: "API rate limit already exceeded for site ID installation." }] }) };
  const closesNothing = { status: 200, json: async () => ({ data: { repository: { pullRequest: { closingIssuesReferences: { nodes: [] } } } } }) };
  const answers = [limited, closesNothing];
  const asked = { refs, repository: "o/n", token: "t", pullRequest: 7, tablesChanged: false, clock };
  assert.deepEqual(await checkOpenIssues({ ...asked, request: async () => answers.shift() }), []);
  assert.deepEqual(waits, [900_000]);
  const denied = { status: 401, headers: new Headers(), json: async () => ({ message: "Bad credentials" }) };
  await assert.rejects(checkOpenIssues({ ...asked, request: async () => denied }), /HTTP 401.*Bad credentials/);
  assert.equal(waits.length, 1);
});

test("an iPhone setting that nothing reads can't be claimed as working", () => {
  const unread = extractUnreadPhoneSettings("  static let unreadSettings: Set<SettingsKey> = [.barTint, .collapseBottomBar]\n");
  assert.deepEqual(unread, ["barTint", "collapseBottomBar"]);
  const settings = {
    tint: { iphone: "implemented", mobileKey: "settings.barTint" },
    collapse: { iphone: "tracked:#1", mobileKey: "settings.collapseBottomBar" },
    clarity: { iphone: "shared", mobileKey: "settings.glassClarity" },
    desktop: { iphone: "desktop-only:mac-window-chrome" },
  };
  const errors = unreadSettingErrors(settings, unread);
  assert.equal(errors.length, 1);
  assert.match(errors[0], /"tint" claims "implemented" on iphone, but the app never reads settings\.barTint/);
  assert.throws(() => extractUnreadPhoneSettings("nothing here"), /unreadSettings/);
});

test("extractors parse settings, commands, mobile actions, and Cargo.toml dependencies", () => {
  const settings = extractDesktopSettings('\nsettings! {\n    alpha_mode: "alphaMode" => bool = false, any, true;\n}\n');
  assert.deepEqual(settings, ["alphaMode"]);

  const commands = extractDesktopCommands('string_enum!(Command {\n    NewTab = "newTab",\n} default NewTab);');
  assert.deepEqual(commands, ["newTab"]);

  const mobile = extractMobileSettings('\nsettings! {\n    NightShade = "browsing.nightShade", Kind::Flag, SettingValue::Bool(false);\n}\n');
  assert.deepEqual(mobile, ["browsing.nightShade"]);

  const actions = extractMobileActions(
    [
      "#[derive(Clone, Debug)]",
      "pub enum TabAction {",
      "    Open {",
      "        request: OpenRequest,",
      "    },",
      "    CloseAll,",
      "    MoveToSpace {",
      "        id: String,",
      "    },",
      "}",
    ].join("\n"),
  );
  assert.deepEqual(actions, ["Open", "CloseAll", "MoveToSpace"]);
  assert.throws(() => extractMobileActions("pub enum Other { A }"), /Could not find pub enum TabAction/);
  assert.throws(() => extractMobileActions("pub enum TabAction {\n    Open {\n"), /Could not find end of pub enum TabAction/);

  const deps = extractCargoDependencies(
    [
      "[package]",
      'name = "demo"',
      "[dependencies]",
      "omnibox.workspace = true",
      'alias = { package = "crypto", path = "../crypto" }',
      "[target.'cfg(unix)'.dependencies]",
      "browsing = { workspace = true }",
      "[dev-dependencies]",
      "ardia-dev-only = { workspace = true }",
    ].join("\n"),
  );
  assert.deepEqual([...deps].sort(), ["browsing", "crypto", "omnibox"]);
});

test("validateParity verifies shared mobile command actions and bases", () => {
  const errors = validateParity({
    matrix: {
      version: 2,
      trackingIssue: 11724,
      features: {
        omnibox: {
          title: "Omnibox",
          core: "omnibox",
          macos: "shared",
          windows: "shared",
          linux: "shared",
          iphone: "shared",
          android: "shared",
        },
      },
      settings: {},
      commands: {
        badBasisCmd: {
          macos: "shared",
          windows: "shared",
          linux: "shared",
          iphone: "shared",
          android: "shared",
          mobileBasis: "Invalid Basis!",
        },
        generalActionCmd: {
          macos: "shared",
          windows: "shared",
          linux: "shared",
          iphone: "tracked:#1",
          android: "implemented",
          mobileAction: "Open",
        },
        generalPatchCmd: {
          macos: "shared",
          windows: "shared",
          linux: "shared",
          iphone: "shared",
          android: "shared",
          mobileAction: "Update",
        },
        missingProofCmd: {
          macos: "shared",
          windows: "shared",
          linux: "shared",
          iphone: "shared",
          android: "shared",
        },
        okActionCmd: {
          macos: "shared",
          windows: "shared",
          linux: "shared",
          iphone: "shared",
          android: "shared",
          mobileAction: "Close",
        },
        okBasisCmd: {
          macos: "shared",
          windows: "shared",
          linux: "shared",
          iphone: "shared",
          android: "shared",
          mobileBasis: "mobile-store-bookmarks",
        },
        okGeneralActionWithBasisCmd: {
          macos: "shared",
          windows: "shared",
          linux: "shared",
          iphone: "shared",
          android: "shared",
          mobileAction: "Open",
          mobileBasis: "mobile-store-bookmarks",
        },
        okTrackedGeneralActionCmd: {
          macos: "shared",
          windows: "shared",
          linux: "shared",
          iphone: "tracked:#1",
          android: "desktop-only:desktop-windowing",
          mobileAction: "Open",
        },
        unknownActionCmd: {
          macos: "shared",
          windows: "shared",
          linux: "shared",
          iphone: "shared",
          android: "shared",
          mobileAction: "DoesNotExist",
        },
      },
    },
    desktopSettings: [],
    desktopCommands: [
      "badBasisCmd",
      "generalActionCmd",
      "generalPatchCmd",
      "missingProofCmd",
      "okActionCmd",
      "okBasisCmd",
      "okGeneralActionWithBasisCmd",
      "okTrackedGeneralActionCmd",
      "unknownActionCmd",
    ],
    mobileSettings: [],
    mobileActions: ["Close", "Open", "Update"],
  });

  assert.equal(errors.length, 5);
  assert.ok(errors.some((e) => e.includes('Command "missingProofCmd" claims shared mobile parity without')));
  assert.ok(errors.some((e) => e.includes('Command "unknownActionCmd" references unknown mobileAction "DoesNotExist"')));
  assert.ok(errors.some((e) => e.includes('Command "badBasisCmd" has invalid mobileBasis')));
  assert.ok(errors.some((e) => e.includes('Command "generalActionCmd" claims mobile parity with only mobileAction "Open", which is too general')));
  assert.ok(errors.some((e) => e.includes('Command "generalPatchCmd" claims mobile parity with only mobileAction "Update", which is too general')));
});

test("validateParity validates feature core crates and Cargo.toml dependencies", () => {
  const workspaceCrates = new Set(["browsing", "mobile-store", "state", "ardia-unused"]);
  const desktopCrateDeps = new Set(["app", "browsing", "state"]);
  const mobileCrateDeps = new Set(["mobile", "browsing", "mobile-store"]);

  const errors = validateParity({
    matrix: {
      version: 2,
      trackingIssue: 11724,
      features: {
        desktopMissingDep: {
          title: "Desktop missing dep",
          core: "mobile-store",
          macos: "shared",
          windows: "shared",
          linux: "shared",
          iphone: "shared",
          android: "shared",
        },
        missingCrate: {
          title: "Missing crate",
          core: "ardia-does-not-exist",
          macos: "implemented",
          windows: "implemented",
          linux: "implemented",
          iphone: "implemented",
          android: "implemented",
        },
        mobileMissingDep: {
          title: "Mobile missing dep",
          core: "ardia-unused",
          macos: "implemented",
          windows: "implemented",
          linux: "implemented",
          iphone: "shared",
          android: "shared",
        },
        mobileStateClaim: {
          title: "State on mobile",
          core: "state",
          macos: "shared",
          windows: "shared",
          linux: "shared",
          iphone: "shared",
          android: "shared",
        },
        nativeShared: {
          title: "Native shared",
          core: "platform-native",
          macos: "shared",
          windows: "shared",
          linux: "shared",
          iphone: "shared",
          android: "implemented",
        },
        validDualCore: {
          title: "Valid dual core",
          core: "browsing, mobile-store",
          macos: "shared",
          windows: "shared",
          linux: "shared",
          iphone: "shared",
          android: "shared",
        },
      },
      settings: {},
      commands: {},
    },
    desktopSettings: [],
    desktopCommands: [],
    mobileSettings: [],
    workspaceCrates,
    desktopCrateDeps,
    mobileCrateDeps,
  });

  assert.ok(errors.some((e) => e.includes('Feature "nativeShared" declares core "platform-native" and cannot claim "shared" on windows')));
  assert.ok(errors.some((e) => e.includes('Feature "nativeShared" declares core "platform-native" and cannot claim "shared" on iphone')));
  assert.ok(errors.some((e) => e.includes('Feature "mobileStateClaim" uses desktop-only core "state" and cannot claim "shared" on iphone')));
  assert.ok(errors.some((e) => e.includes('Feature "mobileStateClaim" uses desktop-only core "state" and cannot claim "shared" on android')));
  assert.ok(errors.some((e) => e.includes('Feature "missingCrate" references unknown core crate "ardia-does-not-exist"')));
  assert.ok(errors.some((e) => e.includes('Feature "desktopMissingDep" claims desktop "shared" without a Cargo.toml dependency')));
  assert.ok(errors.some((e) => e.includes('Feature "mobileMissingDep" claims mobile "shared" without a crates/mobile Cargo.toml dependency')));
  assert.ok(!errors.some((e) => e.includes("validDualCore")));

  const repoCrates = resolveWorkspaceCrates(repoRoot);
  assert.ok(repoCrates.workspaceCrates.has("omnibox"));
  assert.ok(repoCrates.workspaceCrates.has("crypto"));
  assert.ok(repoCrates.desktopCrateDeps.has("state"));
  assert.ok(!repoCrates.mobileCrateDeps.has("state"));
  assert.ok(repoCrates.mobileCrateDeps.has("mobile-store"));
});

test("validateParity enforces desktop-only allowlist and shrinking catch-all ratchet", () => {
  assert.ok(ALLOWED_DESKTOP_ONLY_REASONS.has("desktop-windowing"));
  assert.equal(DESKTOP_ONLY_CATCHALL_CEILINGS["desktop-specific-command"], 60);
  assert.equal(DESKTOP_ONLY_CATCHALL_CEILINGS["desktop-specific-preference"], 8);
  assert.equal(DESKTOP_ONLY_CATCHALL_CEILINGS["desktop-workflow-command"], 6);

  const baseMatrix = {
    version: 2,
    trackingIssue: 11724,
    features: {
      omnibox: {
        title: "Omnibox",
        core: "omnibox",
        macos: "shared",
        windows: "shared",
        linux: "shared",
        iphone: "shared",
        android: "shared",
      },
    },
    settings: {
      unlistedReason: {
        macos: "implemented",
        windows: "implemented",
        linux: "implemented",
        iphone: "desktop-only:brand-new-vague-reason",
        android: "desktop-only:desktop-specific-preference",
      },
    },
    commands: {
      catchallCmd: {
        macos: "implemented",
        windows: "implemented",
        linux: "implemented",
        iphone: "desktop-only:desktop-specific-command",
        android: "desktop-only:desktop-specific-command",
      },
    },
  };

  const exceededErrors = validateParity({
    matrix: baseMatrix,
    desktopSettings: ["unlistedReason"],
    desktopCommands: ["catchallCmd"],
    mobileSettings: [],
    catchallCeilings: {
      "desktop-specific-command": 1,
      "desktop-specific-preference": 1,
      "desktop-workflow-command": 0,
    },
  });

  assert.ok(exceededErrors.some((e) => e.includes('Invalid iphone status for setting "unlistedReason"')));
  assert.ok(exceededErrors.some((e) => e.includes('Generic catch-all "desktop-only:desktop-specific-command" used 2 times, exceeding ratchet ceiling 1')));

  const shrinkErrors = validateParity({
    matrix: {
      ...baseMatrix,
      settings: {
        unlistedReason: {
          macos: "implemented",
          windows: "implemented",
          linux: "implemented",
          iphone: "desktop-only:desktop-windowing",
          android: "desktop-only:desktop-windowing",
        },
      },
    },
    desktopSettings: ["unlistedReason"],
    desktopCommands: ["catchallCmd"],
    mobileSettings: [],
    catchallCeilings: {
      "desktop-specific-command": 4,
      "desktop-specific-preference": 0,
      "desktop-workflow-command": 0,
    },
    enforceTightRatchet: true,
  });

  assert.ok(shrinkErrors.some((e) => e.includes('Generic catch-all "desktop-only:desktop-specific-command" shrank to 2 (ceiling is 4)')));
});

test("extractMobileActions ignores comments, nested block comments, and string or char literals", () => {
  const source = [
    "// pub enum TabAction { CommentedOut }",
    "/* pub enum TabAction { /* nested } { */ NestedCommentedOut } */",
    'const FAKE: &str = "pub enum TabAction { StringInjected }";',
    'const RAW: &str = r#"pub enum TabAction { RawInjected }"#;',
    "const BRACE: char = '{';",
    "const CLOSE: char = '}';",
    "pub enum TabAction {",
    "    // FakeLineVariant,",
    "    /* FakeBlockVariant { /* inner } */ } */",
    '    #[doc = "FakeDocVariant { }"]',
    '    #[cfg_attr(test, doc = r#"FakeRawVariant }"#)]',
    "    Open {",
    "        label: &'static str,",
    "        delim: char,",
    "    },",
    "    OpenTuple(",
    "        OpenRequest,",
    "        Option<String>,",
    "    ),",
    "    #[cfg(",
    "        feature = \"mobile\"",
    "    )]",
    "    CloseAll, // trailing } {",
    "    /* outer /* nested {",
    "       NestedFake,",
    "    */ still_commented } */",
    "    ReopenLastClosed = SOME_CONST,",
    "}",
  ].join("\n");

  assert.deepEqual(extractMobileActions(source), ["Open", "OpenTuple", "CloseAll", "ReopenLastClosed"]);
});

test("extractCargoDependencies handles inline comments, dependency subtables, and renamed packages", () => {
  const toml = [
    "[package] # header comment",
    'name = "demo"',
    "[dependencies] # runtime dependencies",
    'omnibox = { path = "../dir#1" } # inline comment',
    "inline-single = { package = 'content-rules', workspace = true }",
    "[dependencies.browsing] # subtable comment",
    "workspace = true",
    "[dependencies.crypto-alias] # renamed subtable",
    'package = "crypto" # keep real package name',
    'path = "../crypto"',
    "[dependencies.single-quoted-alias] # single-quoted package",
    "package = 'sync-protocol'",
    "workspace = true",
    "[target.'cfg(target_os = \"macos\")'.dependencies] # target table",
    "theme.workspace = true",
    "[target.'cfg(unix)'.dependencies.sync-merge] # target subtable",
    "workspace = true",
    "[dev-dependencies] # ignored",
    "ardia-dev-only.workspace = true",
    "[dev-dependencies.ardia-dev-subtable] # ignored",
    "workspace = true",
    "[build-dependencies.ardia-build-subtable] # ignored",
    "workspace = true",
  ].join("\n");

  assert.deepEqual(
    [...extractCargoDependencies(toml)].sort(),
    [
      "browsing",
      "content-rules",
      "crypto",
      "omnibox",
      "sync-merge",
      "sync-protocol",
      "theme",
    ],
  );
});

test("validateParity rejects multi-crate state on mobile and adversarial malformed inputs", () => {
  const workspaceCrates = new Set(["browsing", "ardia-desktop-only", "mobile-store", "state"]);
  const desktopCrateDeps = new Set(["app", "browsing", "ardia-desktop-only", "state"]);
  const mobileCrateDeps = new Set(["mobile", "browsing", "mobile-store"]);

  const errors = validateParity({
    matrix: {
      version: 2,
      trackingIssue: 11724,
      features: {
        disjointSharedCores: {
          title: "Disjoint desktop and mobile cores",
          core: "ardia-desktop-only, mobile-store",
          macos: "shared",
          windows: "shared",
          linux: "shared",
          iphone: "shared",
          android: "shared",
        },
        emptyCore: {
          title: "Empty core",
          core: "   ",
          macos: "implemented",
          windows: "implemented",
          linux: "implemented",
          iphone: "implemented",
          android: "implemented",
        },
        emptyListPart: {
          title: "Empty list part",
          core: "browsing, , mobile-store",
          macos: "shared",
          windows: "shared",
          linux: "shared",
          iphone: "shared",
          android: "shared",
        },
        invalidCrateName: {
          title: "Bad crate syntax",
          core: "../escape, BadUpper",
          macos: "implemented",
          windows: "implemented",
          linux: "implemented",
          iphone: "implemented",
          android: "implemented",
        },
        multiCrateState: {
          title: "Multi-crate state bypass attempt",
          core: "state, mobile-store",
          macos: "shared",
          windows: "shared",
          linux: "shared",
          iphone: "shared",
          android: "shared",
        },
        unknownFeatureReason: {
          title: "Unknown reason",
          core: "platform-native",
          macos: "implemented",
          windows: "implemented",
          linux: "implemented",
          iphone: "desktop-only:made-up-reason",
          android: "desktop-only:desktop-workflow-command",
        },
      },
      settings: {
        prefOne: {
          macos: "implemented",
          windows: "implemented",
          linux: "implemented",
          iphone: "desktop-only:desktop-specific-preference",
          android: "desktop-only:desktop-specific-preference",
        },
      },
      commands: {
        cmdOne: {
          macos: "implemented",
          windows: "implemented",
          linux: "implemented",
          iphone: "desktop-only:desktop-specific-command",
          android: "desktop-only:desktop-workflow-command",
        },
      },
    },
    desktopSettings: ["prefOne"],
    desktopCommands: ["cmdOne"],
    mobileSettings: [],
    workspaceCrates,
    desktopCrateDeps,
    mobileCrateDeps,
    catchallCeilings: {
      "desktop-specific-command": 0,
      "desktop-specific-preference": 1,
      "desktop-workflow-command": 1,
    },
  });

  assert.ok(errors.some((e) => e.includes('Feature "disjointSharedCores" claims desktop and mobile "shared" with disjoint core crates')));
  assert.ok(errors.some((e) => e.includes('Feature "emptyCore" must declare its core crate(s)')));
  assert.ok(errors.some((e) => e.includes('Feature "emptyListPart" has invalid core crate name ""')));
  assert.ok(errors.some((e) => e.includes('Feature "invalidCrateName" has invalid core crate name "../escape"')));
  assert.ok(errors.some((e) => e.includes('Feature "invalidCrateName" has invalid core crate name "BadUpper"')));
  assert.ok(errors.some((e) => e.includes('Feature "multiCrateState" uses desktop-only core "state" and cannot claim "shared" on iphone')));
  assert.ok(errors.some((e) => e.includes('Feature "multiCrateState" uses desktop-only core "state" and cannot claim "shared" on android')));
  assert.ok(errors.some((e) => e.includes('Invalid iphone status for feature "unknownFeatureReason"')));
  assert.ok(errors.some((e) => e.includes('Generic catch-all "desktop-only:desktop-specific-command" used 1 times, exceeding ratchet ceiling 0')));
  assert.ok(errors.some((e) => e.includes('Generic catch-all "desktop-only:desktop-specific-preference" used 2 times, exceeding ratchet ceiling 1')));
  assert.ok(errors.some((e) => e.includes('Generic catch-all "desktop-only:desktop-workflow-command" used 2 times, exceeding ratchet ceiling 1')));
});

const repoRoot = join(dirname(fileURLToPath(import.meta.url)), "..", "..");

function stubFixture(files) {
  const root = mkdtempSync(join(tmpdir(), "desktop-stubs-"));
  for (const [path, text] of Object.entries(files)) {
    mkdirSync(dirname(join(root, path)), { recursive: true });
    writeFileSync(join(root, path), text);
  }
  return root;
}

const fixtureCrate = {
  "crates/demo/src/lib.rs": '#[cfg_attr(target_os = "macos", path = "platform/macos.rs")]\nmod platform;\n',
  "crates/demo/src/platform/macos.rs": "pub fn record() {}\npub const SUPPORTED: bool = false;\n",
  "crates/demo/src/platform/mod.rs": '#[path = "../capture/platform.rs"]\npub(crate) mod capture;\npub fn real() -> u32 {\n    7\n}\n',
  "crates/demo/src/capture/platform.rs":
    "pub const SUPPORTED: bool = false;\npub fn record(_: u32) {}\npub fn label() -> &'static str {\n    \"linux\"\n}\n#[cfg(test)]\nmod tests {\n    fn helper() {}\n}\n",
  "spec/desktop-stubs/demo.capture.json": `${JSON.stringify(
    {
      source: "crates/demo/src/capture/platform.rs",
      stubs: { SUPPORTED: "tracked:#5077", record: "desktop-only:appkit-event-path" },
    },
    null,
    2,
  )}\n`,
};

test("the matrix and Availability::of must agree on what each desktop refuses", () => {
  const commands = 'string_enum!(Command {\n    NewTab = "newTab",\n    Hide = "std:hide:",\n    Cast = "cast",\n    Share = "share",\n    VideoTour = "videoTour",\n} default NewTab);';
  const availability = (arms, tour = "None") =>
    `pub const VIDEO_TOUR_URL: Option<&str> = ${tour};\nimpl Availability {\n    pub(super) const fn of(command: Command) -> Self {\n        use Command::*;\n        match command {\n${arms}\n            _ => Self::Everywhere,\n        }\n    }\n}`;
  const arms = [
    '            Hide | Cast => Self::MacOnly("only on macOS"),',
    '            Share => Self::NotOnLinux("no dialog"),',
    '            VideoTour if VIDEO_TOUR_URL.is_none() => {\n                Self::Nowhere("There\'s no video")\n            }',
  ].join("\n");
  const refusals = extractCommandRefusals(commands, availability(arms));
  assert.deepEqual(Object.fromEntries(refusals), {
    "std:hide:": ["windows", "linux"],
    cast: ["windows", "linux"],
    share: ["linux"],
    videoTour: ["macos", "windows", "linux"],
  });
  assert.equal(extractCommandRefusals(commands, availability(arms, 'Some("https://a.example")')).has("videoTour"), false);
  assert.throws(() => extractCommandRefusals(commands, availability("            NewTab => gone(),")), /can't read: NewTab/);
  assert.throws(() => extractCommandRefusals(commands, availability('            Gone => Self::MacOnly("x"),')), /isn't a Command/);

  const na = "not-applicable:app-hiding-is-a-macos-concept";
  const row = (macos, windows, linux) => ({ macos, windows, linux });
  const good = { newTab: row("implemented", "shared", "implemented"), "std:hide:": row("implemented", na, na), cast: row("implemented", "tracked:#1", "tracked:#1"), share: row("implemented", "implemented", na), videoTour: row("tracked:#2", "tracked:#2", "tracked:#2") };
  assert.deepEqual(refusalErrors(good, refusals), []);
  assert.match(refusalErrors({ ...good, cast: row("implemented", "implemented", "tracked:#1") }, refusals).join(), /"cast" claims "implemented" on windows/);
  assert.match(refusalErrors({ ...good, newTab: row("implemented", "implemented", na) }, refusals).join(), /"newTab" is .* on linux, but Availability::of still offers it/);
});

test("desktop stub gate passes a fixture whose every non-macOS stub is baselined", () => {
  const root = stubFixture(fixtureCrate);
  try {
    const result = checkDesktopStubs(root);
    assert.deepEqual(result.errors, []);
    assert.equal(result.modules, 1);
    assert.equal(result.stubs, 2);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test("desktop stub gate fails when a module's baseline file is removed", () => {
  const { "spec/desktop-stubs/demo.capture.json": _removed, ...rest } = fixtureCrate;
  const root = stubFixture(rest);
  try {
    const { errors } = checkDesktopStubs(root);
    assert.equal(errors.length, 1);
    assert.match(errors[0], /Un-baselined non-macOS stub\(s\) in crates\/demo\/src\/capture\/platform\.rs/);
    assert.match(errors[0], /spec\/desktop-stubs\/demo\.capture\.json/);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test("desktop stub gate fails when an undocumented silent no-op is added", () => {
  const silent = [
    "pub fn added(value: &str) -> bool {\n    let _ = value;\n    false\n}\n",
    "pub fn added() -> Option<u8> {\n    None\n}\n",
    "pub fn added() -> Vec<u8> {\n    Vec::new()\n}\n",
    "pub fn added() -> std::io::Result<()> {\n    Ok(())\n}\n",
    "pub fn added() -> usize {\n    0\n}\n",
    "impl Demo {\n    pub fn added(&self) {}\n}\n",
  ];
  for (const body of silent) {
    const root = stubFixture({
      ...fixtureCrate,
      "crates/demo/src/capture/platform.rs": fixtureCrate["crates/demo/src/capture/platform.rs"] + body,
    });
    try {
      const { errors } = checkDesktopStubs(root);
      assert.equal(errors.length, 1, body);
      assert.match(errors[0], /Un-baselined non-macOS stub crates\/demo\/src\/capture\/platform\.rs:\d+ (?:Demo::)?added/);
    } finally {
      rmSync(root, { recursive: true, force: true });
    }
  }
});

test("desktop stub gate makes baselines shrink and rejects untracked statuses", () => {
  const root = stubFixture({
    ...fixtureCrate,
    "crates/demo/src/capture/platform.rs": "pub const SUPPORTED: bool = false;\npub fn record(value: u32) {\n    println!(\"{value}\");\n}\n",
    "spec/desktop-stubs/demo.gone.json": '{"source": "crates/demo/src/gone/platform.rs", "stubs": {"x": "tracked:#1"}}\n',
  });
  try {
    const { errors } = checkDesktopStubs(root);
    assert.ok(errors.some((e) => e.includes("Stale entry record in spec/desktop-stubs/demo.capture.json")));
    assert.ok(errors.some((e) => e.includes("Stale baseline spec/desktop-stubs/demo.gone.json")));
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
  const clean = stubFixture(fixtureCrate);
  const { modules } = scanDesktopStubs(clean);
  rmSync(clean, { recursive: true, force: true });
  const errors = validateDesktopStubs({
    modules,
    baselines: new Map([
      ["demo.capture", { source: "crates/demo/src/capture/platform.rs", stubs: { SUPPORTED: "wip", record: "tracked:#0" } }],
    ]),
  });
  assert.ok(errors.some((e) => e.includes("SUPPORTED must be tracked:#N or desktop-only:<reason>")));
  assert.ok(errors.some((e) => e.includes("record must be tracked:#N or desktop-only:<reason>")));
});

test("repository desktop stub gate fails when any real baseline file is removed or a stub is added", () => {
  const { modules, unresolved } = scanDesktopStubs(repoRoot);
  const baselines = readBaselines(repoRoot);
  assert.deepEqual(unresolved, []);
  assert.deepEqual(validateDesktopStubs({ modules, baselines }), []);
  assert.ok(modules.has("app.synthetic_input"));
  for (const key of baselines.keys()) {
    const without = new Map(baselines);
    without.delete(key);
    const errors = validateDesktopStubs({ modules, baselines: without });
    assert.equal(errors.length, 1, key);
    assert.match(errors[0], new RegExp(`spec/desktop-stubs/${key.replace(/\./g, "\\.")}\\.json`));
  }
  const grown = new Map(modules);
  const synthetic = grown.get("app.synthetic_input");
  grown.set("app.synthetic_input", { ...synthetic, stubs: new Map([...synthetic.stubs, ["silently_ignored", 99]]) });
  assert.deepEqual(validateDesktopStubs({ modules: grown, baselines }), [
    "Un-baselined non-macOS stub crates/app/src/synthetic_input/platform.rs:99 silently_ignored: implement it for Linux and Windows or list it in spec/desktop-stubs/app.synthetic_input.json",
  ]);
});

test("stub parser ignores string contents, test modules, and real bodies", () => {
  const source = [
    'pub fn braces() -> &\'static str { "{}" }',
    "pub fn empty_text() -> &'static str { \"\" }",
    "#[cfg(test)]\nfn only_in_tests() {}",
    '#[cfg(target_os = "macos")]\nfn mac_only() {}',
    "fn computes(a: u8) -> u8 { a + 1 }",
    "pub(crate) unsafe fn raw() -> bool { false }",
    "trait Probe { fn probe(&self) -> Option<u8> { None } }",
    "impl<T: Clone> Probe for Holder<T> { fn probe(&self) -> Option<u8> { Some(1) } }",
  ].join("\n");
  const { stubs } = parseItems(maskRust(source), source);
  assert.deepEqual(stubs.map((s) => s.symbol), ["empty_text", "raw", "Probe::probe"]);
});

test("stub parser strips only discarded inputs, never discarded side effects", () => {
  const source = [
    "pub fn install(coordinator_ref: Weak<AppCoordinator>) {\n    let _ = coordinator().set(coordinator_ref);\n}",
    "pub fn notify(sender: Sender<u8>) -> bool {\n    let _ = sender.send(1);\n    false\n}",
    "pub fn ignored(a: u8, b: &str) -> bool {\n    let _ = (a, b);\n    false\n}",
    "pub fn borrowed(path: &Path) -> Option<u8> {\n    let _ = &path;\n    let _unused = (path,);\n    None\n}",
  ].join("\n");
  const { stubs } = parseItems(maskRust(source), source);
  assert.deepEqual(stubs.map((s) => s.symbol), ["ignored", "borrowed"]);
});

test("a flat fallback root resolves its child modules beside its own name", () => {
  const root = stubFixture({
    "crates/demo/src/lib.rs": '#[cfg_attr(target_os = "macos", path = "macos.rs")]\nmod platform;\n',
    "crates/demo/src/macos.rs": "pub fn record() {}\n",
    "crates/demo/src/platform.rs": "mod unsupported;\npub fn real() -> u8 {\n    1\n}\n",
    "crates/demo/src/platform/unsupported.rs": "pub fn nested_stub() {}\n",
    "crates/demo/src/unsupported.rs": "pub fn wrong_sibling() {}\n",
  });
  try {
    const { modules, unresolved } = scanDesktopStubs(root);
    assert.deepEqual(unresolved, []);
    assert.deepEqual(
      [...modules].map(([key, found]) => [key, found.source, [...found.stubs.keys()]]),
      [["demo.platform.unsupported", "crates/demo/src/platform/unsupported.rs", ["nested_stub"]]],
    );
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test("stub parser sees through turbofish types and return around a no-op", () => {
  const source = [
    "pub fn link() -> Option<impl Future<Output = Option<String>>> {\n    None::<std::future::Ready<Option<String>>>\n}",
    "pub fn rows() -> Vec<u8> {\n    Vec::<u8>::new()\n}",
    "pub fn done() -> Result<(), Error> {\n    Ok::<_, Error>(())\n}",
    "pub fn callbacks() -> Vec<Box<dyn Fn() -> u8>> {\n    Vec::<Box<dyn Fn() -> u8>>::new()\n}",
    "pub fn allowed() -> bool {\n    return false;\n}",
    "pub fn missing() -> Option<u8> {\n    return None;\n}",
    "pub fn early() {\n    return;\n}",
    "pub fn parsed(text: &str) -> Option<u8> {\n    text.parse::<u8>().ok()\n}",
    "pub fn found(flag: bool) -> bool {\n    return flag;\n}",
  ].join("\n");
  const { stubs } = parseItems(maskRust(source), source);
  assert.deepEqual(stubs.map((s) => s.symbol), ["link", "rows", "done", "callbacks", "allowed", "missing", "early"]);
});

test("the shared feature catalog names the same settings, phone keys and desktop-only features as the feature matrix", () => {
  const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
  const catalog = readFileSync(join(root, "crates/browsing/src/features.rs"), "utf8");
  const { settings } = JSON.parse(readFileSync(join(root, "spec/feature-matrix.json"), "utf8"));
  const specs = [...catalog.matchAll(/\bFeatureSpec \{\n([\s\S]*?)\n {4}\}/g)]
    .map(([, body]) => ({
      support: body.match(/mobile_support: MobileSupport::(\w+)/)?.[1],
      desktop: body.match(/desktop_setting_key:\s*Some\("([^"]+)"\)/)?.[1],
      mobile: body.match(/mobile_setting_key:\s*Some\("([^"]+)"\)/)?.[1],
    }))
    .filter(({ desktop }) => desktop);
  assert.ok(specs.length >= 5, "the catalog still names desktop settings");
  for (const { support, desktop, mobile } of specs) {
    const row = settings[desktop];
    assert.ok(row, `${desktop} is a setting in spec/feature-matrix.json`);
    assert.equal(mobile, row.mobileKey, `${desktop} has one phone key`);
    const desktopOnly = [row.iphone, row.android].every((status) => status.startsWith("desktop-only:"));
    assert.equal(support === "DesktopOnly", desktopOnly, `${desktop} is desktop-only in both or neither`);
  }
});

test("a number that says why a tab stays awake means the same to every engine and to the app (#15795)", () => {
  const source = (path) => readFileSync(new URL(`../../${path}`, import.meta.url), "utf8");
  const pairs = (text, pattern) => [...text.matchAll(pattern)].map((match) => [match[1], match[2]]);
  const shared = pairs(source("engine/desktop/src/ardia/desktop/ac_desktop_sleep_core.h"), /\bkDesktopKeptBy(\w+)\s*=\s*(\d+);/g);
  const number = new Map(shared.map(([reason, code]) => [reason, Number(code)]));
  assert.ok(number.size >= 10, "the shared list of reasons moved: point this test at it");
  assert.equal(new Set(number.values()).size, shared.length, "two reasons share a number");

  const mac = /enum class DiscardVeto \{([^}]*)\}/.exec(source("engine/core/src/ardia/core/ac_discard_veto.h"))?.[1] ?? "";
  const macReasons = pairs(mac, /\bk(\w+)\s*=\s*(\d+)/g);
  assert.ok(macReasons.length >= 5, "the Mac's reasons moved: point this test at them");
  for (const [reason, code] of macReasons) assert.equal(Number(code), number.get(reason), `the Mac's ${reason}`);

  const hosts = {
    "engine/linux/src/ardia/linux/ac_linux_tab_sleep.h": {
      kLinuxKeptByPostedDocument: "PostedDocument",
      kLinuxKeptByBeforeUnload: "BeforeUnload",
      kLinuxKeptByDownload: "Download",
      kLinuxKeptByCliHold: "CliHold",
      kLinuxKeptByLiveConnection: "LiveConnection",
      kLinuxKeptByWebLock: "WebLock",
      kLinuxKeptByIndexedDBLock: "IndexedDBLock",
    },
    "engine/windows/src/ardia/win/kept_pages.h": {
      kAnswersForm: "PostedDocument",
      kRunsDownload: "Download",
      kOpensLivePage: "OpenedPage",
      kUnsavedAfterUse: "BeforeUnload",
      kHoldsWebLock: "WebLock",
      kHoldsBlockingIndexedDBLock: "IndexedDBLock",
      kLiveConnection: "LiveWebRTC",
      kInspectedByAnotherClient: "DevToolsClient",
    },
  };
  for (const [path, reasons] of Object.entries(hosts)) {
    const own = pairs(source(path), /\binline constexpr int (k\w+)\s*=\s*([^;]+);/g)
      .filter(([name]) => !/SleepUnavailable$|SleptPastSoftKeeps$/.test(name));
    const taken = own.map(([name, value]) => [name, /^ardia::desktop::kDesktopKeptBy(\w+)$/.exec(value)?.[1] ?? value]);
    assert.deepEqual(Object.fromEntries(taken), reasons, `${path}: take each reason from ac_desktop_sleep_core.h, never a number of its own`);
    assert.doesNotMatch(source(path.replace(/\.h$/, ".cc")), /\bcodes\.push_back\(\s*\d/, `${path}: name the reason`);
  }

  const app = source("crates/app/src/tab_lifecycle/engine_codes.rs");
  const arms = /fn engine_code_veto\(code: i32\) -> SleepVeto \{([\s\S]*?)\n\}/.exec(app)?.[1] ?? "";
  const understood = new Map(pairs(arms, /^\s*([\d |]+) => SleepVeto::(\w+),/gm)
    .flatMap(([codes, veto]) => codes.split("|").map((code) => [Number(code), veto])));
  const meaning = {
    PostedDocument: "PostedDocument",
    BeforeUnload: "BeforeUnload",
    Download: "Download",
    CliHold: "CliSession",
    LiveWebRTC: "LiveConnection",
    LiveConnection: "LiveConnection",
  };
  for (const [reason, code] of number) {
    assert.equal(understood.get(code) ?? "Other", meaning[reason] ?? "Other", `the app takes ${code} (${reason}) for something else`);
  }
});
