import ArdiaLibrary
import ArdiaShell
import Foundation
import Network
import Testing
import WebKit
@testable import ArdiaRuntime
@testable import ArdiaWeb

private final class IsolatingServer {
  let listener: NWListener
  var connections: [NWConnection] = []
  var isolates = false
  var holds: Set<String> = []
  var silent: String?
  var asked: [String] = []
  var held: [(NWConnection, Data)] = []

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
    read(connection, after: Data())
  }

  func read(_ connection: NWConnection, after earlier: Data) {
    connection.receive(minimumIncompleteLength: 1, maximumLength: 8192) { data, _, isComplete, error in
      let head = earlier + (data ?? Data())
      let line = head.range(of: Data("\r\n".utf8)).map { String(decoding: head[..<$0.lowerBound], as: UTF8.self) }
      let mayGrow = !isComplete && error == nil && head.count < 65536
      MainActor.assumeIsolated {
        if let path = line?.split(separator: " ").dropFirst().first {
          self.reply(String(path), on: connection)
        } else if line == nil, mayGrow {
          self.read(connection, after: head)
        } else {
          connection.cancel()
        }
      }
    }
  }

  func reply(_ path: String, on connection: NWConnection) {
    asked.append(path)
    if path == silent { return }
    if isolates, path.hasPrefix("/moves") {
      let landing = path.replacing("/moves", with: "/isolated")
      return finish(connection, Data("HTTP/1.1 302 Found\r\nLocation: \(landing)\r\nCache-Control: no-store\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".utf8))
    }
    let policy = isolates && path.hasPrefix("/isolated") ? "Cross-Origin-Opener-Policy: same-origin\r\n" : ""
    let start = "<title>\(path)</title>" + String(repeating: "<p>\(path)</p>", count: 1000)
    let end = "<p>The end</p>"
    let head = "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\n\(policy)Cache-Control: no-store\r\nContent-Length: \(start.utf8.count + end.utf8.count)\r\nConnection: close\r\n\r\n"
    if holds.contains(path) {
      connection.send(content: Data((head + start).utf8), completion: .contentProcessed { _ in })
      held.append((connection, Data(end.utf8)))
    } else {
      finish(connection, Data((head + start + end).utf8))
    }
  }

  func finish(_ connection: NWConnection, _ data: Data) {
    connection.send(content: data, completion: .contentProcessed { _ in connection.cancel() })
  }

  func release() {
    holds = []
    for (connection, rest) in held { finish(connection, rest) }
    held = []
  }

  func stop() {
    listener.cancel()
    for connection in connections { connection.cancel() }
  }
}

@Suite("Back to a page that now asks for a process of its own", .serialized, .loadsPages, .timeLimit(.minutes(5)))
struct IsolatedBackTests {
  private struct Visit {
    let site: IsolatingServer
    let tab: WebTab
    let runtime: CoreRuntime
    let item: URL
    let landing: URL

    func shows(_ url: URL, loading: Bool) -> Bool {
      tab.state.url == url && tab.lastCommittedURL == url && tab.state.isLoading == loading
    }

    func stored() async -> [String] {
      await tab.lastNavigationCommit?.value
      return runtime.tabsSnapshot().tabs.filter { $0.id == tab.id }.map(\.url)
    }

    func visits(to url: URL) async throws -> Int {
      let all = try await LiveLibrarySource(runtime: runtime, downloadsDirectory: nil, actions: .none).history(query: "")
      return all.count { $0.url == url.absoluteString }
    }
  }

  static func until(_ what: String, _ isTrue: () -> Bool) async throws {
    try await waitForPage(what, isTrue)
  }

  static func remains(_ what: String, sourceLocation: SourceLocation = #_sourceLocation, _ isTrue: () -> Bool) async throws {
    for _ in 0..<60 {
      try #require(isTrue(), "\(what)", sourceLocation: sourceLocation)
      try await Task.sleep(for: .milliseconds(5))
    }
  }

  private static func show(_ tab: WebTab, in window: PageWindow) throws {
    tab.makeLive()
    try window.show(tab)
  }

  private static func back(
    to path: String, after earlier: [String] = [], restored: Bool = false, holding: Bool = false, _ steps: (Visit) async throws -> Void
  ) async throws {
    let site = try await IsolatingServer()
    defer { site.stop() }
    let scratch = try Scratch()
    defer { scratch.remove() }
    let (runtime, _) = await scratch.openRuntime()
    let model = AppModel(core: runtime)
    let session = ClearOnLeavingTests.session(in: scratch.root.appending(path: "web"))
    session.attach(model)
    let item = try site.address(path), home = try site.address("/home")
    let landingPath = path.replacing("/moves", with: "/isolated")
    let opened = try runtime.apply(.open(url: "https://start.example/", isPrivate: false, fromAnotherApp: false), nowMs: 1)
    let id = try #require(opened.selectedId)

    let window = try PageWindow()
    defer { window.close() }

    var tab = WebTab(id: id, isPrivate: false, url: nil, title: "", session: session)
    try show(tab, in: window)
    defer { withExtendedLifetime((model, session)) { tab.discard() } }
    if !restored {
      let preferences = try #require(tab.webView).configuration.preferences
      try #require(preferences.responds(to: NSSelectorFromString("_setUsesPageCache:")))
      preferences.setValue(false, forKey: "usesPageCache")
    }
    for page in try earlier.map({ try site.address($0, host: $0 == "/elsewhere" ? "localhost" : "127.0.0.1") }) + [item, home] {
      tab.load(page)
      try await until("\(page) to open") { tab.lastCommittedURL == page && !tab.state.isLoading }
    }
    if restored {
      try #require(tab.saveState() != nil)
      await tab.lastNavigationCommit?.value
      tab.discard()
      await session.sessions.flushed()
      tab = WebTab(id: id, isPrivate: false, url: home, title: "", session: session)
      try show(tab, in: window)
      try await until("the restored page") { tab.lastCommittedURL == home && !tab.state.isLoading }
    }
    site.isolates = true
    site.asked = []
    if holding { site.holds = [landingPath] }
    tab.goBack()
    try await until("the isolated page") { tab.state.title == landingPath }
    try await steps(Visit(site: site, tab: tab, runtime: runtime, item: item, landing: try site.address(landingPath)))
    await runtime.close()
  }

