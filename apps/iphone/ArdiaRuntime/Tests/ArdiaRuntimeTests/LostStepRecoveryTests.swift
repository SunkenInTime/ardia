import Foundation
import Testing
import WebKit
@testable import ArdiaRuntime
@testable import ArdiaWeb

private final class LosesKeptPage: NSObject, WKNavigationDelegate {
  let tab: WebTab
  var losesNext = false
  private(set) var hasLost = false

  init(_ tab: WebTab, in view: WKWebView) {
    self.tab = tab
    super.init()
    view.navigationDelegate = self
  }

  func webView(
    _ webView: WKWebView, decidePolicyFor navigationAction: WKNavigationAction, preferences: WKWebpagePreferences
  ) async -> (WKNavigationActionPolicy, WKWebpagePreferences) {
    if losesNext {
      losesNext = false
      await WKWebsiteDataStore.default().removeData(ofTypes: WKWebsiteDataStore.allWebsiteDataTypes(), modifiedSince: .distantPast)
      hasLost = true
    }
    return await tab.webView(webView, decidePolicyFor: navigationAction, preferences: preferences)
  }

  nonisolated override func responds(to selector: Selector!) -> Bool { super.responds(to: selector) || tab.responds(to: selector) }
  nonisolated override func forwardingTarget(for selector: Selector!) -> Any? { tab }
}

@Suite("Back and Forward show the page after WebKit lost the copy it kept", .serialized, .clearsWebsiteData, .timeLimit(.minutes(5)))
struct LostStepRecoveryTests {
  enum Loss: CaseIterable, Sendable {
    case cleared, lowMemory

    func happen() {
      switch self {
      case .cleared:
        Task { await WKWebsiteDataStore.default().removeData(ofTypes: WKWebsiteDataStore.allWebsiteDataTypes(), modifiedSince: .distantPast) }
      case .lowMemory:
        CFNotificationCenterPostNotification(
          CFNotificationCenterGetDarwinNotifyCenter(), CFNotificationName("org.WebKit.lowMemory" as CFString), nil, nil, true)
      }
    }
  }

  private static func visit(_ url: URL, in tab: WebTab, _ view: WKWebView, by move: () -> Void) async throws {
    move()
    try await waitForPage(url.absoluteString, seen: { ", WebKit is at \(view.url?.absoluteString ?? "nothing"), loading \(view.isLoading)" }) {
      guard !view.isLoading, view.url == url, tab.lastCommittedURL == url else { return false }
      return await PageTitleCommitTests.answers(view, "location.href == '\(url.absoluteString)' && document.readyState == 'complete'")
    }
  }

  @Test("The page appears by itself and the tab keeps its history", arguments: Loss.allCases, ["127.0.0.1", "localhost"])
  func stepsRecover(loss: Loss, host: String) async throws {
    let server = try await SiteServer()
    defer { server.stop() }
    try await PageTitleCommitTests.browse(title: "") { _, tab, view, _ in
      let first = try server.address("/untitled"), second = try server.address("/titled", host: host)
      try await Self.visit(first, in: tab, view) { tab.load(first) }
      try await Self.visit(second, in: tab, view) { tab.load(second) }
      let decision = LosesKeptPage(tab, in: view)
      defer { withExtendedLifetime(decision) {} }
      var losesNext = false
      try #require(tab.session).prepareNavigation = { _, _, _ in
        guard losesNext else { return }
        losesNext = false
        loss.happen()
      }
      let steps: [(page: URL, move: () -> Void, places: [[URL]])] = [
        (first, { tab.goBack() }, [[], [first], [second]]), (second, { tab.goForward() }, [[first], [second], []]),
      ]
      for (number, step) in (steps + steps + steps).enumerated() {
        let earlier = tab.lostStep.secondTries
        decision.losesNext = loss == .cleared && number < steps.count
        losesNext = !decision.losesNext
        try await Self.visit(step.page, in: tab, view, by: step.move)
        #expect(tab.lostStep.secondTries - earlier <= 1, "a step is tried again at most once")
        #expect(StepWhileWaitingTests.history(view) == step.places)
      }
      if loss == .cleared, host == "127.0.0.1" { #expect(tab.lostStep.secondTries > 0, "nothing was lost, so this tested nothing") }
    }
  }

