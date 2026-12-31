import { randomUUID, createHash } from "node:crypto";
import fs from "node:fs";
import { constants } from "node:os";
import { basename, dirname, join, resolve, toNamespacedPath, win32 } from "node:path";
import { dlopen, ptr, toArrayBuffer, type Pointer } from "bun:ffi";

export const INVALID_HANDLE = 0xffffffffffffffffn;
const { errno } = constants;
const GENERIC_READ = 0x80000000;
const GENERIC_WRITE = 0x40000000;
const SHARE_ALL = 7;
const CREATE_NEW = 1;
const OPEN_EXISTING = 3;
const OPEN_ALWAYS = 4;
const OPEN_REPARSE_POINT = 0x00200000;

function loadKernel() {
  return dlopen("kernel32.dll", {
    CloseHandle: { args: ["u64"], returns: "bool" },
    CreateDirectoryW: { args: ["ptr", "ptr"], returns: "bool" },
    CreateFileW: { args: ["ptr", "u32", "u32", "ptr", "u32", "u32", "u64"], returns: "u64" },
    GetLastError: { args: [], returns: "u32" },
    MoveFileExW: { args: ["ptr", "ptr", "u32"], returns: "bool" },
    LockFileEx: { args: ["u64", "u32", "u32", "u32", "u32", "ptr"], returns: "bool" },
    OpenProcess: { args: ["u32", "bool", "u32"], returns: "u64" },
    CreateMutexW: { args: ["ptr", "bool", "ptr"], returns: "u64" },
    ReleaseMutex: { args: ["u64"], returns: "bool" },
    WaitForSingleObject: { args: ["u64", "u32"], returns: "u32" },
    OpenJobObjectW: { args: ["u32", "bool", "ptr"], returns: "u64" },
    IsProcessInJob: { args: ["u64", "u64", "ptr"], returns: "bool" },
    CreateJobObjectW: { args: ["ptr", "ptr"], returns: "u64" },
    SetInformationJobObject: { args: ["u64", "i32", "ptr", "u32"], returns: "bool" },
    AssignProcessToJobObject: { args: ["u64", "u64"], returns: "bool" },
    QueryInformationJobObject: { args: ["u64", "i32", "ptr", "u32", "ptr"], returns: "bool" },
    TerminateJobObject: { args: ["u64", "u32"], returns: "bool" },
    QueryFullProcessImageNameW: { args: ["u64", "u32", "ptr", "ptr"], returns: "bool" },
    K32GetProcessMemoryInfo: { args: ["u64", "ptr", "u32"], returns: "bool" },
    GetProcessTimes: { args: ["u64", "ptr", "ptr", "ptr", "ptr"], returns: "bool" },
    CreateToolhelp32Snapshot: { args: ["u32", "u32"], returns: "u64" },
    Process32FirstW: { args: ["u64", "ptr"], returns: "bool" },
    Process32NextW: { args: ["u64", "ptr"], returns: "bool" },
    CreateNamedPipeW: { args: ["ptr", "u32", "u32", "u32", "u32", "u32", "u32", "ptr"], returns: "u64" },
    ConnectNamedPipe: { args: ["u64", "ptr"], returns: "bool" },
    GetNamedPipeClientProcessId: { args: ["u64", "ptr"], returns: "bool" },
    GetNamedPipeServerProcessId: { args: ["u64", "ptr"], returns: "bool" },
    ReadFile: { args: ["u64", "ptr", "u32", "ptr", "ptr"], returns: "bool" },
    WriteFile: { args: ["u64", "ptr", "u32", "ptr", "ptr"], returns: "bool" },
    GetOverlappedResult: { args: ["u64", "ptr", "ptr", "bool"], returns: "bool" },
    CancelIoEx: { args: ["u64", "ptr"], returns: "bool" },
    CreateEventW: { args: ["ptr", "bool", "bool", "ptr"], returns: "u64" },
    LocalFree: { args: ["u64"], returns: "u64" },
    FindFirstFileW: { args: ["ptr", "ptr"], returns: "u64" },
    FindClose: { args: ["u64"], returns: "bool" },
    GetSystemDirectoryW: { args: ["ptr", "u32"], returns: "u32" },
    GetModuleHandleW: { args: ["ptr"], returns: "u64" },
    GetProcAddress: { args: ["u64", "ptr"], returns: "u64" },
    CreateTimerQueueTimer: { args: ["ptr", "u64", "u64", "u64", "u32", "u32", "u32"], returns: "bool" },
    DeleteTimerQueueTimer: { args: ["u64", "u64", "u64"], returns: "bool" },
  }).symbols;
}

