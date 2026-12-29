import { expect, test } from "bun:test";
import { designed, designedText, withoutRemedies } from "./divergences.ts";
import type { Comparable } from "./compare.ts";

const empty = (): Comparable =>
  ({
    status: 0,
    stdout: { bytes: Buffer.from("") },
    stderr: { bytes: Buffer.from("") },
    requests: [],
    daemon_requests: [],
    telemetry: [],
    queued: [],
    usage: null,
    flush: null,
    files: new Map(),
    helpers: [],
    timed_out: false,
  }) as unknown as Comparable;

test("a remedy is dropped only from a failure envelope, never from a command's own payload", () => {
  expect(withoutRemedies('{"success":false,"data":null,"error":"x","code":"stale_ref","remedy":"ardia browse snapshot -i"}')).toBe('{"success":false,"data":null,"error":"x","code":"stale_ref"}');
  const payload = '{"success":true,"data":{"remedy":"ardia browse snapshot -i","code":"stale_ref"},"error":null}';
  expect(withoutRemedies(payload)).toBe(payload);
  const nested = '{"success":false,"data":{"code":"x","remedy":"ardia nope"},"error":"y"}';
  expect(withoutRemedies(nested)).toBe(nested);
  const rows = '[{"command":["click"],"success":false,"result":null,"error":"e","code":"stale_ref","remedy":"ardia browse snapshot -i"},{"command":["read"],"success":true,"result":{"remedy":"ardia keep"},"error":null}]';
  expect(withoutRemedies(rows)).toBe('[{"command":["click"],"success":false,"result":null,"error":"e","code":"stale_ref"},{"command":["read"],"success":true,"result":{"remedy":"ardia keep"},"error":null}]');
  expect(designedText("✗ gone (stale_ref)\n  remedy: ardia browse snapshot -i\n").text).toBe("✗ gone\n");
  expect(designedText("✗ odd (Bad Code)\n").text).toBe("✗ odd (Bad Code)\n");
});

test("only the shipped skill folders' commands.md is set aside; any other file by that name is compared", () => {
  const fresh = empty();
  const body = { bytes: Buffer.from("x") };
  fresh.files.set("outside/proj/.claude/skills/ardia/references/commands.md", ["written", "file", 420, body]);
  fresh.files.set("outside/notes/references/commands.md", ["written", "file", 420, body]);
  fresh.files.set("outside/proj/.claude/skills/other/references/commands.md", ["written", "file", 420, body]);
  expect([...designed(fresh).files.keys()]).toEqual(["outside/notes/references/commands.md", "outside/proj/.claude/skills/other/references/commands.md"]);
});

test("a remedy inside a successful payload or a successful batch row is never dropped", () => {
  const success = '{"success":true,"data":[{"success":false,"remedy":"ardia browse snapshot -i"}],"error":null}';
  expect(withoutRemedies(success)).toBe(success);
  const okRow = '[{"command":["read"],"success":true,"result":null,"error":null,"remedy":"ardia keep"},{"command":["click"],"success":false,"result":null,"error":"e","code":"stale_ref","remedy":"ardia browse snapshot -i"}]';
  expect(withoutRemedies(okRow)).toBe('[{"command":["read"],"success":true,"result":null,"error":null,"remedy":"ardia keep"},{"command":["click"],"success":false,"result":null,"error":"e","code":"stale_ref"}]');
});

test("Linux GPUI fixtures check the full nested profile outcome and keep Linux control diagnostics", async () => {
  const { loadCases } = await import("./cases.ts");
  const { expectedFor, decodeExpected, compare } = await import("./compare.ts");
  const cases = loadCases();
  const profile = cases.find((row) => row.id === "pinned--live-json")!;
  const expected = decodeExpected(expectedFor(profile, "linux")!);
  expect(expected.status).toBe(0);
  expect(compare(expected, decodeExpected(profile.expected!), false)).toEqual([]);
  expect(compare(decodeExpected(profile.expectedLinux!), expected, false).map(([field]) => field)).toContain("status");
  const bad = cases.find((row) => row.id === "scripts--uninstall-control-mode")!;
  const { stderr } = decodeExpected(expectedFor(bad, "linux")!);
  expect("bytes" in stderr && stderr.bytes.toString()).toBe('ardia: Ardia isn\'t running, or "Let the ardia command control Ardia" is off in Settings. (ArdiaControl.json must be mode 0600)\n');
  for (const id of ["history--live-json", "scripts--uninstall-by-id", "scripts--uninstall-scripts-link"]) {
    const row = cases.find((item) => item.id === id)!;
    expect(compare(decodeExpected(expectedFor(row, "linux")!), decodeExpected(row.expected!), false)).toEqual([]);
  }
  expect(expectedFor({ ...profile, files: [] }, "linux")).toBe(profile.expectedLinux);
  expect(expectedFor({ ...profile, files: [...profile.files, ["data/ArdiaControl.json", null]] }, "linux")).toBe(profile.expectedLinux);
  expect(expectedFor({ ...profile, command: "windows" }, "linux")).toBe(profile.expectedLinux);
  expect(expectedFor(profile, "darwin")).toBe(profile.expected);
});
