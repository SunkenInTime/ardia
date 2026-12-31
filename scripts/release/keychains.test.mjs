import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { writeFileSync, readFileSync, chmodSync, mkdirSync, existsSync } from "node:fs";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import nodeTest from "node:test";
import { closedPath, refusedHere } from "../lib/closed-path.mjs";
import { testFolder } from "../lib/test-folder.mjs";

const lib = join(dirname(fileURLToPath(import.meta.url)), "keychains.sh");
const skip = refusedHere("it runs the functions that change the keychain settings, with a stand-in for security");
const test = (name, run) => nodeTest(name, { skip }, run);
const HARMLESS = ["awk", "bash", "cat", "dirname", "grep", "head", "openssl", "python3", "rm", "sed", "tail"];

function fakeSecurity(state) {
  const bin = join(state, "bin");
  mkdirSync(bin, { recursive: true });
  writeFileSync(join(bin, "security"), `#!/usr/bin/env python3
import json, sys
path = ${JSON.stringify(join(state, "state.json"))}
s = json.load(open(path))
args = sys.argv[1:]
if args[:2] == ["list-keychains", "-d"]:
    if "-s" in args:
        s["list"] = args[args.index("-s") + 1:]
        json.dump(s, open(path, "w"))
    else:
        for k in s["list"]:
            print(f'    "{k}"')
elif args[:2] == ["default-keychain", "-d"]:
    if "-s" in args:
        s["default"] = args[args.index("-s") + 1]
        json.dump(s, open(path, "w"))
    else:
        print(f'    "{s["default"]}"')
else:
    sys.exit(2)
`);
  chmodSync(join(bin, "security"), 0o755);
  return bin;
}

const run = (state, bin, body) =>
  spawnSync("/bin/bash", ["-c", `set -euo pipefail; . ${JSON.stringify(lib)}; ${body}`], {
    encoding: "utf8",
    env: { ...process.env, PATH: closedPath(bin, HARMLESS) },
  });

test("the search list is saved with spaces intact, narrowed to the test keychain, then restored exactly", () => {
  const state = testFolder("keychains-");
  const original = { default: "/Users/r/Library/Keychains/login.keychain-db", list: ["/Users/r/Library/Keychains/login.keychain-db", "/tmp/release signing/release.keychain-db"] };
  writeFileSync(join(state, "state.json"), JSON.stringify(original));
  const bin = fakeSecurity(state);
  const saved = join(state, "saved");
  let result = run(state, bin, `save_keychains ${JSON.stringify(saved)}`);
  assert.equal(result.status, 0, result.stderr);
  assert.deepEqual(readFileSync(saved, "utf8").trimEnd().split("\n"), [original.default, ...original.list]);
  result = run(state, bin, `isolate_keychain "/tmp/carry dir/carry.keychain-db"`);
  assert.equal(result.status, 0, result.stderr);
  assert.deepEqual(JSON.parse(readFileSync(join(state, "state.json"), "utf8")), { default: "/tmp/carry dir/carry.keychain-db", list: ["/tmp/carry dir/carry.keychain-db"] });
  result = run(state, bin, `restore_keychains ${JSON.stringify(saved)}`);
  assert.equal(result.status, 0, result.stderr);
  assert.deepEqual(JSON.parse(readFileSync(join(state, "state.json"), "utf8")), original);
});

