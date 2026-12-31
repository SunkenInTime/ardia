import { execFileSync } from "node:child_process";
import { appendFileSync, existsSync, readFileSync, realpathSync } from "node:fs";
import { pathToFileURL } from "node:url";

export function plan(files, { full = false, draft = false, main = false } = {}) {
  const touches = (pattern) => files.some((path) => pattern.test(path));
  const mobilePath = /^(apps\/(ios|android)\/|mobile\/|crates\/(mobile(?:-ux)?|uniffi-bindgen|import-ffi)\/)/;
  const shared = full || touches(/^(Cargo\.(toml|lock)$|rust-toolchain\.toml$|\.cargo\/|\.config\/|\.github\/(actions\/|workflows\/(ci|release)\.yml)|scripts\/(build|ci|lib|release)\/|packaging\/cli\/|third_party\/|spec\/data\/|official-plugins\.json$|version\.env$)/);
  const cli = full || touches(/^(plugins\/cli\/|scripts\/release\/cli-|\.github\/(actions\/cli\/|workflows\/release-plugins\.yml)|crates\/app\/src\/(control_|ipc[._/]|coordinator\/control_socket\.rs$|plugins\/folders\/shared_table\.json$))/);
  const desktop = shared || files.some((file) => !mobilePath.test(file) && !file.startsWith("plugins/cli/") && /^(crates|plugins|engine)\//.test(file) && !/^engine\/(ios|linux|windows|prebuilt)\//.test(file));
  const ready = full || !draft;
  const affected = (os) => ready && (desktop || touches(new RegExp(`^(packaging/${os}/|engine/(${os}/|prebuilt/${os}[-.])|\\.github/workflows/_os-${os}\\.yml$)`)));
  const both = full || touches(/^(mobile\/|scripts\/mobile\/|\.github\/workflows\/_mobile\.yml$|Cargo\.(toml|lock)$|rust-toolchain\.toml$|spec\/data\/(bangList\.json|tlds\.ts)$|crates\/(mobile[^/]*|uniffi-bindgen|import-ffi|import-core|engine-ffi|omnibox|browsing|content-rules|crypto|flight-recorder|sync-core|sync-merge|sync-protocol|theme)\/)/);
  const ios = both || touches(/^apps\/ios\//);
  const android = both || touches(/^apps\/android\//);
  return {
    macos: affected("macos") || (ready && touches(/^(scripts\/(?:dev|perf)\/|scripts\/native-popover\.test\.mjs$|tools\/checks\/(?:invariants|ux-invariants))/)),
    linux: affected("linux") || (ready && touches(/^packaging\/nix\//)),
    windows: affected("windows"),
    parity: touches(/^(spec\/(feature-matrix\.json$|desktop-stubs\/)|engine\/desktop-unsupported-ops\.json$)/),
    arm64: full || main || touches(/arm64|aarch64/),
    mobile: ready && (ios || android),
    cli,
    ios,
    android,
    web: full || touches(/^(apps\/(site|docs|dashboard|bot|vault)\/|scripts\/lib\/|infra\/|integrations\/|crates\/web-demo\/|spec\/data\/|pnpm-(lock|workspace)\.yaml$|package\.json$)/),
    deny: full || touches(/^(Cargo\.lock$|(.+\/)?Cargo\.toml$|rust-toolchain\.toml$|\.cargo\/config(\.toml)?$|\.config\/deny\.toml$)/)
      || touches(/^(scripts\/ci\/plan\.mjs$|\.github\/(actions\/cargo-deny\/|workflows\/(ci|maintenance)\.yml$))/),
    rust: desktop || touches(/^(crates|mobile|engine|packaging)\//),
  };
}

function lastGreen() {
  const url = `repos/${process.env.GITHUB_REPOSITORY}/actions/workflows/ci.yml/runs?branch=main&event=push&status=success&per_page=1`;
  const options = { encoding: "utf8", timeout: 45000, stdio: ["ignore", "pipe", "ignore"] };
  try {
    const sha = execFileSync("gh", ["api", url, "--jq", '.workflow_runs[0].head_sha // ""'], options).trim();
    if (!/^[0-9a-f]{40}$/.test(sha) || sha === process.env.GITHUB_SHA) return "";
    execFileSync("git", ["merge-base", "--is-ancestor", sha, "HEAD"], options);
    return sha;
  } catch {
    return "";
  }
}

export function changedFiles(event, base) {
  const pr = event.pull_request;
  if (!pr && !base) return null;
  const range = pr ? `${pr.base.sha}...${pr.head.sha}` : `${base}..HEAD`;
  try {
    return execFileSync("git", ["diff", "--no-renames", "--name-only", "-z", range, "--"], {
      encoding: "utf8", maxBuffer: 64 * 1024 * 1024,
    }).split("\0").filter(Boolean);
  } catch (error) {
    if (pr) throw error;
    return null;
  }
}

if (process.argv[1] && existsSync(process.argv[1]) && import.meta.url === pathToFileURL(realpathSync(process.argv[1])).href) {
  const event = JSON.parse(readFileSync(process.env.GITHUB_EVENT_PATH, "utf8"));
  const labels = event.pull_request?.labels.map(({ name }) => name) ?? [];
  const base = process.env.GITHUB_EVENT_NAME === "push" ? lastGreen() : "";
  const files = changedFiles(event, base);
  if (!files) console.warn("::warning::Cannot compare with main's last successful CI push, running everything");
  const result = plan(files ?? [], {
    full: !files || labels.includes("full-ci"),
    draft: event.pull_request?.draft && !labels.includes("land"),
    main: !event.pull_request,
  });
  appendFileSync(process.env.GITHUB_OUTPUT, `base_sha=${files ? base : ""}\n`);
  for (const [key, value] of Object.entries(result)) appendFileSync(process.env.GITHUB_OUTPUT, `${key}=${value}\n`);
}
