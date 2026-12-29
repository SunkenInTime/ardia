document.documentElement.dataset.kitchenSinkInjected = "true";

globalThis.ardiaPluginBridge?.send("script-loaded", { host: location.host, at: Date.now() });
