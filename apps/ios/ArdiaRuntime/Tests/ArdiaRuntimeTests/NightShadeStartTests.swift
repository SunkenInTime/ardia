import ArdiaShell
import ArdiaTestSupport
import Foundation
import Testing
import WebKit
@testable import ArdiaRuntime

@Suite("Night Shade starts from the site's own state", .serialized, .loadsPages, .timeLimit(.minutes(5)))
struct NightShadeStartTests {
  let defaults: UserDefaults
  let sites: SiteStore

  init() throws {
    defaults = ScratchDefaults()
    sites = SiteStore(defaults: defaults)
  }

  func controller(global: SiteNightShade = .always, webView: WKWebView) -> NightShadeController {
    NightShadeController(sites: sites, globalMode: { global }, webViews: { [(webView, webView.url?.host(), false)] }, defaults: defaults)
  }

  func webView(in window: PageWindow) throws -> WKWebView {
    try window.show(WKWebView(frame: .zero, configuration: WKWebViewConfiguration()))
  }

  func nightShadeScripts(in webView: WKWebView) -> [WKUserScript] {
    webView.configuration.userContentController.userScripts.filter { $0.source.contains(NightShadeScript.marker) }
  }

  static func page(background: String, nonce: String) -> String {
    """
    <!doctype html><html><head>
    <script>window.__headSaw = !!document.getElementById("ardia-night-shade")</script>
    <style>body{background:\(background);color:#888}</style></head>
    <body><script>window.__bodySaw = !!document.getElementById("ardia-night-shade")</script>
    <p>Article text</p><script>window.__nonce = "\(nonce)"</script></body></html>
    """
  }

  func load(background: String, host: String, nonce: String, into webView: WKWebView) async throws {
    webView.loadHTMLString(Self.page(background: background, nonce: nonce), baseURL: URL(string: "https://\(host)/"))
    let ready = "window.__nonce === \"\(nonce)\" && document.readyState === \"complete\""
    try await waitForPage("page \(nonce) on \(host)") { (try? await webView.evaluateJavaScript(ready)) as? Bool == true }
  }

  func flag(_ name: String, in webView: WKWebView) async throws -> Bool? {
    try await webView.evaluateJavaScript("window.\(name)") as? Bool
  }

  func isShaded(_ webView: WKWebView) async throws -> Bool? {
    try await webView.evaluateJavaScript("!!document.getElementById(\"ardia-night-shade\")") as? Bool
  }

  @Test("The start state is the site's mode and what is known of its tone, keyed by the normalized host")
  func startStateFollowsTheSite() throws {
    let window = try PageWindow()
    defer { window.close() }
    let view = try webView(in: window)
    let shade = controller(global: .automatic, webView: view)
    #expect(shade.startState(for: "WWW.Light.example", isPrivate: false) == NightShadeStart(host: "light.example", mode: .automatic, knownDark: false))
    shade.setSite(true, host: "light.example", isPrivate: false)
    shade.recordTone(host: "light.example", isPrivate: false, dark: true)
    #expect(shade.startState(for: "light.example", isPrivate: false) == NightShadeStart(host: "light.example", mode: .always, knownDark: true))
    #expect(shade.startState(for: "light.example", isPrivate: true).mode == .always)
    #expect(shade.startState(for: nil, isPrivate: false) == NightShadeStart(host: "", mode: .disabled, knownDark: false))
    #expect(shade.startState(for: "", isPrivate: false) == NightShadeStart(host: "", mode: .disabled, knownDark: false))
  }

  @Test("The script carries the start state and asks native when it has none")
  func scriptCarriesTheStart() {
    let start = NightShadeStart(host: "a.example", mode: .always, knownDark: true)
    #expect(NightShadeScript.source(start).contains(#"{"host":"a.example","knownDark":true,"mode":"always"}"#))
    #expect(!NightShadeScript.source(start).contains(NightShadeScript.startPlaceholder))
    #expect(!NightShadeScript.source(nil).contains(NightShadeScript.startPlaceholder))
    #expect(NightShadeScript.source(start) == NightShadeScript.source(start))
  }

