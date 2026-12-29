function modifiers(event) {
  return (
    Number(event.altKey) |
    (event.ctrlKey << 1) |
    (event.metaKey << 2) |
    (event.shiftKey << 3)
  );
}

function bindInput(surface, send, signal) {
  let press;
  let previous;
  const held = new Map();
  const listen = (type, handler) =>
    surface.addEventListener(
      type,
      (event) => {
        event.stopPropagation();
        handler(event);
      },
      { signal, passive: false },
    );

  const point = (event) => {
    const rect = surface.getBoundingClientRect();
    return {
      x: ((event.clientX - rect.left) * surface.clientWidth) / rect.width,
      y: ((event.clientY - rect.top) * surface.clientHeight) / rect.height,
      modifiers: modifiers(event),
    };
  };

  function release() {
    if (press && !press.touch) {
      send({
        type: "up",
        ...press.last,
        button: press.button,
        buttons: 0,
        clickCount: press.clickCount,
      });
    }
    press = undefined;
    for (const key of held.values())
      send({ ...key, type: "keyup", repeat: false, modifiers: 0 });
    held.clear();
  }

  listen("pointerdown", (event) => {
    if (!event.isPrimary || event.button > 2) return;
    event.preventDefault();
    surface.focus({ preventScroll: true });
    if (event.isTrusted) surface.setPointerCapture(event.pointerId);
    const first = point(event);
    const button = event.button;
    const again =
      previous &&
      event.timeStamp - previous.time < 400 &&
      previous.button === button &&
      Math.hypot(first.x - previous.first.x, first.y - previous.first.y) < 5;
    const clickCount = again ? (previous.clickCount % 3) + 1 : 1;
    press = {
      button,
      clickCount,
      first,
      last: first,
      time: event.timeStamp,
      touch: event.pointerType === "touch",
    };
    if (!press.touch)
      send({
        type: "down",
        ...first,
        button,
        buttons: event.buttons,
        clickCount,
      });
  });

  listen("pointermove", (event) => {
    if (!event.isPrimary) return;
    const current = point(event);
    if (press?.touch) {
      if (
        !press.scrolling &&
        Math.hypot(current.x - press.first.x, current.y - press.first.y) < 6
      )
        return;
      press.scrolling = true;
      send({
        type: "wheel",
        ...press.first,
        deltaX: press.last.x - current.x,
        deltaY: press.last.y - current.y,
      });
    } else if (event.pointerType !== "touch") {
      send({
        type: "move",
        ...current,
        button: press?.button ?? 0,
        buttons: event.buttons,
        clickCount: 0,
      });
    }
    if (press) press.last = current;
  });

  listen("pointerup", (event) => {
    if (!event.isPrimary || !press) return;
    const { button, clickCount, touch, scrolling } = press;
    if (!scrolling) {
      if (touch)
        send({ type: "down", ...press.first, button, clickCount, buttons: 1 });
      send({
        type: "up",
        ...point(event),
        button,
        clickCount,
        buttons: event.buttons,
      });
    }
    previous = scrolling ? undefined : press;
    press = undefined;
  });
  listen("pointercancel", (event) => {
    if (event.isPrimary) release();
  });
  listen("lostpointercapture", (event) => {
    if (event.isPrimary && press) release();
  });
  listen("blur", release);
  listen("contextmenu", (event) => event.preventDefault());
  listen("wheel", (event) => {
    if (event.ctrlKey || event.metaKey) return;
    event.preventDefault();
    const unit =
      event.deltaMode === 1
        ? 16
        : event.deltaMode === 2
          ? surface.clientHeight
          : 1;
    send({
      type: "wheel",
      ...point(event),
      deltaX: event.deltaX * unit,
      deltaY: event.deltaY * unit,
    });
  });

  listen("keydown", (event) => {
    if (event.isComposing || event.key === "Process" || event.key === "Dead")
      return;
    if (
      event.metaKey ||
      event.ctrlKey ||
      ["Meta", "Control"].includes(event.key)
    )
      return;
    event.preventDefault();
    const key = {
      type: "keydown",
      key: event.key,
      code: event.code,
      modifiers: modifiers(event),
      repeat: event.repeat,
    };
    held.set(event.code, key);
    send(key);
    if (event.key === "Escape") surface.blur();
  });
  listen("keyup", (event) => {
    if (!held.delete(event.code)) return;
    event.preventDefault();
    send({
      type: "keyup",
      key: event.key,
      code: event.code,
      modifiers: modifiers(event),
      repeat: false,
    });
  });
  listen("compositionend", (event) => {
    if (event.data) send({ type: "text", text: event.data });
  });
  return release;
}

