import type { Controller } from "./controller.ts";
import type { CryptoQueue } from "./rpc.ts";

export type BridgeMessage = {
  client: number;
  topic: string;
  payload: unknown;
  source: "background" | "content" | "main";
  requestId: number | null;
};

export type BridgeOut = {
  reply(client: number, requestId: number, payload: unknown): void;
  notify(title: string, body: string): void;
};

function fields(payload: unknown): Record<string, unknown> {
  return payload && typeof payload === "object" && !Array.isArray(payload) ? (payload as Record<string, unknown>) : {};
}

export async function handleMessage(event: BridgeMessage, controller: Controller, queue: CryptoQueue, out: BridgeOut): Promise<void> {
  if (event.source !== "background") {
    if (event.requestId !== null) out.reply(event.client, event.requestId, { ok: false, reason: "Cloud Vault only answers its companion" });
    return;
  }
  const payload = fields(event.payload);
  const answer = (value: unknown) => {
    if (event.requestId !== null) out.reply(event.client, event.requestId, value);
  };
  switch (event.topic) {
    case "crypto.wait":
      if (event.requestId !== null) queue.wait(event.client, event.requestId);
      return;
    case "crypto.result":
      queue.result(event.client, event.payload);
      return;
    case "tick":
      queue.expire();
      await controller.tick();
      return;
    case "autofill.query":
      answer(controller.broker.query(payload.sender));
      return;
    case "autofill.fill": {
      const filled = await controller.broker.fill(payload.sender, payload.itemId);
      controller.touch();
      answer(filled);
      return;
    }
    case "autofill.capture": {
      const captured = controller.broker.capture(payload.sender, payload.username, payload.password);
      answer(captured.ok ? { ok: true, saved: captured.saved } : captured);
      if (captured.ok && captured.saved !== "known") {
        const site = controller.broker.captures[0]?.origin.replace(/^https?:\/\//, "") ?? "this site";
        out.notify(captured.saved === "update" ? "Update saved login?" : "Save login?", `Open Cloud Vault to save the login for ${site}.`);
        controller.changed();
      }
      return;
    }
    default:
      answer({ ok: false, reason: "Cloud Vault doesn't know that request" });
  }
}
