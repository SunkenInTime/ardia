import { readFileSync, realpathSync } from "node:fs";
import { win32 } from "node:path";
import { isCompiledPath } from "../install.ts";
import { expandUser, WINDOWS } from "../paths.ts";
import { windowsProgram } from "../proc/program.ts";
import { windowsFold } from "../windows.ts";

const LAUNCHER_MARKER = '@set "ARDIA_LAUNCHER=cli/current/bin/ardia.exe"';
const LAUNCHER_POINTER = /^@set \/p ARDIA_VERSION=<"%~dp0([^"%]+)"\r?$/mu;

export type Installed = { self: string | null; onPath: () => string | null };

const RUNNING: Installed = {
  self: isCompiledPath(import.meta.path) ? process.execPath : null,
  onPath: () => windowsProgram("ardia.exe"),
};

export function isBareName(command: string): boolean {
  return !/[\\/:]/u.test(command);
}

function real(path: string): string | null {
  try {
    return windowsFold(realpathSync.native(path));
  } catch {
    return null;
  }
}

function launcherFor(self: string, onPath: string | null): string | null {
  const plugin = win32.resolve(self, "..", "..", "..");
  const pointer = real(win32.join(plugin, "current"));
  if (pointer === null) return null;
  for (const folder of [win32.resolve(plugin, "..", "..", "bin"), ...(onPath === null ? [] : [win32.dirname(onPath)])]) {
    const launcher = windowsProgram("ardia.exe", folder);
    if (launcher === null) continue;
    try {
      const text = readFileSync(win32.join(folder, "ardia.cmd"), "utf8");
      const target = LAUNCHER_POINTER.exec(text)?.[1];
      if (text.includes(LAUNCHER_MARKER) && target !== undefined && real(win32.join(folder, target)) === pointer) return launcher;
    } catch {}
  }
  return null;
}

export function savedCommand(given: string | null, windows: boolean = WINDOWS, installed: Installed = RUNNING): string | null {
  if (!windows) return given;
  if (given !== null && given.trim()) return isBareName(given) ? windowsProgram(given) : win32.resolve(expandUser(given));
  return installed.self === null ? null : launcherFor(installed.self, installed.onPath()) ?? installed.self;
}
