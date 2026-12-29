import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { gzipSync } from "node:zlib";
import { describe, expect, test } from "bun:test";
import {
  applyUpdate,
  compareSemver,
  DEVELOPER_ID_REQUIREMENT,
  downloadBounded,
  expectedAssetNames,
  fetchReleasesPaginated,
  formatSummaryMarkdown,
  parseNextLink,
  pickLatestRelease,
  readCurrentPinnedState,
  sha256Hex,
  verifyLinuxArchive,
  verifyMacArchive,
  verifySkillsArchive,
  type VerifiedRelease,
} from "../scripts/update-cua-driver.ts";

const REPO_ROOT = path.resolve(import.meta.dir, "../../../..");

function fakeElfX8664(extra = ""): Buffer {
  const header = Buffer.alloc(64);
  header[0] = 0x7f;
  header[1] = 0x45;
  header[2] = 0x4c;
  header[3] = 0x46;
  header[4] = 2;
  header[5] = 1;
  header[6] = 1;
  header[16] = 2;
  header[18] = 0x3e;
  header[19] = 0x00;
  header.writeBigUInt64LE(64n, 32);
  header.writeUInt16LE(64, 52);
  header.writeUInt16LE(56, 54);
  header.writeUInt16LE(1, 56);
  return Buffer.concat([header, Buffer.alloc(56), Buffer.from(extra, "utf8")]);
}

function makeRawTarGz(entries: Array<{ name: string; type?: string; data?: Buffer | string }>): Buffer {
  const blocks: Buffer[] = [];
  for (const item of entries) {
    const header = Buffer.alloc(512);
    const data = item.data === undefined ? Buffer.alloc(0) : Buffer.isBuffer(item.data) ? item.data : Buffer.from(item.data, "utf8");
    const type = item.type ?? "0";
    header.write(item.name, 0, Math.min(100, Buffer.byteLength(item.name)), "utf8");
    header.write("0000755\0", 100, 8, "ascii");
    header.write("0000000\0", 108, 8, "ascii");
    header.write("0000000\0", 116, 8, "ascii");
    header.write(`${data.length.toString(8).padStart(11, "0")}\0`, 124, 12, "ascii");
    header.write("00000000000\0", 136, 12, "ascii");
    header.fill(0x20, 148, 156);
    header.write(type, 156, 1, "ascii");
    header.write("ustar\0", 257, 6, "ascii");
    header.write("00", 263, 2, "ascii");
    let sum = 0;
    for (let i = 0; i < 512; i += 1) sum += header[i] as number;
    header.write(`${sum.toString(8).padStart(6, "0")}\0 `, 148, 8, "ascii");
    blocks.push(header);
    if (data.length > 0) {
      const padded = Buffer.alloc(Math.ceil(data.length / 512) * 512);
      data.copy(padded);
      blocks.push(padded);
    }
  }
  blocks.push(Buffer.alloc(1024));
  return gzipSync(Buffer.concat(blocks));
}

function makeTarGz(top: string, files: Record<string, string | Buffer>, executablePaths: ReadonlySet<string> = new Set()): Buffer {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "ardia-cua-tar-"));
  try {
    const base = path.join(dir, top);
    fs.mkdirSync(base, { recursive: true });
    for (const [rel, content] of Object.entries(files)) {
      const target = path.join(base, rel);
      fs.mkdirSync(path.dirname(target), { recursive: true });
      fs.writeFileSync(target, content, { mode: executablePaths.has(rel) ? 0o755 : 0o644 });
    }
    const out = path.join(dir, `${top}.tar.gz`);
    execFileSync("tar", ["-czf", out, "-C", dir, top], { env: { ...process.env, COPYFILE_DISABLE: "1" }, timeout: 30_000 });
    return fs.readFileSync(out);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
}

function infoPlist(bundleId: string, version: string): string {
  return `<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleIdentifier</key>
  <string>${bundleId}</string>
  <key>CFBundleShortVersionString</key>
  <string>${version}</string>
</dict>
</plist>
`;
}

