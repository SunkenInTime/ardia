import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, readFileSync, readdirSync, symlinkSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { STUCK } from "../lib/stuck.mjs";
import { testFolder } from "../lib/test-folder.mjs";

const root = fileURLToPath(new URL("../..", import.meta.url));
const version = "0.2.52";
const skip = process.platform === "win32" && "release.sh is a Mac script";

const HDIUTIL = `verb="$1"
shift
image="" folder="" mnt="" out=""
while [ $# -gt 0 ]; do
  case "$1" in
    -srcfolder) folder="$2"; shift ;;
    -mountpoint) mnt="$2"; shift ;;
    -o) out="$2"; shift ;;
    *.dmg) image="$1" ;;
    */dmg-mnt | "$TMPDIR"/*) mnt="$1" ;;
  esac
  shift
done
case "$verb" in
  create)
    if [ "\${HOLD_IMAGE:-0}" = 1 ]; then echo "image started" >> "$LOG/events"; while [ -d "$LOG" ]; do sleep 0.05; done; exit 1; fi
    tar -cf "$image" -C "$folder" .
    echo "image built" >> "$LOG/events"
    ;;
  attach) tar -xf "$image" -C "$mnt"; echo "$image" > "$LOG/mounted" ;;
  detach)
    [ -f "$LOG/mounted" ] || exit 1
    tar -cf "$(cat "$LOG/mounted")" -C "$mnt" .
    find "$mnt" -mindepth 1 -delete
    rm "$LOG/mounted"
    ;;
  convert)
    if [ "\${LOSE_TICKET:-0}" = 1 ]; then
      mkdir "$TMPDIR/converted"
      tar -xf "$image" -C "$TMPDIR/converted"
      rm "$TMPDIR/converted/Ardia.app/Contents/CodeResources"
      tar -cf "$out" -C "$TMPDIR/converted" .
    else
      cp "$image" "$out"
    fi
    ;;
esac`;

const XCRUN = `code_of() {
  case "$1" in
    *.app) cksum < "$1/Contents/MacOS/Ardia" ;;
    *.zip) tar -xOf "$1" Ardia.app/Contents/MacOS/Ardia | cksum ;;
    *) cksum < "$1" ;;
  esac
}
case "$1 $2" in
  "notarytool history") ;;
  "notarytool submit")
    name=dmg
    case "$3" in *.zip) name=app ;; esac
    code_of "$3" > "$LOG/$name.submitted"
    echo "$name submitted" >> "$LOG/events"
    echo "id: $name"
    ;;
  "notarytool wait")
    if [ "$3" = app ]; then until grep -qxE "image (built|started)" "$LOG/events"; do [ -d "$LOG" ] || exit 1; sleep 0.05; done; fi
    if [ "\${REJECT:-}" = "$3" ]; then echo "status: Invalid"; exit 0; fi
    cat "$LOG/$3.submitted" >> "$LOG/tickets"
    echo "$3 accepted" >> "$LOG/events"
    echo "status: Accepted"
    ;;
  "stapler staple")
    where=dmg ticket="$3.ticket"
    case "$3" in */dmg-mnt/*) where=image ;; *.app) where=app ;; esac
    case "$3" in *.app) ticket="$3/Contents/CodeResources" ;; esac
    [ "\${FAIL_STAPLE:-}" != "$where" ] || { echo "no staple for $where"; exit 65; }
    grep -qxF "$(code_of "$3")" "$LOG/tickets" || { echo "Record not found for $where"; exit 65; }
    echo ticket > "$ticket"
    echo "$where stapled" >> "$LOG/events"
    ;;
  "stapler validate") case "$3" in *.app) test -f "$3/Contents/CodeResources" ;; *) test -f "$3.ticket" ;; esac ;;
  *) exit 1 ;;
esac`;

