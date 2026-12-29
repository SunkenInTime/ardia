import { spawnSync } from "node:child_process";
import { readFileSync, statSync } from "node:fs";
import { join, posix } from "node:path";
import { fileURLToPath } from "node:url";
import { globToRegExp } from "./select-root-tests.mjs";

export const REPO = fileURLToPath(new URL("../../", import.meta.url));
const FIXTURES = "engine/scripts/linux-fixtures.sh";
const FIXTURE_DIRS = {
  chromium: "engine/chromium/src/chrome/browser/ardia/tests",
  patches: "engine/patches/build/tests",
  desktop: "engine/desktop/tests",
  module: "engine/linux/tests",
};
const NATIVE = /\.(?:cc|cpp|cxx|c|mm|m)$/;
const NATIVE_NAMES = /[\w./+-]+\.(?:cc|cpp|cxx|c|mm|m)\b/g;
const NODE_NAMES = /[\w./+-]+\.test\.[cm]?[jt]sx?\b/g;
const CARGO_RUNNER = "scripts/ci/test-runner.py";
const PARALLEL_RUNNER = "engine/scripts/ci/parallel_tests.py";
const PREFIX = String.raw`^\s*(?:[{!]\s*|(?:if|elif|then|else|while|until|do|exec|env)\s+|timeout(?:\s+-k\s+\S+)?\s+\S+\s+|\w+=(?:"[^"]*"|'[^']*'|\$\(\)|[^\s"'(])*\s+|(?:launch|run_task)\s+\S+\s+)*`;
const SHELL = String.raw`(?:bash|sh|zsh)\s+(?:-[eux]+\s+)*`;
const INLINE_SHELL = new RegExp(`${PREFIX}(?:bash|sh|zsh)\\s+-[eux]*c\\s+(?:'([^']*)'|"([^"]*)")`);
const SHELL_READING_INPUT = new RegExp(`${PREFIX}(?:dbus-run-session\\s+--\\s+)?(?:bash|sh|zsh)(?:\\s+-[eux]+)*\\s*(?:<<|$)`);
const SCRIPT = new RegExp(`${PREFIX}(?:${SHELL}|source\\s+|\\.\\s+)?((?:"[^"]*"|'[^']*'|[^\\s"'<>])+)`);
const PYTHON = new RegExp(`${PREFIX}python3?\\s+(.*)$`);
const COMPILER = new RegExp(`${PREFIX}(?:cc|c\\+\\+|g\\+\\+|clang\\+\\+)\\s`);
const FIXTURE_RUNNER = new RegExp(`${PREFIX}(?:${SHELL})?${FIXTURES.replace(".", "\\.")}(?=\\s|$)`);
const CARGO_TEST = new RegExp(`${PREFIX}cargo\\s+(?:test|nextest\\s+run)\\s`);
const NODE = new RegExp(`${PREFIX}node\\s+(.*)$`);
const ROOT_TESTS = new RegExp(`${PREFIX}node\\s+scripts/ci/select-root-tests\\.mjs\\s+--run\\s*$`);
const NAMED_TESTS = new RegExp(`${PREFIX}node\\s+scripts/ci/select-root-tests\\.mjs\\s+--files\\s+(.*)$`);
const PACKAGE_SCRIPT = new RegExp(`${PREFIX}(?:pnpm|npm|bun)\\s+(?:(?:-C|--dir)\\s+(\\S+)\\s+)?(?:run\\s+)?(?:--if-present\\s+)?(test[\\w:-]*)(?=\\s|$)`);
const FILTERED_SCRIPT = /^\s*pnpm\s+--filter\s+(\S+)\s+run\s+(test[\w:-]*)\s*$/;
export const KNOWN_WAYS = [
  "node --test <files or globs>, node <file> alone, pnpm [-C <folder>] [run] <a package.json script that does>, or test:root in package.json",
  "a Rust or Python test already run this way that names the Node test and starts node --test",
  "a .test.sh file invoked by name, or a shell or Python test that a Node test already run this way starts",
  "any of these in a run step of a workflow that pull requests start, or in a shell script that such a step or script invokes or sources by name",
  "python3 <file> when the file calls unittest.main(), python3 -m unittest <file or module>, python3 -m unittest discover -s <its folder>, or engine/scripts/ci/parallel_tests.py <its folder>",
  'python3 -m unittest "$file" inside a for loop over files or globs, or over an array of them',
  "a compiler command with -o <binary>, then <binary> itself later in the same script",
  "launch and launch_cc, while the wrapper's own body runs what it is given or built",
  "a Python or Rust test already run this way that names the C++ file and starts a compiler",
  `cargo test or cargo nextest run -p <crate> without --no-run or --test, or ${CARGO_RUNNER} macos, linux or windows, for a C++ file a crate's test names`,
];

