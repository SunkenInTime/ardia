(() => {
  try {
    delete window.chrome.webview;
  } catch {}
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
