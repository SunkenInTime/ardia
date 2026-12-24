import ArdiaLibrary
import ArdiaShell
import Foundation
import Network
import Testing
import WebKit
@testable import ArdiaRuntime
@testable import ArdiaWeb

private final class PageServer {
  static let pages = [
    "/untitled": "<p>Untitled",
    "/titled": "<title>Article</title><p>Titled",
    "/unfinished": "<title>Unfinished</title><img src='/unanswered'>",
  ]
  let listener: NWListener
  var connections: [NWConnection] = []

  init() async throws {
    listener = try NWListener(using: .tcp, on: .any)
    listener.newConnectionHandler = { [weak self] connection in
      MainActor.assumeIsolated { self?.answer(connection) }
    }
    let states = AsyncStream<NWListener.State> { continuation in
      listener.stateUpdateHandler = { continuation.yield($0) }
    }
    listener.start(queue: .main)
    for await state in states {
      if case .ready = state { return }
      if case .failed(let error) = state { throw error }
    }
  }

  func address(_ path: String, host: String = "127.0.0.1") throws -> URL {
    let port = try #require(listener.port).rawValue
    return try #require(URL(string: "http://\(host):\(port)\(path)"))
  }

  func answer(_ connection: NWConnection) {
    connections.append(connection)
    connection.start(queue: .main)
    connection.receive(minimumIncompleteLength: 1, maximumLength: 65536) { data, _, _, _ in
      let target = String(decoding: data ?? Data(), as: UTF8.self).split(separator: " ").dropFirst().first ?? ""
      MainActor.assumeIsolated {
        guard let page = Self.pages[String(target.prefix { $0 != "?" })] else { return }
        let head = "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: \(page.utf8.count)\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n"
        connection.send(content: Data((head + page).utf8), completion: .contentProcessed { _ in connection.cancel() })
      }
    }
  }

  func stop() {
    listener.cancel()
    for connection in connections { connection.cancel() }
  }
}

@Suite("The core stores a page's title with that page's address", .serialized, .timeLimit(.minutes(2)))
struct PageTitleCommitTests {
  static func waitUntil(_ what: String, _ stored: () -> [String], _ isTrue: ([String]) async -> Bool) async throws {
    let deadline = Date.now.addingTimeInterval(30)
    while Date.now < deadline {
      if await isTrue(stored()) { return }
      try await Task.sleep(for: .milliseconds(20))
    }
    Issue.record("timed out waiting for \(what), the core has \(stored())")
    throw CancellationError()
  }

  static func show(_ address: String, _ html: String, in view: WKWebView) throws {
    view.loadSimulatedRequest(URLRequest(url: try #require(URL(string: address))), responseHTML: html)
  }

  static func answers(_ view: WKWebView, _ question: String) async -> Bool {
    (try? await view.evaluateJavaScript(question)) as? Bool == true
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

  @Test("Back and Forward within a page that is still loading are in History after another page opens")
  func movesDuringALoadAreVisits() async throws {
    let server = try await PageServer()
    defer { server.stop() }
    try await Self.browse(title: "") { runtime, tab, view, stored in
      let first = try server.address("/unfinished"), moved = try server.address("/moved"), next = try server.address("/titled")
      view.load(URLRequest(url: first))
      try await Self.waitUntil("the unfinished page", stored) { $0 == [first.absoluteString, "Unfinished"] }
      _ = try await view.evaluateJavaScript("history.pushState({}, '', '/moved'); 1")
      try await Self.waitUntil("the moved address", stored) { $0 == [moved.absoluteString, "Unfinished"] }

      tab.goBack()
      try await Self.waitUntil("the page to go back", stored) { _ in await Self.answers(view, "location.pathname == '/unfinished'") }
      tab.goForward()
      try await Self.waitUntil("the page to go forward", stored) { _ in await Self.answers(view, "location.pathname == '/moved'") }
      #expect(view.isLoading)
      view.load(URLRequest(url: next))
      try await Self.waitUntil("the next page", stored) { $0 == [next.absoluteString, "Article"] }

      let visits = try await LiveLibrarySource(runtime: runtime, downloadsDirectory: nil, actions: .none).history(query: "")
      #expect(visits.map(\.url).sorted() == [first, first, moved, moved, next].map(\.absoluteString).sorted())
    }
  }

  @Test("Reload right after Back to an untitled page on another site never gives it the last page's name")
  func reloadAfterBackKeepsTitlesApart() async throws {
    let server = try await PageServer()
    defer { server.stop() }
    try await Self.browse(title: "") { _, tab, view, stored in
      let titled = try server.address("/titled")
      let session = try #require(tab.session)
      var reloadsAfterBack = false
      session.prepareNavigation = { [weak tab] _, _, _ in
        guard reloadsAfterBack else { return }
        reloadsAfterBack = false
        Task {
          try? await Task.sleep(for: .microseconds(500))
          tab?.reload()
        }
      }
      for round in 1...16 {
        let untitled = try server.address("/untitled?\(round)", host: "localhost")
        view.load(URLRequest(url: untitled))
        try await Self.waitUntil("untitled page \(round)", stored) { $0 == [untitled.absoluteString, ""] }
        view.load(URLRequest(url: titled))
        try await Self.waitUntil("titled page \(round)", stored) { $0 == [titled.absoluteString, "Article"] && !view.isLoading }
        _ = try await view.evaluateJavaScript("window.isLeft = true; 1")

        reloadsAfterBack = true
        tab.goBack()
        try await Self.waitUntil("Back or Reload to open a page", stored) { _ in
          await Self.answers(view, "!window.isLeft && document.readyState == 'complete'")
        }
        await tab.lastNavigationCommit?.value
        try #require(stored() != [untitled.absoluteString, "Article"], "round \(round)")
      }
    }
  }
}
