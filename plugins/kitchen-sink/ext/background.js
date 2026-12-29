const bridge = globalThis.ardiaPluginBridge;

bridge.on("ping", (payload) => {
  bridge.send("pong", { at: Date.now(), echo: payload });
});

chrome.tabs.onActivated.addListener(() => {
  bridge.send("tab-switched", { at: Date.now() });
});

bridge.send("hello", { from: "background", version: chrome.runtime.getManifest().version });
