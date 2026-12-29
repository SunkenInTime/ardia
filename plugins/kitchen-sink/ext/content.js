const bridge = globalThis.ardiaPluginBridge;

bridge
  .request("page-seen", { title: document.title, host: location.host })
  .then((answer) => {
    const badge = document.createElement("div");
    badge.className = "kitchen-sink-badge";
    badge.textContent = String(answer && answer.label ? answer.label : "Kitchen Sink");
    document.documentElement.appendChild(badge);
  })
  .catch(() => {});

bridge.on("highlight", (payload) => {
  document.documentElement.dataset.kitchenSink = String(payload && payload.color ? payload.color : "on");
});
