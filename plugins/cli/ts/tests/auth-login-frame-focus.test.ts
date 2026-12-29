import { describe, expect, test } from "bun:test";
import "./libc-loaded.ts";
import { loginHooks, typeInto } from "../src/browse/auth/vault.ts";
import { Input, installInput } from "../src/browse/input/input.ts";
import { Element } from "../src/browse/state/page.ts";
import { cleanup, rig } from "./m3/capture-helpers.ts";

installInput();

describe("auth login autofocused background frame focus", () => {
  test("typeInto clicks an autofocused password field when document.hasFocus() is false and validates guard before clearing", async () => {
    let hasFocus = false;
    let typed = "";
    const counts = { keydown: 0, keyup: 0 };
    const clicks: Element[] = [];
    const built = rig((method, params) => {
      if (method === "Page.getFrameTree") {
        return { frameTree: { frame: { id: "F1", loaderId: "L1", url: "https://login.example/", securityOrigin: "https://login.example", name: "" } } };
      }
      if (method === "Page.createIsolatedWorld") return { executionContextId: 1 };
      if (method === "Runtime.evaluate") return { result: { objectId: "world-1" } };
      if (method === "DOM.focus" || method === "DOM.scrollIntoViewIfNeeded") return {};
      if (method === "Input.dispatchKeyEvent") {
        if (params["type"] === "keyDown" || params["type"] === "rawKeyDown") {
          counts.keydown += 1;
          if (typeof params["text"] === "string") typed += params["text"];
        }
        if (params["type"] === "keyUp") counts.keyup += 1;
        return {};
      }
      if (method === "Runtime.callFunctionOn") {
        const fn = String(params["functionDeclaration"] ?? "");
        if (fn.includes("ardiaBrowse.info")) {
          return { result: { value: { focused: true, value: "", tag: "input", type: "password" } } };
        }
        if (fn.includes("document.hasFocus")) {
          return { result: { value: { origin: "https://login.example", own: "https://login.example", focus: hasFocus, crossed: false } } };
        }
        if (fn.includes("ardiaBrowseInputWatch")) return { result: { value: { ...counts } } };
        return { result: { value: true } };
      }
      return {};
    });
    const prevClick = loginHooks.actions.click;
    loginHooks.actions.click = async (_page, el) => {
      clicks.push(el);
      hasFocus = true;
    };
    try {
      const page = await built.state.page();
      page.takesInput = async () => true;
      await page.refreshFrames(true);
      const frame = page.mainFrame as string;
      new Input(page);
      const el = new Element(frame, "obj-1", 1, "#password");
      let guardCalls = 0;
      await typeInto(page, el, frame, "ab", false, async () => {
        guardCalls += 1;
        if (!hasFocus) throw new Error("frame did not gain focus");
      });
      expect(clicks).toHaveLength(1);
      expect(guardCalls).toBeGreaterThanOrEqual(3);
      expect(typed).toBe("ab");
    } finally {
      loginHooks.actions.click = prevClick;
      cleanup();
    }
  });

  test("typeInto stops before clearField if guard rejects after fallback click", async () => {
    let keyEvents = 0;
    const built = rig((method) => {
      if (method === "Page.getFrameTree") {
        return { frameTree: { frame: { id: "F1", loaderId: "L1", url: "https://login.example/", securityOrigin: "https://login.example", name: "" } } };
      }
      if (method === "Page.createIsolatedWorld") return { executionContextId: 1 };
      if (method === "Runtime.evaluate") return { result: { objectId: "world-1" } };
      if (method === "DOM.focus" || method === "DOM.scrollIntoViewIfNeeded") return {};
      if (method === "Input.dispatchKeyEvent") {
        keyEvents += 1;
        return {};
      }
      if (method === "Runtime.callFunctionOn") {
        return { result: { value: { focused: true, value: "existing", tag: "input", type: "password", origin: "https://login.example", own: "https://login.example", focus: false, crossed: false } } };
      }
      return {};
    });
    const prevClick = loginHooks.actions.click;
    loginHooks.actions.click = async () => {};
    try {
      const page = await built.state.page();
      page.takesInput = async () => true;
      await page.refreshFrames(true);
      const frame = page.mainFrame as string;
      new Input(page);
      const el = new Element(frame, "obj-1", 1, "#password");
      await expect(
        typeInto(page, el, frame, "ab", false, async () => {
          throw new Error("navigated-after-click");
        }),
      ).rejects.toThrow("navigated-after-click");
      expect(keyEvents).toBe(0);
    } finally {
      loginHooks.actions.click = prevClick;
      cleanup();
    }
  });
});
