import assert from "node:assert/strict";
import { test } from "node:test";
import { files, production, read } from "../lib/gpui-source.mjs";

const keepsTheBits = {
  "crates/ardia-app/src/plugins/official/archive.rs": "copies the mode an archive gives a file",
  "crates/ardia-app/src/plugins/official/tree.rs": "seals a plugin's files with the mode they have",
  "crates/ardia-app/src/plugins/programs/tree.rs": "copies a program's mode into the store",
  "crates/ardia-app/src/plugins/programs/os/platform/unix.rs": "checks the mode of a file Ardia sealed itself",
  "crates/ardia-app/src/linux_updates.rs": "asks what sudo can run, which is root's to start",
  "crates/ardia-fs/src/beneath.rs": "records a file's mode in its stamp",
  "crates/ardia-fs/src/fs_modes.rs": "records a file's mode in a plugin's pin",
};
const asksForFolders = ["crates/ardia-app/src/file_arms/paths/unix.rs", "crates/ardia-app/src/file_arms/paths/unix.rs", "crates/ardia-app/src/shared_folders/unix.rs"];
const readsBits = /&\s*(?:0o0?[01]{1,3}\b|libc::S_IX)/g;
const asksDirectly = /\bX_OK\b/g;

test("a program is picked by whether this user can start it, never by any execute bit (#18606)", () => {
  const sources = files("crates", (path) => path.endsWith(".rs") && !/\/tests\/|\/tests\.rs$|_tests\.rs$/.test(path)).map((path) => [path, production(read(path))]);
  const holding = (pattern) => sources.flatMap(([path, code]) => [...code.matchAll(pattern)].map(() => path)).sort();
  assert.deepEqual(holding(readsBits), Object.keys(keepsTheBits).sort(), "0o641 has an execute bit its owner can't use: ask ardia_fs::fs_modes::is_runnable_file");
  assert.deepEqual(holding(asksDirectly), [...asksForFolders, "crates/ardia-fs/src/fs_modes/unix.rs"].sort(), "ask ardia_fs::fs_modes::is_runnable_file, which also wants a regular file");
  assert.match(read("crates/ardia-fs/src/fs_modes/unix.rs"), /faccessat\([\s\S]{0,120}?X_OK,\s*libc::AT_EACCESS/, "it asks for the user Ardia runs as");
});
