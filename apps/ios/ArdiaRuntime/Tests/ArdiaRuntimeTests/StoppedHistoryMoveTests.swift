import Darwin
import Foundation
import Testing
import WebKit
@testable import ArdiaRuntime
@testable import ArdiaWeb

@Suite("Stop during Back or Forward keeps the shown page's place in history", .serialized, .loadsPages, .timeLimit(.minutes(2)))
struct StoppedHistoryMoveTests {
  enum Next: CaseIterable {
    case back, backAtOnce, forward, link, addressAtOnce, desktopSiteAtOnce
  }

  static func places(_ view: WKWebView) -> String {
    let list = view.backForwardList
    return (list.backList.map(\.url.lastPathComponent) + ["[\(list.currentItem?.url.lastPathComponent ?? "")]"]
      + list.forwardList.map(\.url.lastPathComponent)).joined(separator: " ")
  }

  private final class HistoryTrace {
    let name: String
    let tab: WebTab
    let view: WKWebView
    let start: ContinuousClock.Instant
    private var observations: [NSKeyValueObservation] = []
    private var steps: [String] = []

    init(_ name: String, _ tab: WebTab, _ view: WKWebView, start: ContinuousClock.Instant = .now) {
      self.start = start
      self.name = name
      self.tab = tab
      self.view = view
      func watch<Value>(_ key: KeyPath<WKWebView, Value>) {
        observations.append(view.observe(key, options: [.new]) { [weak self] _, _ in
          MainActor.assumeIsolated { self?.record("WebKit") }
        })
      }
      watch(\.isLoading)
      watch(\.url)
      watch(\.estimatedProgress)
      watch(\.canGoBack)
      watch(\.canGoForward)
    }

    func record(_ action: String, at time: ContinuousClock.Instant = .now) {
      let elapsed = start.duration(to: time).components
      let ms = elapsed.seconds * 1000 + elapsed.attoseconds / 1_000_000_000_000_000
      let page = tab.state.url?.lastPathComponent ?? "-"
      let engine = view.url?.lastPathComponent ?? "-"
      let state = "tab=\(page) loading=\(tab.state.isLoading) web=\(engine) loading=\(view.isLoading) progress=\(view.estimatedProgress)"
      steps.append("\(ms)ms \(action) \(state) \(StoppedHistoryMoveTests.places(view))")
    }

    func report(_ what: String, at time: ContinuousClock.Instant = .now) -> String {
      record("timeout", at: time)
      var load = 0.0
      let average = getloadavg(&load, 1) == 1 ? String(load) : "unavailable"
      return "\(name) waiting for \(what), 1 min load average \(average), \(steps.joined(separator: " | "))"
    }

    func until(_ what: String, _ isTrue: () async -> Bool) async throws {
      let deadline = ContinuousClock.now + .seconds(30)
      while ContinuousClock.now < deadline {
        if await isTrue() { return }
        try await Task.sleep(for: .milliseconds(1))
      }
      Issue.record("timed out: \(self.report(what))")
      throw CancellationError()
    }

    func visit(_ url: URL, by move: (WebTab) -> Void) async throws {
      record("visit \(url.lastPathComponent)")
      move(tab)
      try await until(url.path) {
        guard !view.isLoading, view.url == url else { return false }
        return await PageTitleCommitTests.answers(view, "location.href == '\(url.absoluteString)' && !window.isStale && document.readyState == 'complete'")
      }
    }

    func visitUncached(_ url: URL) async throws {
      try await visit(url) { $0.load(url) }
      _ = try await view.evaluateJavaScript("window.isStale = true; 1")
      try await visit(url) { $0.reload() }
    }
  }

  @Test("The timeout distinguishes a long wait after Stop from the page it stopped")
  func historyTimeoutReport() async throws {
    try await PageTitleCommitTests.browse(title: "") { _, tab, view, _ in
      let start = ContinuousClock.now
      let trace = HistoryTrace("back private=false", tab, view, start: start)
      trace.record("Back", at: start)
      trace.record("Stop", at: start + .milliseconds(250))
      let report = trace.report("history", at: start + .milliseconds(30_250))
      #expect(report.hasPrefix("back private=false waiting for history, 1 min load average "))
      #expect(report.components(separatedBy: " | ").count == 3)
      #expect(report.contains("0ms Back tab="))
      #expect(report.contains("250ms Stop tab="))
      #expect(report.contains("30250ms timeout tab="))
      #expect(report.contains(" web="))
      #expect(report.contains(" progress="))
    }
  }