describe("update-cua-driver release discovery", () => {
  test("selects exact X.Y.Z driver releases including upstream prerelease-flagged tags, skipping drafts, suffixed prereleases, and incomplete assets", () => {
    expect(compareSemver("0.74.0", "0.73.1")).toBeGreaterThan(0);
    expect(compareSemver("0.73.1", "0.73.1")).toBe(0);
    expect(compareSemver("0.73.1", "0.74.0")).toBeLessThan(0);

    const a74 = expectedAssetNames("0.74.0");
    const a75 = expectedAssetNames("0.75.0");
    const picked = pickLatestRelease(
      [
        { tag_name: "cua-driver-rs-v0.76.0", draft: true, prerelease: true, assets: [{ name: "a" }] },
        { tag_name: "cua-driver-rs-v0.75.2", prerelease: true },
        { tag_name: "cua-driver-rs-v0.75.1 ", prerelease: true, assets: [{ name: a75.mac }, { name: a75.linux }, { name: a75.skills }] },
        { tag_name: "cua-driver-rs-v0.75.1-rc.1", prerelease: true, assets: [{ name: "a" }] },
        { tag_name: "cua-driver-rs-v0.75.0", prerelease: true, assets: [{ name: a75.mac }, { name: a75.linux }] },
        { tag_name: "cua-driver-rs-v0.74.0", prerelease: true, assets: [{ name: a74.mac }, { name: a74.linux }, { name: a74.skills }] },
        { tag_name: "cua-driver-rs-v0.73.1", prerelease: true, assets: [] },
        { tag_name: "other-pkg-v9.9.9" },
      ],
      "0.73.1",
    );
    expect(picked).toBe("0.74.0");
    expect(pickLatestRelease([{ tag_name: "cua-driver-rs-v0.73.1", prerelease: true, assets: [] }], "0.73.1")).toBeNull();
  });

  test("follows GitHub Link next pagination across pages and refuses non-GitHub pagination hosts", async () => {
    expect(parseNextLink('<https://api.github.com/repos/trycua/cua/releases?per_page=100&page=2>; rel="next", <https://api.github.com/repos/trycua/cua/releases?page=5>; rel="last"')).toBe(
      "https://api.github.com/repos/trycua/cua/releases?per_page=100&page=2",
    );
    const a74 = expectedAssetNames("0.74.0");
    const fakeFetch = (async (input: string | URL | Request) => {
      const url = typeof input === "string" ? input : input instanceof URL ? input.href : input.url;
      if (!url.includes("page=2")) {
        return new Response(JSON.stringify([{ tag_name: "other-pkg-v1.0.0" }]), {
          status: 200,
          headers: { link: '<https://api.github.com/repos/trycua/cua/releases?per_page=100&page=2>; rel="next"' },
        });
      }
      return new Response(
        JSON.stringify([{ tag_name: "cua-driver-rs-v0.74.0", prerelease: true, assets: [{ name: a74.mac }, { name: a74.linux }, { name: a74.skills }] }]),
        { status: 200 },
      );
    }) as typeof fetch;
    const releases = await fetchReleasesPaginated({ fetchImpl: fakeFetch });
    expect(pickLatestRelease(releases, "0.73.1")).toBe("0.74.0");

    const evilNext = (async () =>
      new Response(JSON.stringify([]), {
        status: 200,
        headers: { link: '<https://evil.example/page=2>; rel="next"' },
      })) as unknown as typeof fetch;
    await expect(fetchReleasesPaginated({ fetchImpl: evilNext })).rejects.toThrow("Refused release pagination URL");
  });
});

