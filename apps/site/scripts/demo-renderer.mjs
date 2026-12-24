import { readFileSync } from "node:fs";
import { chromium } from "playwright-core";
import { WebSocketServer, WebSocket } from "ws";

const seed = readFileSync(
  new URL("../../../crates/ardia-web-demo/src/seed/sites.rs", import.meta.url),
  "utf8",
);
const pages = new Map(
  Array.from(
    seed.matchAll(/"(https:\/\/[^"]+)",\s*"([a-z]+)"/g),
    ([, url, key]) => [key, url],
  ),
);
const localHosts = new Set(["127.0.0.1", "localhost", "[::1]"]);
const loopback = new Set(["127.0.0.1", "::1", "::ffff:127.0.0.1"]);
const compositorScale = 2;
const maxFramePixels = 3840 * 2160;

function allowed(req) {
  if (!loopback.has(req.socket.remoteAddress)) return false;
  const host = req.headers.host;
  if (!host || !localHosts.has(host.replace(/:\d+$/, ""))) return false;
  return (
    req.headers.origin ===
    (req.socket.encrypted ? "https://" : "http://") + host
  );
}

const clamp = (n, min, max) =>
  Number.isFinite(n) ? Math.max(min, Math.min(max, Math.round(n))) : min;

function input(cdp, event) {
  const { type, key, code, text } = event;
  const modifiers = clamp(event.modifiers, 0, 15);
  if (type === "text" && typeof text === "string") {
    return cdp.send("Input.insertText", { text: text.slice(0, 512) });
  }
  if (type === "keydown" || type === "keyup") {
    if (typeof key !== "string" || typeof code !== "string") return;
    const down = type === "keydown";
    const printable = down && key.length === 1 && !(modifiers & 6);
    const value = key === "Enter" && down ? "\r" : printable ? key : undefined;
    const codes = {
      Backspace: 8,
      Tab: 9,
      Enter: 13,
      Escape: 27,
      ArrowLeft: 37,
      ArrowUp: 38,
      ArrowRight: 39,
      ArrowDown: 40,
      Delete: 46,
    };
    return cdp.send("Input.dispatchKeyEvent", {
      type: down ? (value ? "keyDown" : "rawKeyDown") : "keyUp",
      key,
      code,
      modifiers,
      text: value,
      autoRepeat: down && Boolean(event.repeat),
      windowsVirtualKeyCode:
        codes[key] ?? (key.length === 1 ? key.toUpperCase().charCodeAt(0) : 0),
    });
  }
  const x = clamp(event.x, 0, 2560);
  const y = clamp(event.y, 0, 1600);
  if (type === "wheel") {
    return cdp.send("Input.dispatchMouseEvent", {
      type: "mouseWheel",
      x,
      y,
      modifiers,
      deltaX: clamp(event.deltaX, -3000, 3000),
      deltaY: clamp(event.deltaY, -3000, 3000),
    });
  }
  if (!["move", "down", "up"].includes(type)) return;
  return cdp.send("Input.dispatchMouseEvent", {
    type: { move: "mouseMoved", down: "mousePressed", up: "mouseReleased" }[
      type
    ],
    x,
    y,
    modifiers,
    buttons: clamp(event.buttons, 0, 7),
    button:
      type === "move" && !event.buttons
        ? "none"
        : (["left", "middle", "right"][event.button] ?? "left"),
    clickCount: type === "move" ? 0 : clamp(event.clickCount, 1, 3),
  });
}