function box() {
  const dir = testFolder("dmg-overlap-");
  for (const path of ["bin", "log", "tmp", "scripts/lib", "scripts/release", "engine", "packaging/macos/dmg", "apps/site/src/content/release-notes"]) mkdirSync(join(dir, path), { recursive: true });
  for (const path of ["release/release.sh", "release/lib.sh", "release/notarize.sh", "release/package.sh", "release/check-packages.sh", "lib/releases.sh", "lib/paths.sh", "lib/launchservices.sh", "lib/hdiutil.sh"]) copyFileSync(join(root, "scripts", path), join(dir, "scripts", path));
  const stub = (path, body) => writeFileSync(join(dir, path), "#!/usr/bin/env bash\nset -eu\n" + body + "\n", { mode: 0o755 });
  const sha = "a".repeat(40);
  const dist = join(dir, "dist", version + "-rc");
  const app = join(dist, "Ardia.xcarchive/Products/Applications/Ardia.app/Contents");
  for (const path of ["MacOS", "Resources", "Frameworks/Chromium Framework.framework"]) mkdirSync(join(app, path), { recursive: true });
  writeFileSync(join(app, "MacOS/Ardia"), "signed code");
  writeFileSync(join(app, "Resources/AppIcon.icns"), "icon");
  writeFileSync(join(dist, "provenance.txt"), "gpui port " + sha + "\n");
  for (const path of ["key", "log/events", "log/tickets", "packaging/macos/dmg/background.tiff", "packaging/macos/dmg/DS_Store"]) writeFileSync(join(dir, path), path.startsWith("log/") ? "" : "fixture");
  stub("bin/hdiutil", HDIUTIL);
  stub("bin/xcrun", XCRUN);
  stub("bin/ditto", 'if [ "$1" = -c ]; then tar -cf "$5" -C "$(dirname "$4")" "$(basename "$4")"; else cp -R "$1" "$2"; fi');
  stub("bin/node", 'while [ $# -gt 0 ]; do if [ "$1" = --values-out ]; then printf "release_build=150\\nmin_macos=14\\n" > "$2"; fi; shift; done');
  stub("bin/git", 'if [ "$3" = show ]; then echo "abc engine-abc hash"; fi');
  stub("bin/plutil", 'echo "${PLIST:-gpui}"');
  stub("bin/security", 'echo "1) ABC Developer ID Application"');
  for (const name of ["curl", "mount", "SetFile", "codesign"]) stub("bin/" + name, ":");
  stub("engine/engine-key.sh", "echo abc");
  stub("scripts/release/engine-checks.sh", "port_build_matches() { :; }\nchromium_version_of() { echo 150.0.0.0; }\ncommitted_chromium_matches() { :; }\nframework_is_published_engine() { :; }");
  stub("scripts/release/export-sign.sh", 'rm -rf "$1/export"; cp -R "$2/Products/Applications" "$1/export"');
  stub("scripts/release/verify.sh", 'test -d "$1"');
  stub("scripts/lib/pack-symbols.sh", 'echo packed > "$4"; echo uuid > "$5"');
  stub("scripts/release/notes.sh", 'echo "$*"');
  stub("scripts/release/appcast.sh", 'test -s "$1/Ardia-$2.zip"; echo feed > "$1/appcast.xml"');
  const run = (script, args, env = {}) => spawnSync("bash", [join(dir, "scripts/release", script), ...args], {
    encoding: "utf8", timeout: STUCK,
    env: {
      PATH: join(dir, "bin") + ":" + process.env.PATH, HOME: dir, TMPDIR: join(dir, "tmp"), LOG: join(dir, "log"), COPYFILE_DISABLE: "1", GPUI_PORT_SHA: sha,
      RELEASE_ENGINE_FLOOR: "150.0.0.0", RELEASE_PROVISIONING_PROFILE: "fixture", SPARKLE_BIN: dir, SPARKLE_KEY_FILE: join(dir, "key"), ARDIA_ARCH: "arm64", ARDIA_LSREGISTER: "/nonexistent", ...env,
    },
  });
  return {
    dist, run,
    sign: (env) => run("release.sh", [version, "--rc", "--phase", "sign"], env),
    events: () => readFileSync(join(dir, "log/events"), "utf8").trim().split("\n"),
    holds: (file) => spawnSync("tar", ["-tf", join(dist, file)], { encoding: "utf8" }).stdout.split("\n").map((line) => line.replace(/^\.\//, "")),
  };
}

test("the DMG's image is built while Apple checks the app, and every copy of the app and the DMG get their tickets", { skip }, () => {
  const { dist, run, sign, events, holds } = box();
  const { status, stdout, stderr } = sign();
  assert.equal(status, 0, stdout + stderr);
  const order = events();
  const at = (event) => {
    assert.equal(order.filter((line) => line === event).length, 1, event + " in " + order);
    return order.indexOf(event);
  };
  assert.ok(at("image built") < at("app accepted"), "the image waited for Apple: " + order);
  assert.ok(at("app accepted") < at("image stapled") && at("image stapled") < at("dmg submitted"), "Apple saw a DMG whose app has no ticket: " + order);
  assert.ok(at("dmg accepted") < at("dmg stapled"));
  assert.ok(holds("Ardia-0.2.52.zip").includes("Ardia.app/Contents/CodeResources"), "the update zip's app has no ticket");
  assert.ok(holds("Ardia-0.2.52.dmg").includes("Ardia.app/Contents/CodeResources"), "the DMG's app has no ticket");
  assert.ok(!holds("Ardia-0.2.52.dmg").includes(".ticket-room"));
  for (const left of ["notarize.zip", "dmg-rw.dmg", "dmg", "dmg-mnt"]) assert.ok(!existsSync(join(dist, left)), left + " is left over");
  const checked = run("check-packages.sh", [dist, version, "--dmg-only"], { REQUIRE_STAPLE: "1", PLIST: version });
  assert.equal(checked.status, 0, checked.stdout + checked.stderr);
});

test("a rejected or unstapled app or DMG fails the release and says which", { skip }, () => {
  for (const [env, said] of [
    [{ REJECT: "app" }, /notarization failed: xcrun notarytool log app/],
    [{ REJECT: "dmg" }, /notarization failed: xcrun notarytool log dmg[\s\S]*building or notarizing Ardia-0\.2\.52\.dmg failed/],
    [{ FAIL_STAPLE: "app" }, /no staple for app/],
    [{ FAIL_STAPLE: "image" }, /no staple for image[\s\S]*couldn't staple the app in the DMG[\s\S]*building or notarizing Ardia-0\.2\.52\.dmg failed/],
    [{ LOSE_TICKET: "1" }, /the app in the finished DMG lost its ticket[\s\S]*building or notarizing Ardia-0\.2\.52\.dmg failed/],
    [{ FAIL_STAPLE: "dmg" }, /no staple for dmg[\s\S]*building or notarizing Ardia-0\.2\.52\.dmg failed/],
  ]) {
    const { status, stdout, stderr } = box().sign(env);
    assert.notEqual(status, 0, JSON.stringify(env));
    assert.match(stdout + stderr, said);
    assert.doesNotMatch(stdout, /Notarized and stapled\./);
  }
});

test("a release Apple rejects while the image is being built leaves no scratch files, and a retry succeeds", { skip }, () => {
  const { dist, sign, events, holds } = box();
  const rejected = sign({ HOLD_IMAGE: "1", REJECT: "app" });
  assert.notEqual(rejected.status, 0);
  assert.match(rejected.stderr, /notarization failed: xcrun notarytool log app/);
  assert.deepEqual(events().sort(), ["app submitted", "image started"], "the image was still being built");
  for (const left of ["dmg", "dmg-rw.dmg", "dmg-mnt"]) assert.ok(!existsSync(join(dist, left)), left + " is left over");
  const { status, stdout, stderr } = sign();
  assert.equal(status, 0, stdout + stderr);
  assert.ok(holds("Ardia-0.2.52.dmg").includes("Ardia.app/Contents/CodeResources"));
});

test("--dmg-prepare starts afresh over what a killed one left", { skip }, () => {
  const { dist, run, holds } = box();
  mkdirSync(join(dist, "export"));
  assert.equal(spawnSync("cp", ["-R", join(dist, "Ardia.xcarchive/Products/Applications/Ardia.app"), join(dist, "export")]).status, 0);
  mkdirSync(join(dist, "dmg/Ardia.app"), { recursive: true });
  mkdirSync(join(dist, "dmg-mnt"));
  const linked = join(dist, "linked");
  mkdirSync(linked);
  symlinkSync(linked, join(dist, "dmg/Applications"));
  for (const left of ["dmg/Ardia.app/partial", "dmg/stale", "dmg-rw.dmg"]) writeFileSync(join(dist, left), "left over");
  const { status, stdout, stderr } = run("package.sh", [dist, version, "identity", "--dmg-prepare"]);
  assert.equal(status, 0, stdout + stderr);
  const inside = holds("dmg-rw.dmg");
  assert.ok(inside.includes("Ardia.app/Contents/MacOS/Ardia") && inside.includes("Applications"));
  assert.ok(!inside.some((path) => /partial|stale/.test(path)), String(inside));
  assert.deepEqual(readdirSync(linked), [], "the new link went into the folder the old one points to");
});

test("check-packages.sh refuses a stapled DMG whose app has no ticket of its own", { skip }, () => {
  const { dist, run } = box();
  const layout = join(dist, "layout");
  mkdirSync(join(layout, "Ardia.app/Contents"), { recursive: true });
  mkdirSync(join(layout, "Applications"));
  assert.equal(spawnSync("tar", ["-cf", join(dist, "Ardia-0.2.52.dmg"), "-C", layout, "."]).status, 0);
  writeFileSync(join(dist, "Ardia-0.2.52.dmg.ticket"), "ticket");
  const { status, stdout } = run("check-packages.sh", [dist, version, "--dmg-only"], { REQUIRE_STAPLE: "1", PLIST: version });
  assert.equal(status, 1, stdout);
  assert.match(stdout, /FAIL .*Ardia-0\.2\.52\.dmg lacks a stapled app/);
});
