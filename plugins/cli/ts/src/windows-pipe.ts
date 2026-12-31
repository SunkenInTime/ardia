import { createHash } from "node:crypto";
import { lstatSync, realpathSync } from "node:fs";
import net, { type Socket } from "node:net";
import { win32 } from "node:path";
import { Duplex } from "node:stream";
import { ptr } from "bun:ffi";
import { closeFd, readFdUpTo } from "./browse/paths.ts";
import { INVALID_HANDLE, openWindows, ownerOnlyPipe, processSid, wide, win32Api, windowsFold, windowsSid } from "./windows.ts";

const PIPE_PREFIX = "\\\\.\\pipe\\";
const SLOT_LIMIT = 8;
const SLOT_BYTES = SLOT_LIMIT * 33;
const SLOT_ID = /^[0-9a-f]{32}$/iu;
const IO_PENDING = 997;
const IO_INCOMPLETE = 996;
const PIPE_CLOSED = new Set([109, 232, 233]);
const IO_SLICE = 64 * 1024;

export function controlPipeName(canonicalRoot: string, sid: string): string {
  const key = createHash("sha256").update(encodedWindowsPath(canonicalRoot)).digest("hex").slice(0, 16);
  return PIPE_PREFIX + "ardia-control-" + sid + "-" + key;
}

function encodedWindowsPath(path: string): Buffer {
  const bytes: number[] = [];
  for (const point of path) {
    const unit = point.charCodeAt(0);
    if (point.length === 1 && unit >= 0xd800 && unit <= 0xdfff) {
      bytes.push(0xe0 | (unit >> 12), 0x80 | ((unit >> 6) & 63), 0x80 | (unit & 63));
    } else bytes.push(...Buffer.from(point, "utf8"));
  }
  return Buffer.from(bytes);
}

export function canonicalWindowsRoot(root: string): string {
  try {
    const real = realpathSync.native(root);
    return win32.toNamespacedPath(real);
  } catch {
    return root;
  }
}

export function controlPipePaths(root: string, sid = windowsSid()): [string, ...string[]] {
  const primary = controlPipeName(canonicalWindowsRoot(root), sid);
  const file = win32.join(root, "ardia.pipes");
  try {
    if (!lstatSync(file).isFile()) return [primary];
    const fd = openWindows(file, 0);
    try {
      const bytes = readFdUpTo(fd, SLOT_BYTES);
      if (bytes.length > SLOT_BYTES) return [primary];
      const slots = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(bytes).split(/\r?\n/u).slice(0, SLOT_LIMIT);
      return [primary, ...slots.filter((slot) => SLOT_ID.test(slot)).map((slot) => primary + "-" + slot.toLowerCase())];
    } finally {
      closeFd(fd);
    }
  } catch {
    return [primary];
  }
}

export function isWindowsPipe(path: string): boolean {
  return process.platform === "win32" && path.startsWith(PIPE_PREFIX) && !/[\\/\0]/u.test(path.slice(PIPE_PREFIX.length));
}

export function browsePipeName(root: string, name: string): string {
  const key = createHash("sha256").update(windowsFold(canonicalWindowsRoot(root))).digest("hex").slice(0, 16);
  return PIPE_PREFIX + "ardia-browse-" + windowsSid() + "-" + key + "-" + name;
}

function pipeError(code: string, detail: string): NodeJS.ErrnoException {
  return Object.assign(new Error(detail), { code });
}

type Io = { event: bigint; state: Buffer; count: Buffer };

function pendingIo(): Io {
  const api = win32Api();
  const event = api.CreateEventW(null, true, false, null);
  if (event === 0n) throw pipeError("EIO", "couldn't allocate a named-pipe event");
  const state = Buffer.alloc(32);
  state.writeBigUInt64LE(event, 24);
  return { event, state, count: Buffer.alloc(4) };
}

export class PipeSocket extends Duplex {
  serverPid: number | undefined;
  private handle = INVALID_HANDLE;
  private readonly polls = new Set<ReturnType<typeof setTimeout>>();
  private referenced = true;

  constructor(file: string | bigint, allowHalfOpen = true) {
    super({ allowHalfOpen });
    if (typeof file === "bigint") {
      this.handle = file;
      return;
    }
    queueMicrotask(() => {
      if (this.destroyed) return;
      try {
        this.open(file);
        this.emit("connect");
      } catch (error) {
        this.destroy(error as Error);
      }
    });
  }

  private open(file: string): void {
    const api = win32Api();
    const overhead = 0x40000000 | 0x00100000 | 0x00010000;
    this.handle = api.CreateFileW(ptr(wide(file)), 0xc0000000, 0, null, 3, overhead, 0n);
    if (this.handle === INVALID_HANDLE) {
      const error = api.GetLastError();
      const code = error === 2 || error === 3 ? "ENOENT" : error === 231 ? "EBUSY" : error === 5 ? "EACCES" : "EIO";
      throw pipeError(code, file + " refused a connection (Windows error " + error + ")");
    }
    const server = Buffer.alloc(4);
    if (!api.GetNamedPipeServerProcessId(this.handle, ptr(server)) || processSid(server.readUInt32LE()) !== windowsSid()) {
      throw pipeError("EACCES", file + " isn't served by your Windows user");
    }
    this.serverPid = server.readUInt32LE();
  }

  ref(): this {
    this.referenced = true;
    for (const timer of this.polls) timer.ref();
    return this;
  }

  unref(): this {
    this.referenced = false;
    for (const timer of this.polls) timer.unref();
    return this;
  }

