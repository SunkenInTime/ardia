import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const made = [];

export function testFolder(prefix, parent = tmpdir()) {
  if (made.length === 0) process.once("exit", removeTestFolders);
  const folder = mkdtempSync(join(parent, prefix));
  made.push(folder);
  return folder;
}

function removeTestFolders() {
  if (process.env.ARDIA_KEEP_TEST_FOLDERS) {
    console.error(`kept for debugging:\n${made.join("\n")}`);
    return;
  }
  for (const folder of made) {
    try {
      rmSync(folder, { recursive: true, force: true });
    } catch (problem) {
      console.error(`couldn't delete the test folder ${folder}: ${problem.message}`);
    }
  }
}
