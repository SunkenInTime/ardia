import { randomBytes } from "node:crypto";
import fs from "node:fs";
import { closePath, O_DIRECTORY, type EntryInfo, flock, listAt, mkdirAt, openAt, openFileAt, removeDirAt, renameAt, statAt, statBytesAt, swapAt, unlinkAt } from "../libc.ts";
import { codeOf, errnoOf, strerror, uid, WINDOWS } from "../paths.ts";
import { privateWindows } from "../windows.ts";
import { reprText } from "../util/repr.ts";

export const MAX_FILE = 64 * 1024 * 1024;
const CHUNK = 1024 * 1024;
const { O_RDONLY, O_WRONLY, O_CREAT, O_EXCL, O_NOFOLLOW, O_NONBLOCK, O_RDWR } = fs.constants;
const S_IFMT = 0o170000;
const S_IFDIR = 0o040000;
const S_IFLNK = 0o120000;
const S_IFREG = 0o100000;

export class StoreError extends Error {
  override readonly name = "StoreError";
}

export class OsError extends Error {
  override readonly name = "OSError";
  constructor(
    readonly errno: number,
    readonly filename?: string,
    readonly filename2?: string,
  ) {
    super(`[Errno ${errno}] ${strerror(errno)}${filename === undefined ? "" : `: ${reprText(filename)}`}${filename2 === undefined ? "" : ` -> ${reprText(filename2)}`}`);
  }

  get strerror(): string {
    return strerror(this.errno);
  }
}

export function os<T>(run: () => T, filename?: string, filename2?: string): T {
  try {
    return run();
  } catch (error) {
    if (error instanceof OsError || error instanceof StoreError) throw error;
    const errno = errnoOf(error);
    if (errno === 0) throw error;
    throw new OsError(errno, filename, filename2);
  }
}

export function isDir(mode: number): boolean {
  return (mode & S_IFMT) === S_IFDIR;
}

export function isLink(mode: number): boolean {
  return (mode & S_IFMT) === S_IFLNK;
}

export function tokenHex(): string {
  return randomBytes(6).toString("hex");
}

export function closeFd(fd: number | null | undefined): void {
  if (fd === null || fd === undefined) return;
  try {
    closePath(fd);
  } catch {}
}

export function lstatAt(dir: number, name: string): EntryInfo {
  return os(() => statAt(dir, name), name);
}

export function openDir(parent: number, name: string, create: boolean): number {
  if (create) {
    try {
      mkdirAt(parent, name, 0o700);
    } catch (error) {
      if (codeOf(error) !== "EEXIST") throw new OsError(errnoOf(error), name);
    }
  }
  let fd: number;
  try {
    fd = openAt(parent, name, O_RDONLY | O_DIRECTORY | O_NOFOLLOW);
  } catch (error) {
    const code = codeOf(error);
    if (code === "ELOOP" || code === "ENOTDIR") throw new StoreError(`${name} is a symbolic link or not a folder; the ardia command only uses real folders`);
    throw new OsError(errnoOf(error), name);
  }
  try {
    if (process.platform === "win32") {
      if (!privateWindows(fd)) throw new StoreError(`${name} must be a private folder of yours`);
    } else if (os(() => fs.fstatSync(fd)).uid !== uid()) {
      throw new StoreError(`${name} belongs to another user`);
    }
    return fd;
  } catch (error) {
    closeFd(fd);
    throw error;
  }
}

export function readFile(dir: number, name: string): Buffer | null {
  let fd: number;
  try {
    fd = openAt(dir, name, O_RDONLY | O_NOFOLLOW | O_NONBLOCK);
  } catch (error) {
    const code = codeOf(error);
    if (code === "ENOENT") return null;
    if (code === "ELOOP") throw new StoreError(`${name} is a symbolic link`);
    throw new OsError(errnoOf(error), name);
  }
  try {
    if ((os(() => fs.fstatSync(fd)).mode & S_IFMT) !== S_IFREG) throw new StoreError(`${name} isn't a regular file`);
    if (process.platform === "win32" && !privateWindows(fd)) throw new StoreError(`${name} must be a private file of yours`);
    const chunks: Buffer[] = [];
    let size = 0;
    for (;;) {
      const chunk = Buffer.alloc(CHUNK);
      const count = os(() => fs.readSync(fd, chunk, 0, CHUNK, null));
      if (count === 0) break;
      size += count;
      if (size > MAX_FILE) throw new StoreError(`${name} is too big`);
      chunks.push(chunk.subarray(0, count));
    }
    return Buffer.concat(chunks);
  } finally {
    closeFd(fd);
  }
}

