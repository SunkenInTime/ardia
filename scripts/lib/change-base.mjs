import { execFileSync } from "node:child_process";
import { root } from "./gpui-source.mjs";

export const gitIn = (cwd) => (...args) => {
  try {
    return execFileSync("git", args, { cwd, encoding: "utf8", maxBuffer: 1 << 26, stdio: ["ignore", "pipe", "ignore"] });
  } catch {
    return null;
  }
};

export function changeBase({ cwd = root, event = process.env.GITHUB_EVENT_NAME } = {}) {
  const git = gitIn(cwd);
  const merge = event === "pull_request" && git("rev-parse", "--verify", "HEAD^2") !== null;
  const base = (merge ? git("rev-parse", "HEAD^1") : git("merge-base", "HEAD", "origin/main"))?.trim() || null;
  return { merge, base };
}
