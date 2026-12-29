import assert from "node:assert/strict";
import { test } from "node:test";
import { app, maskLiterals, production, read, rust } from "../../../scripts/lib/gpui-source.mjs";

const WAIT = /\b(?:sleep(?:_until|_under)?|timer|import_tick|history_worker)\s*\(/g;
const STOPS_SOON = {
  "bookmark_engine/off_main.rs waited": [2, "only runs when no thread could start, and tries again after 5 seconds"],
  "control_ops/challenge.rs look_with": [1, "ends at the call's deadline"],
  "control_ops/challenge.rs open": [2, "ends at the call's deadline"],
  "control_ops/devtools_inspect.rs open": [1, "ends at OPEN_TIMEOUT"],
  "control_ops/logpoints.rs held_for": [1, "ends at OPENING_WAIT"],
  "hidden_windows/reservation.rs reserve_hidden": [1, "ends at the caller's deadline"],
  "live/session.rs run_on_coordinator": [1, "ends after LOAD_MAX_TRIES"],
};
const unlisted = (found, listed) => found.filter(({ name }) => found.filter((one) => one.name === name).length > (listed[name]?.[0] ?? 0)).map(({ at }) => at);
const outdated = (found, listed) => Object.keys(listed).filter((name) => found.filter((one) => one.name === name).length < listed[name][0]);
const closing = (code, open) => {
  for (let at = open, depth = 0; at < code.length; at += 1) {
    if ("([{".includes(code[at])) depth += 1;
    else if (")]}".includes(code[at]) && (depth -= 1) === 0) return at;
  }
  return code.length;
};
const opening = (code, from) => {
  for (let at = from - 1, depth = 0; at >= 0; at -= 1) {
    if (code[at] === "}") depth += 1;
    else if (code[at] === "{" && (depth -= 1) < 0) return at;
  }
  return -1;
};
const flat = (code) => {
  let out = "", depth = 0;
  for (const letter of code) {
    if (letter === "}") depth -= 1;
    if (depth === 0) out += letter;
    if (letter === "{") depth += 1;
  }
  return out;
};
const name = String.raw`\blet\s+(?:(?:Some|Ok)\(\s*)?(?:mut\s+)?(\w+)\)?\s*(?::[^=;]*)?=\s*`;
const strong = new RegExp(String.raw`(\b(?:if|while)\s+|&&\s*)?${name}(?:(?:(?!\bmatch\b)[^;{}])*?\.upgrade\(\)(?!\s*\.(?!(?:filter|ok_or|ok_or_else|unwrap|expect)\b))|Arc::clone\(\s*&?self\s*\)\s*;|match\s+[^;{}]*\.upgrade\(\)\s*\{)`, "g");
const handsBackTheApp = /\bSome\(\s*(\w+)\s*\)\s*(?:if\b[^=]*)?=>\s*(?:\{\s*)?\1\b\s*[,}]/;
const alias = new RegExp(String.raw`${name}(?:Arc::clone\(\s*&?(\w+)\s*\)|(\w+)\.clone\(\))\s*;`, "g");
const kept = (code, { until, whole = code, self = false } = {}) => {
  const names = [...code.matchAll(strong)].filter((found) => until !== undefined || !found[1])
    .filter((found) => !/\bmatch\b/.test(found[0]) || handsBackTheApp.test(whole.slice(whole.indexOf(found[0]) + found[0].length).split(";")[0]))
    .filter((found) => !/\.weak\(\)\s*$/.test(code.slice(found.index).split(";")[0]))
    .map((found) => ({ name: found[2], at: found.index }));
  for (const found of code.matchAll(alias)) {
    const from = found[2] ?? found[3];
    if (from === "self" ? self : names.some((one) => one.name === from)) names.push({ name: found[1], at: found.index });
  }
  return [...new Set(names.filter((one) => !new RegExp(`\\bdrop\\(\\s*${one.name}\\s*\\)`).test(code.slice(one.at) + (until ?? ""))).map((one) => one.name))];
};
const binding = /\bdrop\(\s*(\w+)\s*\)|\blet\s+(?:(?:Some|Ok)\(\s*)?(?:mut\s+)?(\w+)\)?\s*(?::[^=;]*)?=\s*(?:(?:Arc::clone\(\s*&?(\w+)\s*\)|(\w+)\.clone\(\))\s*;)?/g;
const clonesOfOuter = (scopes) => {
  const app = new Set(), clones = new Set();
  for (const { opens, inside } of scopes) {
    for (const [, dropped, to, one, other] of `${opens};${inside}`.matchAll(binding)) {
      const cloned = app.has(one ?? other);
      for (const names of [app, clones]) names.delete(dropped ?? to);
      if (cloned) app.add(to) && clones.add(to);
      else if (to && kept(opens, { until: "" }).includes(to) && !inside.includes(`let ${to} `)) app.add(to);
    }
  }
  return [...clones];
};
const lineOf = (code, at) => code.slice(0, at).split("\n").length;
const headerOf = (code, open) => {
  const before = code.slice(0, open);
  return before.slice(Math.max(before.lastIndexOf(";"), before.lastIndexOf("}"), before.lastIndexOf("{")) + 1);
};
const inAppImpl = (code, at) => {
  for (let open = opening(code, at); open >= 0; open = opening(code, open)) {
    const header = headerOf(code, open);
    if (/(?:^|\])\s*(?:unsafe\s+)?impl\b/.test(header)) return /\bimpl\s+(?:[\w:]+\s+for\s+)?AppCoordinator\b/.test(header);
  }
  return false;
};
const holders = (source) => {
  const code = maskLiterals(source);
  const found = [];
  for (const wait of code.matchAll(WAIT)) {
    if (/\bfn\s+$/.test(code.slice(0, wait.index)) || !/^\)?\s*(?:\)\s*)*\.await\b/.test(code.slice(closing(code, wait.index + wait[0].length - 1) + 1))
      && !/select\([^;]*$/.test(code.slice(Math.max(0, wait.index - 200), wait.index))) continue;
    let from = wait.index;
    for (let open = opening(code, from); open >= 0; from = open, open = opening(code, from)) {
      const header = headerOf(code, open);
      const start = open - header.length;
      const isApp = inAppImpl(code, wait.index);
      const scope = (begin, end) => kept(flat(code.slice(begin, end)), { whole: code.slice(begin, end), self: isApp });
      const held = [...scope(open + 1, from), ...kept(header, { until: flat(code.slice(open + 1, from)) })];
      const named = /\basync\s+fn\s+(\w+)/.exec(header);
      if (named && (/:\s*(?:&\s*)?(?:Arc<\s*)?AppCoordinator\b/.test(header) || isApp && /\(\s*(?:&\s*self\b|self\s*:)/.test(header))) held.push("its caller's app");
      if (/\basync\s+move\s*$/.test(header)) {
        const outer = [], scopes = [];
        for (let inner = start, around = opening(code, start); around >= 0; inner = around, around = opening(code, around)) {
          const opens = headerOf(code, around);
          outer.push(...scope(around + 1, inner), ...kept(opens, { until: "" }));
          scopes.unshift({ opens, inside: flat(code.slice(around + 1, inner)) });
          if (/\bfn\s+\w+/.test(opens) || /\basync\s+(?:move\s*)?$/.test(opens)) break;
        }
        const body = code.slice(open, closing(code, open));
        held.push(...outer.filter((name) => new RegExp(`\\b${name}\\b`).test(body)));
        held.push(...clonesOfOuter(scopes).filter((name) => new RegExp(`(?<!\\.\\s*)\\b${name}\\b(?!\\s*:)`).test(body) && !new RegExp(`\\blet\\b[^=;]*\\b${name}\\b|\\bdrop\\(\\s*${name}\\s*\\)`).test(body)));
      }
      if (held.length) {
        const fns = [...code.slice(0, wait.index).matchAll(/\bfn\s+(\w+)/g)];
        found.push({ fn: fns.at(-1)?.[1], line: lineOf(code, wait.index), held });
        break;
      }
      if (named || /\basync\s+(?:move\s*)?$/.test(header) || /\bfn\s+\w+/.test(header)) break;
    }
  }
  return found;
};