  accept(): Promise<void> {
    const api = win32Api();
    const handle = this.handle;
    const accepted = this.operation((io) => api.ConnectNamedPipe(handle, ptr(io.state)), false, true).then(() => {
      const client = Buffer.alloc(4);
      if (!api.GetNamedPipeClientProcessId(handle, ptr(client)) || processSid(client.readUInt32LE()) !== windowsSid()) {
        throw pipeError("EACCES", "the named-pipe client belongs to another user");
      }
    });
    this.pending.add(accepted);
    return accepted.finally(() => this.pending.delete(accepted));
  }

  private transfer(bytes: Buffer, read: boolean): Promise<number> {
    const api = win32Api();
    const transfer = read ? api.ReadFile : api.WriteFile;
    return this.operation((io) => transfer(this.handle, ptr(bytes), bytes.length, ptr(io.count), ptr(io.state)), read);
  }

  private async operation(start: (io: Io) => boolean, read: boolean, accept = false): Promise<number> {
    const api = win32Api();
    const handle = this.handle;
    if (handle === INVALID_HANDLE) throw pipeError("EPIPE", "the named pipe closed");
    const io = pendingIo();
    try {
      if (start(io)) return io.count.readUInt32LE();
      let error = api.GetLastError();
      if (accept && error === 535) return 0;
      if (error === IO_PENDING) {
        let delay = 1;
        for (;;) {
          if (api.GetOverlappedResult(handle, ptr(io.state), ptr(io.count), false)) return io.count.readUInt32LE();
          error = api.GetLastError();
          if (error !== IO_INCOMPLETE) break;
          await new Promise<void>((done) => {
            const timer = setTimeout(() => {
              this.polls.delete(timer);
              done();
            }, delay);
            if (!this.referenced) timer.unref();
            this.polls.add(timer);
          });
          delay = Math.min(delay * 2, accept ? 20 : 12);
        }
      }
      if (read && PIPE_CLOSED.has(error)) return 0;
      throw pipeError("EPIPE", "named-pipe I/O failed (Windows error " + error + ")");
    } finally {
      api.CloseHandle(io.event);
    }
  }

  private pending = new Set<Promise<unknown>>();

  private io(bytes: Buffer, read: boolean): Promise<number> {
    const transfer = this.transfer(bytes, read);
    this.pending.add(transfer);
    return transfer.finally(() => this.pending.delete(transfer));
  }

  override _read(): void {
    if (this.handle === INVALID_HANDLE && !this.destroyed) {
      this.once("connect", () => this._read());
      return;
    }
    if (this.destroyed) return;
    const chunk = Buffer.allocUnsafe(IO_SLICE);
    void this.io(chunk, true).then((count) => {
      if (!this.destroyed) this.push(count ? chunk.subarray(0, count) : null);
    }, (error: Error) => this.destroy(error));
  }

  override _write(bytes: Buffer, _encoding: BufferEncoding, done: (error?: Error | null) => void): void {
    const write = async () => {
      for (let offset = 0; offset < bytes.length;) {
        const written = await this.io(bytes.subarray(offset, offset + IO_SLICE), false);
        if (!written) throw pipeError("EPIPE", "the named pipe closed");
        offset += written;
      }
    };
    void write().then(() => done(), done);
  }

  override _destroy(error: Error | null, done: (error: Error | null) => void): void {
    const handle = this.handle;
    if (handle === INVALID_HANDLE) {
      done(error);
      return;
    }
    const api = win32Api();
    api.CancelIoEx(handle, null);
    this.handle = INVALID_HANDLE;
    this.ref();
    void Promise.allSettled(this.pending).then(() => {
      api.CloseHandle(handle);
      done(error);
    });
  }
}

export class WindowsPipeServer {
  private waiting: PipeSocket | null = null;
  private standby: PipeSocket | null = null;
  private closed = false;

  constructor(
    private readonly file: string,
    private readonly connected: (socket: PipeSocket) => void,
    private readonly failed: (error: Error) => void,
  ) {
    const first = this.open(true);
    try {
      this.standby = this.open(false);
    } catch (error) {
      first.destroy();
      throw error;
    }
    this.listen(first);
  }

  private open(first: boolean): PipeSocket {
    const handle = ownerOnlyPipe(this.file, first);
    if (handle === INVALID_HANDLE) throw pipeError("EADDRINUSE", "couldn't reserve " + this.file);
    return new PipeSocket(handle);
  }

  private next(): Error | undefined {
    this.waiting = null;
    try {
      const socket = this.standby ?? this.open(false);
      this.standby = null;
      this.listen(socket);
      this.standby = this.open(false);
    } catch (error) {
      return error as Error;
    }
    return undefined;
  }

  private listen(socket: PipeSocket): void {
    this.waiting = socket;
    void socket.accept().then(() => {
      if (this.closed) return;
      const error = this.next();
      this.connected(socket);
      if (error !== undefined) this.failed(error);
    }, () => {
      socket.destroy();
      if (this.closed) return;
      const error = this.next();
      if (error !== undefined) this.failed(error);
    });
  }

  close(): void {
    this.closed = true;
    this.waiting?.destroy();
    this.waiting = null;
    this.standby?.destroy();
    this.standby = null;
  }
}

export type LocalSocket = Socket | PipeSocket;

export function connectLocal(path: string, allowHalfOpen = false): LocalSocket {
  if (isWindowsPipe(path)) return new PipeSocket(path, allowHalfOpen);
  return allowHalfOpen ? net.connect({ path, allowHalfOpen: true }) : net.connect(path);
}
