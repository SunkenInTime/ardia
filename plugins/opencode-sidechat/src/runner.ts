export const DEFAULT_COMMAND: readonly string[] = ["opencode", "run", "--format", "json"];
export const COMMAND_KEY = "command";
export const MAX_LINE = 1024 * 1024;
export const MAX_LOG = 500;
export const MAX_STDERR = 4096;

export type TabContext = {
  id: string;
  url: string;
  title: string;
  profileName?: string;
  loading?: boolean;
} | null;

export type ChatEvent =
  | { kind: "text"; text: string }
  | { kind: "tool"; text: string }
  | { kind: "error"; text: string }
  | { kind: "done" };

export type Message = { role: "user" | "assistant"; text: string; error?: boolean };

export type Exit = { code: number | null; signal: number | null };

type Fields = { [key: string]: unknown };

function isCommand(stored: unknown): stored is string[] {
  return (
    Array.isArray(stored) &&
    stored.length > 0 &&
    stored.every((part: unknown) => typeof part === "string" && part.length > 0)
  );
}

export function commandFor(stored: unknown): string[] {
  return isCommand(stored) ? [...stored] : [...DEFAULT_COMMAND];
}

export function hostOf(url: string): string {
  const match = /^[a-z][a-z0-9+.-]*:\/\/([^/?#]+)/i.exec(url);
  return match ? match[1] : url;
}

export function promptWithContext(prompt: string, tab: TabContext): string {
  if (!tab || !tab.url) return prompt;
  const title = tab.title ? ` (${tab.title.replace(/[\r\n]+/g, " ")})` : "";
  return `${prompt.replace(/[\r\n]+/g, " ")} [The user is looking at ${tab.url}${title}.]`;
}

export class LineSplitter {
  private rest = "";

  push(chunk: string): string[] {
    this.rest += chunk;
    const lines = this.rest.split("\n");
    this.rest = lines.pop() ?? "";
    if (this.rest.length > MAX_LINE) this.rest = "";
    return lines.map((line) => line.trim()).filter((line) => line.length > 0);
  }

  finish(): string[] {
    const last = this.rest.trim();
    this.rest = "";
    return last ? [last] : [];
  }
}

function textOf(value: unknown): string | null {
  return typeof value === "string" ? value : null;
}

function fieldsOf(value: unknown): Fields {
  return value !== null && typeof value === "object" && !Array.isArray(value) ? (value as Fields) : {};
}

function parsed(line: string): unknown {
  try {
    return JSON.parse(line);
  } catch {
    return undefined;
  }
}

export function parseEvent(line: string): ChatEvent | null {
  const raw = parsed(line);
  if (raw === undefined) return { kind: "text", text: `${line}\n` };
  if (raw === null || typeof raw !== "object" || Array.isArray(raw)) return null;
  const event = fieldsOf(raw);
  const part = fieldsOf(event.part ?? fieldsOf(event.properties).part);
  const partType = textOf(part.type) ?? "";
  const type = textOf(event.type) ?? partType;
  if (type === "error" || event.error) {
    const message =
      textOf(fieldsOf(event.error).message) ?? textOf(event.error) ?? textOf(event.message) ?? "OpenCode reported an error.";
    return { kind: "error", text: message };
  }
  if (type === "text" || partType === "text" || type === "message.part.updated") {
    const text = textOf(part.text) ?? textOf(event.text) ?? textOf(event.delta);
    return text === null ? null : { kind: "text", text };
  }
  if (type === "tool_use" || type === "tool" || partType === "tool") {
    const tool = textOf(part.tool) ?? "tool";
    const state = fieldsOf(part.state);
    const title = textOf(state.title) ?? textOf(state.status) ?? "";
    return { kind: "tool", text: title ? `${tool}: ${title}` : tool };
  }
  if (type === "step_finish" || type === "done" || type === "finish") return { kind: "done" };
  return null;
}

export function appendAssistant(messages: Message[], text: string, error = false): Message[] {
  const last = messages[messages.length - 1];
  const open = last !== undefined && last.role === "assistant" && !last.error;
  if (open && !error) return [...messages.slice(0, -1), { ...last, text: last.text + text }];
  if (open && error && last.text === "") return [...messages.slice(0, -1), { role: "assistant", text, error }];
  return [...messages, { role: "assistant", text, error }];
}

export function appendBounded(text: string, chunk: string, limit: number = MAX_STDERR): string {
  const next = text + chunk;
  return next.length > limit ? next.slice(next.length - limit) : next;
}

export function exitProblem(exit: Exit, answered: boolean, stderr: string): string | null {
  if (exit.code === 0 && answered) return null;
  const detail = stderr.trim();
  const how =
    exit.code !== null
      ? `exited with code ${exit.code}`
      : exit.signal !== null
        ? `was stopped by signal ${exit.signal}`
        : "ended";
  const summary = exit.code === 0 ? `OpenCode ${how} without an answer` : `OpenCode ${how}`;
  return detail ? `${summary}:\n\n${detail}` : `${summary}.`;
}

export function appendLog(log: string[], line: string): string[] {
  const next = [...log, line];
  return next.length > MAX_LOG ? next.slice(next.length - MAX_LOG) : next;
}

export function withoutPendingReply(messages: Message[]): Message[] {
  const last = messages[messages.length - 1];
  const pending = last !== undefined && last.role === "assistant" && !last.error && last.text === "";
  return pending ? messages.slice(0, -1) : messages;
}
