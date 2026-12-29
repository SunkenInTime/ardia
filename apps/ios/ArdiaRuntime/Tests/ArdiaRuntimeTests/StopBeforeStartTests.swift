import Foundation
import Network
import Testing
import WebKit
@testable import ArdiaWeb

private final class SilentServer {
  let listener: NWListener
  var connections: [NWConnection] = []
  var answers = false
  var asked: [String] = []

  init() async throws {
    listener = try NWListener(using: .tcp, on: .any)
    listener.newConnectionHandler = { [weak self] connection in
      MainActor.assumeIsolated { self?.accept(connection) }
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

  func accept(_ connection: NWConnection) {
    connections.append(connection)
    connection.start(queue: .main)
    read(from: connection)
  }

  func read(from connection: NWConnection, after earlier: Data = Data()) {
    connection.receive(minimumIncompleteLength: 1, maximumLength: 65536) { [weak self] data, _, isComplete, error in
      let request = earlier + (data ?? Data())
      guard request.contains(UInt8(ascii: "\n")) else {
        if !isComplete, error == nil { MainActor.assumeIsolated { self?.read(from: connection, after: request) } }
        return
      }
      let words = String(decoding: request, as: UTF8.self).split(separator: " ")
      guard MainActor.assumeIsolated({
        self?.asked += words.dropFirst().prefix(1).map { String($0) }
        return self?.answers == true
      }) else { return }
      let answer = "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 4\r\nConnection: close\r\n\r\nPage"
      connection.send(content: Data(answer.utf8), completion: .contentProcessed { _ in connection.cancel() })
    }
  }

  func stop() {
    listener.cancel()
    for connection in connections { connection.cancel() }
  }
}

@Suite("Stop before WebKit reports that a load started", .serialized, .loadsPages, .timeLimit(.minutes(1)))
struct StopBeforeStartTests {
  static func until(_ what: String, _ isTrue: () -> Bool) async throws {
    let deadline = Date.now.addingTimeInterval(30)
    while Date.now < deadline, !isTrue() { try await Task.sleep(for: .milliseconds(2)) }
    try #require(isTrue(), "timed out waiting for \(what)")
  }

  private static func browse(_ steps: (SilentServer, WebTab, WKWebView, URL) async throws -> Void) async throws {
    let server = try await SilentServer()
    defer { server.stop() }
    let session = ClearOnLeavingTests.session(in: nil)
    let tab = WebTab(id: "stopped", isPrivate: false, url: nil, title: "", session: session)
    tab.makeLive()
    defer { withExtendedLifetime(session) { tab.discard() } }
    let view = try #require(tab.webView)
    let window = try PageWindow()
    defer { window.close() }
    try window.show(tab)
    let port = try #require(server.listener.port).rawValue
    try await steps(server, tab, view, try #require(URL(string: "http://127.0.0.1:\(port)/")))
  }

  @Test("Back after a Stop keeps Forward")
  func backKeepsForward() async throws {
    try await Self.browse { server, tab, view, first in
      server.answers = true
      let second = first.appending(path: "second")
      let otherSite = try #require(URL(string: first.absoluteString.replacing("127.0.0.1", with: "localhost")))
      for page in [first, second] {
        tab.load(page)
        try await Self.until("\(page) to open") { tab.lastCommittedURL == page && !tab.state.isLoading }
      }
      server.answers = false
      tab.load(otherSite)
      try await Task.sleep(for: .milliseconds(20))
      #expect(tab.lastCommittedURL == second)
      tab.stopLoading()
      server.answers = true
      tab.goBack()
      try await Self.until("the first page with its place in the list") {
        tab.lastCommittedURL == first && !tab.state.isLoading && view.backForwardList.currentItem?.url == first
      }
      #expect(view.backForwardList.forwardList.map(\.url) == [second])
    }
  }

  @Test("Back or Forward over a load that never stopped keeps the page's place in the list", arguments: [false, true])
  func stepOverPendingLoad(forward: Bool) async throws {
    try await Self.browse { server, tab, view, first in
      server.answers = true
      let second = first.appending(path: "second")
      let otherSite = try #require(URL(string: first.absoluteString.replacing("127.0.0.1", with: "localhost")))
      for page in [first, second] {
        tab.load(page)
        try await Self.until("\(page) to open") { tab.lastCommittedURL == page && !tab.state.isLoading }
      }
      if forward {
        tab.goBack()
        try await Self.until("the first page") { tab.lastCommittedURL == first && !tab.state.isLoading && view.canGoForward }
      }
      let list = view.backForwardList
      let item = try #require(forward ? list.forwardItem : list.backItem)
      server.answers = false
      tab.load(otherSite)
      try await Task.sleep(for: .milliseconds(20))
      server.answers = true
      tab.requested(forward ? view.goForward() : view.goBack(), to: item)
      try await Self.until("the page with its place in the list") {
        tab.lastCommittedURL == item.url && !tab.state.isLoading && view.backForwardList.currentItem === item
      }
      #expect(view.backForwardList.backList.map(\.url) == (forward ? [first] : []))
      #expect(view.backForwardList.forwardList.map(\.url) == (forward ? [] : [second]))
    }
  }

  @Test("Stop ends a link opened after Back within the page")
  func linkAfterBackWithinPage() async throws {
    try await Self.browse { server, tab, view, page in
      server.answers = true
      tab.load(page)
      try await Self.until("the page to open") { tab.lastCommittedURL == page && !tab.state.isLoading }
      _ = try await view.evaluateJavaScript("history.pushState({}, '', '/moved'); 1")
      try await Self.until("the move") { view.url?.path() == "/moved" && view.canGoBack }
      tab.goBack()
      try await Self.until("Back within the page") { view.url == page && !view.isLoading }
      server.answers = false
      _ = try await view.evaluateJavaScript("location.href = '/slow'; 1")
      try await Self.until("the link to reach the server") { server.asked.contains("/slow") && view.isLoading }
      tab.stopLoading()
      try await Self.until("WebKit to end the load") { !view.isLoading }
      #expect(!tab.state.isLoading && tab.lastCommittedURL == page)
    }
  }

  @Test("Stop ends another site opened before Back within the page, whether or not that site has started", arguments: [0, 600])
  func otherSiteBeforeBackWithinPage(stopsAfter milliseconds: Int) async throws {
    try await Self.browse { server, tab, view, page in
      server.answers = true
      tab.load(page)
      try await Self.until("the page to open") { tab.lastCommittedURL == page && !tab.state.isLoading }
      _ = try await view.evaluateJavaScript("history.pushState({}, '', '/moved'); 1")
      try await Self.until("the move") { view.url?.path() == "/moved" && view.canGoBack }
      server.answers = false
      tab.load(try #require(URL(string: page.absoluteString.replacing("127.0.0.1", with: "localhost"))))
      tab.goBack()
      if milliseconds > 0 { try await Task.sleep(for: .milliseconds(milliseconds)) }
      tab.stopLoading()
      #expect(!tab.state.isLoading)
      try await Task.sleep(for: .milliseconds(600))
      try await Self.until("WebKit to end the load") { !view.isLoading }
      #expect(!tab.state.isLoading && tab.lastCommittedURL?.host() == page.host() && view.url?.host() == page.host())
    }
  }

  @Test("A jump within the page after Stop doesn't let the stopped site open")
  func jumpAfterStop() async throws {
    try await Self.browse { server, tab, view, page in
      server.answers = true
      tab.load(page)
      try await Self.until("the page to open") { tab.lastCommittedURL == page && !tab.state.isLoading }
      server.answers = false
      tab.load(try #require(URL(string: page.absoluteString.replacing("127.0.0.1", with: "localhost"))))
      try await Task.sleep(for: .milliseconds(20))
      tab.stopLoading()
      _ = try await view.evaluateJavaScript("location.hash = 'section'; 1")
      try await Task.sleep(for: .milliseconds(600))
      try await Self.until("WebKit to end the load") { !view.isLoading }
      #expect(!tab.state.isLoading && view.url?.host() == page.host())
    }
  }

  @Test("Stop ends another site when Back within the page came just before or just after it", arguments: [false, true])
  func backWithinPageAroundStop(stopsFirst: Bool) async throws {
    try await Self.browse { server, tab, view, page in
      server.answers = true
      tab.load(page)
      try await Self.until("the page to open") { tab.lastCommittedURL == page && !tab.state.isLoading }
      for _ in 1...5 {
        _ = try await view.evaluateJavaScript("history.pushState({}, '', '/moved'); 1")
        try await Self.until("the move") { view.url?.path() == "/moved" && view.canGoBack }
        tab.load(try #require(URL(string: page.absoluteString.replacing("127.0.0.1", with: "localhost"))))
        if stopsFirst { tab.stopLoading() }
        tab.goBack()
        if !stopsFirst { tab.stopLoading() }
        try await Task.sleep(for: .milliseconds(900))
        try await Self.until("WebKit to end the load") { !view.isLoading }
        #expect(!tab.state.isLoading && view.url?.host() == page.host())
      }
    }
  }

  @Test("A form sent to a # address after Stop opens", arguments: [false, true])
  func formAfterStop(stopsLink: Bool) async throws {
    try await Self.browse { server, tab, view, page in
      server.answers = true
      tab.load(page)
      try await Self.until("the page to open") { tab.lastCommittedURL == page && !tab.state.isLoading }
      server.answers = false
      let otherSite = page.absoluteString.replacing("127.0.0.1", with: "localhost")
      if stopsLink {
        _ = try await view.evaluateJavaScript("location.href = '\(otherSite)'; 1")
      } else {
        tab.load(try #require(URL(string: otherSite)))
      }
      try await Self.until("the link to be asked for") { view.isLoading }
      tab.stopLoading()
      #expect(tab.lastCommittedURL == page)
      server.answers = true
      let asked = server.asked.count
      _ = try await view.evaluateJavaScript(
        "const form = document.createElement('form'); form.method = 'post'; form.action = '/#sent'; document.body.append(form); form.submit(); 1")
      let sent = try #require(URL(string: "#sent", relativeTo: page)?.absoluteURL)
      try await Self.until("the form's page") { tab.lastCommittedURL == sent && !tab.state.isLoading }
      #expect(server.asked.count > asked)
    }
  }

  @Test("The tab stops loading at once, WebKit ends the load, and the same address opens again", arguments: [(false, 0), (false, 600), (true, 600)])
  func ends(replacesAnother: Bool, reopensAfter milliseconds: Int) async throws {
    try await Self.browse { server, tab, view, page in
      if replacesAnother { tab.load(page.appending(path: "another")) }
      tab.load(page)
      #expect(tab.state.isLoading)
      tab.stopLoading()
      #expect(!tab.state.isLoading)
      if milliseconds > 0 {
        try await Self.until("WebKit to end the load") { !view.isLoading }
        try await Task.sleep(for: .milliseconds(milliseconds))
        #expect(!view.isLoading && !tab.state.isLoading && tab.lastCommittedURL == nil)
      }

      server.answers = true
      tab.load(page)
      #expect(tab.state.isLoading && tab.state.url == page)
      try await Self.until("the page to open") { tab.lastCommittedURL == page && !tab.state.isLoading }
    }
  }
}