describe("update-cua-driver archive verification", () => {
  test("verifies macOS archive Info.plist, strict Developer ID requirement, and fails closed on mismatch or codesign failure", () => {
    expect(DEVELOPER_ID_REQUIREMENT).toContain("field.1.2.840.113635.100.6.2.6");
    expect(DEVELOPER_ID_REQUIREMENT).toContain("field.1.2.840.113635.100.6.1.13");
    expect(DEVELOPER_ID_REQUIREMENT).toContain('subject.OU] = "YCK386LBJ7"');

    const validArchive = makeTarGz("cua-driver-rs-0.74.0-darwin-arm64", {
      "CuaDriver.app/Contents/Info.plist": infoPlist("com.trycua.driver", "0.74.0"),
      "CuaDriver.app/Contents/MacOS/cua-driver": "#!/bin/sh\necho cua-driver 0.74.0\n",
    });
    const verified = verifyMacArchive(validArchive, "0.74.0", { runCodesign: false });
    expect(verified.sha256).toBe(sha256Hex(validArchive));
    expect(verified.codesignVerified).toBe(false);

    expect(() => verifyMacArchive(validArchive, "0.74.0", { runCodesign: true, codesignBin: "/usr/bin/false" })).toThrow("codesign verification failed");

    const wrongVersion = makeTarGz("cua-driver-rs-0.74.0-darwin-arm64", {
      "CuaDriver.app/Contents/Info.plist": infoPlist("com.trycua.driver", "0.73.1"),
      "CuaDriver.app/Contents/MacOS/cua-driver": "bin",
    });
    expect(() => verifyMacArchive(wrongVersion, "0.74.0", { runCodesign: false })).toThrow("CFBundleShortVersionString");

    const wrongBundle = makeTarGz("cua-driver-rs-0.74.0-darwin-arm64", {
      "CuaDriver.app/Contents/Info.plist": infoPlist("com.evil.driver", "0.74.0"),
      "CuaDriver.app/Contents/MacOS/cua-driver": "bin",
    });
    expect(() => verifyMacArchive(wrongBundle, "0.74.0", { runCodesign: false })).toThrow("CFBundleIdentifier");
  });

  test("verifies Linux x86_64 ELF binary, helper files, and rejects non-ELF, truncated ELF, non-executable, ./ prefix, non-dir top, and duplicate paths", () => {
    const elfBytes = fakeElfX8664("cua-driver-0.74.0");
    const archive = makeTarGz(
      "cua-driver-rs-0.74.0-linux-x86_64",
      {
        "cua-driver": elfBytes,
        "wayland-helper/install.sh": "#!/bin/sh\necho install\n",
        "wayland-helper/winrects@cua/extension.js": "export default class {}\n",
        "wayland-helper/winrects@cua/metadata.json": JSON.stringify({ uuid: "winrects@cua", version: 14 }),
      },
      new Set(["cua-driver", "wayland-helper/install.sh"]),
    );
    const verified = verifyLinuxArchive(archive, "0.74.0");
    expect(verified.sha256).toBe(sha256Hex(archive));
    expect(verified.binarySha256).toBe(sha256Hex(elfBytes));
    expect(verified.gnomeHelperApiVersion).toBe(14);
    expect(Object.keys(verified.helper).sort()).toEqual([
      "wayland-helper/install.sh",
      "wayland-helper/winrects@cua/extension.js",
      "wayland-helper/winrects@cua/metadata.json",
    ]);

    const nonExec = makeTarGz("cua-driver-rs-0.74.0-linux-x86_64", {
      "cua-driver": elfBytes,
      "wayland-helper/install.sh": "#!/bin/sh\n",
      "wayland-helper/winrects@cua/extension.js": "x",
      "wayland-helper/winrects@cua/metadata.json": "{}",
    });
    expect(() => verifyLinuxArchive(nonExec, "0.74.0")).toThrow("not marked executable");

    const truncatedElf = makeTarGz(
      "cua-driver-rs-0.74.0-linux-x86_64",
      {
        "cua-driver": elfBytes.subarray(0, 20),
        "wayland-helper/install.sh": "#!/bin/sh\n",
        "wayland-helper/winrects@cua/extension.js": "x",
        "wayland-helper/winrects@cua/metadata.json": "{}",
      },
      new Set(["cua-driver"]),
    );
    expect(() => verifyLinuxArchive(truncatedElf, "0.74.0")).toThrow("x86_64 ELF");

    const badPhent = Buffer.from(elfBytes);
    badPhent.writeUInt16LE(64, 54);
    const badPhentArchive = makeTarGz(
      "cua-driver-rs-0.74.0-linux-x86_64",
      {
        "cua-driver": Buffer.concat([badPhent, Buffer.alloc(16)]),
        "wayland-helper/install.sh": "#!/bin/sh\n",
        "wayland-helper/winrects@cua/extension.js": "x",
        "wayland-helper/winrects@cua/metadata.json": "{}",
      },
      new Set(["cua-driver"]),
    );
    expect(() => verifyLinuxArchive(badPhentArchive, "0.74.0")).toThrow("x86_64 ELF");

    const trailingSlashFile = makeRawTarGz([
      { name: "cua-driver-rs-0.74.0-linux-x86_64/", type: "5" },
      { name: "cua-driver-rs-0.74.0-linux-x86_64/cua-driver/", type: "0", data: elfBytes },
    ]);
    expect(() => verifyLinuxArchive(trailingSlashFile, "0.74.0")).toThrow("trailing slash");

    const dotSlashArchive = makeRawTarGz([
      { name: "./cua-driver-rs-0.74.0-linux-x86_64/", type: "5" },
      { name: "./cua-driver-rs-0.74.0-linux-x86_64/cua-driver", type: "0", data: elfBytes },
    ]);
    expect(() => verifyLinuxArchive(dotSlashArchive, "0.74.0")).toThrow("Unexpected archive entry outside");

    const badTop = makeRawTarGz([{ name: "cua-driver-rs-0.74.0-linux-x86_64", type: "2" }]);
    expect(() => verifyLinuxArchive(badTop, "0.74.0")).toThrow("not a directory");

    const dupPaths = makeRawTarGz([
      { name: "cua-driver-rs-0.74.0-linux-x86_64/", type: "5" },
      { name: "cua-driver-rs-0.74.0-linux-x86_64/cua-driver", type: "0", data: elfBytes },
      { name: "cua-driver-rs-0.74.0-linux-x86_64/cua-driver", type: "0", data: elfBytes },
    ]);
    expect(() => verifyLinuxArchive(dupPaths, "0.74.0")).toThrow("Duplicate archive entry path");
  });

  test("verifies skills archive strictly, rejecting missing WINDOWS.md, subdirectories, and extra/missing files", () => {
    const state = readCurrentPinnedState(REPO_ROOT);
    const skillPayload: Record<string, string> = { "WINDOWS.md": "# Windows\n" };
    for (const name of state.expectedCachedSkillFiles) skillPayload[name] = `# ${name} 0.74.0\n`;
    const archive = makeTarGz("cua-driver-rs-v0.74.0-skills", skillPayload);
    const verified = verifySkillsArchive(archive, "0.74.0", state.expectedCachedSkillFiles);
    expect(verified.sha256).toBe(sha256Hex(archive));
    expect(Object.keys(verified.files)).toContain("WINDOWS.md");

    const noWindows = { ...skillPayload };
    delete noWindows["WINDOWS.md"];
    expect(() => verifySkillsArchive(makeTarGz("cua-driver-rs-v0.74.0-skills", noWindows), "0.74.0", state.expectedCachedSkillFiles)).toThrow("Skill file set changed");

    const withSubdir = makeRawTarGz([
      { name: "cua-driver-rs-v0.74.0-skills/", type: "5" },
      { name: "cua-driver-rs-v0.74.0-skills/nested/", type: "5" },
    ]);
    expect(() => verifySkillsArchive(withSubdir, "0.74.0", state.expectedCachedSkillFiles)).toThrow("Unexpected directory");
  });

  test("downloadBounded refuses non-HTTPS URLs and strips auth header on cross-origin redirects", async () => {
    await expect(downloadBounded("http://example.com/file", 1024)).rejects.toThrow("Refused non-HTTPS URL");
    const seenAuth: Array<string | null> = [];
    const fakeFetch = (async (input: string | URL | Request, init?: RequestInit) => {
      const url = typeof input === "string" ? input : input instanceof URL ? input.href : input.url;
      const headers = new Headers(init?.headers);
      seenAuth.push(headers.get("authorization"));
      if (url.startsWith("https://api.github.com/")) {
        return new Response(null, { status: 302, headers: { location: "https://objects.githubusercontent.com/asset" } });
      }
      return new Response("payload", { status: 200 });
    }) as typeof fetch;
    const data = await downloadBounded("https://api.github.com/test", 1024, { fetchImpl: fakeFetch, token: "secret-token" });
    expect(data.toString("utf8")).toBe("payload");
    expect(seenAuth).toEqual(["Bearer secret-token", null]);
  });
});

