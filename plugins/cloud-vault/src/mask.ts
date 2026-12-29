export const BULLET = "•";

export function masked(secret: string): string {
  return BULLET.repeat(secret.length);
}

export function maskedEdit(secret: string, shown: string): string {
  let head = 0;
  while (head < shown.length && shown[head] === BULLET) head++;
  if (head === shown.length) return secret.slice(0, Math.min(head, secret.length));
  let tail = 0;
  while (tail < shown.length - head && shown[shown.length - 1 - tail] === BULLET) tail++;
  const typed = shown.slice(head, shown.length - tail).split(BULLET).join("");
  const keptHead = Math.min(head, secret.length);
  const keptTail = Math.min(tail, secret.length - keptHead);
  return secret.slice(0, keptHead) + typed + (keptTail > 0 ? secret.slice(secret.length - keptTail) : "");
}

export function hostLabel(url: string | null | undefined): string {
  const match = /^https?:\/\/(?:[^@/?#]*@)?([^/:?#]+)/i.exec(url ?? "");
  return match ? match[1].toLowerCase() : "";
}

export function syncLabel(lastSyncAt: number | null, pending: number, now: number): string {
  if (pending > 0) return `${pending} change${pending === 1 ? "" : "s"} waiting to sync`;
  if (lastSyncAt === null) return "Not synced yet";
  const minutes = Math.floor((now - lastSyncAt) / 60_000);
  return minutes < 1 ? "Synced just now" : `Synced ${minutes} min ago`;
}
