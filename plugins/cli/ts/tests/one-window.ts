type Message = { id?: number; method?: string; sessionId?: string; params?: Record<string, unknown>; result?: Record<string, unknown> };
type Link = { upstream: WebSocket; waiting: string[]; attaching: Map<number, string>; tabs: Map<string, string> };

export type OneWindow = { port: number; lostInput: string[]; stop: () => void };

const SEEN = /document\.visibilityState/gu;

export function oneWindow(browserPort: number): OneWindow {
  let front = "";
  const lostInput: string[] = [];

  const shownAs = (message: Message, target: string): string => {
    const params = { ...message.params };
    for (const name of ["functionDeclaration", "expression"]) {
      if (typeof params[name] === "string") params[name] = params[name].replace(SEEN, target === front ? '"visible"' : '"hidden"');
    }
    return JSON.stringify({ ...message, params });
  };

  const server = Bun.serve<Link>({
    port: 0,
    hostname: "127.0.0.1",
    async fetch(request, self) {
      const at = new URL(request.url).pathname;
      if (at.startsWith("/devtools/")) {
        const data: Link = { upstream: new WebSocket(`ws://127.0.0.1:${browserPort}${at}`), waiting: [], attaching: new Map(), tabs: new Map() };
        return self.upgrade(request, { data }) ? undefined : new Response("no", { status: 400 });
      }
      const body = await (await fetch(`http://127.0.0.1:${browserPort}${at}`)).text();
      return new Response(body.replaceAll(`127.0.0.1:${browserPort}`, `127.0.0.1:${self.port}`), { headers: { "content-type": "application/json" } });
    },
    websocket: {
      maxPayloadLength: 256 * 1024 * 1024,
      idleTimeout: 0,
      open(socket) {
        const { upstream, waiting, attaching, tabs } = socket.data;
        upstream.onopen = () => {
          for (const text of waiting.splice(0)) upstream.send(text);
        };
        upstream.onclose = () => socket.close();
        upstream.onmessage = (event) => {
          const text = String(event.data);
          const message = JSON.parse(text) as Message;
          const target = message.id === undefined ? undefined : attaching.get(message.id);
          if (target !== undefined && typeof message.result?.["sessionId"] === "string") tabs.set(message.result["sessionId"], target);
          socket.send(text);
        };
      },
      message(socket, data) {
        const { upstream, waiting, attaching, tabs } = socket.data;
        let text = String(data);
        const message = JSON.parse(text) as Message;
        const target = message.sessionId === undefined ? undefined : tabs.get(message.sessionId);
        if (message.method === "Target.attachToTarget" && message.id !== undefined) attaching.set(message.id, String(message.params?.["targetId"]));
        if (message.method === "Target.activateTarget") front = String(message.params?.["targetId"]);
        if (target !== undefined && target !== front && message.method?.startsWith("Input.")) {
          lostInput.push(message.method);
          socket.send(JSON.stringify({ id: message.id, sessionId: message.sessionId, result: {} }));
          return;
        }
        if (target !== undefined && text.includes("document.visibilityState")) text = shownAs(message, target);
        if (upstream.readyState === WebSocket.OPEN) upstream.send(text);
        else waiting.push(text);
      },
      close(socket) {
        socket.data.upstream.close();
      },
    },
  });
  return { port: server.port as number, lostInput, stop: () => void server.stop(true) };
}