  private static func open(_ path: String, in visit: Visit) async throws {
    let next = try visit.site.address(path)
    let staysLoading = visit.tab.state.isLoading
    visit.site.isolates = false
    visit.site.holds = [path]
    visit.tab.load(next)
    try await until("the next page") {
      #expect(!staysLoading || visit.tab.state.isLoading)
      return visit.tab.state.title == path
    }
    try await remains("the next page is still arriving") { visit.shows(next, loading: true) }
    visit.site.release()
    try await until("the next load to end") { visit.shows(next, loading: false) }
    #expect(await visit.stored() == [next.absoluteString])
  }

  @Test("In a restored tab it loads until it has arrived, once and at its own address, and may then move to the address it was asked at")
  func arrivesSlowly() async throws {
    try await Self.back(to: "/moves", restored: true, holding: true) { visit in
      try await Self.remains("the page is still arriving") { visit.shows(visit.landing, loading: true) }
      visit.site.release()
      try await Self.until("the load to end") { visit.shows(visit.landing, loading: false) }
      try await Self.remains("the load has ended") { visit.shows(visit.landing, loading: false) }
      #expect(visit.site.asked == ["/moves", "/isolated"])
      #expect(visit.tab.state.canGoForward)
      #expect(visit.tab.saveState() != nil)
      #expect(await visit.stored() == [visit.landing.absoluteString])
      #expect(try await visit.visits(to: visit.item) == 1)

      _ = try await visit.tab.webView?.evaluateJavaScript("history.pushState(null, '', '/moves'); 1")
      try await Self.until("the address the page moved to") { visit.shows(visit.item, loading: false) }
      #expect(await visit.stored() == [visit.item.absoluteString])
    }
  }

  @Test("A page isolated at the same address ends too, and the next load shows as loading")
  func sameAddress() async throws {
    try await Self.back(to: "/isolated") { visit in
      try await Self.until("the load to end") { visit.shows(visit.landing, loading: false) }
      try await Self.remains("the load has ended") { visit.shows(visit.landing, loading: false) }
      #expect(visit.site.asked == ["/isolated"])
      try await Self.open("/next", in: visit)
    }
  }

  @Test("An older visit to the address it was asked at isn't taken for it, and loading that address while it arrives keeps showing as loading")
  func loadsWhileArriving() async throws {
    try await Self.back(to: "/moves", after: ["/moves", "/between"], holding: true) { visit in
      try await Self.remains("the page is still arriving") { visit.shows(visit.landing, loading: true) }
      #expect(await visit.stored() == [visit.landing.absoluteString])
      #expect(try await visit.visits(to: visit.item) == 2)
      try await Self.open("/moves", in: visit)
    }
  }

  @Test("Stop ends it while it is arriving, and Stop during the next Back, to another site, keeps its address and its place in history")
  func stops() async throws {
    try await Self.back(to: "/moves", after: ["/elsewhere"], holding: true) { visit in
      try await Self.remains("the page is still arriving") { visit.shows(visit.landing, loading: true) }
      visit.tab.stopLoading()
      try await Self.until("Stop to end the load") { visit.shows(visit.landing, loading: false) }
      try await Self.remains("the load has ended") { visit.shows(visit.landing, loading: false) }
      #expect(visit.tab.state.failure == nil)

      let view = try #require(visit.tab.webView)
      visit.site.silent = "/elsewhere"
      visit.tab.goBack()
      try await Self.until("the other site to be asked") { visit.site.asked.contains("/elsewhere") }
      visit.tab.stopLoading()
      try await Self.until("history to return to the page") {
        view.backForwardList.backList.count == 1 && !view.isLoading && visit.shows(visit.landing, loading: false)
      }
      try await Self.remains("the page keeps its address") { visit.shows(visit.landing, loading: false) }
      #expect(visit.site.asked == ["/moves", "/isolated", "/elsewhere"])
      #expect(await visit.stored() == [visit.landing.absoluteString])
      let home = try visit.site.address("/home")
      visit.tab.goForward()
      try await Self.until("Forward to the next page") { visit.shows(home, loading: false) }
    }
  }
}
