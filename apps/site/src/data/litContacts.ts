import { loadColor } from "./loadColor";

export function litContacts(perSecond: number, contacts: number) {
  const lit = Math.min(contacts, Math.round(perSecond));
  return Array.from({ length: contacts }, (_, step) => (step * 18 + 24) % contacts)
    .map((cell, order) => ({ cell, on: order < lit ? 1 - (order / lit) * 0.75 : 0, color: loadColor(lit / contacts) }))
    .sort((a, b) => a.cell - b.cell);
}
