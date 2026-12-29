import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";

const WORLD = readFileSync(new URL("../assets/webkit/world.js", import.meta.url), "utf8").replace(/\r\n/g, "\n");
const START = "  let typed = false;\n";
const END = 'typed && post("typed"));\n';

export function page(userActive = false) {
  const from = WORLD.indexOf(START);
  const to = WORLD.indexOf(END, from);
  assert.ok(from > 0 && to > from, "world.js notes edits in one block");
  const listeners = {};
  const posted = [];
  const addEventListener = (type, run, capture) => {
    if (capture || type === "pageshow") (listeners[type] ??= []).push(run);
  };
  vm.runInNewContext(`(() => {${WORLD.slice(from, to + END.length)}})()`, {
    addEventListener,
    navigator: { userActivation: { isActive: userActive } },
    queueMicrotask,
    post: (...args) => posted.push(args),
  });
  const send = (type, field, more = {}) => {
    const event = { type, isTrusted: true, target: field, composedPath: () => [field], ...more };
    for (const run of listeners[type] ?? []) run(event);
  };
  return { posted, send };
}
