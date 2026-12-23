(() => {
  if (window.top !== window || globalThis.__cloudVaultAutofill) return;
  Object.defineProperty(globalThis, "__cloudVaultAutofill", { value: true });

  const valueSetter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set;
  const ORIGIN = location.origin;
  const USER_TYPES = new Set(["text", "email", "tel", ""]);
  const USERNAME_HINT = /\b(user(?:name)?|email|login|account|identifier)\b/i;
  const FIELD_TAGS = new Set(["INPUT", "TEXTAREA", "SELECT"]);
  const EMBEDDED_TAGS = new Set(["IFRAME", "FRAME", "OBJECT", "EMBED"]);
  let host = null;
  let root = null;
  let anchor = null;
  let lastCaptured = "";
  let generation = 0;
  let offers = 0;
  let offer = null;

  const ask = (message) => chrome.runtime.sendMessage(message).catch(() => ({ ok: false }));

  const samePage = () => location.origin === ORIGIN && document.visibilityState === "visible" && document.hasFocus();

  const visible = (input) => {
    const box = input.getBoundingClientRect();
    const style = getComputedStyle(input);
    const shown = typeof input.checkVisibility !== "function" || input.checkVisibility({ opacityProperty: true, visibilityProperty: true, contentVisibilityAuto: true });
    return shown && box.width > 1 && box.height > 1 && style.visibility !== "hidden" && style.display !== "none" && Number(style.opacity) > 0.1 && !input.disabled && !input.readOnly;
  };

  const passwordsIn = (scope) => [...scope.querySelectorAll("input[type=password]")].filter(visible);

  const usernameFor = (password, scope = password.form || document) => {
    const inputs = [...scope.querySelectorAll("input")].filter((input) => visible(input) && (password.form ? input.form === password.form : !input.form));
    const at = inputs.indexOf(password);
    for (let index = at - 1; index >= 0; index--) {
      const input = inputs[index];
      if (USER_TYPES.has(input.type) && input.autocomplete !== "one-time-code") return input;
    }
    return null;
  };

  const safeFormAction = (form) => {
    if (!form) return true;
    const raw =
      typeof form.getAttribute === "function"
        ? form.getAttribute("action")
        : typeof form.action === "string"
          ? form.action
          : null;
    if (raw === null || raw === undefined) return true;
    const trimmed = String(raw).trim();
    if (!trimmed) return true;
    try {
      const base = typeof location.href === "string" && location.href ? location.href : `${ORIGIN}/`;
      const resolved = new URL(trimmed, base);
      return (resolved.protocol === "https:" || resolved.protocol === "http:") && resolved.origin === ORIGIN;
    } catch {
      return false;
    }
  };

  const codeField = (scope = document) =>
    [...scope.querySelectorAll('input[autocomplete="one-time-code"]')].find(
      (input) => visible(input) && (scope === document ? !input.form : input.form === scope),
    ) || null;

  const planFor = (field) => {
    if (field) {
      if (!visible(field)) return null;
      const form = field.form || null;
      if (!safeFormAction(form)) return null;
      if (field.autocomplete === "one-time-code") {
        return { generation, field, form, username: null, password: null, code: field, codeOnly: true };
      }
      let password = null;
      if (field.type === "password") {
        password = field;
      } else if (form) {
        password = passwordsIn(form)[0] || null;
      } else {
        password = passwordsIn(document).find((input) => !input.form && usernameFor(input) === field) || null;
      }
      const username = password ? usernameFor(password) : null;
      if (!password && !(USER_TYPES.has(field.type) && isClearUsername(field))) return null;
      return { generation, field, form, username, password, code: codeField(form || document), codeOnly: false };
    }
    const active = document.activeElement;
    if (active && EMBEDDED_TAGS.has(active.tagName)) return null;
    const passwords = passwordsIn(document).filter((input) => safeFormAction(input.form || null));
    if (passwords.length === 1) {
      const password = passwords[0];
      const form = password.form || null;
      return { generation, field: null, form, username: usernameFor(password), password, code: codeField(form || document), codeOnly: false };
    }
    if (passwords.length === 0) {
      const codes = [...document.querySelectorAll('input[autocomplete="one-time-code"]')].filter(
        (input) => visible(input) && safeFormAction(input.form || null),
      );
      if (codes.length === 1) {
        const code = codes[0];
        return { generation, field: null, form: code.form || null, username: null, password: null, code, codeOnly: true };
      }
    }
    return null;
  };

  const fieldLike = (element) => !!element && (FIELD_TAGS.has(element.tagName) || element.isContentEditable === true);

  const intact = (plan) => {
    if (!plan || plan.generation !== generation) return false;
    if (!safeFormAction(plan.form)) return false;
    const fields = [plan.field, plan.username, plan.password, plan.codeOnly ? plan.code : null].filter(Boolean);
    if (fields.length === 0) return false;
    if (!fields.every((input) => input.isConnected && visible(input) && (input.form || null) === plan.form)) return false;
    const active = document.activeElement;
    if (active && EMBEDDED_TAGS.has(active.tagName)) return false;
    if (!fieldLike(active) || fields.includes(active)) return true;
    return plan.form !== null && active.form === plan.form;
  };

  const setValue = (input, value) => {
    if (!input || typeof value !== "string") return;
    input.focus();
    valueSetter.call(input, value);
    input.dispatchEvent(new Event("input", { bubbles: true }));
    input.dispatchEvent(new Event("change", { bubbles: true }));
  };

  const fill = (answer, plan) => {
    if (!answer || answer.ok !== true || !samePage() || !intact(plan)) return;
    if (plan.password) {
      setValue(plan.username, answer.username);
      setValue(plan.password, answer.password);
    } else if (!plan.codeOnly) {
      setValue(plan.field, answer.username);
    }
    if (answer.totp && plan.code && plan.code.isConnected && visible(plan.code)) setValue(plan.code, answer.totp);
    hide();
  };

  const hide = () => {
    generation++;
    if (host) host.remove();
    host = null;
    root = null;
  };

  const button = (label, onPick) => {
    const item = document.createElement("button");
    item.type = "button";
    item.textContent = label;
    item.addEventListener("click", (event) => {
      if (!event.isTrusted) return;
      event.preventDefault();
      event.stopPropagation();
      onPick();
    });
    return item;
  };

  const show = (input) => {
    hide();
    anchor = input;
    host = document.createElement("cloud-vault-key");
    root = host.attachShadow({ mode: "closed" });
    const box = input.getBoundingClientRect();
    const style = document.createElement("style");
    style.textContent =
      ":host{all:initial}div{position:fixed;z-index:2147483647;display:flex;flex-direction:column;gap:2px;padding:4px;border-radius:8px;background:Canvas;color:CanvasText;box-shadow:0 4px 16px rgba(0,0,0,.25);font:12px system-ui}button{all:unset;cursor:pointer;padding:4px 8px;border-radius:6px}button:hover{background:Highlight;color:HighlightText}";
    const panel = document.createElement("div");
    panel.style.left = `${Math.max(0, box.right - 28)}px`;
    panel.style.top = `${box.top + 2}px`;
    panel.append(
      button("🔑", async () => {
        const answer = await ask({ type: "query" });
        panel.textContent = "";
        if (!answer || answer.ok !== true || answer.candidates.length === 0) {
          panel.append(button(answer && answer.reason ? answer.reason : "No saved logins for this site", hide));
          return;
        }
        for (const candidate of answer.candidates.slice(0, 8)) {
          panel.append(
            button(candidate.username || candidate.title, async () => {
              const plan = planFor(input);
              fill(await ask({ type: "fill", itemId: candidate.id }), plan);
            }),
          );
        }
      }),
    );
    root.append(style, panel);
    document.documentElement.append(host);
  };

  document.addEventListener(
    "focusin",
    (event) => {
      const input = event.target;
      if (!(input instanceof HTMLInputElement) || !event.isTrusted) return;
      if (input.type === "password" || (USER_TYPES.has(input.type) && passwordsIn(input.form || document).length > 0)) show(input);
    },
    true,
  );

  document.addEventListener(
    "mousedown",
    (event) => {
      if (host && event.target !== host && event.target !== anchor) hide();
    },
    true,
  );

  const edited = new WeakSet();
  document.addEventListener(
    "input",
    (event) => {
      if (event.isTrusted && event.target instanceof HTMLInputElement && event.target.type === "password") {
        edited.add(event.target);
      }
    },
    true,
  );

  const formlessGroup = (target) => {
    let node = target ? target.parentElement : null;
    while (node) {
      const atRoot = node === document.body || node === document.documentElement;
      const matches = passwordsIn(node).filter(
        (input) => input.value && edited.has(input) && !input.form && (!atRoot || input.parentElement === node),
      );
      if (matches.length === 1 || (matches.length > 1 && matches.every((input) => input.value === matches[0].value))) {
        return { scope: node, password: matches[0] };
      }
      if (matches.length > 1 || atRoot) return null;
      node = node.parentElement;
    }
    return null;
  };

  const isClearUsername = (input) => {
    if (input.type === "email") return true;
    const ac = (input.autocomplete || "").toLowerCase();
    if (ac === "username" || ac === "email") return true;
    const hint = `${input.name || ""} ${input.id || ""} ${input.placeholder || ""} ${(typeof input.getAttribute === "function" && input.getAttribute("aria-label")) || ""}`;
    return USERNAME_HINT.test(hint);
  };

  const formlessUsername = (password, startScope) => {
    const direct = usernameFor(password, startScope);
    if (direct) return direct;
    let node = startScope;
    while (node && node !== document.body && node !== document.documentElement) {
      const parent = node.parentElement;
      if (!parent || parent === document.body || parent === document.documentElement) return null;
      const others = passwordsIn(parent).filter(
        (input) => !input.form && input !== password && !(edited.has(input) && input.value === password.value),
      );
      if (others.length > 0) return null;
      const found = usernameFor(password, parent);
      if (found) return isClearUsername(found) ? found : null;
      node = parent;
    }
    return null;
  };

  const capture = (form, target = null) => {
    let password = null;
    let username = null;
    if (form) {
      password = passwordsIn(form).find((input) => input.value && edited.has(input)) || null;
      username = password ? usernameFor(password, form) : null;
    } else {
      const group = formlessGroup(target);
      if (!group) return;
      password = group.password;
      username = formlessUsername(password, group.scope);
    }
    if (!password) return;
    const user = username ? username.value : "";
    const key = `${user}\0${password.value}`;
    if (key === lastCaptured) return;
    lastCaptured = key;
    ask({ type: "capture", username: user, password: password.value });
  };

  document.addEventListener(
    "submit",
    (event) => {
      if (event.isTrusted && event.target instanceof HTMLFormElement) capture(event.target);
    },
    true,
  );

  document.addEventListener(
    "click",
    (event) => {
      const target = event.target instanceof Element ? event.target.closest('button,input[type="submit"],input[type="button"]') : null;
      if (!event.isTrusted || !target || target.type === "reset") return;
      capture(target.form || target.closest("form"), target);
    },
    true,
  );

  chrome.runtime.onMessage.addListener((message, sender, sendResponse) => {
    if (sender.id !== chrome.runtime.id || !message) return;
    if (message.type === "identify") {
      const field = document.activeElement instanceof HTMLInputElement ? document.activeElement : null;
      const plan = planFor(field);
      if (!plan) {
        offer = null;
        sendResponse({ origin: location.origin, request: null });
        return;
      }
      offer = { request: ++offers, field, plan };
      sendResponse({ origin: location.origin, request: offer.request });
      return;
    }
    if (message.type !== "fill" || message.expectOrigin !== location.origin) return;
    const pending = offer;
    if (!pending || !pending.plan || message.request !== pending.request) return;
    offer = null;
    if (pending.field && document.activeElement !== pending.field) return;
    fill({ ok: true, username: message.username, password: message.password, totp: message.totp }, pending.plan);
  });
})();
