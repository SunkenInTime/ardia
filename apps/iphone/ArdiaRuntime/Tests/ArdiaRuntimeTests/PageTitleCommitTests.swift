import ArdiaLibrary
import ArdiaShell
import Foundation
import Testing
import WebKit
@testable import ArdiaRuntime
@testable import ArdiaWeb

@Suite("The core stores a page's title with that page's address", .serialized, .timeLimit(.minutes(2)))
struct PageTitleCommitTests {
  static func waitUntil(_ what: String, _ stored: () -> [String], _ isTrue: ([String]) -> Bool) async throws {
    let deadline = Date.now.addingTimeInterval(30)
    while Date.now < deadline {
      if isTrue(stored()) { return }
      try await Task.sleep(for: .milliseconds(20))
    }
    Issue.record("timed out waiting for \(what), the core has \(stored())")
    throw CancellationError()
  }

  static func show(_ address: String, _ html: String, in view: WKWebView) throws {
    view.loadSimulatedRequest(URLRequest(url: try #require(URL(string: address))), responseHTML: html)
  }

  static func browse(title: String, _ steps: (CoreRuntime, WebTab, WKWebView, () -> [String]) async throws -> Void) async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let (runtime, _) = await scratch.openRuntime()
    let model = AppModel(core: runtime)
    let session = ClearOnLeavingTests.session(in: nil)
    session.attach(model)
    let opened = try runtime.apply(.open(url: "https://start.example/", isPrivate: false, fromAnotherApp: false), nowMs: 1)
    let id = try #require(opened.selectedId)
    let tab = WebTab(id: id, isPrivate: false, url: nil, title: title, session: session)
    tab.makeLive()
    defer { withExtendedLifetime((model, session)) { tab.discard() } }
    let view = try #require(tab.webView)
    try await steps(runtime, tab, view) { runtime.tabsSnapshot().tabs.filter { $0.id == id }.flatMap { [$0.url, $0.title] } }
    await runtime.close()
  }

  @Test("An untitled page never takes the last page's name, and a moved address keeps its own")
  func titlesStayWithTheirPages() async throws {
    try await Self.browse(title: "") { runtime, tab, view, stored in
      try Self.show("https://b.example/", "<p>Untitled", in: view)
      try await Self.waitUntil("the first untitled page", stored) { $0 == ["https://b.example/", ""] }
      try Self.show("https://a.example/", "<title>Article</title><p>Titled", in: view)
      try await Self.waitUntil("the titled page", stored) { $0 == ["https://a.example/", "Article"] }
      _ = try await view.evaluateJavaScript("history.pushState({}, '', '/moved'); 1")
      try await Self.waitUntil("the moved address", stored) { $0 == ["https://a.example/moved", "Article"] }
      _ = try await view.evaluateJavaScript("for (let n = 1; n <= 40; n++) { history.replaceState({}, '', '/' + n); document.title = 'Page ' + n } 1")
      try await Self.waitUntil("the last of many quick moves", stored) { $0 == ["https://a.example/40", "Page 40"] }
      _ = try await view.evaluateJavaScript("history.replaceState({}, '', '/replaced'); document.title = 'Renamed'; 1")
      try await Self.waitUntil("the replaced address and its new title", stored) { $0 == ["https://a.example/replaced", "Renamed"] }

      tab.goBack()
      try await Self.waitUntil("the Back button within the page", stored) { $0 == ["https://a.example/", "Renamed"] }
      _ = try await view.evaluateJavaScript("document.title = 'Renamed again'; 1")
      try await Self.waitUntil("a new title after Back", stored) { $0 == ["https://a.example/", "Renamed again"] }
      _ = try await view.evaluateJavaScript("history.forward(); 1")
      try await Self.waitUntil("the page's own Forward", stored) { $0 == ["https://a.example/replaced", "Renamed again"] }
      _ = try await view.evaluateJavaScript("history.back(); 1")
      try await Self.waitUntil("the page's own Back within the page", stored) { $0 == ["https://a.example/", "Renamed again"] }

      _ = try await view.evaluateJavaScript("history.back(); 1")
      try await Self.waitUntil("the page's own Back", stored) { tab.state.failure != nil || $0 == ["https://b.example/", ""] }
      try Self.show("https://c.example/", "<p>Untitled", in: view)
      try await Self.waitUntil("the next untitled page", stored) { $0.first == "https://c.example/" && !view.isLoading }
      try await Task.sleep(for: .milliseconds(300))
      #expect(stored() == ["https://c.example/", ""])

      let visits = try await LiveLibrarySource(runtime: runtime, downloadsDirectory: nil, actions: .none).history(query: "")
      #expect(visits.contains { $0.url == "https://c.example/" })
      let named = visits.filter { visit in ["Article", "Page", "Renamed"].contains { visit.title.contains($0) } }
      #expect(named.allSatisfy { $0.url.hasPrefix("https://a.example/") })
    }
  }

  @Test("A reopened tab drops its saved name when the site answers with another, untitled page")
  func savedTitleGoesWithItsPage() async throws {
    try await Self.browse(title: "Article") { _, tab, view, stored in
      try Self.show("https://signin.example/", "<p>Untitled", in: view)
      try await Self.waitUntil("the untitled page", stored) { $0.first == "https://signin.example/" && !view.isLoading }
      #expect(stored() == ["https://signin.example/", ""])
      #expect(tab.state.title.isEmpty)
    }
  }
}
