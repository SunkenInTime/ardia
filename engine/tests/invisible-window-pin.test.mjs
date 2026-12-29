import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, readdirSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, relative } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const repo = fileURLToPath(new URL("../../", import.meta.url));
const core = join(repo, "engine/core/src/ardia/core");
const read = (path) => readFileSync(path, "utf8");
const pin = read(join(core, "ac_invisible_window.mm"));
const pictureInPicture = read(join(core, "ac_picture_in_picture.mm"));
const clang =
  process.platform === "darwin" ? ["clang++"].find((name) => spawnSync(name, ["--version"]).status === 0) : undefined;

const objectiveCSources = (dir) =>
  readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) return objectiveCSources(path);
    return /\.(mm|m|h)$/.test(entry.name) ? [path] : [];
  });

const masked = (source) =>
  source.replace(/\/\/[^\n]*|\/\*[\s\S]*?\*\/|"(?:\\.|[^"\\\n])*"|'(?:\\.|[^'\\\n])*'/g, (token) =>
    token.startsWith("/") ? token.replace(/[^\n]/g, " ") : token[0] + " ".repeat(token.length - 2) + token.at(-1),
  );

const enclosingSends = (source) => {
  const shape = masked(source);
  const opens = [];
  const sends = new Map();
  for (let at = 0; at < shape.length; at += 1) {
    const char = shape[at];
    if ("([{".includes(char)) opens.push(at);
    if (")]}".includes(char)) {
      const open = opens.pop();
      if (shape[open] === "[" && char === "]") sends.set(open, at);
    }
  }
  return { shape, sends };
};

const keywordsOf = (shape, open, close) => {
  const keywords = [];
  let depth = 0;
  for (let at = open + 1; at < close; at += 1) {
    const char = shape[at];
    if ("([{".includes(char)) depth += 1;
    if (")]}".includes(char)) depth -= 1;
    if (depth !== 0 || char !== ":" || shape[at + 1] === ":" || shape[at - 1] === ":") continue;
    const name = /([A-Za-z_]\w*)\s*$/.exec(shape.slice(open + 1, at));
    if (name) keywords.push({ name: name[1], start: open + 1 + name.index, end: at + 1 });
  }
  return keywords;
};

const keyValueSends = (source) => {
  const { shape, sends } = enclosingSends(source);
  const found = [];
  const unparsed = [];
  for (const match of shape.matchAll(/\b(add|remove)Observer\s*:/g)) {
    const open = Math.max(...[...sends.keys()].filter((start) => start < match.index && sends.get(start) > match.index));
    if (open === -Infinity) {
      unparsed.push(match.index);
      continue;
    }
    const keywords = keywordsOf(shape, open, sends.get(open));
    const verb = match[1];
    if (!keywords.some((keyword) => keyword.name === "forKeyPath")) {
      if (!keywords.length || keywords[0].start !== match.index) unparsed.push(match.index);
      continue;
    }
    if (keywords[0].start !== match.index) {
      unparsed.push(match.index);
      continue;
    }
    const close = sends.get(open);
    const argument = (index) =>
      source.slice(keywords[index].end, index + 1 < keywords.length ? keywords[index + 1].start : close).replace(/\s+/g, " ").trim();
    const parts = Object.fromEntries(keywords.map((keyword, index) => [keyword.name, argument(index)]));
    found.push({
      verb,
      receiver: source.slice(open + 1, keywords[0].start).replace(/\s+/g, " ").trim(),
      observer: parts[`${verb}Observer`],
      keyPath: parts.forKeyPath,
      context: parts.context,
    });
  }
  return { found, unparsed };
};

const unmatchedRegistrations = (source) => {
  const { found, unparsed } = keyValueSends(source);
  const removals = found.filter((send) => send.verb === "remove");
  const unmatched = unparsed.map((at) => `unparsed observer send at offset ${at}`);
  for (const add of found.filter((send) => send.verb === "add")) {
    const index = removals.findIndex(
      (remove) =>
        remove.receiver === add.receiver &&
        remove.observer === add.observer &&
        remove.keyPath === add.keyPath &&
        (remove.context === undefined || remove.context === add.context),
    );
    if (index < 0) unmatched.push(`[${add.receiver} addObserver:${add.observer} forKeyPath:${add.keyPath}]`);
    else removals.splice(index, 1);
  }
  return unmatched;
};

test("closing a pinned window unregisters its alphaValue observer", { skip: !clang && "macOS with clang++ is required" }, () => {
  const scratch = mkdtempSync(join(tmpdir(), "ardia-invisible-window-pin-"));
  try {
    const binary = join(scratch, "invisible-window-pin");
    const compiled = spawnSync(
      clang,
      [
        "-std=c++20", "-fobjc-arc", "-Wall", "-Wextra", "-Wno-unused-parameter", "-Werror",
        "-fsanitize=undefined,address", "-g",
        "-I", join(repo, "engine/core/src"),
        join(core, "ac_invisible_window.mm"),
        fileURLToPath(new URL("./invisible-window-pin.test.mm", import.meta.url)),
        "-framework", "AppKit",
        "-o", binary,
      ],
      { encoding: "utf8", timeout: 180_000 },
    );
    assert.equal(compiled.status, 0, compiled.stderr);
    const ran = spawnSync(binary, [], { encoding: "utf8", timeout: 60_000 });
    assert.equal(ran.status, 0, ran.stdout + ran.stderr);
    assert.match(ran.stdout, /invisible window pin scenarios passed/);
    assert.doesNotMatch(ran.stderr, /key value observers were still registered/);
  } finally {
    rmSync(scratch, { recursive: true, force: true });
  }
});

