import ArdiaShell
import ArdiaTestSupport
import Foundation
import Testing
import WebKit
@testable import ArdiaRuntime
@testable import ArdiaWeb

@Suite("Stop ends a load that a redirect moved to another site", .serialized, .loadsPages, .timeLimit(.minutes(2)))
struct StoppedRedirectTests {
  static func waitUntil(_ what: String, seconds: Double = 30, _ isTrue: () -> Bool) async throws {
    let deadline = Date.now.addingTimeInterval(seconds)
    while Date.now < deadline {
      if isTrue() { return }
      try await Task.sleep(for: .milliseconds(1))
    }
    Issue.record("timed out waiting for \(what)")
    throw CancellationError()
  }

  static func stopRedirect(from home: URL, to other: URL, in tab: WebTab, on server: SiteServer, after delay: Int = 100) async throws {
    server.redirects["/redirect"] = other
    tab.load(try server.address("/redirect"))
    try await waitUntil("the redirect") { tab.webView?.url == other }
    try await Task.sleep(for: .milliseconds(delay))
    tab.stopLoading()
    try await waitUntil("Stop to end the load", seconds: 5) { !tab.state.isLoading && tab.state.url == home }
  }

  @Test("The old page and address stay, and the stopped address opens when asked again", arguments: [0, 5, 100, 300])
  func stopDuringARedirect(delay: Int) async throws {
    let server = try await SiteServer()
    let session = ClearOnLeavingTests.session(in: nil)
    let tab = WebTab(id: "stopped", isPrivate: false, url: nil, title: "", session: session)
    tab.makeLive()
    defer {
      withExtendedLifetime(session) { tab.discard() }
      server.stop()
    }
    let window = try PageWindow()
    defer { window.close() }
    try window.show(tab)
    let home = try server.address("/untitled"), other = try server.address("/late", host: "localhost")
    tab.load(home)
    try await Self.waitUntil("the first page") { tab.lastCommittedURL == home && !tab.state.isLoading }

    try await Self.stopRedirect(from: home, to: other, in: tab, on: server, after: delay)
    try await Task.sleep(for: .milliseconds(500))
    #expect(!tab.state.isLoading)
    #expect(tab.state.url == home)
    #expect(tab.lastCommittedURL == home)

    let loads = tab.state.loadGeneration
    server.pages["/late"] = "<title>Late</title>"
    tab.load(other)
    try await Self.waitUntil("the stopped address to open") { tab.lastCommittedURL == other && !tab.state.isLoading }
    #expect(tab.state.loadGeneration == loads + 1)
    #expect(tab.state.url == other)
  }

  @Test("Back within the page during the redirect ends the load and shows that step's address", arguments: StepWhileWaitingTests.Step.allCases, [false, true])
  func stepWithinThePage(step: StepWhileWaitingTests.Step, stopsFirst: Bool) async throws {
    let server = try await SiteServer()
    let session = ClearOnLeavingTests.session(in: nil)
    let tab = WebTab(id: "stepped", isPrivate: false, url: nil, title: "", session: session)
    tab.makeLive()
    defer {
      withExtendedLifetime(session) { tab.discard() }
      server.stop()
    }
    let window = try PageWindow()
    defer { window.close() }
    try window.show(tab)
    let view = try #require(tab.webView)
    let home = try server.address("/untitled"), moved = try server.address("/moved"), other = try server.address("/late", host: "localhost")
    tab.load(home)
    try await Self.waitUntil("the first page") { tab.lastCommittedURL == home && !tab.state.isLoading }
    _ = try await view.evaluateJavaScript("history.pushState({}, '', '/moved'); 1")
    try await Self.waitUntil("the moved address") { tab.lastCommittedURL == moved }

    server.redirects["/redirect"] = other
    tab.load(try server.address("/redirect"))
    try await Self.waitUntil("WebKit to hand the redirect over") { view.url == other && view.estimatedProgress == 1 }
    if stopsFirst { tab.stopLoading() }
    step.back(tab, view)
    try await Self.waitUntil("Back within the page") { !tab.state.isLoading && tab.state.url == home && view.backForwardList.currentItem?.url == home }
    #expect(!tab.state.isLoading)
    #expect(tab.state.url == home)
    #expect(StepWhileWaitingTests.history(view) == [[], [home], [moved]])

    server.silentPath = other.path()
    tab.unload()
    tab.makeLive()
    try window.show(tab)
    let restored = try #require(tab.webView)
    try await Self.waitUntil("the reached page to reopen") { !restored.isLoading && restored.url == home }
    #expect(!server.isAsked)
    #expect(StepWhileWaitingTests.history(restored) == [[], [home], [moved]])
  }