function loadSecurity() {
  return dlopen("advapi32.dll", {
    ConvertStringSecurityDescriptorToSecurityDescriptorW: { args: ["ptr", "u32", "ptr", "ptr"], returns: "bool" },
    GetSecurityInfo: { args: ["u64", "u32", "u32", "ptr", "ptr", "ptr", "ptr", "ptr"], returns: "u32" },
    GetAce: { args: ["u64", "u32", "ptr"], returns: "bool" },
    OpenProcessToken: { args: ["u64", "u32", "ptr"], returns: "bool" },
    GetTokenInformation: { args: ["u64", "u32", "ptr", "u32", "ptr"], returns: "bool" },
    ConvertSidToStringSidW: { args: ["u64", "ptr"], returns: "bool" },
  }).symbols;
}

let kernel: ReturnType<typeof loadKernel> | undefined;
let security: ReturnType<typeof loadSecurity> | undefined;
export function win32Api() {
  return kernel ??= loadKernel();
}

const JOB_OBJECT_BASIC_ACCOUNTING_INFORMATION = 1;
const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION = 9;
const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE = 0x2000;
const PROCESS_TERMINATE = 0x0001;
const PROCESS_SET_QUOTA = 0x0100;
const EXECUTE_ONLY_ONCE = 8;
const ADMINISTRATORS = "S-1-5-32-544";
const WRITE_ACCESS = 0x500d0156;
const REPARSE_POINT = 0x400;
const APP_ALIAS = 0x8000001b;
const UNIX_EPOCH = 116444736000000000n;

export function canonicalDestination(folder: string, real: (path: string) => string = fs.realpathSync.native): string {
  const full = resolve(folder);
  const rest = [basename(full)];
  for (let at = dirname(full); ; at = dirname(at)) {
    try {
      return join(real(at), ...rest);
    } catch {
      if (dirname(at) === at) return full;
      rest.unshift(basename(at));
    }
  }
}

export function withWindowsMutex(folder: string, write: () => void): void {
  const api = win32Api();
  const key = createHash("sha256").update(windowsFold(canonicalDestination(folder))).digest("hex");
  const mutex = api.CreateMutexW(null, false, ptr(wide("ArdiaSkill-" + key)));
  if (!mutex) throw winError("EACCES", errno.EACCES, folder);
  try {
    const status = api.WaitForSingleObject(mutex, 10000);
    if (status !== 0 && status !== 0x80) throw winError("EBUSY", errno.EBUSY, folder);
    try {
      write();
    } finally {
      api.ReleaseMutex(mutex);
    }
  } finally {
    api.CloseHandle(mutex);
  }
}

export class WindowsJob {
  private constructor(private readonly handle: bigint, readonly name: string) {}

  static create(): WindowsJob | undefined {
    const api = win32Api();
    const name = "ArdiaJob-" + randomUUID();
    const handle = api.CreateJobObjectW(null, ptr(wide(name)));
    if (handle === 0n) return undefined;
    const job = new WindowsJob(handle, name);
    if (job.limit(JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE)) return job;
    job.close();
    return undefined;
  }

