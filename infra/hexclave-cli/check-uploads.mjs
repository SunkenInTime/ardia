import assert from "node:assert/strict";
import { cpSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { createJiti } from "jiti";

const { packageSourceDirectory } = await createJiti(import.meta.url).import("@hexclave/cli/src/lib/source-packaging.ts");
for (const service of ["docs", "dashboard"]) {
  const dir = mkdtempSync(join(tmpdir(), `hexclave-${service}-`));
  try {
    cpSync(fileURLToPath(new URL(`../${service}/`, import.meta.url)), dir, { recursive: true });
    writeFileSync(join(dir, "app.tar"), "");
    assert.deepEqual(packageSourceDirectory(dir).paths, ["Dockerfile", "app.tar"]);
    console.log(`Hexclave uploads the ${service} Dockerfile and its built app.tar`);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}
