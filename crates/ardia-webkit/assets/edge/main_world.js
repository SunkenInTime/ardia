(() => {
  try {
    delete window.chrome.webview;
  } catch {}
  const listen = EventTarget.prototype.addEventListener;
  const capture = window.MediaDevices?.prototype;
  const captured = new Set();
  if (typeof capture?.getUserMedia === "function") {
    capture.getUserMedia = new Proxy(capture.getUserMedia, {
      apply(target, self, args) {
        const asked = Reflect.apply(target, self, args);
        asked.then(
          (stream) => stream.getTracks().forEach((track) => captured.add(new WeakRef(track))),
          () => {},
        );
        return asked;
      },
    });
  }
  listen.call(document, "ardia:stop-capture", (event) => {
    const kind = event.detail === "camera" ? "video" : "audio";
    for (const held of captured) {
      const track = held.deref();
      if (track && track.kind !== kind) continue;
      captured.delete(held);
      if (!track || track.readyState === "ended") continue;
      track.stop();
      track.dispatchEvent(new Event("ended"));
    }
  });
  const floating = window.DocumentPictureInPicture?.prototype;
  const request = floating?.requestWindow;
  if (typeof request !== "function") return;
  const { apply } = Reflect;
  const dispatch = EventTarget.prototype.dispatchEvent;
  const Told = CustomEvent;
  const doc = document;
  floating.requestWindow = new Proxy(request, {
    apply(target, self, args) {
      const detail = `${Number(args[0]?.width) || 0}x${Number(args[0]?.height) || 0}`;
      apply(dispatch, doc, [new Told("ardia:floating-window", { detail })]);
      return apply(target, self, args);
    },
  });
})();