  static waitForMembership(name: string): boolean {
    const api = win32Api();
    const job = api.OpenJobObjectW(4, false, ptr(wide(name)));
    if (!job) return false;
    try {
      const member = Buffer.alloc(4);
      const deadline = performance.now() + 5000;
      do {
        if (!api.IsProcessInJob(INVALID_HANDLE, job, ptr(member))) return false;
        if (member.readInt32LE() !== 0) return true;
        Bun.sleepSync(5);
      } while (performance.now() < deadline);
      return false;
    } finally {
      api.CloseHandle(job);
    }
  }

  private limit(flags: number): boolean {
    const limits = Buffer.alloc(144);
    limits.writeUInt32LE(flags, 16);
    return win32Api().SetInformationJobObject(this.handle, JOB_OBJECT_EXTENDED_LIMIT_INFORMATION, ptr(limits), limits.length);
  }

  outlive(): boolean {
    return this.limit(0);
  }

  assign(pid: number): boolean {
    const api = win32Api();
    const child = api.OpenProcess(PROCESS_TERMINATE | PROCESS_SET_QUOTA, false, pid);
    if (child === 0n) return false;
    try {
      return api.AssignProcessToJobObject(this.handle, child);
    } finally {
      api.CloseHandle(child);
    }
  }

  alive(): boolean {
    const counts = Buffer.alloc(48);
    return !win32Api().QueryInformationJobObject(this.handle, JOB_OBJECT_BASIC_ACCOUNTING_INFORMATION, ptr(counts), counts.length, null)
      || counts.readUInt32LE(40) > 0;
  }

  terminate(): boolean {
    return win32Api().TerminateJobObject(this.handle, 1);
  }

  close(): void {
    win32Api().CloseHandle(this.handle);
  }
}

export function wide(value: string): Buffer {
  return Buffer.from(value + "\0", "utf16le");
}

function winError(code: string, number: number, path: string): NodeJS.ErrnoException {
  return Object.assign(new Error(code + ": " + path), { code, errno: -number, path });
}

type Opened = { path: string; lock?: bigint; dev: bigint; ino: bigint };
const descriptors = new Map<number, Opened>();
export const directoryFlag = fs.constants.O_DIRECTORY ?? 0x40000000;

export function openWindows(path: string, flags: number, mode = 0o600): number {
  const folder = (flags & directoryFlag) !== 0;
  const filename = resolve(path);
  const before = fs.lstatSync(filename, { bigint: true, throwIfNoEntry: false });
  if (before?.isSymbolicLink()) throw winError("ELOOP", errno.ELOOP, path);
  if (folder && !before?.isDirectory()) throw before ? winError("ENOTDIR", errno.ENOTDIR, path) : winError("ENOENT", errno.ENOENT, path);
  if (!folder && before && !before.isFile() && !before.isDirectory()) throw winError("EINVAL", errno.EINVAL, path);
  if (before?.isDirectory() && flags & (fs.constants.O_WRONLY | fs.constants.O_RDWR)) throw winError("EISDIR", errno.EISDIR, path);
  const fd = fs.openSync(filename, flags & ~(directoryFlag | fs.constants.O_TRUNC), mode);
  try {
    const held = fs.fstatSync(fd, { bigint: true });
    const current = fs.lstatSync(filename, { bigint: true });
    if (current.isSymbolicLink() || current.dev !== held.dev || current.ino !== held.ino) throw winError("ELOOP", errno.ELOOP, path);
    if (flags & fs.constants.O_TRUNC) fs.ftruncateSync(fd, 0);
    descriptors.set(fd, { path: filename, dev: held.dev, ino: held.ino });
    return fd;
  } catch (error) {
    fs.closeSync(fd);
    throw error;
  }
}

