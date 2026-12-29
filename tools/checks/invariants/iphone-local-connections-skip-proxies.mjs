import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { test } from "node:test";
import { read, root } from "../../../scripts/lib/gpui-source.mjs";

const connections = (code) => [...code.matchAll(/\bNWConnection\s*\(((?:[^()]|\((?:[^()]|\([^()]*\))*\))*)\)/g)].map(({ index, 1: given }) => {
  const parameters = given.match(/\busing:\s*([\w.]+)/)?.[1];
  const own = code.lastIndexOf(`let ${parameters} = NWParameters`, index);
  return own >= 0 && code.slice(own, index).includes(`${parameters}.preferNoProxies = true`);
});

test("every connection the iPhone app and its tests open skips the system's proxies (#17653)", () => {
  const files = execFileSync("git", ["-C", root, "ls-files", "-z", "--", "apps/ios/*.swift"], { encoding: "utf8" }).split("\0").filter(Boolean);
  const found = files.flatMap((path) => connections(read(path)).map((direct) => ({ path, direct })));
  assert.ok(found.length >= 3, `only ${found.length} connections were found`);
  assert.deepEqual(found.filter(({ direct }) => !direct).map(({ path }) => path), [], "set preferNoProxies: without it macOS at times refuses a connection to a new local listener with Address already in use");
});

test("the connection check rejects the test helper as it was", () => {
  assert.deepEqual(connections("let connection = NWConnection(to: endpoint, using: .tcp)"), [false]);
  assert.deepEqual(connections("let connection = NWConnection(\n  to: endpoint,\n  using: .tcp\n)"), [false]);
  assert.deepEqual(connections("NWConnection(to: .hostPort(host: .ipv4(.loopback), port: port), using: .tcp)"), [false]);
  assert.deepEqual(connections("let parameters = NWParameters.tcp\nlet connection = NWConnection(to: endpoint, using: parameters)"), [false]);
  assert.deepEqual(connections("let parameters = NWParameters.tcp\nparameters.preferNoProxies = true\nlet connection = NWConnection(to: endpoint, using: parameters)"), [true]);
});
