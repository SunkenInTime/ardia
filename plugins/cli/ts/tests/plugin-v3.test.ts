import { afterAll, describe, expect, test } from "bun:test";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { manifestId, manifestProblems } from "../src/plugin-rules.ts";
import type { JsonObject } from "../src/json.ts";
import { loadJson } from "../src/util/json-decode.ts";

const CLI_MANIFEST = path.resolve(import.meta.dir, "..", "..", "plugin.json");
const DATA = fs.mkdtempSync(path.join(os.tmpdir(), "ardia-plugin-v3-"));

afterAll(() => {
  fs.rmSync(DATA, { recursive: true, force: true });
});

function parse(text: string): JsonObject {
  return loadJson(text) as JsonObject;
}

describe("manifest v3 validation", () => {
  test("plugins/cli/plugin.json passes manifest v3 checks", () => {
    const doc = parse(fs.readFileSync(CLI_MANIFEST, "utf8"));
    expect(doc.get("manifest")).toBe(3n);
    expect(manifestId(doc)).toBe("cli");
    expect(manifestProblems({ data_dir: DATA }, doc)).toEqual([]);
  });

  test("rejects missing capabilities.programs when contributes.programs is declared", () => {
    const doc = parse(
      JSON.stringify({
        manifest: 3,
        id: "tool",
        name: "Tool",
        main: "dist/main.js",
        contributes: { programs: [{ name: "tool", path: "bin/tool" }] },
      }),
    );
    expect(manifestProblems({ data_dir: DATA }, doc)).toContain("contributes.programs needs capabilities.programs");
  });

  test("rejects invalid v3 ids and unknown capabilities", () => {
    const doc = parse(
      JSON.stringify({
        manifest: 3,
        id: "Bad_ID",
        name: "Bad",
        main: "dist/main.js",
        capabilities: { bogus: true },
      }),
    );
    const problems = manifestProblems({ data_dir: DATA }, doc);
    expect(problems).toContain("id must be 1 to 64 lowercase letters, digits and dashes");
    expect(problems).toContain("capabilities.bogus is not a capability Ardia knows");
  });

  test("rejects bidi control characters and invalid detail capability values", () => {
    const doc = parse(
      JSON.stringify({
        manifest: 3,
        id: "tool",
        name: "Safe\u202eName",
        main: "dist/main.js",
        capabilities: { process: 123, fs: ["ok", ""], net: {}, webview: true },
      }),
    );
    const problems = manifestProblems({ data_dir: DATA }, doc);
    expect(problems).toContain("name must be 1 to 80 bytes with no control characters");
    expect(problems).toContain("capabilities.process must be true, false or a list of what it uses");
    expect(problems).toContain("capabilities.fs items must be short text with no control characters");
    expect(problems).toContain("capabilities.net must be true, false or a list of what it uses");
    expect(problems).toContain("capabilities.webview must be a list of origins or patterns");
  });

  test("rejects unknown top-level or nested keys and malformed versions", () => {
    const doc = parse(
      JSON.stringify({
        manifest: 3,
        id: "tool",
        name: "Tool",
        version: "not-semver",
        main: "dist/main.js",
        permissions: { secrets: true },
        process: { run: ["/bin/sh"] },
        capabilities: { programs: true },
        contributes: {
          bogus: [],
          programs: [{ name: "tool", path: "bin/tool", extra: true }],
        },
        telemetry: { title: "Usage", items: ["Count"], extra: 1 },
      }),
    );
    const problems = manifestProblems({ data_dir: DATA }, doc);
    expect(problems).toContain("permissions isn't a key of a manifest v3 plugin");
    expect(problems).toContain("process isn't a key of a manifest v3 plugin");
    expect(problems).toContain("version must be MAJOR.MINOR.PATCH (optional -prerelease)");
    expect(problems).toContain("contributes.bogus isn't a key of contributes");
    expect(problems).toContain("contributes.programs[0].extra isn't a key of contributes.programs[0]");
    expect(problems).toContain("telemetry.extra isn't a key of telemetry");
  });

  test("rejects malformed contribution lists and does not count them as entry points", () => {
    const doc = parse(
      JSON.stringify({
        manifest: 3,
        id: "tool",
        name: "Tool",
        contributes: { docks: [null], shortcuts: "nope" },
      }),
    );
    const problems = manifestProblems({ data_dir: DATA }, doc);
    expect(problems).toContain("contributes.docks must hold objects");
    expect(problems).toContain("contributes.shortcuts must be a list of at most 64");
    expect(problems).toContain("a plugin needs main, a dock, a slot or a contribution");
  });
});

describe("a plugin.schema.json an older Ardia left behind", () => {
  const STALE_SCHEMA = {
    $schema: "https://json-schema.org/draft/2020-12/schema",
    type: "object",
    if: { properties: { manifest: { const: 2 } }, required: ["manifest"] },
    then: { properties: { manifest: { const: 2, description: "The manifest's version" } } },
    else: { properties: { manifest: { type: "integer", minimum: 0, maximum: 1, description: "Version 1 manifests still load; Ardia reads them as version 2" } } },
  };

  function staleData(where: "config" | "config-schema"): string {
    const data = fs.mkdtempSync(path.join(DATA, `stale-${where}-`));
    fs.mkdirSync(path.join(data, where), { recursive: true });
    fs.writeFileSync(path.join(data, where, "plugin.schema.json"), JSON.stringify(STALE_SCHEMA));
    return data;
  }

  for (const where of ["config", "config-schema"] as const) {
    test(`Command Line's manifest 3 still checks clean with a manifest 2 schema in ${where}/`, () => {
      const doc = parse(fs.readFileSync(CLI_MANIFEST, "utf8"));
      const problems = manifestProblems({ data_dir: staleData(where) }, doc);
      expect(problems.filter((problem) => problem.includes("needs a newer Ardia"))).toEqual([]);
      expect(problems).toEqual([]);
    });

    test(`a manifest 4 plugin is still refused with a manifest 2 schema in ${where}/`, () => {
      const doc = parse(JSON.stringify({ manifest: 4, id: "later", name: "Later", main: "dist/main.js" }));
      expect(manifestProblems({ data_dir: staleData(where) }, doc)).toEqual(["manifest 4 needs a newer Ardia (this one reads up to 3)"]);
    });
  }
});
