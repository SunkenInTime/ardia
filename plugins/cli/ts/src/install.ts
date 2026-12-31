import { realpathSync } from "node:fs";
import { dirname } from "node:path";

export function isCompiledPath(path: string): boolean {
  return path.startsWith("/$bunfs/") || /^\/?B:[\\/]~BUN[\\/]root[\\/]/iu.test(path);
}

export function installRoot(): string | null {
  try {
    return dirname(dirname(realpathSync(process.execPath)));
  } catch {
    return null;
  }
}