  @Test("The page's own Back recovers too, unless its address is in the history twice", arguments: [false, true])
  func pagesOwnBack(isTwice: Bool) async throws {
    let server = try await SiteServer()
    defer { server.stop() }
    try await PageTitleCommitTests.browse(title: "") { _, tab, view, _ in
      let target = try server.address("/untitled"), between = try server.address("/shown"), last = try server.address("/titled")
      for page in (isTwice ? [target, between] : []) + [target, last] {
        try await Self.visit(page, in: tab, view) { tab.load(page) }
      }
      let decision = LosesKeptPage(tab, in: view)
      defer { withExtendedLifetime(decision) {} }
      decision.losesNext = true
      let back = { view.evaluateJavaScript("history.back(); 1") { _, _ in } }
      if isTwice {
        tab.lostStep.patienceToShow = .milliseconds(20)
        tab.lostStep.allowed(try #require(view.backForwardList.backItem))
        back()
        try await waitForPage("the step to be lost") { decision.hasLost && view.estimatedProgress > progressBeforeLoadStarts }
        try await Task.sleep(for: .seconds(1))
        #expect(view.isLoading, "nothing was lost, so this tested nothing")
        #expect(tab.lostStep.secondTries == 0)
      } else {
        try await Self.visit(target, in: tab, view, by: back)
        #expect(tab.lostStep.secondTries == 1)
        #expect(StepWhileWaitingTests.history(view) == [[], [target], [last]])
      }
    }
  }

  @Test("A Back that is stopped before WebKit asks about it isn't tried again")
  func stopBeforeTheQuestion() async throws {
    let server = try await SiteServer()
    defer { server.stop() }
    try await PageTitleCommitTests.browse(title: "") { _, tab, view, _ in
      let first = try server.address("/untitled"), second = try server.address("/titled", host: "localhost")
      try await Self.visit(first, in: tab, view) { tab.load(first) }
      try await Self.visit(second, in: tab, view) { tab.load(second) }
      tab.lostStep.patienceToStart = .zero
      var isAsked = false
      try #require(tab.session).prepareNavigation = { _, _, _ in isAsked = true }
      tab.goBack()
      tab.stopLoading()
      try await waitForPage("WebKit to ask about Back") { isAsked }
      try await waitForPage("Stop to end the load") { !view.isLoading }
      #expect(tab.lostStep.secondTries == 0)
      #expect(!tab.state.isLoading)
    }
  }

  @Test("Back within a page counts as done, so where the page goes next stays", arguments: ["/titled", "/unfinished"])
  func backWithinThePage(path: String) async throws {
    let server = try await SiteServer()
    defer { server.stop() }
    try await PageTitleCommitTests.browse(title: "") { _, tab, view, _ in
      let page = try server.address(path), next = try server.address("/next")
      tab.load(page)
      try await waitForPage("the page") { tab.lastCommittedURL == page && view.title?.isEmpty == false }
      _ = try await view.evaluateJavaScript("history.pushState({}, '', '/moved'); 1")
      try await waitForPage("the moved address") { tab.lastCommittedURL?.path() == "/moved" }
      tab.lostStep.patienceToStart = .milliseconds(400)
      tab.goBack()
      try await waitForPage("Back within the page") { tab.lastCommittedURL == page }
      _ = try await view.evaluateJavaScript("history.pushState({}, '', '/next'); 1")
      try await waitForPage("the next address") { tab.lastCommittedURL == next }
      try await Task.sleep(for: .seconds(1))
      #expect(tab.lostStep.secondTries == 0)
      #expect(view.url == next)
      #expect(view.isLoading == (path == "/unfinished"))
    }
  }

  enum Interruption: CaseIterable, Sendable { case nothing, dialog, crash }

  @Test("A dialog that opens, even one answered at once, and a crash end the watch", arguments: Interruption.allCases)
  func interruptions(by interruption: Interruption) async throws {
    let server = try await SiteServer()
    defer { server.stop() }
    try await PageTitleCommitTests.browse(title: "") { _, tab, view, _ in
      let first = try server.address("/untitled"), second = try server.address("/titled")
      try await Self.visit(first, in: tab, view) { tab.load(first) }
      try await Self.visit(second, in: tab, view) { tab.load(second) }
      server.silentPath = "/unanswered"
      tab.load(try server.address("/unanswered"))
      try await waitForPage("the server to be asked") { server.isAsked }
      tab.lostStep.patienceToStart = .milliseconds(100)
      tab.lostStep.allowed(try #require(view.backForwardList.backItem))
      switch interruption {
      case .nothing: break
      case .dialog:
        let dialog = PageRequest(kind: .alert(message: "Hello"), host: "example.com") { _ in }
        tab.handle(dialog)
        tab.state.finish(dialog, with: .accepted)
      case .crash: tab.webViewWebContentProcessDidTerminate(view)
      }
      try await Task.sleep(for: .milliseconds(500))
      #expect(tab.lostStep.secondTries == (interruption == .nothing ? 1 : 0))
    }
  }

  @Test("A slow page is asked for once, and Stop ends the wait")
  func slowPageIsLeftAlone() async throws {
    let server = try await SiteServer()
    defer { server.stop() }
    try await PageTitleCommitTests.browse(title: "") { _, tab, view, _ in
      let first = try server.address("/untitled"), second = try server.address("/titled")
      try await Self.visit(first, in: tab, view) { tab.load(first) }
      try await Self.visit(second, in: tab, view) { tab.load(second) }
      await WKWebsiteDataStore.default().removeData(ofTypes: WKWebsiteDataStore.allWebsiteDataTypes(), modifiedSince: .distantPast)
      tab.lostStep.patienceToShow = .milliseconds(20)
      server.silentPath = "/untitled"
      let asked = server.connections.count
      tab.goBack()
      try await waitForPage("the server to be asked") { server.isAsked }
      try await Task.sleep(for: .milliseconds(500))
      #expect(server.connections.count == asked + 1)
      #expect(tab.lostStep.secondTries == 0)
      tab.stopLoading()
      try await waitForPage("Stop to end the load") { !view.isLoading }
      #expect(tab.lostStep.secondTries == 0)
    }
  }
}
