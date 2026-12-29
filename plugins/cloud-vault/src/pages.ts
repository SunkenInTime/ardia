import type { Envelope } from "./api.ts";
import { isKind, validId } from "./items.ts";

export class SyncProtocolError extends Error {
  constructor(message: string) {
    super(message);
    this.name = "SyncProtocolError";
  }
}

export type CheckedPage = { items: unknown[]; hasMore: boolean };

function positive(value: unknown): value is number {
  return Number.isSafeInteger(value) && (value as number) >= 1;
}

export function wellFormed(value: unknown): value is Envelope {
  if (!value || typeof value !== "object") return false;
  const envelope = value as Record<string, unknown>;
  if (!validId(envelope.id) || !isKind(envelope.kind) || typeof envelope.deleted !== "boolean" || typeof envelope.data !== "string") return false;
  return positive(envelope.version) && positive(envelope.revision);
}

export function checkedPage(raw: unknown): CheckedPage {
  const page = (raw ?? {}) as Record<string, unknown>;
  if (!Array.isArray(page.items) || typeof page.hasMore !== "boolean") throw new SyncProtocolError("the server sent a sync page Cloud Vault can't read");
  return { items: page.items, hasMore: page.hasMore };
}
