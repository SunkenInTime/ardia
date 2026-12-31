import { connect as bunConnect, type Socket } from "bun";
import { browsePipeName, PipeSocket } from "../windows-pipe.ts";
import { windowsPathAt } from "../windows.ts";
import { dirname } from "node:path";
import { close, type Dir } from "../privatefs.ts";
import { interrupted, wakeOnInterrupt } from "../control.ts";
import { connectAt, peerUid } from "../libc.ts";
import { codeOf, errnoOf, uid } from "../paths.ts";
import { BrowseError, gone, interruptedAfterSend, stalled, unreachable } from "./errors.ts";
import { formatG } from "../util/numbers.ts";

export const MAX_RESPONSE = 256 * 1024 * 1024;
const POLL_MS = 100;
const ABSENT = new Set(["ECONNREFUSED", "ENOENT", "ETIMEDOUT"]);
export const CONNECT_WAIT_MS = 15_000;

export class Interrupted extends Error {}

export class Absent extends Error {}

type Received = { chunks: Uint8Array[]; size: number; ended: boolean; failure: string | undefined; lineEnded: boolean; tooLarge: boolean };

type LinkSocket = Omit<Pick<Socket, "write" | "pause" | "resume" | "ref" | "unref" | "terminate">, "write"> & {
  write(bytes: Uint8Array): number | null;
};

type FdSocketHandlers = {
  data(socket: Socket, chunk: Uint8Array): void;
  drain(socket: Socket): void;
  end(socket: Socket): void;
  close(socket: Socket, error?: Error): void;
  error(socket: Socket, error: Error): void;
};
const connectSocket = bunConnect as unknown as (options: { fd: number; allowHalfOpen: boolean; socket: FdSocketHandlers }) => Promise<Socket>;

export type FrameState = "never-started" | "partial" | "flushing" | "fully-sent";

const SENT = new Uint8Array(0);

export class OutgoingFrame {
  state: FrameState = "never-started";

  constructor(
    public bytes: Uint8Array,
    private readonly queue: OutgoingFrame[],
    readonly flushed: (() => void) | undefined,
  ) {}

  get mayHaveReachedPeer(): boolean {
    return this.state !== "never-started";
  }

  withdraw(): boolean {
    if (this.state !== "never-started") return false;
    const index = this.queue.indexOf(this);
    if (index < 0) return false;
    this.queue.splice(index, 1);
    return true;
  }
}

export type Withdraw = () => boolean;

export class Link {
  readonly got: Received = { chunks: [], size: 0, ended: false, failure: undefined, lineEnded: false, tooLarge: false };
  limit = MAX_RESPONSE;
  waking: (() => void) | undefined;
  socket: LinkSocket | undefined;
  onChunk: ((chunk: Uint8Array) => void) | undefined;
  onEnd: ((failure?: string) => void) | undefined;
  onDrained: (() => void) | undefined;
  private readonly writeQueue: OutgoingFrame[] = [];

  get queuedBytes(): number {
    let total = 0;
    for (const frame of this.writeQueue) total += frame.bytes.length;
    return total;
  }

  wake(): void {
    this.waking?.();
  }

  received(chunk: Uint8Array): void {
    if (this.onChunk !== undefined) {
      this.onChunk(chunk);
      return;
    }
    const got = this.got;
    if (got.lineEnded || got.tooLarge) return;
    got.chunks.push(chunk);
    got.size += chunk.length;
    if (got.size > this.limit) got.tooLarge = true;
    else if (chunk.at(-1) === 0x0a) got.lineEnded = true;
    this.wake();
  }

  ended(failure?: string): void {
    this.got.ended = true;
    if (failure !== undefined) this.got.failure ??= failure;
    if (this.onEnd !== undefined) this.onEnd(this.got.failure);
    this.wake();
  }

  prepare(bytes: Uint8Array, flushed?: () => void): OutgoingFrame {
    return new OutgoingFrame(bytes, this.writeQueue, flushed);
  }

  enqueue(frame: OutgoingFrame): void {
    this.writeQueue.push(frame);
    this.drain();
  }

  sendFrame(bytes: Uint8Array, flushed?: () => void): OutgoingFrame {
    const frame = this.prepare(bytes, flushed);
    this.enqueue(frame);
    return frame;
  }

