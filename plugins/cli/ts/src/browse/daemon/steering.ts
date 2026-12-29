import type { State } from "../state/state.ts";
import { type Options, pageContentArtifact } from "./render.ts";

export const DIALOG_ADVICE = "a dialog is still open: answer it with `ardia browse dialog accept [text]` or `ardia browse dialog dismiss`";

export function steeringNotice(state: Pick<State, "drainSignals">, options: Options): string {
  const { lines, openDialog } = state.drainSignals();
  if (lines.length === 0) return "";
  const events = lines.filter((line) => !line.startsWith("… ")).length;
  const lead = `→ ${events === 1 ? "async browser event" : `${events} async browser events`}${openDialog ? ` (${DIALOG_ADVICE})` : ""}:`;
  return `${lead}\n${pageContentArtifact(lines.join("\n"), options)}\n`;
}