async function livePage(socket, url, browser) {
  const context = await browser.newContext({
    acceptDownloads: false,
    serviceWorkers: "block",
    colorScheme: "dark",
    viewport: { width: 1100, height: 790 },
  });
  if (socket.readyState !== WebSocket.OPEN) return context.close();
  socket.once("close", () => context.close().catch(() => {}));
  const page = await context.newPage();
  page.on("popup", (popup) => popup.close().catch(() => {}));
  page.on("crash", () => socket.close(1011, "Chromium page closed"));
  const origin = new URL(url).origin;
  const report = (message) => {
    if (socket.readyState === WebSocket.OPEN)
      socket.send(JSON.stringify({ type: "error", message }));
  };
  page.on("domcontentloaded", async () => {
    const title = await page.title().catch(() => "");
    if (title && socket.readyState === WebSocket.OPEN)
      socket.send(JSON.stringify({ type: "title", title }));
  });
  await context.route("**/*", (route) => {
    const request = route.request();
    const target = new URL(request.url());
    if (target.protocol !== "https:" || localHosts.has(target.hostname))
      return route.abort();
    if (
      request.isNavigationRequest() &&
      request.frame() === page.mainFrame() &&
      target.origin !== origin
    ) {
      return route.abort();
    }
    return route.continue();
  });
  const cdp = await context.newCDPSession(page);
  let active = false;
  let size;
  const startStream = () =>
    cdp.send("Page.startScreencast", {
      format: "jpeg",
      quality: 96,
      maxWidth: Math.round(size.width * size.deviceScaleFactor),
      maxHeight: Math.round(size.height * size.deviceScaleFactor),
    });
  const setVisible = async (visible) => {
    if (!size || visible === active) return;
    active = visible;
    if (active) await startStream();
    else await cdp.send("Page.stopScreencast");
  };
  cdp.on("Page.screencastFrame", ({ data, sessionId }) => {
    const ack = () =>
      cdp.send("Page.screencastFrameAck", { sessionId }).catch(() => {});
    if (active && socket.readyState === WebSocket.OPEN)
      socket.send(Buffer.from(data, "base64"), ack);
    else ack();
  });
  return async (event) => {
    if (event.type === "resize") {
      const width = clamp(event.width, 100, 2560);
      const height = clamp(event.height, 100, 1600);
      const deviceScaleFactor = Math.min(
        Number.isFinite(event.devicePixelRatio)
          ? Math.max(1, event.devicePixelRatio)
          : compositorScale,
        compositorScale,
        Math.sqrt(maxFramePixels / (width * height)),
      );
      if (
        size?.width === width &&
        size?.height === height &&
        size?.deviceScaleFactor === deviceScaleFactor
      )
        return;
      const initial = !size;
      if (active) await cdp.send("Page.stopScreencast");
      size = { width, height, deviceScaleFactor };
      await cdp.send("Emulation.setDeviceMetricsOverride", {
        ...size,
        screenWidth: width,
        screenHeight: height,
        mobile: false,
      });
      if (active) await startStream();
      if (initial) {
        await setVisible(true);
        page
          .goto(url, { waitUntil: "domcontentloaded", timeout: 30000 })
          .then(async (response) => {
            if (!response || response.ok()) return;
            const empty = await page.evaluate(
              () =>
                !document.body?.children.length &&
                !document.body?.textContent.trim(),
            );
            if (empty)
              report(
                `${new URL(url).hostname} returned HTTP ${response.status()}.`,
              );
          })
          .catch(() => {
            if (
              page.url() === "about:blank" ||
              page.url().startsWith("chrome-error:")
            )
              report("The site could not be reached.");
          });
      }
    } else if (event.type === "visible") {
      await setVisible(event.visible === true);
    } else if (active) {
      await input(cdp, event);
    }
  };
}

export function attachBrowser(server) {
  if (!server) return;
  const sessions = new WebSocketServer({
    noServer: true,
    maxPayload: 4096,
    perMessageDeflate: false,
  });
  let launching;
  function getBrowser() {
    if (launching) return launching;
    const start = chromium.launch({
      headless: true,
      chromiumSandbox: true,
      args: ["--enable-gpu", `--force-device-scale-factor=${compositorScale}`],
    });
    launching = start;
    const clear = () => {
      if (launching === start) launching = undefined;
    };
    start.then((browser) => browser.once("disconnected", clear), clear);
    return start;
  }
  function connect(req, socket, head) {
    if (!req.url?.startsWith("/demo/session/")) return;
    const url = pages.get(req.url.slice("/demo/session/".length));
    if (!allowed(req) || !url || sessions.clients.size >= 24)
      return socket.destroy();
    sessions.handleUpgrade(req, socket, head, (ws) => {
      ws.on("error", () => ws.terminate());
      const ready = getBrowser().then((browser) => livePage(ws, url, browser));
      const fail = () => ws.close(1011, "Could not start the live page");
      let queue = ready.catch(fail);
      ws.on("message", (data) => {
        let event;
        try {
          event = JSON.parse(data.toString());
        } catch {
          return ws.close(1003);
        }
        if (!event || typeof event.type !== "string") return ws.close(1003);
        if (["resize", "visible"].includes(event.type)) {
          queue = queue
            .then(async (send) => {
              await send?.(event);
              return send;
            })
            .catch(fail);
        } else {
          queue.then((send) => send?.(event)).catch(fail);
        }
      });
      ws.once("close", () => {
        if (sessions.clients.size === 0) {
          const previous = launching;
          launching = undefined;
          previous?.then((browser) => browser.close()).catch(() => {});
        }
      });
    });
  }
  server.on("upgrade", connect);
  server.once("close", () => {
    for (const session of sessions.clients) session.terminate();
    sessions.close();
  });
}
