import assert from "node:assert/strict";
import { test } from "node:test";
import { workflows } from "./workflows.mjs";

const { publish, "perf-gate": perf, ...others } = workflows.release.jobs;
const platforms = ["macos", "linux", "windows"];
const results = ["success", "failure", "cancelled", "skipped"];
const downloads = (job) => job.steps.filter(({ uses }) => uses?.startsWith("actions/download-artifact@")).map((step) => step.with.name);

const expression = publish.if.trim().replace(/^\$\{\{([\s\S]*)\}\}$/, "$1").replace(/\bneeds\.([\w-]+)\./g, 'needs["$1"].');
const evaluate = new Function("needs", "inputs", "cancelled", `return Boolean(${expression});`);
const publishes = (changed = {}, inputs = {}, cancelled = false) => {
  const needs = Object.fromEntries(publish.needs.map((name) => [name, { result: changed[name] ?? "success", outputs: { tag_sha: "" } }]));
  return evaluate(needs, { from_run: "", dry_run: false, skip_perf: false, ...inputs }, () => cancelled);
};

test("perf-gate starts as soon as macos finishes and reads only its Apple Silicon artifact", () => {
  assert.deepEqual(perf.needs, ["generalized-tests", "macos"]);
  assert.deepEqual(downloads(perf), ["macos-arm64"]);
  assert.doesNotMatch(JSON.stringify(perf), /needs\.(?:linux|windows)\b/);
  assert.doesNotMatch(perf.if, /\b(?:always|failure|cancelled)\(\)/);
});

test("publish waits for every platform and perf-gate, and no other job depends on perf-gate", () => {
  for (const name of ["generalized-tests", ...platforms, "perf-gate"]) assert.ok(publish.needs.includes(name), name);
  for (const [name, job] of Object.entries(others)) assert.ok(![job.needs ?? []].flat().includes("perf-gate"), name);
});

test("publish runs only when all three platforms succeed, whatever perf-gate says", () => {
  for (const dry_run of [true, false]) {
    for (const skip_perf of [true, false]) {
      for (const macos of results) for (const linux of results) for (const windows of results) for (const gate of results) {
        const expected = [macos, linux, windows].every((result) => result === "success") && (gate === "success" || (skip_perf && gate === "skipped"));
        const needs = { macos, linux, windows, "perf-gate": gate };
        assert.equal(publishes(needs, { dry_run, skip_perf }), expected, JSON.stringify({ ...needs, dry_run, skip_perf }));
      }
    }
  }
  assert.equal(publishes({ "generalized-tests": "failure" }), false);
  assert.equal(publishes({}, {}, true), false);
});
