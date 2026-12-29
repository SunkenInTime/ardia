const MAX_FIELD = 4096;

function originOf(url) {
  try {
    return new URL(url).origin;
  } catch {
    return null;
  }
}

export function senderOf(sender, tabActive) {
  const url = typeof sender.url === "string" ? sender.url : "";
  const origin = originOf(url);
  if (!origin || (typeof sender.origin === "string" && sender.origin !== origin)) return null;
  return { url, frameId: typeof sender.frameId === "number" ? sender.frameId : -1, tabActive };
}

function text(value) {
  return typeof value === "string" ? value.slice(0, MAX_FIELD) : "";
}

export function relay(bridge) {
  return async function handle(message, sender) {
    if (!message || typeof message !== "object") return { ok: false, reason: "unknown request" };
    const who = senderOf(sender, await bridge.focused(sender.tab));
    if (!who) return { ok: false, reason: "Cloud Vault couldn't tell which page asked" };
    if (message.type === "query") return bridge.request("autofill.query", { sender: who });
    if (message.type === "fill") return bridge.request("autofill.fill", { sender: who, itemId: text(message.itemId) });
    if (message.type === "capture") {
      return bridge.request("autofill.capture", { sender: who, username: text(message.username), password: text(message.password) });
    }
    return { ok: false, reason: "unknown request" };
  };
}