  send(bytes: Uint8Array, flushed?: () => void): Withdraw {
    const frame = this.sendFrame(bytes, flushed);
    return () => frame.withdraw();
  }

  drain(): void {
    const socket = this.socket;
    if (socket === undefined) return;
    while (this.writeQueue.length > 0) {
      const head = this.writeQueue[0] as OutgoingFrame;
      if (head.state === "flushing") return;
      const wrote = socket.write(head.bytes);
      if (wrote === null) {
        head.state = "flushing";
        return;
      }
      if (wrote < 0) {
        this.ended("EPIPE");
        return;
      }
      if (wrote < head.bytes.length) {
        if (wrote > 0) head.state = "partial";
        head.bytes = head.bytes.subarray(wrote);
        if (wrote > 0) this.onDrained?.();
        return;
      }
      this.finishWrite(head);
    }
    this.wake();
    this.onDrained?.();
  }

  acknowledgeWrite(error?: Error | null): void {
    const head = this.writeQueue[0];
    if (head?.state !== "flushing") return;
    if (error) {
      this.ended(codeOf(error) ?? "EIO");
      return;
    }
    this.finishWrite(head);
    this.drain();
  }

  private finishWrite(frame: OutgoingFrame): void {
    frame.state = "fully-sent";
    frame.bytes = SENT;
    this.writeQueue.shift();
    frame.flushed?.();
  }

  pause(): void {
    this.socket?.pause();
  }

  resume(): void {
    this.socket?.resume();
  }

  destroy(): void {
    this.writeQueue.length = 0;
    this.socket?.terminate();
    this.socket = undefined;
  }
}

function wait(link: Link | undefined, until: number): Promise<void> {
  return new Promise((resolve) => {
    const finish = () => {
      clearTimeout(timer);
      if (link !== undefined && link.waking === finish) link.waking = undefined;
      wakeOnInterrupt(undefined);
      resolve();
    };
    const timer = setTimeout(finish, Math.max(1, Math.min(POLL_MS, until - performance.now())));
    if (link !== undefined) link.waking = finish;
    wakeOnInterrupt(finish);
  });
}

function connectedFd(dir: Dir, name: string, deadline: number): number {
  try {
    return connectAt(dir.fd, name, deadline - performance.now());
  } catch (error) {
    if (ABSENT.has(codeOf(error) ?? "")) throw new Absent();
    throw error;
  }
}

export async function linkOnFd(fd: number, peerUidOf: (fd: number) => number = peerUid): Promise<Link> {
  let peer: number | undefined;
  try {
    peer = peerUidOf(fd);
  } catch {
    peer = undefined;
  }
  if (peer !== uid()) {
    close(fd);
    throw new BrowseError("The session socket isn't served by your user; refusing it", 1, undefined, "socket_refused");
  }
  const link = new Link();
  try {
    link.socket = await connectSocket({
      fd,
      allowHalfOpen: true,
      socket: {
        data: (_socket, chunk) => link.received(chunk),
        drain: () => link.drain(),
        end: () => link.ended(),
        close: (_socket, error) => link.ended(error === undefined ? undefined : (codeOf(error) ?? String(errnoOf(error)))),
        error: (_socket, error) => link.ended(codeOf(error) ?? String(errnoOf(error))),
      },
    });
  } catch (error) {
    close(fd);
    throw error;
  }
  return link;
}

export async function connect(dir: Dir, name: string, deadline: number, signal?: AbortSignal): Promise<Link> {
  if (interrupted()) throw new Interrupted();
  if (process.platform === "win32") return linkOnPipe(browsePipeName(dirname(windowsPathAt(dir.fd)), name), deadline, signal);
  return linkOnFd(connectedFd(dir, name, deadline));
}

