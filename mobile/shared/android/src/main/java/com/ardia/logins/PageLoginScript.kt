package com.ardia.logins

import android.webkit.WebView
import androidx.webkit.JavaScriptReplyProxy
import androidx.webkit.Navigation
import androidx.webkit.NavigationListener
import androidx.webkit.WebMessageCompat
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature

object PageLoginScript {
    class Installed(val navigationListener: Boolean)

    fun install(web: WebView, attached: () -> Boolean, heard: (String?, String, Boolean, JavaScriptReplyProxy) -> Unit, navigated: (started: Boolean) -> Unit, committed: () -> Unit): Installed? = runCatching {
        val world = WebViewCompat.getExecutionWorld(web, WORLD)
        WebViewCompat.addWebMessageListener(web, BRIDGE, setOf("*"), world) { _, message, origin, isMainFrame, reply ->
            if (!attached() || message.type != WebMessageCompat.TYPE_STRING) return@addWebMessageListener
            heard(message.data, origin.toString(), isMainFrame, reply)
        }
        WebViewCompat.addJavaScriptOnEvent(web, script, WebViewCompat.INJECTION_EVENT_DOCUMENT_START, setOf("*"), world)
        val listens = WebViewFeature.isFeatureSupported(WebViewFeature.NAVIGATION_LISTENER)
        if (listens) {
            WebViewCompat.addNavigationListener(web, object : NavigationListener {
                override fun onNavigationStarted(navigation: Navigation) {
                    if (attached() && !navigation.isSameDocument) navigated(true)
                }

                override fun onNavigationRedirected(navigation: Navigation) {
                    if (attached() && !navigation.isSameDocument) navigated(true)
                }

                override fun onNavigationCompleted(navigation: Navigation) {
                    if (!attached() || navigation.isSameDocument) return
                    navigated(false)
                    if (navigation.didCommit() && !navigation.didCommitErrorPage()) committed()
                }
            })
        }
        Installed(listens)
    }.getOrNull()

    const val WORLD = "ardia-logins"
    const val BRIDGE = "ardiaLogins"
    private const val LONGEST_PASSWORD_BYTES = LoginSubmits.LONGEST_PASSWORD_BYTES
    private const val SUBMIT = LoginSubmits.SUBMIT
    private const val GONE = LoginSubmits.GONE
    private const val HELLO = LoginSubmits.HELLO
    private const val ARM = LoginSubmits.ARM
    private const val DISARM = LoginSubmits.DISARM
    private const val LONGEST_USERNAME = LoginRows.LONGEST_USERNAME_BYTES
    private const val SAME_SUBMIT_MILLIS = 2_000