describe("update-cua-driver applyUpdate round-trip", () => {
  test("refuses to apply without codesign verification and preserves parity formats, float literals, and inline/digest threshold", () => {
    const tempRepo = fs.mkdtempSync(path.join(os.tmpdir(), "ardia-cua-repo-"));
    try {
      const copyFile = (rel: string) => {
        const src = path.join(REPO_ROOT, rel);
        const dst = path.join(tempRepo, rel);
        fs.mkdirSync(path.dirname(dst), { recursive: true });
        fs.copyFileSync(src, dst);
      };
      copyFile("plugins/cli/ts/src/computer/driver.ts");
      copyFile("plugins/cli/ts/src/cua-skill.ts");
      copyFile("plugins/cli/ts/tests/parity/blobs.json");
      copyFile("plugins/cli/ts/tests/parity/expected-blobs.json");
      const casesDir = path.join(REPO_ROOT, "plugins/cli/ts/tests/parity/cases");
      for (const name of fs.readdirSync(casesDir)) {
        if (name.endsWith(".json")) copyFile(`plugins/cli/ts/tests/parity/cases/${name}`);
      }

      const current = readCurrentPinnedState(tempRepo);
      const [maj, min] = current.version.split(".").map(Number) as [number, number, number];
      const nextVersion = `${maj}.${min + 1}.0`;
      const macArchive = makeTarGz(`cua-driver-rs-${nextVersion}-darwin-arm64`, {
        "CuaDriver.app/Contents/Info.plist": infoPlist("com.trycua.driver", nextVersion),
        "CuaDriver.app/Contents/MacOS/cua-driver": `mac-bin-${nextVersion}`,
      });
      const linuxArchive = makeTarGz(
        `cua-driver-rs-${nextVersion}-linux-x86_64`,
        {
          "cua-driver": fakeElfX8664(`linux-bin-${nextVersion}`),
          "wayland-helper/install.sh": `#!/bin/sh\necho ${nextVersion}\n`,
          "wayland-helper/winrects@cua/extension.js": "export default 99;\n",
          "wayland-helper/winrects@cua/metadata.json": JSON.stringify({ uuid: "winrects@cua", version: 14 }),
        },
        new Set(["cua-driver", "wayland-helper/install.sh"]),
      );
      const skillMap: Record<string, string> = { "WINDOWS.md": `# Windows ${nextVersion}\n` };
      for (const name of current.expectedCachedSkillFiles) {
        skillMap[name] = name === "SKILL.md" ? `${"# Big SKILL\n".repeat(1800)}` : `# ${name} ${nextVersion}\n`;
      }
      const skillsArchive = makeTarGz(`cua-driver-rs-v${nextVersion}-skills`, skillMap);

      const mac = verifyMacArchive(macArchive, nextVersion, { runCodesign: false });
      const linux = verifyLinuxArchive(linuxArchive, nextVersion);
      const skills = verifySkillsArchive(skillsArchive, nextVersion, current.expectedCachedSkillFiles);
      const baseVerified: VerifiedRelease = {
        version: nextVersion,
        macSha256: mac.sha256,
        linuxSha256: linux.sha256,
        linuxBinarySha256: linux.binarySha256,
        linuxHelper: linux.helper,
        gnomeHelperApiVersion: linux.gnomeHelperApiVersion,
        skillsSha256: skills.sha256,
        skillsFiles: skills.files,
        codesignVerified: false,
      };

      expect(() => applyUpdate(tempRepo, current.version, current.metadataHash, baseVerified)).toThrow("without Apple Developer ID codesign verification");

      const originalDriver = fs.readFileSync(path.join(tempRepo, "plugins/cli/ts/src/computer/driver.ts"), "utf8");
      const originalSkill = fs.readFileSync(path.join(tempRepo, "plugins/cli/ts/src/cua-skill.ts"), "utf8");
      let writeCount = 0;
      expect(() =>
        applyUpdate(
          tempRepo,
          current.version,
          current.metadataHash,
          { ...baseVerified, codesignVerified: true },
          {
            writeFile: (filePath, content) => {
              writeCount += 1;
              if (writeCount === 2) {
                fs.writeFileSync(filePath, "partial-corrupted-write");
                throw new Error("simulated write failure");
              }
              fs.writeFileSync(filePath, content);
            },
          },
        ),
      ).toThrow("simulated write failure");
      expect(fs.readFileSync(path.join(tempRepo, "plugins/cli/ts/src/computer/driver.ts"), "utf8")).toBe(originalDriver);
      expect(fs.readFileSync(path.join(tempRepo, "plugins/cli/ts/src/cua-skill.ts"), "utf8")).toBe(originalSkill);
      expect(readCurrentPinnedState(tempRepo).version).toBe(current.version);

      const summary = applyUpdate(tempRepo, current.version, current.metadataHash, { ...baseVerified, codesignVerified: true });
      expect(summary.previousVersion).toBe(current.version);
      expect(summary.nextVersion).toBe(nextVersion);
      expect(summary.gnomeHelperApiChanged).toBe(true);
      expect(summary.gnomeHelperApiVersion).toBe(14);

      const updatedState = readCurrentPinnedState(tempRepo);
      expect(updatedState.version).toBe(nextVersion);
      expect(updatedState.metadataHash).toBe(linux.helper["wayland-helper/winrects@cua/metadata.json"] ?? "");

      const computerCases = fs.readFileSync(path.join(tempRepo, "plugins/cli/ts/tests/parity/cases/computer.json"), "utf8");
      expect(computerCases).toContain(`cua-driver ${nextVersion}`);
      expect(computerCases).toContain(`cua-driver is pinned at ${nextVersion}`);
      expect(computerCases).not.toContain(current.version);

      const skillsCasesRaw = fs.readFileSync(path.join(tempRepo, "plugins/cli/ts/tests/parity/cases/skills.json"), "utf8");
      expect(skillsCasesRaw).toContain(`cli-home/cua-driver/${nextVersion}/skills/SKILL.md`);
      expect(skillsCasesRaw).not.toContain(`cli-home/cua-driver/${current.version}/skills/`);
      expect(skillsCasesRaw).toContain(`\\"version\\": \\"${nextVersion}\\"`);
      expect(skillsCasesRaw).toContain('"next_at": 9000000000000.0');
      expect(skillsCasesRaw).not.toContain(`cua-driver-rs-v${current.version}`);

      const parsedSkills = JSON.parse(skillsCasesRaw) as Array<{ id: string; expected?: { files?: Record<string, unknown[]> } }>;
      const generalCase = parsedSkills.find((c) => c.id === "skills--install-general-with-cua");
      const browserPayload = generalCase?.expected?.files?.["home/.agents/skills/cua-driver/BROWSER.md"]?.[3] as Record<string, unknown>;
      const skillPayload = generalCase?.expected?.files?.["home/.agents/skills/cua-driver/SKILL.md"]?.[3] as Record<string, unknown>;
      expect(typeof browserPayload.text).toBe("string");
      expect(browserPayload.sha256).toBeUndefined();
      expect(skillPayload.sha256).toBe(skills.files["SKILL.md"]?.sha256);
      expect(skillPayload.size).toBe(skills.files["SKILL.md"]?.size);
      expect(skillPayload.text).toBeUndefined();

      const expectedBlobs = JSON.parse(fs.readFileSync(path.join(tempRepo, "plugins/cli/ts/tests/parity/expected-blobs.json"), "utf8")) as Record<string, unknown>;
      const skillSha = skills.files["SKILL.md"]?.sha256 ?? "";
      assert.ok(skillSha.length === 64 && skillSha in expectedBlobs);

      const md = formatSummaryMarkdown(summary);
      expect(md).toContain(nextVersion);
      expect(md).toContain("API version: 14");
      expect(md).toContain("YCK386LBJ7");
      expect(md).toContain("not signature-verified");
    } finally {
      fs.rmSync(tempRepo, { recursive: true, force: true });
    }
  });
});
