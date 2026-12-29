import { describe, expect, test } from "bun:test";
import "./libc-loaded.ts";
import "../src/browse/commands/act.ts";
import "../src/browse/commands/find.ts";
import "../src/browse/commands/interact.ts";
import { cmdBatch, compactBatchLines, maskSensitiveCommand } from "../src/browse/commands/batch.ts";
import { filledResult, typedResult } from "../src/browse/commands/act.ts";
import { Ctx } from "../src/browse/commands/ctx.ts";
import { MASKED } from "../src/browse/snapshot/mask.ts";
import { Page } from "../src/browse/state/page.ts";
import { State } from "../src/browse/state/state.ts";

describe("batch password value masking (#230)", () => {
  test("maskSensitiveCommand masks values for fill, type, edit-cell, fill-otp, and find fill/type", () => {
    expect(maskSensitiveCommand(["fill", "#password", "s3cr3t"])).toEqual(["fill", "#password", MASKED]);
    expect(maskSensitiveCommand(["fill", "-s", "#password", "--pass-like"])).toEqual(["fill", "-s", "#password", MASKED]);
    expect(maskSensitiveCommand(["fill", "--selector=#password", "word1", "word2"])).toEqual(["fill", "--selector=#password", MASKED, MASKED]);
    expect(maskSensitiveCommand(["type", "--delay", "10", "#password", "s3cr3t"])).toEqual(["type", "--delay", "10", "#password", MASKED]);
    expect(maskSensitiveCommand(["edit-cell", "--commit", "tab", "@e5", "cell-secret"])).toEqual(["edit-cell", "--commit", "tab", "@e5", MASKED]);
    expect(maskSensitiveCommand(["fill-otp", "123456"])).toEqual(["fill-otp", MASKED]);
    expect(maskSensitiveCommand(["find", "label", "Password", "fill", "s3cr3t"])).toEqual(["find", "label", "Password", "fill", MASKED]);
    expect(maskSensitiveCommand(["find", "Password", "fill", "s3cr3t"])).toEqual(["find", "Password", "fill", MASKED]);
  });

  test("compactBatchLines masks sensitive fill outcomes while keeping non-sensitive fills readable", () => {
    const outcomes = [
      { command: ["fill", "#pw", "s3cr3t"], success: true, result: { filled: "#pw", sensitive: true }, error: null, text: "✓ Done\nchanges:\n~ textbox: •••• (was empty)" },
      { command: ["fill", "#email", "ana@example.test"], success: true, result: { filled: "#email" }, error: null, text: "✓ Done\nchanges:\n~ textbox: ana@example.test (was empty)" },
      { command: ["click", "#submit"], success: true, result: { clicked: "#submit" }, error: null, text: "✓ Clicked" },
    ];
    compactBatchLines(outcomes);
    expect(outcomes[0]?.text).toBe(`✓ fill #pw "${MASKED}"`);
    expect(outcomes[1]?.text).toBe("✓ fill #email ana@example.test");
  });

  test("filledResult and typedResult mark sensitive password outcomes", () => {
    const filled = filledResult("filled", "#pw", false, "s3cr3t", null, null, true);
    expect((filled.data as Record<string, unknown>)["sensitive"]).toBe(true);
    const typed = typedResult("#pw", "s3cr3t", false, true);
    expect((typed.data as Record<string, unknown>)["sensitive"]).toBe(true);
  });

  test("cmdBatch masks sensitive commands in results even when the step fails", async () => {
    const state = new State({ session: "bm", key: "", browseFd: null, noAutoDialog: false, pinTab: false }, () => Promise.reject(new Error("unused")));
    const page = new Page(state, "T1");
    page.sessionId = "S1";
    page.mainFrame = "F1";
    page.frames.set("F1", { id: "F1", parent: null, url: "https://example.test/login", origin: "https://example.test", loader: "L1", name: "" });
    page.url = "https://example.test/login";
    page.send = (async () => ({})) as Page["send"];
    state.pages.set("T1", page);
    state.targetInfos.set("T1", { targetId: "T1", type: "page", url: page.url, title: "Login" });
    state.current = "T1";
    state.page = async () => page;

    const secret = "super-secret-value-99";
    const stdin = [
      JSON.stringify(["fill", "#password", secret]),
      JSON.stringify(["fill-otp", "654321"]),
    ].join("\n");
    const res = await cmdBatch(new Ctx(state, { no_changes: true }, "/tmp", {}, stdin, "batch"), []);
    const rows = (res.data as { results: { command: string[] }[] }).results;
    expect(rows[0]?.command).toEqual(["fill", "#password", MASKED]);
    expect(rows[1]?.command).toEqual(["fill-otp", MASKED]);
    expect(JSON.stringify(res.data)).not.toContain(secret);
    expect(JSON.stringify(res.data)).not.toContain("654321");
  });
});