    val script: String = """
(() => {
  if (window !== window.top || location.protocol !== "https:" || globalThis.__ardiaLoginFields) return;
  const bridge = globalThis.$BRIDGE;
  if (!bridge || typeof bridge.postMessage !== "function" || typeof bridge.addEventListener !== "function" || typeof WeakRef !== "function") return;
  globalThis.__ardiaLoginFields = true;
  const send = (message) => {
    try {
      bridge.postMessage(message);
    } catch (error) {}
  };
  const mint = () => {
    const bytes = new Uint8Array(16);
    crypto.getRandomValues(bytes);
    return Array.from(bytes, (b) => (b < 16 ? "0" : "") + b.toString(16)).join("");
  };
  const token = mint();
  const page = document;
  const valueOf = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value");
  const visible = (el) => !!el && el.isConnected && !el.disabled && !el.readOnly && el.getClientRects().length > 0;
  const autocompleteTokens = (el) => (el.getAttribute("autocomplete") || "").toLowerCase().split(/\s+/);
  const oneTimeCode = (el) => autocompleteTokens(el).includes("one-time-code");
  const isCurrentPassword = (el) => !!el && el.tagName === "INPUT" && el.type === "password" && !autocompleteTokens(el).includes("new-password") && !oneTimeCode(el);
  const passwordIn = (root) => Array.from((root || document).querySelectorAll("input[type=password]")).find((el) => visible(el) && isCurrentPassword(el)) || null;
  const TEXT_LIKE = ["text", "email", "tel"];
  const isTextLike = (el) => !!el && el.tagName === "INPUT" && TEXT_LIKE.includes(el.type);
  const IDENTIFIER_HINT = /^(?:user(?:name)?|login|email|identifier|account)$/i;
  const isLoginIdentifier = (el) => {
    if (!visible(el) || !isTextLike(el) || oneTimeCode(el)) return false;
    const tokens = autocompleteTokens(el);
    if (tokens.includes("new-password")) return false;
    if (el.type === "email") return true;
    if (tokens.some((token) => token === "username" || token === "email" || token === "webauthn")) return true;
    const name = el.getAttribute("name") || "";
    const id = el.getAttribute("id") || "";
    return IDENTIFIER_HINT.test(name) || IDENTIFIER_HINT.test(id);
  };
  const sameFormInputs = (el) => Array.from((el.form || document).querySelectorAll("input")).filter((input) => input.form === el.form);
  const usernameFor = (password) => {
    const scope = password.form || document;
    const fields = Array.from(scope.querySelectorAll("input")).filter((el) => visible(el) && isTextLike(el));
    return fields.filter((el) => el.compareDocumentPosition(password) & Node.DOCUMENT_POSITION_FOLLOWING).pop() || null;
  };
  const loginField = (el) => {
    if (!el || el.tagName !== "INPUT" || !visible(el)) return null;
    if (el.type === "password") return isCurrentPassword(el) ? { password: el, username: usernameFor(el), form: el.form, focused: el, usernameOnly: false } : null;
    const password = passwordIn(el.form || document);
    if (password) return usernameFor(password) === el ? { password, username: el, form: password.form, focused: el, usernameOnly: false } : null;
    const same = sameFormInputs(el);
    if (same.some((input) => input.type === "password" && visible(input))) return null;
    const usernames = same.filter((input) => visible(input) && isTextLike(input) && !oneTimeCode(input) && !autocompleteTokens(input).includes("new-password"));
    return usernames.length === 1 && usernames[0] === el && isLoginIdentifier(el) ? { password: null, username: el, form: el.form, focused: el, usernameOnly: true } : null;
  };
  const bound = new Map();
  const MOST_BOUND = 32;
  const weak = (el) => (el ? new WeakRef(el) : null);
  const bind = (found) => {
    const id = mint();
    if (bound.size >= MOST_BOUND) bound.delete(bound.keys().next().value);
    bound.set(id, { password: weak(found.password), username: weak(found.username), form: weak(found.form), focused: weak(found.focused), hasPassword: !!found.password, hasUsername: !!found.username, hasForm: !!found.form, usernameOnly: !!found.usernameOnly });
    return id;
  };
  const resolve = (id) => {
    const record = bound.get(id);
    if (!record) return null;
    const password = record.password ? record.password.deref() : null;
    const username = record.username ? record.username.deref() : null;
    const form = record.form ? record.form.deref() : null;
    const focused = record.focused.deref();
    if (!focused || (record.hasPassword && !password) || (record.hasUsername && !username) || (record.hasForm && !form)) return null;
    return { password, username, form, focused, usernameOnly: record.usernameOnly };
  };
  let active = null;
  let filling = false;
  const hide = () => {
    if (!active) return;
    active = null;
    send("loginField:hide");
  };
  addEventListener("focusin", (e) => {
    if (!e.isTrusted || filling) return;
    const found = loginField(e.target);
    if (!found) return hide();
    const id = bind(found);
    active = id;
    const report = found.usernameOnly ? { t: token, f: id, p: false, u: true } : { t: token, f: id, p: e.target === found.password };
    send("loginField:" + JSON.stringify(report));
  }, true);
  addEventListener("focusout", (e) => {
    if (!e.isTrusted || filling || !active) return;
    const record = resolve(active);
    if (record && e.target !== record.password && e.target !== record.username) return;
    setTimeout(() => {
      const now = document.activeElement;
      const current = active && resolve(active);
      if (active && (!current || !((current.password && now === current.password) || (current.username && now === current.username)))) hide();
    }, 0);
  }, true);
  addEventListener("pagehide", hide, true);
  const onScreen = (el) => !!el && el.isConnected && el.getClientRects().length > 0 && !["hidden", "collapse"].includes(getComputedStyle(el).visibility);
  const usable = (el) => onScreen(el) && !el.disabled;
  const elementsOf = Object.getOwnPropertyDescriptor(HTMLFormElement.prototype, "elements").get;
  const inputsOf = (form) => Array.from(elementsOf.call(form)).filter((el) => el instanceof HTMLInputElement);
  const scopeOf = (field) => (field.form ? inputsOf(field.form) : Array.from(document.querySelectorAll("input")).filter((el) => !el.form));
  const lonePassword = (inputs) => {
    const all = inputs.filter((el) => el.type === "password" && usable(el));
    return all.length === 1 && !oneTimeCode(all[0]) ? all[0] : null;
  };
  const savedUsernameFor = (password, inputs) => inputs.filter((el) => usable(el) && isTextLike(el) && !oneTimeCode(el) && el.compareDocumentPosition(password) & Node.DOCUMENT_POSITION_FOLLOWING).pop() || null;
  const encoder = new TextEncoder();
  let armed = false;
  const armedMessage = "$ARM" + JSON.stringify({ t: token });
  const disarmedMessage = "$DISARM" + JSON.stringify({ t: token });
  let askedToArm = false;
  const askToArm = () => {
    if (armed || askedToArm || document !== page || !document.querySelector("input[type=password]")) return;
    askedToArm = true;
    send("$HELLO" + JSON.stringify({ t: token }));
  };
  let lastSubmit = null;
  const submitted = (password) => {
    if (!armed || !password || password.tagName !== "INPUT" || password.type !== "password" || !usable(password) || oneTimeCode(password) || document !== page) return;
    const inputs = scopeOf(password);
    if (lonePassword(inputs) !== password) return;
    const user = savedUsernameFor(password, inputs);
    const p = valueOf.get.call(password);
    const u = user ? valueOf.get.call(user) : "";
    if (typeof p !== "string" || !p || encoder.encode(p).length > $LONGEST_PASSWORD_BYTES || typeof u !== "string" || u.length > $LONGEST_USERNAME) return;
    const now = Date.now();
    if (lastSubmit && lastSubmit.u === u && lastSubmit.p === p && now - lastSubmit.at < $SAME_SUBMIT_MILLIS) return;
    const id = mint();
    lastSubmit = { u, p, at: now };
    setTimeout(() => {
      if (lastSubmit && lastSubmit.at === now) lastSubmit = null;
    }, $SAME_SUBMIT_MILLIS);
    send("$SUBMIT" + JSON.stringify({ t: token, s: id, u, p }));
    const field = new WeakRef(password);
    let told = false;
    for (const wait of [1000, 2500, 5000]) {
      setTimeout(() => {
        if (told || onScreen(field.deref())) return;
        told = true;
        send("$GONE" + JSON.stringify({ t: token, s: id }));
      }, wait);
    }
  };
  addEventListener("focusin", (e) => {
    if (armed || !e.isTrusted || !(e.target instanceof HTMLInputElement)) return;
    if (lonePassword(scopeOf(e.target))) send("$HELLO" + JSON.stringify({ t: token }));
  }, true);
  let armCheck = 0;
  const watcher = new MutationObserver(() => {
    if (armed || askedToArm) return watcher.disconnect();
    if (armCheck) return;
    armCheck = setTimeout(() => {
      armCheck = 0;
      askToArm();
      if (armed || askedToArm) watcher.disconnect();
    }, 300);
  });
  const watch = () => {
    askToArm();
    if (!armed && !askedToArm && document.documentElement) watcher.observe(document.documentElement, { childList: true, subtree: true });
  };
  if (document.readyState === "loading") addEventListener("DOMContentLoaded", watch, { once: true });
  else watch();
  addEventListener("load", () => {
    if (!armed) {
      askedToArm = false;
      askToArm();
    }
  }, { once: true });
  addEventListener("submit", (e) => {
    if (!e.isTrusted || !(e.target instanceof HTMLFormElement)) return;
    submitted(lonePassword(inputsOf(e.target)));
  }, true);
  addEventListener("keydown", (e) => {
    if (!e.isTrusted || e.key !== "Enter" || e.isComposing) return;
    const el = e.target;
    if (el && el.tagName === "INPUT" && el.type === "password") submitted(el);
  }, true);
  addEventListener("click", (e) => {
    if (!e.isTrusted || !e.target || typeof e.target.closest !== "function") return;
    const control = e.target.closest("button, input[type=submit]");
    if (!control || control.type !== "submit" || !control.form) return;
    submitted(lonePassword(inputsOf(control.form)));
  }, true);
  const stillTheBoundField = (found, expectUsernameOnly) => {
    if (!found || document !== page || !!found.usernameOnly !== expectUsernameOnly) return false;
    const { password, username, form, focused } = found;
    const now = document.activeElement;
    if (expectUsernameOnly) {
      if (password || !username || !username.isConnected || username.ownerDocument !== page || username.form !== form || !isLoginIdentifier(username)) return false;
      if (sameFormInputs(username).some((input) => input.type === "password" && visible(input))) return false;
      return !!now && (now === focused || now === username);
    }
    if (!password || !password.isConnected || password.ownerDocument !== page || !isCurrentPassword(password) || !visible(password) || password.form !== form) return false;
    if (username && (!username.isConnected || username.ownerDocument !== page || username.form !== form || !isTextLike(username) || !visible(username))) return false;
    return !!now && (now === focused || now === password || now === username);
  };
  const announce = (el) => {
    el.dispatchEvent(new Event("input", { bubbles: true }));
    el.dispatchEvent(new Event("change", { bubbles: true }));
  };
  bridge.addEventListener("message", (event) => {
    const data = event && event.data;
    if (data === armedMessage) {
      armed = true;
      return;
    }
    if (data === disarmedMessage) {
      armed = false;
      lastSubmit = null;
      return;
    }
    const isUsernameFill = typeof data === "string" && data.slice(0, 18) === "loginFillUsername:";
    const isPasswordFill = typeof data === "string" && data.slice(0, 10) === "loginFill:";
    if (!isPasswordFill && !isUsernameFill) return;
    let fill = null;
    try {
      fill = JSON.parse(data.slice(isUsernameFill ? 18 : 10));
    } catch (error) {
      return;
    }
    if (isUsernameFill) {
      if (!fill || fill.t !== token || typeof fill.f !== "string" || typeof fill.u !== "string" || !fill.u) return;
    } else {
      if (!fill || fill.t !== token || typeof fill.f !== "string" || typeof fill.p !== "string" || !fill.p || typeof fill.u !== "string") return;
    }
    const id = fill.f;
    let wrote = false;
    filling = true;
    try {
      const found = resolve(id);
      bound.delete(id);
      if (stillTheBoundField(found, isUsernameFill)) {
        if (isUsernameFill) {
          valueOf.set.call(found.username, fill.u);
          announce(found.username);
          wrote = true;
        } else {
          const writeUsername = !!(found.username && fill.u);
          if (writeUsername) valueOf.set.call(found.username, fill.u);
          valueOf.set.call(found.password, fill.p);
          fill.p = "";
          if (writeUsername) announce(found.username);
          announce(found.password);
          wrote = true;
        }
      }
    } catch (error) {
    } finally {
      if (typeof fill.p === "string") fill.p = "";
      filling = false;
      send((wrote ? "loginFilled:" : "loginFillRefused:") + JSON.stringify({ t: token, f: id }));
    }
  });
})();
""".trim()

    val hasLoginFormScript: String = """
(() => {
  const onScreen = (el) => !!el && el.isConnected && el.getClientRects().length > 0 && !["hidden", "collapse"].includes(getComputedStyle(el).visibility);
  const oneTimeCode = (el) => (el.getAttribute("autocomplete") || "").toLowerCase().split(/\s+/).includes("one-time-code");
  return Array.from(document.querySelectorAll("input[type=password]")).some((el) => onScreen(el) && !oneTimeCode(el));
})();
""".trim()
}