export function writeFile(dir: number, name: string, data: Uint8Array, mode = 0o644): void {
  const flags = O_WRONLY | O_CREAT | O_EXCL | O_NOFOLLOW;
  const fd = os(() => (WINDOWS ? openFileAt(dir, name, flags, mode) as number : openAt(dir, name, flags, mode)), name);
  try {
    if (process.platform === "win32" && !privateWindows(fd)) throw new StoreError(`${name} must be a private file of yours`);
    let offset = 0;
    while (offset < data.byteLength) offset += os(() => fs.writeSync(fd, data, offset, data.byteLength - offset));
    os(() => fs.fsyncSync(fd));
  } finally {
    closeFd(fd);
  }
}

export function renameIn(dir: number, from: string, to: string): void {
  os(() => renameAt(dir, from, to), from, to);
}

export function writeAtomic(dir: number, name: string, data: Uint8Array): void {
  const temp = `.${name}-${tokenHex()}`;
  try {
    writeFile(dir, temp, data);
    renameIn(dir, temp, name);
  } catch (error) {
    try {
      unlinkAt(dir, temp);
    } catch {}
    throw error;
  }
}

export function exists(dir: number, name: string): boolean {
  try {
    statAt(dir, name);
    return true;
  } catch (error) {
    if (codeOf(error) === "ENOENT") return false;
    throw new OsError(errnoOf(error), name);
  }
}

function clearTree(parent: number, name: string): void {
  let fd: number;
  try {
    fd = openAt(parent, name, O_RDONLY | O_DIRECTORY | O_NOFOLLOW);
  } catch {
    return;
  }
  try {
    let names: Buffer[] = [];
    try {
      names = listAt(fd);
    } catch {}
    for (const child of names) {
      let info: EntryInfo | undefined;
      try {
        info = statBytesAt(fd, child);
      } catch {}
      if (info !== undefined && isDir(info.mode)) {
        clearTree(fd, child.toString("utf8"));
        try {
          removeDirAt(fd, child);
        } catch {}
      } else {
        try {
          unlinkAt(fd, child);
        } catch {}
      }
    }
  } finally {
    closeFd(fd);
  }
}

export function removeTree(dir: number, name: string): void {
  let info: EntryInfo;
  try {
    info = statAt(dir, name);
  } catch (error) {
    if (codeOf(error) === "ENOENT") return;
    throw new OsError(errnoOf(error), name);
  }
  if (isDir(info.mode)) {
    clearTree(dir, name);
    try {
      removeDirAt(dir, name);
    } catch {}
    return;
  }
  try {
    unlinkAt(dir, name);
  } catch {}
}

export function swap(dir: number, first: string, second: string): void {
  try {
    swapAt(dir, first, second);
  } catch (error) {
    throw new OsError(errnoOf(error), second);
  }
}

const REPLACED = /^\.replaced\.([^./\\][^/\\]*)\.[0-9a-f]{12}$/u;

export function asides(dir: number): [string, string][] {
  return listNames(dir).sort().flatMap((entry): [string, string][] => {
    const target = REPLACED.exec(entry)?.[1];
    if (target === undefined || !isDir(lstatAt(dir, entry).mode)) return [];
    return [[entry, target]];
  });
}

export function recoverAsides(dir: number): void {
  for (const [entry, target] of asides(dir)) {
    if (!exists(dir, target)) renameIn(dir, entry, target);
    else removeTree(dir, retire(dir, entry, target));
  }
}

function retire(dir: number, aside: string, current: string): string {
  const retired = `.old-${current}-${tokenHex()}`;
  renameIn(dir, aside, retired);
  return retired;
}

export function replaceDir(dir: number, staged: string, current: string): string {
  if (process.platform !== "win32") {
    swap(dir, staged, current);
    return staged;
  }
  const aside = `.replaced.${current}.${tokenHex()}`;
  renameIn(dir, current, aside);
  try {
    renameIn(dir, staged, current);
  } catch (error) {
    try {
      renameIn(dir, aside, current);
    } catch (rollback) {
      throw new AggregateError([error, rollback], "couldn't restore " + current + " from " + aside);
    }
    throw error;
  }
  try {
    return retire(dir, aside, current);
  } catch {
    return aside;
  }
}

export function stagingDir(parent: number, prefix: string): [string, number] {
  const name = `.${prefix}-${tokenHex()}`;
  os(() => mkdirAt(parent, name, 0o755), name);
  return [name, openDir(parent, name, false)];
}

export function makeDir(parent: number, name: string, mode: number): void {
  os(() => mkdirAt(parent, name, mode), name);
}

export function listNames(dir: number): string[] {
  return os(() => listAt(dir)).map((name) => name.toString("utf8"));
}

export function openLock(dir: number): number {
  return os(() => openAt(dir, ".lock", O_RDWR | O_CREAT | O_NOFOLLOW, 0o600), ".lock");
}

export function tryLock(fd: number): boolean {
  return os(() => flock(fd, true, false));
}
