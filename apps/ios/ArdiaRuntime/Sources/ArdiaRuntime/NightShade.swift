import ArdiaCoreKit
import ArdiaDesign
import ArdiaShell
import ArdiaWeb
import Foundation
import Observation
import UIKit
import WebKit

nonisolated struct NightShadeStart: Codable, Equatable, Sendable {
  let host: String
  let mode: SiteNightShade
  let knownDark: Bool
}

nonisolated enum NightShadeScript {
  static let worldName = "ArdiaNightShade"
  static let handler = "ardiaNightShade"
  static let marker = "__ardiaNightShade"
  static let startPlaceholder = "__ARDIA_NIGHT_SHADE_START__"

  static func apply(_ mode: SiteNightShade) -> String {
    "window.\(marker) && window.\(marker)(\"\(mode.rawValue)\")"
  }

  static func source(_ start: NightShadeStart?) -> String {
    template.replacingOccurrences(of: startPlaceholder, with: encoded(start))
  }

  static func encoded(_ start: NightShadeStart?) -> String {
    guard let start else { return "null" }
    let encoder = JSONEncoder()
    encoder.outputFormatting = [.sortedKeys, .withoutEscapingSlashes]
    guard let data = try? encoder.encode(start) else { return "null" }
    return String(decoding: data, as: UTF8.self)
  }

  static let template = #"""
  (() => {
    if (window.__ardiaNightShade) return;
    const STYLE_ID = "ardia-night-shade";
    const CSS = "html{filter:invert(1) hue-rotate(180deg) contrast(0.7241) brightness(1.16)!important;background-color:#fff!important}" +
      "img,video,canvas,picture,iframe,embed,object,svg image,:not(html)[style*=\"background-image\"]:not([style*=\"background-image:none\"]):not([style*=\"background-image: none\"]){filter:invert(1) hue-rotate(180deg) brightness(1.05)!important}" +
      "picture img{filter:none!important}";
    const start = __ARDIA_NIGHT_SHADE_START__;
    const host = location.hostname.toLowerCase().replace(/\.$/, "").replace(/^(www\.)+/, "");
    let mode = "disabled";
    let knownDark = false;
    const prefersDark = window.matchMedia("(prefers-color-scheme: dark)");
    const report = (active, dark, surface = null) => {
      try {
        window.webkit.messageHandlers.ardiaNightShade.postMessage({ type: "nightShadeState", active, dark, surface });
      } catch (e) {}
    };
    const luminance = (color) => {
      const m = /rgba?\(([\d.]+),\s*([\d.]+),\s*([\d.]+)(?:,\s*([\d.]+))?/.exec(color || "");
      let rgb;
      if (m) {
        if (m[4] !== undefined && Number(m[4]) < 0.1) return null;
        rgb = m.slice(1, 4);
      } else {
        try {
          const canvas = Object.assign(document.createElement("canvas"), { width: 1, height: 1 });
          const pixel = canvas.getContext("2d");
          if (!pixel) return null;
          pixel.fillStyle = "transparent";
          pixel.fillStyle = color;
          pixel.fillRect(0, 0, 1, 1);
          const [r, g, b, alpha] = pixel.getImageData(0, 0, 1, 1).data;
          if (alpha / 255 < 0.1) return null;
          rgb = [r, g, b];
        } catch (e) {
          return null;
        }
      }
      const [r, g, b] = rgb.map((v) => {
        const c = Number(v) / 255;
        return c <= 0.03928 ? c / 12.92 : Math.pow((c + 0.055) / 1.055, 2.4);
      });
      return 0.2126 * r + 0.7152 * g + 0.0722 * b;
    };
    const pageIsLight = () => {
      const root = document.documentElement;
      if (!root) return false;
      const scheme = getComputedStyle(root).colorScheme || "";
      if (/dark/.test(scheme) && (!/light/.test(scheme) || prefersDark.matches)) return false;
      for (const el of [document.body, root]) {
        if (!el) continue;
        const value = luminance(getComputedStyle(el).backgroundColor);
        if (value !== null) return value > 0.45;
      }
      return true;
    };
    const setStyle = (on) => {
      let style = document.getElementById(STYLE_ID);
      if (on && !style) {
        const parent = document.head || document.documentElement;
        if (!parent) return;
        style = document.createElement("style");
        style.id = STYLE_ID;
        style.textContent = CSS;
        parent.appendChild(style);
      } else if (!on && style) {
        style.remove();
      }
    };
    const shadedSurface = () => {
      try {
        const canvas = Object.assign(document.createElement("canvas"), { width: 1, height: 1 });
        const context = canvas.getContext("2d");
        context.fillStyle = "#fff";
        context.fillRect(0, 0, 1, 1);
        const edges = document.body?.getBoundingClientRect();
        if (edges && Math.round(edges.left) <= 0 && Math.round(edges.right) >= document.documentElement.clientWidth) {
          context.fillStyle = getComputedStyle(document.body).backgroundColor;
          context.fillRect(0, 0, 1, 1);
        }
        const [r, g, b] = Array.from(context.getImageData(0, 0, 1, 1).data, (v) => 1 - v / 255);
        return [[-0.574, 1.43, 0.144], [0.426, 0.43, 0.144], [0.426, 1.43, -0.856]].map(([x, y, z]) => {
          const rotated = Math.min(1, Math.max(0, x * r + y * g + z * b));
          return Math.round(255 * Math.min(1, 1.16 * (0.7241 * (rotated - 0.5) + 0.5)));
        });
      } catch (e) {
        return null;
      }
    };
    const wanted = () => mode === "always" || (mode === "automatic" && prefersDark.matches);
    const settle = () => {
      if (!wanted()) {
        setStyle(false);
        report(false, null);
        return;
      }
      setStyle(false);
      const light = pageIsLight();
      knownDark = !light;
      setStyle(light);
      report(light, !light, light ? shadedSurface() : null);
    };
    window.__ardiaNightShade = (next) => {
      if (next === "disabled" || next === "automatic" || next === "always") mode = next;
      settle();
    };
    prefersDark.addEventListener("change", settle);
    window.addEventListener("pageshow", (event) => {
      if (event.persisted) settle();
    });
    window.addEventListener("resize", () => {
      if (wanted() && !knownDark) report(true, null, shadedSurface());
    });
    const whenReady = () => {
      if (document.readyState === "loading") {
        if (wanted() && !knownDark) {
          setStyle(true);
          report(true, null);
        } else {
          requestAnimationFrame(() => {
            if (!document.getElementById(STYLE_ID)) report(false, null);
          });
        }
        document.addEventListener("DOMContentLoaded", settle, { once: true });
        window.addEventListener("load", settle, { once: true });
      } else {
        settle();
      }
    };
    if (start && start.host === host) {
      if (start.mode === "automatic" || start.mode === "always") mode = start.mode;
      knownDark = start.knownDark === true;
      whenReady();
    } else {
      (async () => {
        try {
          const answer = await window.webkit.messageHandlers.ardiaNightShade.postMessage({ type: "nightShade" });
          if (typeof answer === "string") {
            if (answer === "automatic" || answer === "always") mode = answer;
          } else if (answer && typeof answer === "object") {
            if (answer.mode === "automatic" || answer.mode === "always") mode = answer.mode;
            knownDark = answer.knownDark === true;
          }
        } catch (e) {}
        whenReady();
      })();
    }
  })();
  """#
}

final class NightShadeReplies: NSObject, WKScriptMessageHandlerWithReply {
  private let isPrivate: Bool
  private let resolve: (String, Bool) -> (mode: SiteNightShade, knownDark: Bool)
  private let report: (WKWebView?, String, Bool, RGB?, Bool?) -> Void

  init(
    isPrivate: Bool,
    resolve: @escaping (String, Bool) -> (mode: SiteNightShade, knownDark: Bool),
    report: @escaping (WKWebView?, String, Bool, RGB?, Bool?) -> Void
  ) {
    self.isPrivate = isPrivate
    self.resolve = resolve
    self.report = report
  }

  func userContentController(_ userContentController: WKUserContentController, didReceive message: WKScriptMessage) async -> (Any?, String?) {
    guard message.frameInfo.isMainFrame,
      let host = [message.frameInfo.securityOrigin.host, message.frameInfo.request.url?.host() ?? ""].first(where: { !$0.isEmpty })
    else {
      return (["mode": SiteNightShade.disabled.rawValue, "knownDark": false], nil)
    }
    if let body = message.body as? [String: Any], body["type"] as? String == "nightShadeState" {
      let active = body["active"] as? Bool ?? false
      let dark = body["dark"] as? Bool
      report(message.webView, host, isPrivate, active ? NightShadeController.surface(body["surface"]) : nil, dark)
      return (true, nil)
    }
    let resolved = resolve(host, isPrivate)
    return (["mode": resolved.mode.rawValue, "knownDark": resolved.knownDark], nil)
  }
}

@Observable
public final class NightShadeController {
  static let darkHostsKey = "ardia.nightShade.darkHosts"
  static let darkHostsLimit = 256
  static let whiteSurface = RGB(hex: 0x292929)

  @ObservationIgnored private let sites: SiteStore
  @ObservationIgnored private let globalMode: () -> SiteNightShade
  @ObservationIgnored private let webViews: () -> [(webView: WKWebView, host: String?, isPrivate: Bool)]
  @ObservationIgnored private let onActiveChanged: (WKWebView, RGB?) -> Void
  @ObservationIgnored private let defaults: UserDefaults
  @ObservationIgnored private var installed = NSHashTable<WKUserContentController>.weakObjects()
  @ObservationIgnored private var darkHosts: [String: Bool]
  @ObservationIgnored private var privateDarkHosts: [String: Bool] = [:]

  public init(
    sites: SiteStore,
    globalMode: @escaping () -> SiteNightShade,
    webViews: @escaping () -> [(webView: WKWebView, host: String?, isPrivate: Bool)],
    defaults: UserDefaults = .standard,
    onActiveChanged: @escaping (WKWebView, RGB?) -> Void = { _, _ in }
  ) {
    self.sites = sites
    self.globalMode = globalMode
    self.webViews = webViews
    self.defaults = defaults
    self.onActiveChanged = onActiveChanged
    darkHosts = defaults.dictionary(forKey: Self.darkHostsKey) as? [String: Bool] ?? [:]
  }

  public static func live(sites: SiteStore, runtime: CoreRuntime, web: WebSession, model: AppModel) -> NightShadeController {
    NightShadeController(
      sites: sites,
      globalMode: { SettingsBridge.nightShade(runtime.client?.settings.get(key: .nightShade) ?? .unset) },
      webViews: { [weak web, weak model] in
        guard let web, let model else { return [] }
        return model.tabs.tabs.compactMap { tab in web.existingTab(tab.id).flatMap { page in page.webView.map { ($0, page.pageURL?.host(), tab.isPrivate) } } }
      },
      onActiveChanged: { [weak web, weak model] webView, surface in
        let tabs = (model?.tabs.tabs ?? []).compactMap { web?.existingTab($0.id) } + [web?.peek?.tab].compactMap(\.self)
        let state = tabs.first { $0.webView === webView }?.state
        if surface == nil, let state, state.nightShadeSurface == nil { return }
        let color = surface.map { UIColor(red: $0.red, green: $0.green, blue: $0.blue, alpha: 1) }
        webView.underPageBackgroundColor = color
        webView.backgroundColor = color ?? .systemBackground
        if let state, state.nightShadeSurface != surface { state.nightShadeSurface = surface }
      }
    )
  }

  static func surface(_ reported: Any?) -> RGB {
    guard let parts = reported as? [Double], parts.count == 3, parts.allSatisfy({ (0...255).contains($0) }) else { return whiteSurface }
    return RGB(red: parts[0] / 255, green: parts[1] / 255, blue: parts[2] / 255)
  }

  public func mode(for host: String, isPrivate: Bool) -> SiteNightShade {
    sites.nightShade(for: host, isPrivate: isPrivate, default: globalMode())
  }

  public func isOn(for host: String, isPrivate: Bool, dark: Bool) -> Bool {
    switch mode(for: host, isPrivate: isPrivate) {
    case .always: true
    case .automatic: dark
    case .disabled: false
    }
  }

  public func knownDark(for host: String, isPrivate: Bool) -> Bool {
    let key = SiteStore.normalize(host)
    if isPrivate, let value = privateDarkHosts[key] { return value }
    return darkHosts[key] == true
  }

  func recordTone(host: String, isPrivate: Bool, dark: Bool) {
    let key = SiteStore.normalize(host)
    guard !key.isEmpty else { return }
    if isPrivate {
      if privateDarkHosts.count >= Self.darkHostsLimit, privateDarkHosts[key] == nil {
        privateDarkHosts.removeAll()
      }
      privateDarkHosts[key] = dark
      return
    }
    guard darkHosts[key] != dark else { return }
    if darkHosts.count >= Self.darkHostsLimit, darkHosts[key] == nil {
      darkHosts.removeAll()
    }
    darkHosts[key] = dark
    defaults.set(darkHosts, forKey: Self.darkHostsKey)
  }

  public func forgetTones() {
    darkHosts.removeAll()
    privateDarkHosts.removeAll()
    defaults.removeObject(forKey: Self.darkHostsKey)
  }

  public func endPrivateBrowsing() {
    privateDarkHosts.removeAll()
  }

  public func setSite(_ on: Bool, host: String, isPrivate: Bool) {
    sites.setNightShade(on ? .always : .disabled, for: host, isPrivate: isPrivate)
    applyAll()
  }

  public func watch(_ web: WebSession) {
    withObservationTracking {
      _ = web.revision
      _ = web.liveTabID
    } onChange: { [weak self, weak web] in
      Task { @MainActor in
        guard let self, let web else { return }
        self.installAll()
        self.watch(web)
      }
    }
    installAll()
  }

  public func installAll() {
    for (webView, host, isPrivate) in webViews() { install(in: webView, host: host, isPrivate: isPrivate) }
  }

  public func applyAll() {
    installAll()
    let world = WKContentWorld.world(name: NightShadeScript.worldName)
    for (webView, host, isPrivate) in webViews() {
      guard let host, !host.isEmpty else { continue }
      let next = mode(for: host, isPrivate: isPrivate)
      if next == .disabled { onActiveChanged(webView, nil) }
      webView.evaluateJavaScript(NightShadeScript.apply(next), in: nil, in: world, completionHandler: nil)
    }
  }

  func prepare(_ webView: WKWebView, host: String?, isPrivate: Bool) {
    install(in: webView, host: host, isPrivate: isPrivate)
    bake(startState(for: host, isPrivate: isPrivate), into: webView.configuration.userContentController)
  }

  func startState(for host: String?, isPrivate: Bool) -> NightShadeStart {
    let key = host.map(SiteStore.normalize) ?? ""
    guard !key.isEmpty else { return NightShadeStart(host: "", mode: .disabled, knownDark: false) }
    return NightShadeStart(host: key, mode: mode(for: key, isPrivate: isPrivate), knownDark: knownDark(for: key, isPrivate: isPrivate))
  }

  func bake(_ start: NightShadeStart, into controller: WKUserContentController) {
    let source = NightShadeScript.source(start)
    let scripts = controller.userScripts
    guard !scripts.contains(where: { $0.source == source }) else { return }
    let kept = scripts.filter { !$0.source.contains(NightShadeScript.marker) }
    controller.removeAllUserScripts()
    for script in kept { controller.addUserScript(script) }
    let world = WKContentWorld.world(name: NightShadeScript.worldName)
    controller.addUserScript(WKUserScript(source: source, injectionTime: .atDocumentStart, forMainFrameOnly: true, in: world))
  }

  func install(in webView: WKWebView, host: String?, isPrivate: Bool) {
    let controller = webView.configuration.userContentController
    guard !installed.contains(controller) else { return }
    installed.add(controller)
    let world = WKContentWorld.world(name: NightShadeScript.worldName)
    let replies = NightShadeReplies(
      isPrivate: isPrivate,
      resolve: { [weak self] host, isPrivate in
        guard let self else { return (.disabled, false) }
        return (self.mode(for: host, isPrivate: isPrivate), self.knownDark(for: host, isPrivate: isPrivate))
      },
      report: { [weak self] webView, host, isPrivate, surface, dark in
        guard let self else { return }
        if let dark { self.recordTone(host: host, isPrivate: isPrivate, dark: dark) }
        if let webView { self.onActiveChanged(webView, surface) }
      }
    )
    controller.addScriptMessageHandler(replies, contentWorld: world, name: NightShadeScript.handler)
    let start = startState(for: host, isPrivate: isPrivate)
    bake(start, into: controller)
    guard host != nil else { return }
    webView.evaluateJavaScript(NightShadeScript.source(start), in: nil, in: world, completionHandler: nil)
  }
}