  @Test("Unloading the tab then keeps the page on screen and its Back history", arguments: [(false, false), (true, false), (true, true)])
  func unloadAfterStop(movesInPlace: Bool, isPrivate: Bool) async throws {
    let server = try await SiteServer()
    let scratch = try Scratch()
    let session = ClearOnLeavingTests.session(in: scratch.root)
    let tab = WebTab(id: "unloaded", isPrivate: isPrivate, url: nil, title: "", session: session)
    tab.makeLive()
    defer {
      withExtendedLifetime(session) { tab.discard() }
      server.stop()
      scratch.remove()
    }
    let window = try PageWindow()
    defer { window.close() }
    try window.show(tab)
    let home = try server.address("/untitled"), moved = try server.address("/moved")
    tab.load(home)
    try await Self.waitUntil("the first page") { tab.lastCommittedURL == home && !tab.state.isLoading }
    tab.saveState()
    if movesInPlace {
      _ = try await tab.webView?.evaluateJavaScript("history.pushState({}, '', '/moved'); 1")
      try await Self.waitUntil("the moved address") { tab.lastCommittedURL == moved }
    }
    try await Self.stopRedirect(from: movesInPlace ? moved : home, to: try server.address("/late", host: "localhost"), in: tab, on: server)

    tab.unload()
    tab.makeLive()
    try window.show(tab)
    try await Self.waitUntil("the tab to come back", seconds: 5) {
      guard let list = tab.webView?.backForwardList, let current = list.currentItem else { return false }
      return (list.backList + [current]).map(\.url) == (movesInPlace ? [home, moved] : [home])
    }
    if !movesInPlace { #expect(tab.state.url == home) }
  }

  @Test("The page menu's zoom and Desktop Site still reach the page on screen")
  func pageMenuAfterStop() async throws {
    let server = try await SiteServer()
    defer { server.stop() }
    let scratch = try Scratch()
    defer { scratch.remove() }
    let (runtime, _) = await scratch.openRuntime()
    let defaults = ScratchDefaults()
    let model = AppModel(core: runtime), sites = SiteStore(defaults: defaults), web = ClearOnLeavingTests.session(in: nil)
    web.sites = sites
    web.attach(model)
    defer { web.closeAllPages() }
    let source = LivePageMenuSource(
      model: model, runtime: runtime, sync: SyncCoordinator(runtime: runtime, paths: scratch.paths, deviceName: "iPhone"),
      currentSpace: { nil }, web: web, sites: sites,
      nightShade: NightShadeController(sites: sites, globalMode: { .disabled }, webViews: { [] }, defaults: defaults),
      translation: TranslationPreferences(runtime: nil, defaults: defaults))
    let home = try server.address("/untitled")
    try runtime.apply(.open(url: home.absoluteString, isPrivate: false, fromAnotherApp: false), nowMs: 1)
    model.refreshTabs()
    let window = try PageWindow()
    defer { window.close() }
    let tab = try window.show(web.show(try #require(model.selectedTab)))
    try await Self.waitUntil("the first page") { tab.lastCommittedURL == home && !tab.state.isLoading }
    try await Self.stopRedirect(from: home, to: try server.address("/late", host: "localhost"), in: tab, on: server)

    source.perform(.setZoom(percent: 125))
    #expect(tab.state.zoom.percent > 100)
    source.perform(.setDesktopSite(true))
    #expect(tab.state.isDesktopSite)
    await runtime.close()
  }
}