export function windowsPathAt(fd: number, name?: string | Buffer): string {
  const entry = descriptors.get(fd);
  if (!entry) throw winError("EBADF", errno.EBADF, "directory descriptor");
  const current = fs.lstatSync(entry.path, { bigint: true });
  if (current.isSymbolicLink() || current.dev !== entry.dev || current.ino !== entry.ino) throw winError("ELOOP", errno.ELOOP, entry.path);
  if (name === undefined) return entry.path;
  const child = name.toString();
  if (child === ".") return entry.path;
  if (!child || child === ".." || /[\\/:\0]/u.test(child) || /[. ]$/u.test(child) || /^(?:CON|PRN|AUX|NUL|COM[1-9¹²³]|LPT[1-9¹²³])(?:\.|$)/iu.test(child)) {
    throw winError("EINVAL", errno.EINVAL, child);
  }
  return join(entry.path, child);
}

export function closeWindows(fd: number): void {
  const entry = descriptors.get(fd);
  descriptors.delete(fd);
  if (entry?.lock !== undefined) win32Api().CloseHandle(entry.lock);
  fs.closeSync(fd);
}

export function renameWindows(from: string, to: string): number {
  const api = win32Api();
  if (api.MoveFileExW(ptr(wide(toNamespacedPath(resolve(from)))), ptr(wide(toNamespacedPath(resolve(to)))), 0)) return 0;
  switch (api.GetLastError()) {
    case 2:
    case 3: return errno.ENOENT;
    case 5: return errno.EACCES;
    case 17: return errno.EXDEV;
    case 80:
    case 183: return errno.EEXIST;
    default: return errno.EIO;
  }
}

export function lockWindows(fd: number, exclusive: boolean, wait: boolean): boolean {
  const entry = descriptors.get(fd);
  if (entry?.lock !== undefined) return true;
  const file = windowsPathAt(fd);
  const directory = fs.fstatSync(fd).isDirectory();
  const target = directory ? join(file, ".ardia-directory.lock") : file;
  const api = win32Api();
  const handle = api.CreateFileW(ptr(wide(toNamespacedPath(target))), (GENERIC_READ | (exclusive || directory ? GENERIC_WRITE : 0)) >>> 0, SHARE_ALL, null, directory ? OPEN_ALWAYS : OPEN_EXISTING, OPEN_REPARSE_POINT, 0n);
  if (handle === INVALID_HANDLE) throw winError("EACCES", errno.EACCES, target);
  const position = Buffer.alloc(32);
  if (api.LockFileEx(handle, (exclusive ? 2 : 0) | (wait ? 0 : 1), 0, 0xffffffff, 0xffffffff, ptr(position))) {
    if (entry) entry.lock = handle;
    return true;
  }
  const problem = api.GetLastError();
  api.CloseHandle(handle);
  if (problem === 33 && !wait) return false;
  throw winError("EIO", errno.EIO, target);
}

export function isAppAlias(path: string): boolean {
  if (process.platform !== "win32") return false;
  const api = win32Api();
  const entry = Buffer.alloc(592);
  const search = api.FindFirstFileW(ptr(wide(toNamespacedPath(resolve(path)))), ptr(entry));
  if (search === INVALID_HANDLE) return false;
  api.FindClose(search);
  return (entry.readUInt32LE(0) & REPARSE_POINT) !== 0 && entry.readUInt32LE(36) === APP_ALIAS;
}

export function systemProgram(...parts: string[]): string {
  if (process.platform !== "win32") return win32.join("C:\\Windows\\System32", ...parts);
  const folder = Buffer.alloc(65536);
  const length = win32Api().GetSystemDirectoryW(ptr(folder), folder.length / 2);
  if (length === 0 || length >= folder.length / 2) throw winError("ENOENT", errno.ENOENT, "the Windows system folder");
  return win32.join(folder.toString("utf16le", 0, length * 2), ...parts);
}

let upcase: ((unit: number) => number) | undefined;

export function windowsFold(path: string): string {
  if (process.platform !== "win32") return path.toLowerCase();
  let folded = "";
  for (let at = 0; at < path.length; at += 1) {
    const unit = path.charCodeAt(at);
    if (unit < 0x80) folded += path.charAt(at).toUpperCase();
    else {
      upcase ??= dlopen("ntdll.dll", { RtlUpcaseUnicodeChar: { args: ["u16"], returns: "u16" } }).symbols.RtlUpcaseUnicodeChar;
      folded += String.fromCharCode(upcase(unit));
    }
  }
  return folded;
}

