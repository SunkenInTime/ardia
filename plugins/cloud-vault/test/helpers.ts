import { createEngine } from "../ext/engine.js";
import { rpcBackend } from "../src/backend.ts";
import type { CryptoBackend } from "../src/backend.ts";
import type { Http, HttpRequest, HttpResponse } from "../src/api.ts";

export const engine = createEngine(globalThis.crypto);
export const backend: CryptoBackend = rpcBackend((op, args) => engine(op, args));

export function memoryStorage() {
  const data = new Map<string, unknown>();
  return {
    data,
    async get(key: string) {
      return data.has(key) ? structuredClone(data.get(key)) : null;
    },
    async set(key: string, value: unknown) {
      data.set(key, structuredClone(value));
    },
  };
}

export function memorySecrets() {
  const data = new Map<string, string>();
  return {
    data,
    async get(key: string) {
      return data.get(key) ?? null;
    },
    async set(key: string, value: string) {
      data.set(key, value);
    },
    async remove(key: string) {
      data.delete(key);
    },
  };
}

export function clock(start = Date.parse("2026-12-07T12:00:00Z")) {
  const state = { now: start };
  return { state, now: () => state.now, advance: (ms: number) => (state.now += ms) };
}

export function fromFetch(fetch: (request: Request) => Promise<Response>): Http {
  return async (url: string, init: HttpRequest): Promise<HttpResponse> => {
    const response = await fetch(new Request(url, { method: init.method, headers: init.headers, body: init.body }));
    const headers: Record<string, string> = {};
    response.headers.forEach((value, name) => {
      headers[name.toLowerCase()] = value;
    });
    return { status: response.status, headers, body: await response.text() };
  };
}

export function memoryClipboard() {
  const state = { text: "" as string | null };
  return {
    state,
    async readText() {
      return state.text;
    },
    async writeText(text: string) {
      state.text = text;
    },
  };
}