test("a task that waits for a timer or a history worker doesn't keep the app alive (#17542)", () => {
  const found = rust(app).flatMap((path) => holders(production(read(path))).map(({ fn, line, held }) => ({ name: `${path.slice(app.length + 1)} ${fn}`, at: `${path}:${line} holds ${held.join(", ")}` })));
  assert.deepEqual(unlisted(found, STOPS_SOON), [], "keep a Weak and upgrade it again after the wait: the app may own this task, and then neither ever goes away");
  assert.deepEqual(outdated(found, STOPS_SOON), [], "lower the count, or remove what no longer waits like this");
});

test("the rule finds each way a waiting task held the app", () => {
  const held = (code) => holders(code).length;
  const task = (body) => `impl AppCoordinator {\n fn go(&self) {\n  let me = self.weak();\n  self.spawn(async move {\n${body}\n  });\n }\n}`;
  assert.equal(held(task("let Some(me) = me.upgrade() else { return };\nsleep(WAIT).await;")), 1);
  assert.equal(held(task("while let Some(me) = me.upgrade() {\nme.look();\nsleep(WAIT).await;\n}")), 1);
  assert.equal(held(task("while let Some(me) = me.upgrade() {\ndrop(me);\nsleep(WAIT).await;\n}")), 0);
  assert.equal(held(task("if let Some(me) = me.upgrade() { me.look(); }\nsleep(WAIT).await;")), 0);
  assert.equal(held(task("sleep(WAIT).await;\nlet Some(me) = me.upgrade() else { return };\nme.look();")), 0);
  assert.equal(held("impl AppCoordinator {\n fn go(self: &Arc<Self>) {\n  let me = Arc::clone(self);\n  self.spawn(async move { loop { me.look(); sleep(WAIT).await; } });\n }\n}"), 1);
  assert.equal(held("impl AppCoordinator {\n async fn follow(self: &Arc<Self>) {\n  loop { sleep(WAIT).await; }\n }\n}"), 1);
  assert.equal(held("impl Load {\n async fn apply(&self, app: &AppCoordinator) {\n  history_worker(app, move || prepare()).await;\n }\n}"), 1);
  assert.equal(held("impl Load {\n async fn apply(&self, app: &Weak<AppCoordinator>) {\n  history_worker(app, move || prepare()).await;\n }\n}"), 0);
  assert.equal(held(task("let me = me.upgrade().unwrap();\nsleep(WAIT).await;")), 1);
  assert.equal(held(task("let me = match me.upgrade() { Some(me) => me, None => return };\nsleep(WAIT).await;")), 1);
  assert.equal(held(task("let ready = match me.upgrade() { Some(me) => me.ready(), None => return };\nsleep(WAIT).await;")), 0);
  assert.equal(held(task("let ready = me.upgrade().map(|me| me.ready());\nsleep(WAIT).await;")), 0);
  assert.equal(held(task("let Some(me) = me.upgrade() else { return };\nlet other = me.clone();\ndrop(me);\nsleep(WAIT).await;")), 1);
  assert.equal(held("impl AppCoordinator {\n fn go(self: &Arc<Self>) {\n  let me = self.clone();\n  self.spawn(async move { sleep(WAIT).await; me.look(); });\n }\n}"), 1);
  assert.equal(held("impl AppCoordinator {\n async fn go(&self, ready: impl Fn() -> bool) {\n  loop { sleep(WAIT).await; }\n }\n}"), 1);
  assert.equal(held("impl Search {\n fn go(&self) {\n  let me = self.clone();\n  spawn(async move { sleep(WAIT).await; me.look(); });\n }\n}"), 0);
  assert.equal(held("impl AppCoordinator {\n fn go(&self, weak: Weak<Self>) {\n  if let Some(me) = weak.upgrade() {\n   self.spawn(async move { sleep(WAIT).await; me.look(); });\n  }\n }\n}"), 1);
  assert.equal(held("impl AppCoordinator {\n fn go(&self, weak: Weak<Self>) {\n  if let Some(me) = weak.upgrade() {\n   me.look();\n   self.spawn(async move { sleep(WAIT).await; });\n  }\n }\n}"), 0);
  assert.equal(held(task("let me = me.upgrade().unwrap().weak();\nsleep(WAIT).await;")), 0);
  assert.equal(held(task("let me = me.upgrade().unwrap().clone();\nsleep(WAIT).await;")), 1);
  assert.equal(held(task("let me = match me.upgrade() { Some(me) => { me } None => return };\nsleep(WAIT).await;")), 1);
  assert.equal(held(task("let ready = match me.upgrade() { Some(me) => { me.ready() } None => return };\nsleep(WAIT).await;")), 0);
  const cloned = (before, body, first = "") => held(`impl AppCoordinator {\n fn go(&self, weak: Weak<Self>) {\n  if let Some(me) = weak.upgrade() {\n   ${before}\n   self.spawn(async move { ${first} sleep(WAIT).await; ${body} });\n  }\n }\n}`);
  assert.equal(cloned("let other = me.clone();", "other.look();"), 1);
  assert.equal(cloned("let other = Arc::clone(&me);", "other.look();"), 1);
  assert.equal(cloned("let other = me.clone(); let third = other.clone();", "third.look();"), 1);
  assert.equal(cloned("let other = me.clone();", "look();"), 0);
  assert.equal(cloned("let other = me.clone(); let other = other.weak();", "other.upgrade();"), 0);
  assert.equal(cloned("let me = me.weak(); let other = me.clone();", "other.upgrade();"), 0);
  assert.equal(cloned("let other = me.clone();", "let other = 1; look(other);"), 0);
  assert.equal(cloned("let other = me.clone();", "view.other.look();"), 0);
  assert.equal(cloned("let other = me.clone();", "", "drop(other);"), 0);
});

test("a listed place can't gain another wait, and the list only shrinks", () => {
  const found = [{ name: "a.rs one", at: "a.rs:1" }, { name: "a.rs one", at: "a.rs:2" }];
  assert.deepEqual(unlisted(found, { "a.rs one": [2] }), []);
  assert.deepEqual(unlisted(found, { "a.rs one": [1] }), ["a.rs:1", "a.rs:2"]);
  assert.deepEqual(unlisted(found, {}), ["a.rs:1", "a.rs:2"]);
  assert.deepEqual(outdated(found, { "a.rs one": [3], "b.rs two": [1] }), ["a.rs one", "b.rs two"]);
});
