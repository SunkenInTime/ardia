import { copyFileSync, existsSync, mkdirSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { sleep } from "../../lib/instance.mjs";

export function contentMarks(marks, since, window) {
  const content = marks.find((m) => m.content >= since && (window === undefined || m.window === window));
  return { content, committed: content && marks.find((m) => m.committed >= content.content && m.window === content.window) };
}

export async function waitForContentMarks(read, since, window, timeoutMs = 5000) {
  let found = contentMarks(read(), since, window);
  for (const end = Date.now() + timeoutMs; !found.committed && Date.now() < end; ) {
    await sleep(20);
    found = contentMarks(read(), since, window);
  }
  return found;
}

export async function keepMissingMark({ dir, marks, appLog, windows, picture }) {
  const kept = [], problems = [];
  let drawn = "its window state couldn't be read";
  const step = async (what, run) => {
    try {
      await run();
    } catch (error) {
      problems.push(`${what}: ${error.message}`);
    }
  };
  await step("folder", () => {
    rmSync(dir, { recursive: true, force: true });
    mkdirSync(dir, { recursive: true });
  });
  for (const [name, from] of [["marks.jsonl", marks], ["app.log", appLog]]) {
    await step(name, () => {
      if (!existsSync(from)) return;
      copyFileSync(from, join(dir, name));
      kept.push(name);
    });
  }
  await step("windows.json", async () => {
    const state = await windows().catch((error) => ({ error: error.message }));
    writeFileSync(join(dir, "windows.json"), JSON.stringify(state, null, 2));
    kept.push("windows.json");
    const frames = (state?.windows ?? []).map((w) => w.frame_count).filter(Number.isFinite);
    if (frames.length) drawn = `frames its windows drew: ${frames.join(", ")}`;
  });
  await step("window.png", () => {
    if (picture(join(dir, "window.png"))) kept.push("window.png");
  });
  return [drawn, kept.length ? `${kept.join(", ")} in ${dir}` : "nothing could be kept", ...problems].join("; ");
}