test("Picture in Picture hides windows through the pin that unregisters on close", () => {
  assert.match(pictureInPicture, /#include "ardia\/core\/ac_invisible_window\.h"/);
  assert.doesNotMatch(pictureInPicture, /ACInvisibleWindowPin|forKeyPath\s*:/);
  assert.equal(pictureInPicture.split("MakeInvisible(").length, 2);
  assert.match(
    pictureInPicture,
    /void HideInProcessWindow\(gfx::NativeWindow window\) \{\n\s+auto\* host = views::NativeWidgetMacNSWindowHost::GetFromNativeWindow\(window\);\n\s+if \(host && host->GetInProcessNSWindowBridge\(\)\) \{\n\s+MakeInvisible\(window\.GetNativeNSWindow\(\)\);/,
  );
  assert.equal(pictureInPicture.split("HideInProcessWindow(").length, 4);
  assert.match(pin, /name:NSWindowWillCloseNotification/);
  assert.match(pin, /\[window removeObserver:self forKeyPath:@"alphaValue" context:kInvisibleAlphaContext\]/);
  assert.match(pin, /- \(void\)dealloc \{\n\s+\[self detach\];/);
  assert.match(read(join(core, "BUILD.gn")), /"ac_invisible_window\.h",\n\s+"ac_invisible_window\.mm",/);
});

test("the KVO guard pairs each registration with its own removal, through nested expressions", () => {
  const paired = `[[self window] addObserver:pin forKeyPath:@"alphaValue" options:(NSKeyValueObservingOptions)0 context:Context(@"]")];
[[self window] removeObserver:pin forKeyPath:@"alphaValue" context:Context(@"]")];
[NSNotificationCenter.defaultCenter addObserver:self selector:@selector(x:) name:Name object:nil];`;
  assert.deepEqual(unmatchedRegistrations(paired), []);
  assert.deepEqual(keyValueSends(paired).found.map((send) => [send.verb, send.receiver, send.observer, send.keyPath]), [
    ["add", "[self window]", "pin", '@"alphaValue"'],
    ["remove", "[self window]", "pin", '@"alphaValue"'],
  ]);
  const twoForOne = `[a addObserver:p forKeyPath:@"x" options:0 context:c];
[a addObserver:p forKeyPath:@"x" options:0 context:c];
[a removeObserver:p forKeyPath:@"x" context:c];`;
  assert.equal(unmatchedRegistrations(twoForOne).length, 1);
  const otherObserver = `[a addObserver:p forKeyPath:@"x" options:0 context:c];
[a removeObserver:q forKeyPath:@"x" context:c];`;
  assert.equal(unmatchedRegistrations(otherObserver).length, 1);
  const otherObject = `[a addObserver:p forKeyPath:@"x" options:0 context:c];
[b removeObserver:p forKeyPath:@"x" context:c];`;
  assert.equal(unmatchedRegistrations(otherObject).length, 1);
  const otherContext = `[a addObserver:p forKeyPath:@"x" options:0 context:c];
[a removeObserver:p forKeyPath:@"x" context:d];`;
  assert.equal(unmatchedRegistrations(otherContext).length, 1);
  const nestedArgument = `[a addObserver:[Pin pinFor:a] forKeyPath:Path([b keyPath]) options:0 context:c];`;
  assert.deepEqual(unmatchedRegistrations(nestedArgument), ["[a addObserver:[Pin pinFor:a] forKeyPath:Path([b keyPath])]"]);
  const hidden = `auto add = @selector(addObserver:forKeyPath:options:context:);`;
  assert.equal(unmatchedRegistrations(hidden).length, 1);
  const spaced = `[w addObserver :pin forKeyPath :@"x" options:0 context:c];
[w removeObserver: pin forKeyPath : @"x" context : c];`;
  assert.deepEqual(unmatchedRegistrations(spaced), []);
  assert.deepEqual(keyValueSends(spaced).found.map((send) => [send.verb, send.receiver, send.observer, send.keyPath, send.context]), [
    ["add", "w", "pin", '@"x"', "c"],
    ["remove", "w", "pin", '@"x"', "c"],
  ]);
  assert.equal(unmatchedRegistrations(`[w addObserver :pin forKeyPath :@"x" options:0 context:c];`).length, 1);
  const insideArgument = `[outer foo:[w addObserver:pin forKeyPath:@"x" options:0 context:c] bar:[w removeObserver:pin forKeyPath:@"x" context:c]];`;
  assert.deepEqual(keyValueSends(insideArgument).found.map((send) => [send.verb, send.receiver, send.observer]), [
    ["add", "w", "pin"],
    ["remove", "w", "pin"],
  ]);
  assert.deepEqual(unmatchedRegistrations(insideArgument), []);
  assert.deepEqual(unmatchedRegistrations(`[outer foo:[w addObserver:pin forKeyPath:@"x" options:0 context:c]];`), [
    '[w addObserver:pin forKeyPath:@"x"]',
  ]);
  const commented = `/* [a addObserver:p forKeyPath:@"x" options:0 context:c]; */`;
  assert.deepEqual(unmatchedRegistrations(commented), []);
});

test("every KVO registration in the engine has its own removal in its file", () => {
  const unmatched = objectiveCSources(join(repo, "engine")).flatMap((path) =>
    unmatchedRegistrations(read(path)).map((send) => `${relative(repo, path)} ${send}`),
  );
  assert.deepEqual(unmatched, []);
  const pinSends = keyValueSends(pin).found.filter((send) => send.keyPath === '@"alphaValue"');
  assert.deepEqual(pinSends.map((send) => send.verb), ["add", "remove"]);
});
