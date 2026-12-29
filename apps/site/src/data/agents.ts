export const SUPPORTED = [
  { id: "claude", name: "Claude" },
  { id: "codex", name: "Codex" },
  { id: "antigravity", name: "Google Antigravity" },
  { id: "grok", name: "Grok Build" },
  { id: "opencode", name: "OpenCode" },
] as const;

export type MarkId = typeof SUPPORTED[number]["id"];
