import { realpathSync } from "node:fs";
import { dirname } from "node:path";

export function installRoot(): string | null {
  try {
    return dirname(dirname(realpathSync(process.execPath)));
  } catch {
    return null;
  }
}