export function connectPage(container, key, source) {
  function showFallback(message) {
    const notice = document.createElement("section");
    notice.style.cssText =
      "display:grid;place-content:center;gap:12px;height:100%;padding:24px;color:#0f182c;font:16px/1.5 Helvetica Neue,Arial,sans-serif;text-align:center";
    const link = document.createElement("a");
    link.href = source;
    link.target = "_blank";
    link.rel = "noopener noreferrer";
    link.style.color = "#2f5dbd";
    link.textContent = "Open " + new URL(source).hostname + " in a new tab";
    notice.append(message, link);
    container.replaceChildren(notice);
  }
  if (!/^(localhost|127\.0\.0\.1|\[::1\])$/.test(location.hostname)) {
    showFallback("This site does not allow embedding in a web demo.");
    return () => {};
  }
  const url = new URL(
    `/demo/session/${encodeURIComponent(key)}`,
    location.href,
  );
  url.protocol = location.protocol === "https:" ? "wss:" : "ws:";
  const socket = new WebSocket(url);
  const controller = new AbortController();
  const { signal } = controller;
  const surface = document.createElement("canvas");
  surface.tabIndex = 0;
  surface.setAttribute(
    "aria-label",
    container.getAttribute("aria-label") || key,
  );
  surface.style.cssText =
    "display:block;width:100%;height:100%;touch-action:none";
  container.append(surface);
  const context =
    surface.getContext("bitmaprenderer", { alpha: false }) ??
    surface.getContext("2d", { alpha: false });
  let decoding = false;
  let pending;
  let visible;
  let inViewport = true;
  let generation = 0;
  let width = 0;
  let height = 0;
  let pixelRatio = 0;

  function send(message) {
    if (socket.readyState === WebSocket.OPEN)
      socket.send(JSON.stringify(message));
  }
  const release = bindInput(surface, send, signal);
  function sync() {
    if (socket.readyState !== WebSocket.OPEN) return;
    const active =
      inViewport &&
      !container.hidden &&
      !document.hidden &&
      container.clientWidth > 0 &&
      container.clientHeight > 0;
    if (
      active &&
      (width !== container.clientWidth ||
        height !== container.clientHeight ||
        pixelRatio !== window.devicePixelRatio)
    ) {
      width = container.clientWidth;
      height = container.clientHeight;
      pixelRatio = window.devicePixelRatio;
      send({ type: "resize", width, height, devicePixelRatio: pixelRatio });
    }
    if (active === visible) return;
    visible = active;
    if (!visible) {
      release();
      pending = undefined;
      generation++;
    }
    send({ type: "visible", visible });
  }
  const resize = new ResizeObserver(sync);
  resize.observe(container);
  const viewport = new IntersectionObserver((entries) => {
    inViewport = entries.at(-1).isIntersecting;
    sync();
  });
  viewport.observe(container);
  function watchResolution() {
    matchMedia(`(resolution: ${window.devicePixelRatio}dppx)`).addEventListener(
      "change",
      () => {
        watchResolution();
        sync();
      },
      { once: true, signal },
    );
  }
  watchResolution();
  const visibility = new MutationObserver(sync);
  visibility.observe(container, {
    attributes: true,
    attributeFilter: ["hidden"],
  });
  document.addEventListener("visibilitychange", sync, { signal });

  function dispose() {
    if (signal.aborted) return;
    controller.abort();
    release();
    resize.disconnect();
    viewport.disconnect();
    visibility.disconnect();
    socket.close();
    surface.remove();
    generation++;
    pending = undefined;
  }

  function fail(message) {
    dispose();
    const notice = document.createElement("section");
    notice.style.cssText =
      "display:grid;place-content:center;gap:12px;height:100%;padding:24px;color:#0f182c;font:16px/1.5 Helvetica Neue,Arial,sans-serif";
    const link = document.createElement("a");
    link.href = source;
    link.target = "_blank";
    link.rel = "noopener noreferrer";
    link.style.color = "#2f5dbd";
    link.textContent = "Open " + new URL(source).hostname + " in a new tab";
    notice.append(message, link);
    container.replaceChildren(notice);
  }

  async function paint(frame) {
    decoding = true;
    const at = generation;
    try {
      const bitmap = await createImageBitmap(frame);
      if (at === generation) {
        if (pixelRatio !== window.devicePixelRatio) sync();
        if (surface.width !== bitmap.width) surface.width = bitmap.width;
        if (surface.height !== bitmap.height) surface.height = bitmap.height;
        if ("transferFromImageBitmap" in context)
          context.transferFromImageBitmap(bitmap);
        else context.drawImage(bitmap, 0, 0);
      }
      bitmap.close();
    } catch (error) {
      if (!signal.aborted)
        console.error("Failed to decode Chromium frame", error);
    } finally {
      decoding = false;
      if (pending) {
        const next = pending;
        pending = undefined;
        void paint(next);
      }
    }
  }

  socket.addEventListener("open", sync, { signal });
  socket.addEventListener(
    "close",
    () => fail("The local browser session ended."),
    { signal },
  );
  socket.addEventListener(
    "message",
    ({ data }) => {
      if (typeof data === "string") {
        const message = JSON.parse(data);
        if (message.type === "error") fail(message.message);
        if (message.type === "title")
          surface.setAttribute("aria-label", message.title);
      } else if (visible) {
        if (decoding) pending = data;
        else void paint(data);
      }
    },
    { signal },
  );
  return dispose;
}