let selfSid: string | undefined;

export function processSid(pid: number): string | undefined {
  const api = win32Api();
  const advapi = security ??= loadSecurity();
  const processHandle = api.OpenProcess(0x1000, false, pid);
  if (processHandle === 0n) return undefined;
  const token = Buffer.alloc(8);
  try {
    if (!advapi.OpenProcessToken(processHandle, 8, ptr(token))) return undefined;
    const handle = token.readBigUInt64LE();
    try {
      const size = Buffer.alloc(4);
      const user = Buffer.alloc(128);
      if (!advapi.GetTokenInformation(handle, 1, ptr(user), user.length, ptr(size))) return undefined;
      return sidString(user.readBigUInt64LE());
    } finally {
      api.CloseHandle(handle);
    }
  } finally {
    api.CloseHandle(processHandle);
  }
}

function sidString(value: bigint): string | undefined {
  const api = win32Api();
  const advapi = security ??= loadSecurity();
  const sid = Buffer.alloc(8);
  if (!advapi.ConvertSidToStringSidW(value, ptr(sid))) return undefined;
  const address = sid.readBigUInt64LE();
  try {
    let text = "";
    for (let i = 0; i < 184; i += 1) {
      const ch = new DataView(toArrayBuffer(Number(address) as Pointer, i * 2, 2)).getUint16(0, true);
      if (!ch) return text;
      text += String.fromCharCode(ch);
    }
    return undefined;
  } finally {
    api.LocalFree(address);
  }
}

function ownerOnly<T>(inherit: boolean, create: (attributes: Pointer) => T): T {
  const api = win32Api();
  const advapi = security ??= loadSecurity();
  const user = windowsSid();
  const sddl = wide(`O:${user}D:P(A;${inherit ? "OICI" : ""};FA;;;${user})`);
  const descriptor = Buffer.alloc(8);
  if (!advapi.ConvertStringSecurityDescriptorToSecurityDescriptorW(ptr(sddl), 1, ptr(descriptor), null)) throw new Error("Cannot create private Windows permissions");
  const address = descriptor.readBigUInt64LE();
  const attributes = Buffer.alloc(24);
  attributes.writeUInt32LE(attributes.length);
  attributes.writeBigUInt64LE(address, 8);
  try {
    return create(ptr(attributes));
  } finally {
    api.LocalFree(address);
  }
}

export function ownerOnlyPipe(file: string, first: boolean): bigint {
  return ownerOnly(false, (attributes) => win32Api().CreateNamedPipeW(ptr(wide(file)), 0x40000003 | (first ? 0x80000 : 0), 8, 255, 65536, 65536, 0, attributes));
}

export function mkdirPrivateWindows(path: string): void {
  ownerOnly(true, (attributes) => {
    const api = win32Api();
    if (api.CreateDirectoryW(ptr(wide(toNamespacedPath(path))), attributes)) return;
    if (api.GetLastError() === 183) throw winError("EEXIST", errno.EEXIST, path);
    throw winError("EACCES", errno.EACCES, path);
  });
}

export function privateWindows(fd: number, administratorsMayOwn = false): boolean {
  return guardedWindows(fd, administratorsMayOwn, false);
}

export function writableOnlyByUserWindows(path: string, folder: boolean): boolean {
  const fd = openWindows(path, fs.constants.O_RDONLY | (folder ? directoryFlag : 0));
  try {
    return guardedWindows(fd, true, true);
  } finally {
    closeWindows(fd);
  }
}

