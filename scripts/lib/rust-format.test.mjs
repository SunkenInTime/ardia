import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { chmodSync, copyFileSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import test from "node:test";
import { requirePackage } from "./packages.cjs";
import "./scratch-git.mjs";

const YAML = requirePackage("yaml");
const repo = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const step = YAML.parse(readFileSync(join(repo, ".github/workflows/rust.yml"), "utf8")).jobs["core-linux"].steps.find(({ name }) => name === "Format and Clippy");

test("the Rust workflow checks core-rs files that no crate names, each with the edition of its crate", (t) => {
  const root = realpathSync(mkdtempSync(join(tmpdir(), "rust-format-")));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const write = (path, text) => {
    mkdirSync(dirname(join(root, path)), { recursive: true });
    writeFileSync(join(root, path), text);
  };
  const tool = (name, body) => {
    write(`bin/${name}`, `#!/bin/sh\n${body}\n`);
    chmodSync(join(root, "bin", name), 0o755);
  };
  mkdirSync(join(root, "tree", "scripts", "lib"), { recursive: true });
  try {
    copyFileSync(join(repo, "scripts/lib/rust-format.sh"), join(root, "tree/scripts/lib/rust-format.sh"));
  } catch (problem) {
    if (problem.code !== "ENOENT") throw problem;
  }
  const core = "tree/packages/core-rs";
  const manifests = {
    "Cargo.toml": '[workspace]\nmembers = ["crates/*"]\n\n[workspace.package]\nedition = "2021"\n',
    "crates/shared/Cargo.toml": '[package]\nname = "shared"\nedition.workspace = true\n',
    "crates/table/Cargo.toml": '[package]\nname = "table"\nedition = { workspace = true }\n',
    "crates/newer/Cargo.toml": '[package]\nname = "newer"\nedition = "2024"\n\n[dependencies]\nserde = "1"\n',
    "crates/indented/Cargo.toml": '  [ package ]\n  name = "indented"\n  edition = "2018" # not "2024"\n',
    "crates/quoted/Cargo.toml": "[package]\nname = 'quoted'\nedition = '2024'\n",
    "crates/spaced/Cargo.toml": '[package]\nname = "spaced"\n\tedition . workspace = true\n\n[package.metadata]\nedition = "2015"\n',
    "crates/root/Cargo.toml": '[package]\nname = "root"\nversion = "0.1.0"\n\n[workspace]\n\n[workspace.package]\nedition = "2024"\n',
    "crates/root/member/Cargo.toml": '[package]\nname = "member"\nedition.workspace = true\n',
    "crates/own/Cargo.toml": '[workspace.package]\nedition = "2018"\n\n[package]\nname = "own"\nedition.workspace = true\n',
    "crates/own/plain/Cargo.toml": '[package]\nname = "plain"\n',
    "crates/commented/Cargo.toml": '[package]\nname = "commented"\nedition.workspace = true # was edition = "2015"\n',
    "crates/key/Cargo.toml": '[package]\nname = "key"\n"edition" = "2018"\n',
    "crates/odd\n/Cargo.toml": '[package]\nname = "odd"\nedition = "2018"\n',
    "crates/silent/Cargo.toml": '[package]\nname = "silent"\nversion = "0.1.0"\n',
    "tests/boringssl/Cargo.toml": '[workspace]\nmembers = ["update"]\n',
    "tests/boringssl/update/Cargo.toml": '[package]\nname = "update"\nedition = "2018"\n',
  };
  for (const [path, text] of Object.entries(manifests)) write(`${core}/${path}`, text);
  const editions = {
    "crates/shared/src/forgotten.rs": "2021",
    "crates/shared/src/cut.rs": "2021",
    "crates/shared/src/cut.rs\nb.rs": "2021",
    "crates/table/src/forgotten.rs": "2021",
    "crates/newer/src/deep/down/forgotten.rs": "2024",
    "crates/indented/src/forgotten.rs": "2018",
    "crates/quoted/src/forgotten.rs": "2024",
    "crates/spaced/src/forgotten.rs": "2021",
    "crates/root/src/forgotten.rs": "2015",
    "crates/root/member/src/forgotten.rs": "2024",
    "crates/own/src/forgotten.rs": "2018",
    "crates/own/plain/src/forgotten.rs": "2015",
    "crates/commented/src/forgotten.rs": "2021",
    "crates/key/src/forgotten.rs": "2018",
    "crates/odd\n/forgotten.rs": "2018",
    "crates/silent/src/forgotten.rs": "2015",
    "tests/boringssl/update/vectors.rs": "2018",
    "tests/boringssl/café.rs": "2021",
    "tests/boringssl/update/two\nlines.rs": "2018",
    "forgotten.rs": "2021",
  };
  const files = Object.keys(editions);
  const oneLine = (file) => file.replace("\n", " and ");
  write(`${core}/crates/shared/src/lib.rs`, "drift, which cargo fmt reports itself\n");
  tool("cargo", 'if [ "$1" = fmt ]; then printf "Formatting %s\\n" "$PWD/crates/shared/src/lib.rs" "$PWD/crates/shared/src/cut.rs" b.rs | sed "s/^Formatting b/b/"; fi\nexit 0');
  tool("rustfmt", [
    'edition=; files=; while [ $# -gt 0 ]; do case "$1" in --edition) edition=$2; shift ;; -*) ;; *) files="$files $1" ;; esac; shift; done',
    'text=$(cat $files)',
    'echo "$edition $text" >> "$FAKE_LOG"',
    'case "$text" in *drift*) echo "Diff in <stdin>:1:"; exit 1 ;; esac',
  ].join("\n"));
  const git = (...args) => execFileSync("git", ["-C", join(root, "tree"), ...args]);
  git("init", "-q");
  const run = (drifted) => {
    for (const file of files) write(`${core}/${file}`, `${oneLine(file)}${file === drifted ? " drift" : ""}\n`);
    git("add", "-A", "--", ":!packages/core-rs/target");
    write(`${core}/target/debug/build/cbindgen/out/tests.rs`, "drift from a restored build cache\n");
    write("log", "");
    const result = spawnSync("bash", ["-c", step.run], {
      cwd: join(root, core), encoding: "utf8",
      env: { ...process.env, PATH: `${join(root, "bin")}:${process.env.PATH}`, RUNNER_TEMP: root, FAKE_LOG: join(root, "log") },
    });
    return { ...result, checked: readFileSync(join(root, "log"), "utf8").split("\n").filter(Boolean).sort() };
  };
  const clean = run(null);
  assert.equal(clean.status, 0, `${clean.stdout}${clean.stderr}`);
  assert.deepEqual(clean.checked, files.map((file) => `${editions[file]} ${oneLine(file)}`).sort());
  for (const file of files) {
    const result = run(file);
    assert.notEqual(result.status, 0, `${file} drifted unnoticed`);
    assert.ok(result.stdout.includes(`Diff in ${join(root, core, file)}:1:`), `${file}: ${result.stdout}${result.stderr}`);
  }
});