const STARTS_A_PROCESS = /\bsubprocess\.(?:run|Popen|check_call|check_output)\b|\bCommand::new\b/;
const NAMES_A_COMPILER = /\b(?:c\+\+|clang|xcrun|CXX)/;

const isPythonTest = (path) => /^(?:test_.*|.*_test|.*\.test)\.py$/.test(posix.basename(path));
const isNativeTest = (path) => NATIVE.test(path) && (/(?:^|\/)tests?\//.test(path) || /_(?:unit|browser)?tests?\.\w+$/.test(path));
const isNodeTest = (path) => /\.test\.[cm]?[jt]sx?$/.test(path);
const isShellTest = (path) => path.endsWith(".test.sh");
export const isStandaloneTest = (path) => isNodeTest(path) || isShellTest(path)
  || (/^(?:engine|scripts|crates|apps|infra|plugins|integrations|mobile|\.github)\//.test(path) && isPythonTest(path))
  || (/^(?:engine|scripts|crates)\//.test(path) && isNativeTest(path));

export function repository(root = REPO) {
  const listed = spawnSync("git", ["ls-files", "-z", "--cached", "--others", "--exclude-standard"], { cwd: root, encoding: "utf8", maxBuffer: 1 << 28 });
  if (listed.status !== 0) throw new Error(listed.stderr);
  const texts = new Map();
  return {
    files: new Set(listed.stdout.split("\0").filter((path) => path && statSync(join(root, path), { throwIfNoEntry: false })?.isFile())),
    read(path) {
      if (!texts.has(path)) texts.set(path, readFileSync(join(root, path), "utf8").replace(/\r\n/g, "\n"));
      return texts.get(path);
    },
    fixtureTasks() {
      const run = spawnSync("bash", [FIXTURES, "--list"], { cwd: root, encoding: "utf8" });
      if (run.status !== 0) throw new Error(`${FIXTURES} --list failed: ${run.stderr}`);
      return run.stdout;
    },
  };
}

export function ignoredTestSources(root = REPO) {
  const listed = spawnSync("git", ["ls-files", "-z", "--others", "--ignored", "--exclude-standard", "--", "engine", "scripts", "crates"], { cwd: root, encoding: "utf8", maxBuffer: 1 << 28 });
  if (listed.status !== 0) throw new Error(listed.stderr);
  return listed.stdout.split("\0").filter((path) => /(?:^|\/)tests?\/.*\.(?:h|hpp|cc|cpp|cxx|c|mm|m|py|rs)$/.test(path));
}

function workingDirectory(lines, at, column) {
  const starts = (line) => line.startsWith(`${" ".repeat(Math.max(column - 2, 0))}- `);
  const inside = (line) => !line.trim() || line.startsWith(" ".repeat(column));
  let from = at;
  while (from > 0 && !starts(lines[from]) && inside(lines[from])) from--;
  let to = at + 1;
  while (to < lines.length && inside(lines[to])) to++;
  const key = new RegExp(`^.{${column}}working-directory:\\s*["']?([^\\s"'$]+)["']?\\s*$`);
  return lines.slice(from, to).map((line) => line.match(key)?.[1]).find(Boolean);
}

export function runBlocks(yaml) {
  const lines = yaml.split("\n");
  const blocks = [];
  for (let at = 0; at < lines.length; at++) {
    const entry = lines[at].match(/^(\s*(?:- )?)([\w.-]+):\s*(?:&\S+\s+)?(.*)$/);
    if (!entry) continue;
    const [, indent, key, value] = entry;
    const dir = key === "run" && workingDirectory(lines, at, indent.length);
    const enter = dir ? `cd ${dir}\n` : "";
    if (!/^[|>][+-]?\d*$/.test(value)) {
      if (key === "run" && value) blocks.push(enter + value);
      continue;
    }
    const body = [];
    while (at + 1 < lines.length && (!lines[at + 1].trim() || lines[at + 1].match(/^ */)[0].length > indent.length)) body.push(lines[++at]);
    if (key === "run") blocks.push(enter + body.join("\n"));
  }
  return blocks;
}

const perText = (compute) => {
  const known = new Map();
  return (text) => {
    if (!known.has(text)) known.set(text, compute(text));
    return known.get(text);
  };
};

function closing(text, from, open, close) {
  let depth = 1;
  let quote = "";
  for (let at = from; at < text.length; at++) {
    const char = text[at];
    if (char === "\\" && quote !== "'") at++;
    else if (quote) quote = char === quote ? "" : quote;
    else if (char === "'" || char === '"') quote = char;
    else if (char === open) depth++;
    else if (char === close && --depth === 0) return at;
  }
  return text.length;
}

function readShell(shell, block, start) {
  let dir = start;
  let text = "";
  let pipeline = block.length;
  const outer = [];
  const heredocs = [];
  const finish = () => {
    const command = text;
    text = "";
    if (!command.trim()) return;
    const inline = command.match(INLINE_SHELL);
    if (inline) readShell(inline[1] ?? inline[2], block, dir);
    const moved = command.match(/^\s*(?:[{!]\s*)*cd\s+["']?([^\s"']+)/);
    if (moved) dir = moved[1].includes("$") ? "." : posix.join(dir, moved[1]);
    block.push({ command, dir, block });
  };
  const endPipeline = () => {
    finish();
    pipeline = block.length;
  };
  const substitution = (at) => {
    const end = closing(shell, at, "(", ")");
    readShell(shell.slice(at, end), block, dir);
    return end;
  };
  for (let at = 0; at < shell.length; at++) {
    const char = shell[at];
    const rest = shell.slice(at, at + 2);
    if (char === "\\") {
      text += shell[at + 1] === "\n" ? " " : shell.slice(at, at + 2);
      at++;
    } else if (char === "'") {
      const end = shell.indexOf("'", at + 1);
      text += shell.slice(at, end < 0 ? shell.length : end + 1);
      at = end < 0 ? shell.length : end;
    } else if (char === '"') {
      text += char;
      for (at++; at < shell.length && shell[at] !== '"'; at++) {
        if (shell[at] === "\\") text += shell[at++] + (shell[at] ?? "");
        else if (shell.startsWith("$(", at)) {
          at = substitution(at + 2);
          text += "$()";
        } else if (shell.startsWith("${", at)) {
          const end = closing(shell, at + 2, "{", "}");
          text += shell.slice(at, end + 1).replaceAll('"', "");
          at = end;
        } else text += shell[at];
      }
      text += '"';
    } else if (rest === "$(" || rest === "<(") {
      at = substitution(at + 2);
      text += "$()";
    } else if (rest === "${") {
      const end = closing(shell, at + 2, "{", "}");
      text += shell.slice(at, end + 1);
      at = end;
    } else if (char === "#" && /(?:^|\s)$/.test(text)) {
      while (at + 1 < shell.length && shell[at + 1] !== "\n") at++;
    } else if (rest === "<<" && shell[at + 2] !== "<" && shell[at - 1] !== "<") {
      const opening = shell.slice(at).match(/^<<(-?)\s*(['"]?)([\w.-]+)\2/);
      if (!opening) {
        text += char;
        continue;
      }
      heredocs.push({ word: opening[3], runs: SHELL_READING_INPUT.test(text) });
      at += opening[0].length - 1;
    } else if (char === "\n") {
      endPipeline();
      for (const { word, runs } of heredocs.splice(0)) {
        const body = [];
        while (at + 1 < shell.length) {
          const next = shell.indexOf("\n", at + 1);
          const line = shell.slice(at + 1, next < 0 ? shell.length : next);
          at = next < 0 ? shell.length : next;
          if (line.trim() === word) break;
          body.push(line);
        }
        if (runs) readShell(body.join("\n"), block, dir);
      }
    } else if (/^\s*\[\[/.test(text) && !text.trimEnd().endsWith("]]")) {
      text += char;
    } else if (char === "(" && /=$/.test(text)) {
      const end = closing(shell, at + 1, "(", ")");
      text += shell.slice(at, end + 1);
      at = end;
    } else if (char === "(") {
      if (shell[at + 1] === ")") {
        text = "";
        at++;
        continue;
      }
      finish();
      outer.push(dir);
    } else if (char === ")") {
      if (outer.length) {
        finish();
        dir = outer.pop();
      } else {
        text = "";
        block.length = pipeline;
      }
    } else if (rest === "&&" || rest === "||") {
      endPipeline();
      at++;
    } else if (char === ";" || (char === "&" && shell[at - 1] !== ">" && shell[at + 1] !== ">")) {
      endPipeline();
    } else if (char === "|") {
      finish();
    } else text += char;
  }
  finish();
}

const commandsFrom = (shell, dir) => {
  const block = [];
  readShell(shell, block, dir);
  block.forEach((entry, at) => Object.assign(entry, { shell, at }));
  return block;
};
const commandsIn = perText((shell) => commandsFrom(shell, "."));

const words = perText((command) => command.match(/[^\s'"`(){}<>=,]+/g) ?? []);
const nodeNames = perText((text) => [...new Set(text.match(NODE_NAMES) ?? [])]);
const startsNodeTests = perText((text) => /["']node["'][\s\S]*["']--test["']/.test(text));
const NOT_THE_FILE = { bash: /^-\w*[nc]/, sh: /^-\w*[nc]/, python3: /^-[mc]/ };
const startedByNode = perText((text) => [...text.matchAll(/["'](bash|sh|python3)["'],\s*\[([^\]]*)/g)].flatMap(([, program, list]) => {
  const args = (list.match(/(?:[^,(]|\([^)]*\))+/g) ?? []).map((arg) => arg.trim());
  const file = args.findIndex((arg) => !/^["']-/.test(arg));
  if (file < 0 || args.slice(0, file).some((arg) => NOT_THE_FILE[program].test(arg.slice(1)))) return [];
  return [...args[file].matchAll(/["']([^"'\s]+)["']/g)].map(([, word]) => word);
}));
const nativeNames = perText((text) => [...new Set(text.match(NATIVE_NAMES) ?? [])]);
const startsCompiler = perText((text) => STARTS_A_PROCESS.test(text) && NAMES_A_COMPILER.test(text));
const importedModules = perText((text) => [...text.matchAll(/^\s*(?:from|import)\s+(\w+)/gm)].map(([, module]) => module));

const globMatches = (glob, name) => new RegExp(`^${glob.replace(/[.+^${}()|[\]\\]/g, "\\$&").replace(/\*/g, "[^/]*")}$`).test(name);

function wrapperBody(shell, name) {
  const body = shell.match(new RegExp(`^( *)${name}\\(\\) \\{\\n([\\s\\S]*?)\\n\\1\\}`, "m"))?.[2];
  return body ? commandsIn(body) : [];
}

function runsItsBinary({ command, block, at }) {
  const args = words(command);
  const binary = args.includes("-o") ? args[args.indexOf("-o") + 1] : null;
  return binary !== null && block.slice(at + 1).some((later) => words(later.command)[0] === binary);
}

function runsNativeTest(entry) {
  if (!/^\s*launch_cc\s/.test(entry.command)) return COMPILER.test(entry.command) && runsItsBinary(entry);
  return wrapperBody(entry.shell, "launch_cc").some((inner) => COMPILER.test(inner.command) && inner.command.includes('"$src"') && runsItsBinary(inner));
}

function named(word, dir, files) {
  const tail = word.replace(/^\$\{?\w+\}?\//, "").replace(/^\.\//, "");
  return [posix.normalize(tail), posix.join(dir, tail)].find((path) => files.has(path));
}

function dropsItsCommand({ command, shell }) {
  const wrapper = command.match(/^\s*(launch|run_task)\s/)?.[1];
  return Boolean(wrapper) && !wrapperBody(shell, wrapper).some((inner) => /^\s*"\$@"/.test(inner.command));
}

const TAKES_A_VALUE = /^(?:--import|--require|-r|--loader|--experimental-loader|--env-file|--env-file-if-exists|--conditions|-C|--input-type|--test-concurrency|--test-timeout|--test-shard|--test-reporter|--test-reporter-destination|--test-global-setup)$/;

function nodeFiles(args) {
  let at = 0;
  while (args[at]?.startsWith("-")) at += TAKES_A_VALUE.test(args[at]) ? 2 : 1;
  if (args.slice(0, at).includes("--test")) return args.slice(at).filter((arg) => !arg.startsWith("-"));
  return at === 0 && args.length === 1 ? args : [];
}

function nodeTestsRunBy(entry, tests) {
  const handed = entry.command.match(NAMED_TESTS)?.[1].trim().split(/\s+/).map((word) => word.replace(/["']/g, ""));
  if (handed) return dropsItsCommand(entry) ? [] : tests.filter((path) => handed.some((word) => posix.join(entry.dir, word) === path));
  const bun = entry.command.trim().match(/^bun (test|scripts\/test-runner\.ts) (.+)$/);
  if (bun) {
    const args = bun[2].split(/\s+/);
    const root = args.find((arg) => arg.startsWith("--root="))?.slice(7);
    if (bun[1] === "test") return tests.filter((path) => args.some((arg) => posix.join(entry.dir, arg) === path));
    if (!root) return [];
    const excluded = args.filter((arg) => arg.startsWith("--exclude=")).map((arg) => globToRegExp(posix.join(entry.dir, arg.slice(10))));
    return tests.filter((path) => path.startsWith(posix.join(entry.dir, root) + "/") && !excluded.some((glob) => glob.test(path)));
  }
  const args = entry.command.match(NODE)?.[1].trim().split(/\s+/).map((word) => word.replace(/["']/g, ""));
  if (!args || dropsItsCommand(entry) || args.some((arg) => /^--test-(?:name-pattern|skip-pattern|only)\b/.test(arg))) return [];
  const globs = nodeFiles(args).map((word) => globToRegExp(posix.join(entry.dir, word)));
  return tests.filter((path) => globs.some((glob) => glob.test(path)));
}

function packageCommands(entry, { files, read }, seen) {
  if (dropsItsCommand(entry)) return [];
  const [, folder = ".", script] = entry.command.match(PACKAGE_SCRIPT) ?? [];
  const [, filter, task] = entry.command.match(FILTERED_SCRIPT) ?? [];
  const manifest = (dir) => {
    const path = posix.join(dir, "package.json");
    return files.has(path) ? JSON.parse(read(path)) : {};
  };
  const scripts = [];
  if (ROOT_TESTS.test(entry.command)) scripts.push([".", "test:root"]);
  if (script) scripts.push([posix.join(entry.dir, folder), script]);
  if (task) {
    const workspaces = [...read("pnpm-workspace.yaml").matchAll(/^ {2}- (\S+)$/gm)].map(([, dir]) => dir);
    scripts.push(...workspaces.filter((dir) => manifest(dir).name === filter).map((dir) => [dir, task]));
  }
  return scripts.flatMap(([dir, name]) => {
    const text = manifest(dir).scripts?.[name];
    if (!text || seen.has(`${dir}#${name}`)) return [];
    seen.add(`${dir}#${name}`);
    return commandsIn(text).map((inner) => ({ ...inner, dir: posix.join(dir, inner.dir) }));
  });
}

function loopedGlobs({ block, at }, name) {
  let closed = 0;
  for (let from = at - 1; from >= 0; from--) {
    const { command } = block[from];
    if (/^\s*done\b/.test(command)) closed++;
    else if (/^\s*(?:do\s+)?(?:for|while|until)\b/.test(command) && closed-- === 0) {
      closed = 0;
      const [, looped, list] = command.match(/^\s*(?:do\s+)?for\s+(\w+)\s+in\s+(.*)$/) ?? [];
      if (looped !== name) continue;
      const array = list.match(/^"\$\{(\w+)\[@\]\}"\s*$/)?.[1];
      const items = array ? block.slice(0, from).findLast((other) => new RegExp(`^\\s*${array}\\+?=`).test(other.command))?.command.match(/^\s*\w+=\(([^)]*)\)\s*$/)?.[1] : list;
      return words(items ?? "").filter((item) => !item.includes("$"));
    }
  }
  return [];
}

function pythonTestsRunBy(entry, tests, read) {
  const { command, dir } = entry;
  const python = command.match(PYTHON);
  if (!python || dropsItsCommand(entry)) return [];
  const args = [...words(python[1])];
  while (/^-[A-Zuv]+$/.test(args[0])) args.shift();
  const inFolder = (folder, pattern) => tests.filter((path) => posix.dirname(path) === posix.join(dir, folder) && globMatches(pattern, posix.basename(path)));
  if (posix.join(dir, args[0] ?? "") === PARALLEL_RUNNER) return args[1] ? inFolder(args[1], "test*.py") : [];
  if (args[0] !== "-m") {
    const path = named(args[0] ?? "", dir, new Set(tests));
    return path && /\bunittest\.main\(/.test(read(path)) ? [path] : [];
  }
  if (args[1] !== "unittest") return [];
  if (args[2] === "discover") {
    const option = (flag) => args[args.indexOf(flag) + 1];
    return inFolder(args.includes("-s") ? option("-s") : ".", args.includes("-p") ? option("-p") : "test*.py");
  }
  return args.slice(2).flatMap((word) => {
    if (/^\$\w+$/.test(word)) {
      const globs = loopedGlobs(entry, word.slice(1)).map((glob) => posix.join(dir, glob));
      return tests.filter((path) => globs.some((glob) => posix.dirname(glob) === posix.dirname(path) && globMatches(posix.basename(glob), posix.basename(path))));
    }
    const module = posix.join(dir, `${word.split(".")[0]}.py`);
    return named(word, dir, new Set(tests)) ?? (tests.includes(module) ? [module] : []);
  });
}

const runsWholeFixtureSuite = ({ command }) => FIXTURE_RUNNER.test(command) && !/--(?:list|pure-python|only)\b/.test(command);

function platformsTestingCrate(crate, commands, read) {
  const name = read(`${crate}/Cargo.toml`).match(/^name\s*=\s*"([^"]+)"/m)?.[1];
  return new Set(commands.flatMap(({ command, block }) => {
    const python = words(command.match(PYTHON)?.[1] ?? "").filter((word) => !/^-[A-Zuv]+$/.test(word));
    if (python[0] === CARGO_RUNNER) {
      const passed = /"\$\{args\[@\]\}"/.test(command) ? block.map((other) => other.command.match(/^\s*args=\((\S+)/)?.[1]) : [python[1]];
      return passed.filter((subcommand) => ["macos", "linux", "windows"].includes(subcommand));
    }
    const args = words(command);
    const runs = CARGO_TEST.test(command) && !/\s--(?:no-run|doc|test)(?=[\s=]|$)/.test(command.split(/\s--(?=\s|$)/)[0]);
    if (runs && args.includes("--workspace")) return ["macos", "linux", "windows"];
    return runs && args.some((word, at) => word === name && args[at - 1] === "-p") ? ["any"] : [];
  }));
}

function usedActions({ files, read }, workflows) {
  const reached = new Set(workflows);
  for (const path of reached) {
    for (const [, reusable] of read(path).matchAll(/^\s*uses: \.\/(\.github\/workflows\/[\w-]+\.ya?ml)/gm)) {
      if (files.has(reusable)) reached.add(reusable);
    }
    for (const [, action] of read(path).matchAll(/^\s*(?:- )?uses:\s*["']?\.\/(\.github\/actions\/[\w./-]+)/gm)) {
      for (const name of ["action.yml", "action.yaml"]) if (files.has(posix.join(action, name))) reached.add(posix.join(action, name));
    }
  }
  return [...reached];
}

function scriptRunBy({ command, dir }, files) {
  const word = command.match(SCRIPT)?.[1].replace(/["']/g, "");
  return word && named(word, dir, files);
}

const pullRequestsStart = (yaml) => {
  const on = yaml.match(/^(?:on|"on"|'on'):.*\n(?:[ \t].*\n|\n)*/m)?.[0];
  return !on || /\bpull_request/.test(on);
};

const reachedCommands = (repo) => {
  const { files, read } = repo;
  const workflows = [...files].filter((path) => /^\.github\/workflows\/[^/]+\.ya?ml$/.test(path) && pullRequestsStart(read(path)));
  const commands = usedActions(repo, workflows).flatMap((path) => {
    const yaml = read(path);
    const apps = yaml.match(/^[ ]+app:\n((?: +-[ ]+[\w-]+\n)+)/m)?.[1].trim().split(/\s*- /).filter(Boolean);
    return runBlocks(yaml).flatMap((block) => {
      if (!apps || !block.includes('cd "apps/$APP"') || !yaml.includes('APP: ${{ matrix.app }}')) return commandsIn(block);
      return apps.flatMap((app) => commandsIn(block.replaceAll("$APP", app)));
    });
  });
  const scripts = new Set();
  const packageScripts = new Set();
  const isFolder = (dir) => [...files].some((path) => path.startsWith(`${dir}/`));
  for (const entry of commands) {
    commands.push(...packageCommands(entry, repo, packageScripts));
    const path = scriptRunBy(entry, files);
    const dir = path && entry.dir !== "." && isFolder(entry.dir) ? entry.dir : ".";
    if (!path || scripts.has(`${dir} ${path}`) || (posix.extname(path) && !path.endsWith(".sh"))) continue;
    if (!path.endsWith(".sh") && !/^#!.*\b(?:ba|z)?sh\b/.test(read(path))) continue;
    scripts.add(`${dir} ${path}`);
    commands.push(...commandsFrom(read(path), dir));
  }
  return commands;
};

function fixtureTests(tasks, tests) {
  return tasks.split("\n").flatMap((line) => {
    const [kind, , target = ""] = line.split(" ");
    const path = kind === "node" ? target : posix.join(FIXTURE_DIRS[kind] ?? "", `${target.split(".")[0]}.py`);
    return tests.includes(path) ? [path] : [];
  });
}

function withImports(python, { files, read }) {
  const reached = new Set(python);
  for (const path of reached) {
    for (const module of importedModules(read(path))) {
      const imported = posix.join(posix.dirname(path), `${module}.py`);
      if (files.has(imported)) reached.add(imported);
    }
  }
  return reached;
}

function cargoTestSources(crate, { files, read }) {
  const manifest = read(`${crate}/Cargo.toml`);
  const inCrate = [...files].filter((path) => path.startsWith(`${crate}/`));
  const roots = new Set([
    ...manifest.split(/^(?=\[)/m).filter((section) => /^\[(?:lib|\[(?:bin|test)\])\]/.test(section) && !/^test\s*=\s*false/m.test(section))
      .flatMap((section) => section.match(/^path\s*=\s*"([^"]+\.rs)"/m)?.[1] ?? []).map((path) => posix.join(crate, path)),
    ...inCrate.filter((path) => /^(?:src\/(?:lib|main)|tests\/[^/]+|tests\/[^/]+\/main)\.rs$/.test(path.slice(crate.length + 1))),
  ]);
  const sources = new Set([...roots].filter((path) => files.has(path)));
  for (const path of sources) {
    const base = roots.has(path) || posix.basename(path) === "mod.rs" ? posix.dirname(path) : path.replace(/\.rs$/, "");
    for (const [, at, name] of read(path).matchAll(/(?:#\[path\s*=\s*"([^"]+)"\]\s*)?(?:pub(?:\([^)]*\))?\s+)?\bmod\s+(\w+)\s*;/g)) {
      const places = at ? [posix.join(posix.dirname(path), at)] : [posix.join(base, `${name}.rs`), posix.join(base, name, "mod.rs")];
      for (const place of places) if (files.has(place)) sources.add(place);
    }
  }
  return sources;
}

const sharedDepth = (left, right) => {
  const [a, b] = [left.split("/"), right.split("/")];
  let depth = 0;
  while (depth < a.length && a[depth] === b[depth]) depth++;
  return depth;
};

function testsNamedIn(path, text, tests, names) {
  return names(text).flatMap((mention) => {
    const tail = `/${mention.replace(/^(?:\.{0,2}\/)+/, "")}`;
    const ending = tests.filter((test) => `/${test}`.endsWith(tail));
    const nearest = Math.max(...ending.map((test) => sharedDepth(path, test)));
    const near = ending.filter((test) => sharedDepth(path, test) === nearest);
    if (near.length < 2) return near;
    return near.filter((test) => new RegExp(`['"/]${posix.basename(posix.dirname(test))}['"/]`).test(text));
  });
}

export function testFilesNothingRuns(repo) {
  const tests = [...repo.files].filter(isStandaloneTest).sort();
  const pythonTests = tests.filter(isPythonTest);
  const nativeTests = tests.filter(isNativeTest);
  const nodeTests = tests.filter(isNodeTest);
  const commands = reachedCommands(repo);
  const python = commands.flatMap((command) => pythonTestsRunBy(command, pythonTests, repo.read));
  if (commands.some(runsWholeFixtureSuite)) python.push(...fixtureTests(repo.fixtureTasks(), tests));
  const run = new Set(python);
  if (repo.files.has("engine/gn/BUILD.gn") && repo.files.has("engine/linux/copies.tsv")) {
    const copies = new Map(repo.read("engine/linux/copies.tsv").trim().split("\n").map((line) => line.split("\t").reverse()));
    const targets = repo.read("engine/gn/BUILD.gn").matchAll(/test\("([\w-]+)"\) \{([^}]+)\}/g);
    for (const [, target, body] of targets) {
      if (!commands.some(({ command }) => command.trim().startsWith(`out/Release_GN_linux_x64/${target} `))) continue;
      for (const source of nativeNames(body)) run.add(copies.get("ardia/core_rs/" + source));
    }
  }
  for (const entry of commands) {
    for (const path of nodeTestsRunBy(entry, nodeTests)) run.add(path);
    const script = scriptRunBy(entry, repo.files);
    if (script && isShellTest(script)) run.add(script);
  }
  for (const entry of commands) {
    if (!runsNativeTest(entry)) continue;
    const { command, dir } = entry;
    for (const word of words(command)) {
      const path = named(word, dir, repo.files);
      if (path && isNativeTest(path)) run.add(path);
    }
  }
  const cratesOf = (paths) => new Set(paths.filter((path) => path.startsWith("crates/")).map((path) => path.split("/").slice(0, 2).join("/")));
  const cargoSourcesFor = (paths) => [...cratesOf(paths)].flatMap((crate) => {
    const platforms = platformsTestingCrate(crate, commands, repo.read);
    const covered = (path) => platforms.has("any") || (path.includes("/macos/") ? platforms.has("macos") : platforms.size > 0);
    return [...cargoTestSources(crate, repo)].filter(covered);
  });
  const cargo = cargoSourcesFor(nativeTests);
  const compiles = (paths) => paths.some((path) => startsCompiler(repo.read(path)));
  const withHelpers = (path) => [path, ...cargo.filter((helper) => repo.read(path).includes(`${posix.basename(helper, ".rs")}::`))];
  const runners = new Set([
    ...nodeTests.filter((path) => run.has(path) && /\bspawnSync\(\s*(?:clang|["'](?:clang\+\+|c\+\+|cc)["'])\s*,/.test(repo.read(path))),
    ...[...new Set(python)].map((path) => [...withImports([path], repo)]).filter(compiles).flat(),
    ...cargo.filter((path) => nativeNames(repo.read(path)).length && compiles(withHelpers(path))),
  ]);
  for (const path of runners) testsNamedIn(path, repo.read(path), nativeTests, nativeNames).forEach((test) => run.add(test));
  for (const path of new Set([...python, ...cargoSourcesFor(nodeTests)])) {
    if (startsNodeTests(repo.read(path))) testsNamedIn(path, repo.read(path), nodeTests, nodeNames).forEach((test) => run.add(test));
  }
  const started = new Set(nodeTests.filter((path) => run.has(path)).flatMap((path) => startedByNode(repo.read(path))));
  for (const path of tests) if (!isNodeTest(path) && started.has(path)) run.add(path);
  return tests.filter((path) => !run.has(path));
}

export function describeOrphan(repo, path) {
  const name = posix.basename(path);
  const naming = reachedCommands(repo).find(({ command }) => words(command).some((word) => word === name || word.endsWith(`/${name}`)));
  return naming ? `${path}: \`${naming.command.trim()}\` names it, but not in a way known to run it` : `${path}: no command a workflow reaches names it`;
}
