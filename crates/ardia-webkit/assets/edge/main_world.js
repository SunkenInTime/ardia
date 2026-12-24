(() => {
  try {
    delete window.chrome.webview;
  } catch {}
  const listen = EventTarget.prototype.addEventListener;
  const media = window.HTMLMediaElement?.prototype;
  if (typeof media?.play === "function") {
    const { play, pause } = media;
    const call = Reflect.apply;
    const Refusal = DOMException;
    const refuse = Promise.reject.bind(Promise);
    const now = performance.now.bind(performance);
    const active = Object.getOwnPropertyDescriptor(window.UserActivation?.prototype ?? {}, "isActive")?.get;
    const activation = navigator.userActivation;
    const SETTLED_MS = 1000;
    let quiet = false;
    let used = false;
    const noteUse = (event) => {
      if (!event.isTrusted || (event.type === "keydown" && (event.key === "Escape" || event.metaKey))) return;
      used = true;
    };
    for (const type of ["pointerdown", "keydown"]) listen.call(window, type, noteUse, true);
    const started = now();
    const asked = () => used || (!!active && now() - started > SETTLED_MS && call(active, activation, []));
    const playing = new Set();
    listen.call(document, "play", (event) => {
      if (!(event.target instanceof HTMLMediaElement)) return;
      if (quiet && !asked()) call(pause, event.target, []);
      else playing.add(event.target);
    }, true);
    listen.call(document, "pause", (event) => playing.delete(event.target), true);
    media.play = new Proxy(play, {
      apply(target, self, args) {
        if (quiet && self instanceof HTMLMediaElement && !asked()) {
          return refuse(new Refusal("play() failed because the user didn't interact with the document first.", "NotAllowedError"));
        }
        return call(target, self, args);
      },
    });
    listen.call(document, "ardia:quiet", () => {
      quiet = true;
      if (!asked()) for (const held of playing) call(pause, held, []);
    });
  }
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
