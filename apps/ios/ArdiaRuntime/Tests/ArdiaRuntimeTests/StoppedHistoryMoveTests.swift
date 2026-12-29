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

  static func until(_ what: String, _ view: WKWebView, _ isTrue: () async -> Bool) async throws {
    let deadline = Date.now.addingTimeInterval(30)
    while Date.now < deadline {
      if await isTrue() { return }
      try await Task.sleep(for: .milliseconds(1))
    }
    Issue.record("timed out waiting for \(what), WebKit shows \(view.url?.absoluteString ?? "nothing") in \(places(view))")
    throw CancellationError()
  }

  static func visit(_ url: URL, _ tab: WebTab, _ view: WKWebView, by move: (WebTab) -> Void) async throws {
    move(tab)
    try await until(url.path, view) {
      guard !view.isLoading, view.url == url else { return false }
      return await PageTitleCommitTests.answers(view, "location.href == '\(url.absoluteString)' && !window.isStale && document.readyState == 'complete'")
    }
  }

  static func visitUncached(_ url: URL, _ tab: WebTab, _ view: WKWebView) async throws {
    try await visit(url, tab, view) { $0.load(url) }
    _ = try await view.evaluateJavaScript("window.isStale = true; 1")
    try await visit(url, tab, view) { $0.reload() }
  }

  @Test("The next Back, Forward, link, address or Desktop Site after it starts from the shown page", arguments: Next.allCases, [false, true])
  func nextMoveStartsFromTheShownPage(next: Next, isPrivate: Bool) async throws {
    let server = try await SiteServer()
    defer { server.stop() }
    try await PageTitleCommitTests.browse(title: "", isPrivate: isPrivate) { _, tab, view, _ in
      let shown = try server.address("/shown"), linked = try server.address("/titled")
      let other = try server.address("/untitled", host: "localhost")
      try await Self.visit(linked, tab, view) { $0.load(linked) }
      if next == .forward {
        try await Self.visit(shown, tab, view) { $0.load(shown) }
        try await Self.visitUncached(other, tab, view)
        try await Self.visit(shown, tab, view) { $0.goBack() }
      } else {
        try await Self.visitUncached(other, tab, view)
        try await Self.visit(shown, tab, view) { $0.load(shown) }
      }
      let before = Self.places(view)
      _ = try await view.evaluateJavaScript("window.isKept = true; window.isStale = \(next == .desktopSiteAtOnce); 1")

      server.silentPath = other.path
      if next == .forward { tab.goForward() } else { tab.goBack() }
      try await Self.until("the move to reach the other site", view) { server.isAsked }
      tab.stopLoading()
      #expect(tab.state.url == shown)
      #expect(!tab.state.isLoading)
      if ![.backAtOnce, .addressAtOnce, .desktopSiteAtOnce].contains(next) {
        try await Self.until("history to return to the shown page", view) {
          #expect(tab.state.url == shown)
          #expect(!tab.state.isLoading)
          return Self.places(view) == before && view.url == shown && !view.isLoading
        }
        #expect(await PageTitleCommitTests.answers(view, "window.isKept"))
      }

      server.silentPath = nil
      switch next {
      case .back, .backAtOnce:
        try await Self.visit(other, tab, view) { $0.goBack() }
        #expect(Self.places(view) == "titled [untitled] shown")
      case .forward:
        try await Self.visit(other, tab, view) { $0.goForward() }
        #expect(Self.places(view) == "titled shown [untitled]")
      case .link:
        try await Self.visit(linked, tab, view) { _ in view.evaluateJavaScript("document.links[0].click()") { _, _ in } }
        #expect(Self.places(view) == "titled untitled shown [titled]")
      case .addressAtOnce:
        try await Self.visit(linked, tab, view) { $0.load(linked) }
        #expect(Self.places(view) == "titled untitled shown [titled]")
      case .desktopSiteAtOnce:
        try await Self.visit(shown, tab, view) { $0.setDesktopSite(true) }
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
      let earlier = try server.address("/untitled"), shown = try server.address("/shown")
      try await Self.visitUncached(earlier, tab, view)
      try await Self.visit(shown, tab, view) { $0.load(shown) }
      tab.goBack()
      try await Self.until("the move to start", view) { view.url == earlier }
      tab.stopLoading()
      try await Self.until("the page and history to agree", view) {
        guard !view.isLoading, tab.state.url == view.url, view.backForwardList.currentItem?.url == view.url else { return false }
        return await PageTitleCommitTests.answers(view, "location.href == '\(view.url?.absoluteString ?? "")'")
      }
      #expect(!tab.state.isLoading)
    }
  }
}