test("a restore that doesn't take is an error, not a quiet pass", () => {
  const state = testFolder("keychains-");
  writeFileSync(join(state, "state.json"), JSON.stringify({ default: "/a", list: ["/a"] }));
  const bin = fakeSecurity(state);
  writeFileSync(join(bin, "security-real"), "");
  const stuck = join(state, "stuck-bin");
  mkdirSync(stuck);
  writeFileSync(join(stuck, "security"), `#!/usr/bin/env bash\nif [ "$1" = list-keychains ] && [ "$3" != -s ]; then echo '    "/a"'; elif [ "$1" = default-keychain ] && [ "$3" != -s ]; then echo '    "/a"'; fi\n`);
  chmodSync(join(stuck, "security"), 0o755);
  const saved = join(state, "saved");
  writeFileSync(saved, "/b\n/b\n/c\n");
  const result = run(state, stuck, `restore_keychains ${JSON.stringify(saved)}`);
  assert.notEqual(result.status, 0);
  assert.match(result.stderr, /wasn't restored/);
});

test("without a stand-in for security, nothing answers in its place", () => {
  const state = testFolder("keychains-");
  const result = run(state, join(state, "bin"), "command -v security codesign defaults open || echo closed; searched_keychains");
  assert.notEqual(result.status, 0);
  assert.equal(result.stdout, "closed\n");
  assert.match(result.stderr, /security: command not found/);
});

test("a restore whose saved file is missing or empty is an error and changes nothing", () => {
  const state = testFolder("keychains-");
  const settings = { default: "/a", list: ["/a"] };
  writeFileSync(join(state, "state.json"), JSON.stringify(settings));
  const bin = fakeSecurity(state);
  writeFileSync(join(state, "empty"), "");
  for (const name of ["absent", "empty"]) {
    const result = run(state, bin, `restore_keychains ${JSON.stringify(join(state, name))}`);
    assert.notEqual(result.status, 0, name);
    assert.match(result.stderr, /no saved keychain settings at .*, so nothing was restored/);
    assert.deepEqual(JSON.parse(readFileSync(join(state, "state.json"), "utf8")), settings);
  }
});

test("a keychain is put first in a search list whose paths hold spaces, each path kept whole", () => {
  const state = testFolder("keychains-");
  const list = ["/Users/r/Library/Keychains/login.keychain-db", "/Users/r/Library/Keychains/Team Builds.keychain-db"];
  writeFileSync(join(state, "state.json"), JSON.stringify({ default: list[0], list }));
  const bin = fakeSecurity(state);
  const added = "/tmp/release signing/release.keychain-db";
  let result = run(state, bin, `prepend_keychain ${JSON.stringify(added)}`);
  assert.equal(result.status, 0, result.stderr);
  assert.deepEqual(JSON.parse(readFileSync(join(state, "state.json"), "utf8")).list, [added, ...list]);
  result = run(state, bin, `prepend_keychain ${JSON.stringify(added)}`);
  assert.equal(result.status, 0, result.stderr);
  assert.deepEqual(JSON.parse(readFileSync(join(state, "state.json"), "utf8")).list, [added, ...list]);
});

const OVER_TWO_PIPE_BUFFERS = 128 * 1024;
const manyKeychains = Array.from({ length: 2500 }, (_, n) => `/tmp/filler/${String(n).padStart(40, "0")}.keychain-db`);

test("the default keychain is read from output larger than a pipe holds", () => {
  const state = testFolder("keychains-");
  const bin = join(state, "bin");
  mkdirSync(bin);
  const listed = ["/a b", ...manyKeychains].map((path) => `    "${path}"\n`).join("");
  assert.ok(listed.length > OVER_TWO_PIPE_BUFFERS);
  writeFileSync(join(state, "listed"), listed);
  writeFileSync(join(bin, "security"), `#!/bin/sh\ncat ${JSON.stringify(join(state, "listed"))}\n`, { mode: 0o755 });
  const result = run(state, bin, "default_keychain");
  assert.equal(result.status, 0, result.stderr);
  assert.equal(result.stdout, "/a b\n");
});

test("a keychain is put first in a search list larger than a pipe holds, and the list is read to its end", () => {
  const state = testFolder("keychains-");
  assert.ok(manyKeychains.join("\n").length > OVER_TWO_PIPE_BUFFERS);
  writeFileSync(join(state, "state.json"), JSON.stringify({ default: "/a", list: manyKeychains }));
  const bin = fakeSecurity(state);
  const statuses = join(state, "statuses");
  const recorded = `eval "original_$(declare -f searched_keychains)"; searched_keychains() { local status=0; original_searched_keychains || status=$?; echo "$status" >> ${JSON.stringify(statuses)}; return "$status"; }`;
  const result = run(state, bin, `${recorded}; prepend_keychain "/tmp/release signing/release.keychain-db"`);
  assert.equal(result.status, 0, result.stderr);
  assert.equal(readFileSync(statuses, "utf8"), "0\n0\n");
  assert.deepEqual(JSON.parse(readFileSync(join(state, "state.json"), "utf8")).list, ["/tmp/release signing/release.keychain-db", ...manyKeychains]);
});

test("saved settings larger than a pipe holds are restored exactly", () => {
  const state = testFolder("keychains-");
  const original = { default: "/a b", list: manyKeychains };
  writeFileSync(join(state, "state.json"), JSON.stringify({ default: "/test", list: ["/test"] }));
  const bin = fakeSecurity(state);
  const saved = join(state, "saved");
  writeFileSync(saved, `${[original.default, ...original.list].join("\n")}\n`);
  const result = run(state, bin, `restore_keychains ${JSON.stringify(saved)}`);
  assert.equal(result.status, 0, result.stderr);
  assert.deepEqual(JSON.parse(readFileSync(join(state, "state.json"), "utf8")), original);
});

test("a search list that can't be read stops the change before anything is set", () => {
  const state = testFolder("keychains-");
  const bin = join(state, "bin");
  mkdirSync(bin);
  const writes = join(state, "writes");
  writeFileSync(join(bin, "security"), `#!/usr/bin/env bash\nif [ "$3" = -s ]; then echo "$@" >> ${JSON.stringify(writes)}; exit 0; fi\necho "security: SecKeychainCopySearchList: failed" >&2\nexit 1\n`);
  chmodSync(join(bin, "security"), 0o755);
  for (const body of [`prepend_keychain "/tmp/x.keychain-db"`, `save_keychains ${JSON.stringify(join(state, "saved"))}`]) {
    const result = run(state, bin, body);
    assert.notEqual(result.status, 0, `${body}: ${result.stdout}`);
    assert.match(result.stderr, /couldn't read the (default keychain|keychain search list)/);
  }
  assert.ok(!existsSync(writes), "the search list was set from a list that couldn't be read");
  assert.ok(!existsSync(join(state, "saved")) || readFileSync(join(state, "saved"), "utf8") === "", "a snapshot was saved from a failed read");
});

function certificate(state, name, subject) {
  const key = join(state, `${name}.key`);
  const pem = join(state, `${name}.pem`);
  const made = spawnSync("openssl", ["req", "-x509", "-newkey", "rsa:2048", "-nodes", "-keyout", key, "-out", pem, "-days", "1", "-subj", subject], { encoding: "utf8" });
  assert.equal(made.status, 0, made.stderr);
  const hash = spawnSync("openssl", ["x509", "-in", pem, "-noout", "-fingerprint", "-sha1"], { encoding: "utf8" }).stdout.trim().split("=")[1].replaceAll(":", "");
  return { hash, pem: readFileSync(pem, "utf8"), subject };
}

function identityKeychain(state, identities) {
  const bin = join(state, "bin");
  mkdirSync(bin, { recursive: true });
  const listed = identities.map((c, n) => `  ${n + 1}) ${c.hash} "${c.subject.match(/CN=([^/]+)/)[1]}"`).join("\n");
  const certs = identities.map((c) => `SHA-256 hash: ${"0".repeat(64)}\nSHA-1 hash: ${c.hash}\n${c.pem}`).join("");
  writeFileSync(join(state, "identities.txt"), `${listed}\n     ${identities.length} valid identities found\n`);
  writeFileSync(join(state, "certificates.txt"), certs);
  writeFileSync(join(bin, "security"), `#!/bin/sh
case "$1" in
  find-identity) cat ${JSON.stringify(join(state, "identities.txt"))} ;;
  find-certificate) cat ${JSON.stringify(join(state, "certificates.txt"))} ;;
  *) exit 2 ;;
esac
`);
  chmodSync(join(bin, "security"), 0o755);
  return bin;
}

test("an identity is the team's by its certificate's OU, not the name in its parentheses", () => {
  const state = testFolder("keychains-team-");
  const development = certificate(state, "dev", "/UID=ABCDE12345/CN=Apple Development: Created via API (ABCDE12345)/OU=U5L5T3NGVV/O=Mantra Patel/C=US");
  const elsewhere = certificate(state, "other", "/UID=U5L5T3NGVV/CN=Apple Development: Someone (U5L5T3NGVV)/OU=ZZZZZ99999/O=Someone/C=US");
  const developerId = certificate(state, "devid", "/UID=U5L5T3NGVV/CN=Developer ID Application: mantra patel (U5L5T3NGVV)/OU=U5L5T3NGVV/O=mantra patel/C=US");
  const pick = (identities, kind) => {
    const bin = identityKeychain(state, identities);
    return spawnSync("/bin/bash", ["-c", `set -euo pipefail; . ${JSON.stringify(lib)}; team_identity /tmp/test.keychain-db ${JSON.stringify(kind)} U5L5T3NGVV`], {
      encoding: "utf8",
      env: { ...process.env, PATH: closedPath(bin, HARMLESS) },
    });
  };
  const found = pick([elsewhere, development], "Apple Development");
  assert.equal(found.status, 0, found.stderr);
  assert.equal(found.stdout.trim(), development.hash);
  const notOurs = pick([elsewhere], "Apple Development");
  assert.notEqual(notOurs.status, 0, "a certificate whose parentheses name the team but whose OU is another team's");
  assert.equal(notOurs.stdout, "");
  const releaseOne = pick([developerId, development], "Developer ID Application");
  assert.equal(releaseOne.stdout.trim(), developerId.hash);
  assert.notEqual(pick([developerId], "Apple Development").status, 0, "a Developer ID identity is never taken for an Apple Development one");
});

test("a team identity is found when its certificate comes before more output than a pipe holds", () => {
  const state = testFolder("keychains-team-");
  const ours = certificate(state, "ours", "/UID=U5L5T3NGVV/CN=Developer ID Application: Someone (U5L5T3NGVV)/OU=U5L5T3NGVV/O=Someone/C=US");
  const bin = identityKeychain(state, [ours]);
  const others = `SHA-1 hash: ${"0".repeat(40)}\n${ours.pem}`.repeat(200);
  assert.ok(others.length > OVER_TWO_PIPE_BUFFERS);
  writeFileSync(join(state, "certificates.txt"), others, { flag: "a" });
  const result = run(state, bin, `team_identity /tmp/test.keychain-db "Developer ID Application" U5L5T3NGVV`);
  assert.equal(result.status, 0, result.stderr);
  assert.equal(result.stdout.trim(), ours.hash);
});

test("signing cleanup deletes the temporary keychain, key files and exported paths", () => {
  const state = testFolder("signing-cleanup-");
  const secrets = join(state, "release-signing");
  mkdirSync(secrets);
  const keychain = join(secrets, "release.keychain-db");
  writeFileSync(keychain, "");
  writeFileSync(join(secrets, "sparkle-key"), "");
  const bin = join(state, "bin");
  mkdirSync(bin);
  writeFileSync(join(bin, "security"), `#!/bin/sh
echo "$@" >> "$RUNNER_TEMP/calls"
`, { mode: 0o755 });
  const env = { ...process.env, RUNNER_TEMP: state, GITHUB_ENV: join(state, "env"), PATH: closedPath(bin, HARMLESS) };
  const result = spawnSync("/bin/bash", [join(dirname(lib), "signing.sh"), "cleanup"], { env, encoding: "utf8" });
  assert.equal(result.status, 0, result.stderr);
  assert.equal(existsSync(secrets), false);
  assert.equal(readFileSync(join(state, "calls"), "utf8"), `delete-keychain ${keychain}\nfind-identity -v -p codesigning\n`);
  assert.equal(readFileSync(env.GITHUB_ENV, "utf8"), "RELEASE_PROVISIONING_PROFILE=\nSPARKLE_KEY_FILE=\nNOTARY_KEY=\nSMOKE_SIGNING_IDENTITY=\n");
});