  @Test("Baking swaps only Night Shade's own script and skips a state it already holds")
  func bakingKeepsOtherScripts() throws {
    let window = try PageWindow()
    defer { window.close() }
    let view = try webView(in: window)
    let shade = controller(webView: view)
    let other = WKUserScript(source: "window.__other = true", injectionTime: .atDocumentEnd, forMainFrameOnly: true)
    view.configuration.userContentController.addUserScript(other)
    shade.prepare(view, host: "a.example", isPrivate: false)
    shade.prepare(view, host: "a.example", isPrivate: false)
    #expect(view.configuration.userContentController.userScripts.count == 2)
    #expect(view.configuration.userContentController.userScripts.first?.source == "window.__other = true")
    #expect(nightShadeScripts(in: view).map(\.source) == [NightShadeScript.source(shade.startState(for: "a.example", isPrivate: false))])
    shade.prepare(view, host: "b.example", isPrivate: false)
    #expect(view.configuration.userContentController.userScripts.count == 2)
    #expect(view.configuration.userContentController.userScripts.first?.source == "window.__other = true")
    #expect(nightShadeScripts(in: view).map(\.source) == [NightShadeScript.source(shade.startState(for: "b.example", isPrivate: false))])
  }

  @Test("A light site is shaded before its first script runs, without waiting for a reply from the app")
  func aLightSiteIsShadedBeforeItsFirstScript() async throws {
    let window = try PageWindow()
    defer { window.close() }
    let view = try webView(in: window)
    let shade = controller(webView: view)
    shade.prepare(view, host: "light.example", isPrivate: false)
    try await load(background: "#fff", host: "light.example", nonce: "1", into: view)
    #expect(try await flag("__headSaw", in: view) == true)
    #expect(try await flag("__bodySaw", in: view) == true)
    #expect(try await isShaded(view) == true)
  }

  @Test("A site known to have its own dark look is left alone")
  func aKnownDarkSiteIsLeftAlone() async throws {
    let window = try PageWindow()
    defer { window.close() }
    let view = try webView(in: window)
    let shade = controller(webView: view)
    shade.recordTone(host: "dark.example", isPrivate: false, dark: true)
    shade.prepare(view, host: "dark.example", isPrivate: false)
    try await load(background: "#111", host: "dark.example", nonce: "1", into: view)
    #expect(try await flag("__headSaw", in: view) == false)
    #expect(try await isShaded(view) == false)
  }

  @Test("A background in a newer color format counts as the dark or light color it is", arguments: [
    ("oklch(0.19 0.02 235.5)", false),
    ("oklch(0.97 0.01 100)", true),
  ])
  func newerColorFormatsAreMeasured(background: String, shaded: Bool) async throws {
    let window = try PageWindow()
    defer { window.close() }
    let view = try webView(in: window)
    let shade = controller(webView: view)
    shade.prepare(view, host: "modern.example", isPrivate: false)
    try await load(background: background, host: "modern.example", nonce: "1", into: view)
    #expect(try await isShaded(view) == shaded)
  }

  @Test("Each navigation is baked for its own host before the page loads")
  func eachNavigationIsBakedForItsHost() async throws {
    let window = try PageWindow()
    defer { window.close() }
    let view = try webView(in: window)
    let shade = controller(webView: view)
    shade.setSite(false, host: "off.example", isPrivate: false)
    shade.prepare(view, host: "light.example", isPrivate: false)
    try await load(background: "#fff", host: "light.example", nonce: "light", into: view)
    #expect(try await flag("__headSaw", in: view) == true)

    shade.prepare(view, host: "off.example", isPrivate: false)
    try await load(background: "#fff", host: "off.example", nonce: "off", into: view)
    #expect(try await flag("__headSaw", in: view) == false)
    #expect(try await isShaded(view) == false)

    shade.prepare(view, host: "light.example", isPrivate: false)
    try await load(background: "#fff", host: "light.example", nonce: "again", into: view)
    #expect(try await flag("__headSaw", in: view) == true)
    #expect(nightShadeScripts(in: view).count == 1)
  }
}