  @Test("The next Back, Forward, link, address or Desktop Site after it starts from the shown page", arguments: Next.allCases, [false, true])
  func nextMoveStartsFromTheShownPage(next: Next, isPrivate: Bool) async throws {
    let server = try await SiteServer()
    defer { server.stop() }
    try await PageTitleCommitTests.browse(title: "", isPrivate: isPrivate) { _, tab, view, _ in
      let trace = HistoryTrace("\(next) private=\(isPrivate)", tab, view)
      let shown = try server.address("/shown"), linked = try server.address("/titled")
      let other = try server.address("/untitled", host: "localhost")
      try await trace.visit(linked) { $0.load(linked) }
      if next == .forward {
        try await trace.visit(shown) { $0.load(shown) }
        try await trace.visitUncached(other)
        try await trace.visit(shown) { $0.goBack() }
      } else {
        try await trace.visitUncached(other)
        try await trace.visit(shown) { $0.load(shown) }
      }
      let before = Self.places(view)
      _ = try await view.evaluateJavaScript("window.isKept = true; window.isStale = \(next == .desktopSiteAtOnce); 1")

      server.silentPath = other.path
      trace.record(next == .forward ? "Forward" : "Back")
      if next == .forward { tab.goForward() } else { tab.goBack() }
      try await trace.until("the move to reach the other site") { server.isAsked }
      trace.record("Stop")
      tab.stopLoading()
      trace.record("Stop returned")
      #expect(tab.state.url == shown)
      #expect(!tab.state.isLoading)
      if ![.backAtOnce, .addressAtOnce, .desktopSiteAtOnce].contains(next) {
        try await trace.until("history to return to the shown page") {
          #expect(tab.state.url == shown)
          #expect(!tab.state.isLoading)
          return Self.places(view) == before && view.url == shown && !view.isLoading
        }
        #expect(await PageTitleCommitTests.answers(view, "window.isKept"))
      }

      trace.record("next move")
      server.silentPath = nil
      switch next {
      case .back, .backAtOnce:
        try await trace.visit(other) { $0.goBack() }
        #expect(Self.places(view) == "titled [untitled] shown")
      case .forward:
        try await trace.visit(other) { $0.goForward() }
        #expect(Self.places(view) == "titled shown [untitled]")
      case .link:
        try await trace.visit(linked) { _ in view.evaluateJavaScript("document.links[0].click()") { _, _ in } }
        #expect(Self.places(view) == "titled untitled shown [titled]")
      case .addressAtOnce:
        try await trace.visit(linked) { $0.load(linked) }
        #expect(Self.places(view) == "titled untitled shown [titled]")
      case .desktopSiteAtOnce:
        try await trace.visit(shown) { $0.setDesktopSite(true) }
        #expect(tab.desktopSite(for: shown))
        #expect(Self.places(view) == before)
      }
      #expect(tab.state.url == view.url)
    }
  }

  @Test("A Back within one site ends with the page and history agreeing")
  func sameSiteBackAgrees() async throws {
    let server = try await SiteServer()
    defer { server.stop() }
    try await PageTitleCommitTests.browse(title: "") { _, tab, view, _ in
      let trace = HistoryTrace("same-site Back", tab, view)
      let earlier = try server.address("/untitled"), shown = try server.address("/shown")
      try await trace.visitUncached(earlier)
      try await trace.visit(shown) { $0.load(shown) }
      trace.record("Back")
      tab.goBack()
      try await trace.until("the move to start") { view.url == earlier }
      trace.record("Stop")
      tab.stopLoading()
      trace.record("Stop returned")
      try await trace.until("the page and history to agree") {
        guard !view.isLoading, tab.state.url == view.url, view.backForwardList.currentItem?.url == view.url else { return false }
        return await PageTitleCommitTests.answers(view, "location.href == '\(view.url?.absoluteString ?? "")'")
      }
      #expect(!tab.state.isLoading)
    }
  }
}