function guardedWindows(fd: number, administratorsMayOwn: boolean, othersMayRead: boolean): boolean {
  const file = windowsPathAt(fd);
  const api = win32Api();
  const advapi = security ??= loadSecurity();
  const READ_CONTROL = 0x20000;
  const BACKUP_SEMANTICS = 0x02000000;
  const handle = api.CreateFileW(ptr(wide(toNamespacedPath(file))), READ_CONTROL, 3, null, OPEN_EXISTING, OPEN_REPARSE_POINT | BACKUP_SEMANTICS, 0n);
  if (handle === INVALID_HANDLE) return false;
  const owner = Buffer.alloc(8);
  const acl = Buffer.alloc(8);
  const descriptor = Buffer.alloc(8);
  try {
    windowsPathAt(fd);
    if (advapi.GetSecurityInfo(handle, 1, 5, ptr(owner), null, ptr(acl), null, ptr(descriptor)) !== 0) return false;
    const user = windowsSid();
    const dacl = acl.readBigUInt64LE();
    if (!dacl || !owner.readBigUInt64LE()) return false;
    const holder = sidString(owner.readBigUInt64LE());
    if (holder !== user && !(administratorsMayOwn && holder === ADMINISTRATORS)) return false;
    const count = new DataView(toArrayBuffer(Number(dacl) as Pointer, 0, 8)).getUint16(4, true);
    const ace = Buffer.alloc(8);
    for (let i = 0; i < count; i++) {
      if (!advapi.GetAce(dacl, i, ptr(ace))) return false;
      const address = ace.readBigUInt64LE();
      const header = new DataView(toArrayBuffer(Number(address) as Pointer, 0, 8));
      const type = header.getUint8(0);
      const inheritOnly = (header.getUint8(1) & 8) !== 0;
      if (type === 1 || inheritOnly) continue;
      if (type !== 0) return false;
      if (othersMayRead && (header.getUint32(4, true) & WRITE_ACCESS) === 0) continue;
      const trustee = sidString(address + 8n);
      if (trustee !== user && trustee !== "S-1-5-18" && trustee !== ADMINISTRATORS) return false;
    }
    return true;
  } finally {
    if (descriptor.readBigUInt64LE()) api.LocalFree(descriptor.readBigUInt64LE());
    api.CloseHandle(handle);
  }
}

function createPrivateFile(path: string): boolean {
  return ownerOnly(false, (attributes) => {
    const api = win32Api();
    const handle = api.CreateFileW(ptr(wide(toNamespacedPath(resolve(path)))), (GENERIC_READ | GENERIC_WRITE) >>> 0, SHARE_ALL, attributes, CREATE_NEW, OPEN_REPARSE_POINT, 0n);
    if (handle !== INVALID_HANDLE) {
      api.CloseHandle(handle);
      return true;
    }
    switch (api.GetLastError()) {
      case 80:
      case 183: return false;
      case 2:
      case 3: throw winError("ENOENT", errno.ENOENT, path);
      case 32: throw winError("EBUSY", errno.EBUSY, path);
      default: throw winError("EACCES", errno.EACCES, path);
    }
  });
}

export function openPrivateWindows(path: string, flags: number, mode: number): number {
  const { O_CREAT, O_EXCL, O_TRUNC } = fs.constants;
  const created = (flags & O_CREAT) !== 0 && createPrivateFile(path);
  if (!created && (flags & O_CREAT) !== 0 && (flags & O_EXCL) !== 0) throw winError("EEXIST", errno.EEXIST, path);
  let fd: number | undefined;
  try {
    fd = openWindows(path, flags & ~(O_CREAT | O_EXCL | O_TRUNC), mode);
    if (!privateWindows(fd)) throw winError("EACCES", errno.EACCES, path);
    if (flags & O_TRUNC) fs.ftruncateSync(fd, 0);
    return fd;
  } catch (error) {
    if (fd !== undefined) closeWindows(fd);
    if (created) fs.rmSync(path, { force: true });
    throw error;
  }
}

let watchdog: bigint | undefined;

