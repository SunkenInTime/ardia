(async () => {
  const isTop = window.top === window;
  if (!isTop && !/trustarc|truste|consent|cmp|privacy|cookie|usercentrics|didomi|onetrust|cookiebot|sourcepoint|sp-prod|message_id=|fundingchoices|cookielaw|evidon/i.test(location.hostname + location.pathname + location.search)) return;

  const visible = (el) => !!el && el.isConnected && (el.offsetWidth > 0 || el.offsetHeight > 0 || el.getClientRects().length > 0);
  const usable = (el) => !!el && el.isConnected && !el.disabled;
  const click = (el) => { if (!usable(el)) return false; el.click(); return true; };
  const first = (root, selectors) => {
    for (const s of selectors) for (const el of root.querySelectorAll(s)) if (usable(el) && visible(el)) return el;
    for (const s of selectors) for (const el of root.querySelectorAll(s)) if (usable(el)) return el;
    return null;
  };
  const hide = (selectors) => {
    for (const s of selectors) for (const el of document.querySelectorAll(s)) el.style.setProperty("display", "none", "important");
  };
  const lockedBy = (classes) => classes.length > 0 && [document.documentElement, document.body].some((el) => el && classes.some((c) => el.classList.contains(c)));
  const releaseLock = (classes) => {
    for (const el of [document.documentElement, document.body]) {
      if (!el) continue;
      el.classList.remove(...classes);
      if (getComputedStyle(el).overflow === "hidden") el.style.setProperty("overflow", "auto", "important");
    }
  };
  const unlockScroll = () => {
    for (const el of [document.documentElement, document.body]) {
      if (!el) continue;
      el.classList.remove("didomi-popup-open", "qc-cmp-ui-showing", "sp-message-open", "cmp-open", "ot-overflow-hidden", "cookie-consent-open", "modal-open");
      if (getComputedStyle(el).overflow === "hidden") el.style.setProperty("overflow", "auto", "important");
      if (getComputedStyle(el).position === "fixed" && el === document.body) el.style.setProperty("position", "static", "important");
    }
  };

  const inShadow = (hostSelector, selectors) => {
    for (const host of document.querySelectorAll(hostSelector)) {
      const found = host.shadowRoot && first(host.shadowRoot, selectors);
      if (found) return found;
    }
    return null;
  };
  const simple = (bannerSelector, rejectSelectors, leftovers, locks) => ({
    detect: () => document.querySelector(bannerSelector),
    reject: () => click(first(document, rejectSelectors)),
    leftovers: leftovers || [bannerSelector],
    locks,
  });

  const platforms = [
    {
      detect: () => document.getElementById("onetrust-banner-sdk") || document.getElementById("onetrust-consent-sdk"),
      reject: () => click(first(document, ["#onetrust-reject-all-handler", ".ot-pc-refuse-all-handler", "#onetrust-pc-sdk .ot-pc-refuse-all-handler"])),
      leftovers: ["#onetrust-banner-sdk", "#onetrust-consent-sdk .onetrust-pc-dark-filter"],
      locks: ["ot-overflow-hidden"],
    },
    {
      detect: () => document.getElementById("CybotCookiebotDialog"),
      reject: () => click(first(document, ["#CybotCookiebotDialogBodyButtonDecline", "#CybotCookiebotDialogBodyLevelButtonLevelOptinDeclineAll", "[data-cookiebanner=\"reject_button\"]"])),
      leftovers: ["#CybotCookiebotDialog", "#CybotCookiebotDialogBodyUnderlay"],
    },
    {
      detect: () => document.getElementById("didomi-host") || document.querySelector(".didomi-popup-container"),
      reject: () => click(first(document, ["#didomi-notice-disagree-button", ".didomi-continue-without-agreeing", "#didomi-popup button.didomi-components-button--secondary[aria-label*=\"isagree\"]"])),
      leftovers: ["#didomi-host", ".didomi-popup-backdrop"],
      locks: ["didomi-popup-open"],
    },
    {
      detect: () => document.querySelector(".qc-cmp2-container, #qc-cmp2-container"),
      reject: () => click(first(document, [".qc-cmp2-summary-buttons button[mode=\"secondary\"]", ".qc-cmp2-footer button[mode=\"secondary\"]"])),
      leftovers: [".qc-cmp2-container", "#qc-cmp2-container"],
      locks: ["qc-cmp-ui-showing"],
    },
    {
      detect: () => document.getElementById("truste-consent-track") || document.querySelector(".truste_box_overlay, #truste-consent-buttons") || /trustarc|truste/i.test(location.hostname) ? document.body : null,
      reject: () => click(first(document, ["#truste-consent-required", "#truste-consent-reject", ".rejectAll", "#rejectAll", "a.call[aria-label*=\"eject\"]"])),
      leftovers: ["#truste-consent-track", ".truste_box_overlay", ".truste_overlay"],
    },
    {
      detect: () => document.getElementById("usercentrics-root") || document.getElementById("usercentrics-cmp-ui"),
      reject: () => {
        for (const id of ["usercentrics-root", "usercentrics-cmp-ui"]) {
          const host = document.getElementById(id);
          const root = host && host.shadowRoot;
          if (root && click(first(root, ["button[data-testid=\"uc-deny-all-button\"]", "button#deny", "button.deny", "[data-action-type=\"deny\"]"]))) return true;
        }
        return false;
      },
      leftovers: ["#usercentrics-root", "#usercentrics-cmp-ui"],
    },
    {
      detect: () => isTop ? null : document.querySelector(".sp_choice_type_13, .sp_choice_type_15, .sp_choice_type_SAVE_AND_EXIT"),
      reject: () => click(first(document, [".sp_choice_type_13", ".sp_choice_type_15"])),
      leftovers: [],
    },
    {
      detect: () => isTop ? document.querySelector('[id^="sp_message_container_"]') : null,
      reject: () => {
        for (const el of document.querySelectorAll('[id^="sp_message_container_"]')) el.style.setProperty("display", "none", "important");
        return true;
      },
      leftovers: ['[id^="sp_message_container_"]'],
    },
    {
      detect: () => document.getElementById("fides-banner") || document.getElementById("fides-overlay"),
      reject: () => click(first(document, ["#fides-banner .fides-reject-all-button", ".fides-reject-all-button"])),
      leftovers: ["#fides-overlay", "#fides-banner-container", "#fides-banner"],
    },
    {
      detect: () => {
        if (!isTop || !/(^|\.)cnn\.com$/.test(location.hostname)) return null;
        const heading = [...document.querySelectorAll("h1, h2, h3, p, div")].find((el) => el.childElementCount === 0 && /^Legal Terms and Privacy$/i.test((el.textContent || "").trim()));
        let node = heading;
        while (node && node !== document.body && getComputedStyle(node).position !== "fixed") node = node.parentElement;
        return node && node !== document.body ? node : null;
      },
      reject: () => {
        const heading = [...document.querySelectorAll("h1, h2, h3, p, div")].find((el) => el.childElementCount === 0 && /^Legal Terms and Privacy$/i.test((el.textContent || "").trim()));
        for (let node = heading; node && node !== document.body; node = node.parentElement) {
          if (getComputedStyle(node).position === "fixed") node.style.setProperty("display", "none", "important");
        }
        return Boolean(heading);
      },
      leftovers: [],
    },
    {
      detect: () => document.getElementById("bbccookies") || document.querySelector(".gdpr-lmd-wall, .gdpr-lmd-banner"),
      reject: () => {
        for (const el of document.querySelectorAll("#bbccookies, .gdpr-lmd-wall, .gdpr-lmd-banner")) el.style.setProperty("display", "none", "important");
        return true;
      },
      leftovers: [],
    },
    {
      detect: () => /(^|\.)consent\.(google|youtube)\./.test(location.hostname) ? document.body : null,
      reject: () => {
        const input = document.querySelector("form input[name=\"set_eom\"][value=\"true\"]");
        const form = input && input.form;
        return click(form && form.querySelector("button, input[type=\"submit\"]"));
      },
      leftovers: [],
    },
    {
      detect: () => /(^|\.)google\.[a-z.]+$/.test(location.hostname) ? document.getElementById("W0wltc") : null,
      reject: () => click(document.getElementById("W0wltc")),
      leftovers: [],
    },
    {
      detect: () => document.getElementById("cmpbox") || document.getElementById("cmpwrapper"),
      reject: () => click(first(document, [".cmpboxbtnno", "#cmpbntnotxt", "a.cmpboxbtn.cmpboxbtnno"]) || inShadow("#cmpwrapper", [".cmpboxbtnno", "#cmpbntnotxt", "a.cmpboxbtn.cmpboxbtnno"])),
      leftovers: ["#cmpbox", "#cmpbox2", "#cmpwrapper"],
      locks: ["cmpboxBGLock"],
    },
    simple(".fc-consent-root", [".fc-cta-do-not-consent", ".fc-button.fc-cta-do-not-consent"], [".fc-consent-root", ".fc-dialog-overlay"]),
    simple(".cky-consent-container, .cky-modal", [".cky-btn-reject"], [".cky-consent-container", ".cky-overlay", ".cky-modal"]),
    simple("#cookie-law-info-bar", ["#cookie_action_close_header_reject", "[data-cli_action=\"reject\"]"], ["#cookie-law-info-bar", ".cli-modal-backdrop", "#cliSettingsPopup"]),
    simple("#cmplz-cookiebanner-container .cmplz-cookiebanner, .cmplz-cookiebanner", [".cmplz-btn.cmplz-deny", ".cmplz-deny"], [".cmplz-cookiebanner", "#cmplz-cookiebanner-container"]),
    simple(".osano-cm-window, .osano-cm-dialog", [".osano-cm-denyAll", ".osano-cm-deny"], [".osano-cm-dialog", ".osano-cm-window"]),
    simple("#iubenda-cs-banner", [".iubenda-cs-reject-btn"], ["#iubenda-cs-banner"], ["iubenda-cs-visible"]),
    simple("[data-tid=\"banner-decline\"]", ["button[data-tid=\"banner-decline\"]", "[data-tid=\"banner-decline\"]"], ["#termly-code-snippet-support"]),
    simple("#axeptio_overlay, .axeptio_widget", ["#axeptio_btn_dismiss", "button[aria-label*=\"ontinue without\"]"], ["#axeptio_overlay"]),
    simple("#cookiescript_injected", ["#cookiescript_reject"], ["#cookiescript_injected", "#cookiescript_injected_wrapper"]),
    simple(".ch2-container, .ch2-dialog", [".ch2-deny-all-btn", ".ch2-dialog-actions .ch2-btn-secondary"], [".ch2-container"]),
    simple(".klaro .cookie-notice, .klaro .cookie-modal", [".klaro .cn-decline", ".klaro .cm-btn-decline"], [".klaro .cookie-notice", ".klaro .cookie-modal"]),
    simple("[data-cookiefirst-widget], .cookiefirst-root", ["[data-cookiefirst-action=\"reject\"]"], [".cookiefirst-root"]),
    simple("#BorlabsCookieBox ._brlbs-block-content, #BorlabsCookieBox .brlbs-cmpnt-dialog", ["#BorlabsCookieBox ._brlbs-refuse-btn a", "#BorlabsCookieBox [data-cookie-refuse]", "#BorlabsCookieBox .brlbs-btn-accept-only-essential"], ["#BorlabsCookieBox"], ["borlabs-position-fix"]),
    simple("#cookie-notice", ["#cn-refuse-cookie"], ["#cookie-notice"]),
    simple("#moove_gdpr_cookie_info_bar", [".moove-gdpr-infobar-reject-btn"], ["#moove_gdpr_cookie_info_bar"], ["gdpr-infobar-visible"]),
    simple("#hs-eu-cookie-confirmation", ["#hs-eu-decline-button"], ["#hs-eu-cookie-confirmation"]),
    simple("#shopify-pc__banner", ["#shopify-pc__banner__btn-decline"], ["#shopify-pc__banner"]),
    simple("[data-hook=\"ccsu-banner-wrapper\"]", ["[data-hook=\"ccsu-banner-decline-all\"]"], ["[data-hook=\"ccsu-banner-wrapper\"]"]),
    simple(".sqs-cookie-banner-v2", [".sqs-cookie-banner-v2-deny"], [".sqs-cookie-banner-v2"]),
    simple("#ccc", ["#ccc-reject-settings", "#ccc-notify-reject"], ["#ccc", "#ccc-overlay"]),
    simple("#_evidon_banner, #_evidon-barrier-wrapper", ["#_evidon-decline-button", "#_evidon-barrier-declinebutton"], ["#_evidon_banner", "#_evidon-barrier-wrapper", "#evidon-banner-overlay"]),
    simple("#tarteaucitronRoot #tarteaucitronAlertBig", ["#tarteaucitronAllDenied2"], ["#tarteaucitronAlertBig", "#tarteaucitronBack"]),
    simple(".orejime-Notice, .orejime-Modal", [".orejime-Notice-declineButton", ".orejime-Button--decline"], [".orejime-Notice"]),
    simple("#cc-main .cm, #cc_div #cm", ["#cc-main [data-role=\"necessary\"]", "#cc_div #c-s-bn"], ["#cc-main .cm", "#cc_div #cm"], ["show--consent", "show--settings"]),
  ];

  const REJECT_WORDS = /^(?:(?:reject|decline|deny|refuse|disagree)(?: all| all cookies| cookies| optional cookies| non-essential cookies| additional cookies| and close)?|(?:only|use only|accept only|allow only) (?:necessary|essential|required|strictly necessary)(?: cookies)?|(?:necessary|essential|required) (?:cookies )?only|continue without (?:accepting|agreeing)|alle ablehnen|ablehnen|nur (?:notwendige|erforderliche|essenzielle)(?: cookies)?(?: (?:akzeptieren|zulassen|erlauben|verwenden))?|tout refuser|refuser(?: tout)?|continuer sans accepter|rechazar(?: todo| todas| todas las cookies)?|rifiuta(?: tutto| tutti)?|alles weigeren|weigeren|rejeitar(?: tudo| todos)?|recusar(?: tudo)?|odrzuć(?: wszystkie)?|avvisa alla|avvis alle|afvis alle|hylkää kaikki|neka alla)$/;
  const BANNER_WORDS = /cookie|consent|gdpr|privacy|datenschutz|confidentialit|privacidad|privacit/i;
  const BANNER_SELECTOR = "[id*=cookie i], [class*=cookie i], [id*=consent i], [class*=consent i], [id*=gdpr i], [class*=gdpr i], [id*=privacy i], [class*=privacy i], [aria-label*=cookie i], [aria-label*=consent i], [role=dialog], [role=alertdialog], [aria-modal=true]";
  const BUTTON_SELECTOR = "button, [role=button], input[type=button], input[type=submit], a";
  const label = (el) => (el.value && el.tagName === "INPUT" ? el.value : el.textContent || el.getAttribute("aria-label") || "")
    .toLowerCase().replace(/\s+/g, " ").replace(/[^\p{L}\p{N} -]+/gu, "").trim();
  const navigatesAway = (el) => {
    if (el.tagName !== "A") return false;
    const href = (el.getAttribute("href") || "").trim();
    if (!href || href.startsWith("#") || /^javascript:/i.test(href)) return false;
    try { return new URL(href, document.baseURI).href.split("#")[0] !== location.href.split("#")[0]; } catch (e) { return true; }
  };
  const clicked = new WeakSet();
  let genericTries = 0;
  const genericReject = () => {
    if (genericTries >= 3) return;
    const banners = new Set();
    for (const el of document.querySelectorAll(BANNER_SELECTOR)) {
      if (!visible(el) || el === document.body || el === document.documentElement) continue;
      const text = (el.textContent || "").slice(0, 4000);
      if (text.length < 20 || !BANNER_WORDS.test(text)) continue;
      banners.add(el);
    }
    for (const banner of banners) {
      for (const button of banner.querySelectorAll(BUTTON_SELECTOR)) {
        if (clicked.has(button) || !usable(button) || !visible(button)) continue;
        const words = label(button);
        if (words.length > 40 || !REJECT_WORDS.test(words)) continue;
        if (navigatesAway(button)) continue;
        clicked.add(button);
        genericTries += 1;
        button.click();
        setTimeout(unlockScroll, 400);
        return;
      }
    }
  };

  const done = new Set();
  const attempt = () => {
    for (const [index, platform] of platforms.entries()) {
      if (done.has(index)) continue;
      let found = null;
      try { found = platform.detect(); } catch (e) {}
      if (!found) continue;
      let rejected = false;
      try { rejected = platform.reject(); } catch (e) {}
      if (rejected) {
        done.add(index);
        setTimeout(() => { hide(platform.leftovers); unlockScroll(); }, 400);
      } else if (!visible(found) && lockedBy(platform.locks || [])) {
        releaseLock(platform.locks);
      }
    }
    if (done.size === 0) {
      try { genericReject(); } catch (e) {}
    }
  };

  let scheduled = false;
  const observer = new MutationObserver(() => {
    if (scheduled) return;
    scheduled = true;
    setTimeout(() => { scheduled = false; attempt(); }, 250);
  });
  attempt();
  observer.observe(document.documentElement, { childList: true, subtree: true });
  setTimeout(() => observer.disconnect(), 20000);
})();