function openPipeAttempt(path: string, deadline: number): Promise<Link> {
  return new Promise((resolve, reject) => {
    const link = new Link();
    const socket = new PipeSocket(path);
    const openingError = (error: Error) => {
      clearTimeout(timer);
      socket.off("connect", onConnect);
      reject(error);
    };
    const onConnect = () => {
      clearTimeout(timer);
      socket.off("error", openingError);
      link.socket = {
        write: (bytes) => {
          if (socket.destroyed) return -1;
          if (socket.writableNeedDrain) return 0;
          socket.write(bytes, (error) => link.acknowledgeWrite(error));
          return null;
        },
        pause: () => { socket.pause(); },
        resume: () => { socket.resume(); },
        ref: () => { socket.ref(); },
        unref: () => { socket.unref(); },
        terminate: () => { socket.destroy(); },
      };
      socket.on("data", (chunk: Buffer) => link.received(chunk));
      socket.on("drain", () => link.drain());
      socket.on("end", () => link.ended());
      socket.on("close", () => link.ended());
      socket.on("error", (error) => link.ended(codeOf(error) ?? "EIO"));
      resolve(link);
    };
    const timer = setTimeout(() => {
      socket.off("error", openingError);
      socket.off("connect", onConnect);
      socket.destroy();
      reject(new Absent());
    }, Math.max(1, deadline - performance.now()));
    socket.once("error", openingError);
    socket.once("connect", onConnect);
  });
}

export async function linkOnPipe(path: string, deadline: number, signal?: AbortSignal): Promise<Link> {
  let delay = 5;
  let busy: Error | undefined;
  for (;;) {
    if (interrupted()) throw new Interrupted();
    if (signal?.aborted) throw new BrowseError("cancelled", 130, "interrupted");
    try {
      return await openPipeAttempt(path, deadline);
    } catch (error) {
      if (error instanceof Absent) {
        if (busy !== undefined) throw unreachable(`the ardia browse daemon pipe stayed busy (${busy.message})`);
        throw error;
      }
      const code = codeOf(error) ?? "";
      if (code === "EBUSY") {
        busy = error instanceof Error ? error : new Error(String(error));
        const remaining = deadline - performance.now();
        if (remaining <= 0) throw unreachable(`the ardia browse daemon pipe stayed busy (${busy.message})`);
        await wait(undefined, Math.min(deadline, performance.now() + delay));
        if (interrupted()) throw new Interrupted();
        if (deadline <= performance.now()) throw unreachable(`the ardia browse daemon pipe stayed busy (${busy.message})`);
        delay = Math.min(delay * 2, 50);
        continue;
      }
      if (ABSENT.has(code)) throw new Absent();
      throw error;
    }
  }
}

export async function exchange(link: Link, line: Uint8Array, command: string, seconds: number, limit = MAX_RESPONSE): Promise<Buffer> {
  const deadline = performance.now() + seconds * 1000;
  const got = link.got;
  link.limit = limit;
  const frame = link.sendFrame(line);
  try {
    while (frame.state !== "fully-sent") {
      if (got.failure !== undefined || got.ended) {
        if (got.chunks.length === 0) {
          if (frame.mayHaveReachedPeer) throw gone(command);
          throw unreachable("the ardia browse daemon closed the connection before taking the command (see the session log)");
        }
        break;
      }
      if (interrupted()) throw interruptionOf(frame, command);
      if (performance.now() >= deadline) {
        if (frame.mayHaveReachedPeer) throw stalledAnswer(command, seconds);
        throw unreachable(`the ardia browse daemon didn't take the command in ${formatG(seconds)} s (see the session log)`);
      }
      await wait(link, deadline);
    }
    for (;;) {
      if (got.tooLarge) throw new BrowseError("The daemon's answer was too large", 1, undefined, "answer_too_large");
      if (got.lineEnded || got.ended) break;
      if (got.failure !== undefined) throw gone(command);
      if (interrupted()) throw interruptionOf(frame, command);
      if (performance.now() >= deadline) throw stalledAnswer(command, seconds);
      await wait(link, deadline);
    }
  } finally {
    link.destroy();
  }
  const raw = Buffer.concat(got.chunks);
  if (raw.at(-1) !== 0x0a) throw gone(command);
  return raw;
}

function interruptionOf(frame: OutgoingFrame, command: string): Error {
  return (frame.mayHaveReachedPeer ? interruptedAfterSend(command) : null) ?? new Interrupted();
}

export class Stalled extends BrowseError {}

function stalledAnswer(command: string, seconds: number): BrowseError {
  const error = stalled(command, seconds);
  return new Stalled(error.text, error.exit, error.code, error.fallback);
}
