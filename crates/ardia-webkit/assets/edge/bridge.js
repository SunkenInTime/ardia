(() => {
  if (window.webkit) return;
  const send = globalThis.ardiaPost;
  if (typeof send !== "function") return;
  const isTop = window === window.top;
  const handler = (name) => ({
    postMessage(body) {
      let value = body;
      if (typeof body === "string") {
        try {
          value = JSON.parse(body);
        } catch {
          return;
        }
      }
      send(JSON.stringify({ to: name, body: value, top: isTop, origin: self.origin }));
    },
  });
  window.webkit = { messageHandlers: { ardia: handler("ardia"), ardiaAutofill: handler("ardiaAutofill") } };
})();