export function armWindowsWatchdog(ms: number, code: number): number {
  if (watchdog !== undefined) return -errno.EBUSY;
  const api = win32Api();
  const exit = api.GetProcAddress(api.GetModuleHandleW(ptr(wide("kernel32.dll"))), ptr(Buffer.from("ExitProcess\0", "latin1")));
  const timer = Buffer.alloc(8);
  if (exit === 0n || !api.CreateTimerQueueTimer(ptr(timer), 0n, exit, BigInt(code), ms, 0, EXECUTE_ONLY_ONCE)) return -errno.EIO;
  watchdog = timer.readBigUInt64LE();
  return 0;
}

export function disarmWindowsWatchdog(): number {
  if (watchdog === undefined) return 0;
  if (!win32Api().DeleteTimerQueueTimer(0n, watchdog, INVALID_HANDLE)) return -errno.EIO;
  watchdog = undefined;
  return 0;
}

export function windowsSid(): string {
  const sid = selfSid ??= processSid(process.pid);
  if (!sid) throw new Error("couldn't determine the current Windows user SID");
  return sid;
}

export function windowsFootprint(pid: number): number | null {
  const api = win32Api();
  const handle = api.OpenProcess(0x1000, false, pid);
  if (handle === 0n) return null;
  const memory = Buffer.alloc(72);
  memory.writeUInt32LE(memory.length);
  try {
    return api.K32GetProcessMemoryInfo(handle, ptr(memory), memory.length) ? Number(memory.readBigUInt64LE(16)) : null;
  } finally {
    api.CloseHandle(handle);
  }
}

type ProcessRow = { pid: number; ppid: number; name: string };

function processTable(wanted: (row: ProcessRow) => boolean, limit = Number.POSITIVE_INFINITY): ProcessRow[] | undefined {
  const api = win32Api();
  const snapshot = api.CreateToolhelp32Snapshot(2, 0);
  if (snapshot === INVALID_HANDLE) return undefined;
  const entry = Buffer.alloc(568);
  entry.writeUInt32LE(entry.length);
  const found: ProcessRow[] = [];
  try {
    for (let ok = api.Process32FirstW(snapshot, ptr(entry)); ok && found.length < limit; ok = api.Process32NextW(snapshot, ptr(entry))) {
      const row = { pid: entry.readUInt32LE(8), ppid: entry.readUInt32LE(32), name: entry.toString("utf16le", 44).split("\0")[0] ?? "" };
      if (wanted(row)) found.push(row);
    }
    return found;
  } finally {
    api.CloseHandle(snapshot);
  }
}

export type NamedProcess = { pid: number; path: string; uptime: number | null };

export function windowsProcessesNamed(name: string): NamedProcess[] | undefined {
  return processTable((row) => row.name.toLowerCase() === name.toLowerCase())?.map(({ pid }) => {
    const known = windowsProcess(pid);
    if (known === null) return { pid, path: "", uptime: null };
    return { pid, path: known.path, uptime: Math.max(0, Math.floor(Date.now() / 1000 - Number((BigInt(known.started) - UNIX_EPOCH) / 10_000_000n))) };
  });
}

export function windowsProcess(pid: number): { ppid: number; started: string; name: string; path: string } | null {
  const api = win32Api();
  const handle = api.OpenProcess(0x1000, false, pid);
  if (handle === 0n) return null;
  try {
    const row = processTable((entry) => entry.pid === pid, 1)?.[0];
    if (!row) return null;
    const times = Buffer.alloc(32);
    const file = Buffer.alloc(65536);
    const length = Buffer.alloc(4);
    length.writeUInt32LE(file.length / 2);
    if (!api.GetProcessTimes(handle, ptr(times), ptr(times, 8), ptr(times, 16), ptr(times, 24))) return null;
    const path = api.QueryFullProcessImageNameW(handle, 0, ptr(file), ptr(length)) ? file.toString("utf16le", 0, length.readUInt32LE() * 2) : "";
    return { ppid: row.ppid, started: times.readBigUInt64LE().toString(), name: row.name || basename(path), path };
  } finally {
    api.CloseHandle(handle);
  }
}
