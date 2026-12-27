import ArdiaCoreKit
import ArdiaLibrary
import ArdiaShell
@testable import ArdiaRuntime
@testable import ArdiaWeb
import Foundation
import Network
import Testing
import WebKit

private final class FileServer {
  static let half = Data(count: 100_000)
  let listener: NWListener
  var held: [NWConnection] = []
  var asked: [String] = []
  var files: Set<String> = ["/photos.zip"]

  init() async throws {
    listener = try NWListener(using: .tcp, on: .any)
    listener.newConnectionHandler = { [weak self] connection in
      MainActor.assumeIsolated {
        connection.start(queue: .main)
        self?.read(from: connection)
      }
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

  func read(from connection: NWConnection, after earlier: Data = Data()) {
    connection.receive(minimumIncompleteLength: 1, maximumLength: 65536) { [weak self] data, _, isComplete, error in
      MainActor.assumeIsolated {
        let request = earlier + (data ?? Data())
        guard request.contains(UInt8(ascii: "\n")) else {
          if !isComplete, error == nil { self?.read(from: connection, after: request) }
          return
        }
        let path = String(decoding: request, as: UTF8.self).split(separator: " ").dropFirst().first.map(String.init) ?? ""
        self?.answer(path, on: connection)
      }
    }
  }

  func answer(_ path: String, on connection: NWConnection) {
    asked.append(path)
    guard files.contains(path) else {
      let page = "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 4\r\nCache-Control: no-store\r\nConnection: close\r\n\r\nPage"
      return connection.send(content: Data(page.utf8), completion: .contentProcessed { _ in connection.cancel() })
    }
    let head = "HTTP/1.1 200 OK\r\nContent-Type: application/zip\r\nContent-Disposition: attachment; filename=\"photos.zip\"\r\n"
      + "Content-Length: \(Self.half.count * 2)\r\nConnection: close\r\n\r\n"
    held.append(connection)
    connection.send(content: Data(head.utf8) + Self.half, completion: .contentProcessed { _ in })
  }

  func sendTheRest() {
    for connection in held { connection.send(content: Self.half, completion: .contentProcessed { _ in connection.cancel() }) }
    held.removeAll()
  }

  func stop() {
    listener.cancel()
    for connection in held { connection.cancel() }
  }
}

@Suite("A download leaves no empty tab or old row behind", .serialized, .loadsPages, .timeLimit(.minutes(2)))
struct RetryClearsUpTests {
  enum Place: Sendable { case normal, incognito, onlyIncognitoTab }
  enum Answer: CaseIterable, Sendable { case download, cancel, pageCrashes, showsAPage }

  static func until(_ what: String, _ isTrue: () async throws -> Bool) async throws {
    let deadline = Date.now.addingTimeInterval(30)
    while Date.now < deadline {
      if try await isTrue() { return }
      try await Task.sleep(for: .milliseconds(10))
    }
    Issue.record("timed out waiting for \(what)")
  }

  private static func fail(_ url: URL, from local: URL, isPrivate: Bool, in center: DownloadCenter) async throws -> String {
    let window = try PageWindow()
    defer { window.close() }
    let download = try await window.show(WKWebView()).startDownload(using: URLRequest(url: local))
    center.track(download, isPrivate: isPrivate)
    download.delegate = nil
    let response = URLResponse(url: url, mimeType: "application/zip", expectedContentLength: 9, textEncodingName: nil)
    _ = await center.download(download, decideDestinationUsing: response, suggestedFilename: "photos.zip")
    center.download(download, didFailWithError: URLError(.networkConnectionLost), resumeData: nil)
    return try #require(center.items.last?.id).uuidString.lowercased()
  }

  @Test("The old row goes once the download starts, and the tab closes if it only asked for the file", .serialized, arguments: Answer.allCases)
  func retry(answer: Answer) async throws {
    try await Self.retry(place: .normal, answer: answer)
  }

  @Test("In Incognito, the old row goes once the download starts, and the tab closes if it only asked for the file", .serialized, arguments: Answer.allCases)
  func retryInIncognito(answer: Answer) async throws {
    try await Self.retry(place: .incognito, answer: answer)
  }

  @Test("The only Incognito tab stays open after a retry, and the old row goes once the download starts", .serialized, arguments: Answer.allCases)
  func retryInTheOnlyIncognitoTab(answer: Answer) async throws {
    try await Self.retry(place: .onlyIncognitoTab, answer: answer)
  }

  private static func retry(place: Place, answer: Answer) async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let server = try await FileServer()
    defer { server.stop() }
    let (runtime, _) = await scratch.openRuntime()
    let isPrivate = place != .normal
    let center = DownloadCenter(directory: scratch.root.appending(path: "Downloads"), privateRoot: scratch.root.appending(path: "Private"))
    let web = WebSession(snapshots: TabSnapshotStore(directory: nil), downloads: center, sessions: SessionStateStore(directory: nil))
    let recorder = DownloadRecorder(runtime: runtime, forwardingTo: nil)
    center.observer = recorder
    let model = AppModel(core: runtime)
    web.attach(model)
    LiveLibrarySource.clearsUpRetries(of: web, in: runtime, recorder: recorder)
    let library = LiveLibrarySource(
      runtime: runtime, downloadsDirectory: nil,
      actions: LibraryActions(
        cancelDownload: { _ in }, retryDownload: { LiveLibrarySource.retryDownload($0, from: $1, model: model, web: web) },
        retryPrivateDownload: { LiveLibrarySource.retryPrivateDownload($0, model: model, web: web) }, spaces: { SpacesState(sync: .off) },
        privateDownloads: { LiveLibrarySource.privateItems(from: center, showingPrivate: model.isShowingPrivate) }))
    let port = try #require(server.listener.port).rawValue
    let site = try #require(URL(string: "http://127.0.0.1:\(port)/"))

    model.isIncognito = isPrivate
    let first = try runtime.validateExternalUrl(site.absoluteString, source: .typed)
    #expect(model.openPage(first, isPrivate: isPrivate))
    let earlier = try #require(model.selectedTab)
    let window = try PageWindow()
    defer { window.close() }
    try window.show(web.show(earlier))
    try await StopBeforeStartTests.until("the first page") { web.existingTab(earlier.id)?.lastCommittedURL != nil }
    #expect(model.openPage(first, isPrivate: isPrivate))
    let neighbour = try #require(model.selectedTab?.id)
    #expect(model.selectTab(id: earlier.id))

    let file = site.appending(path: answer == .showsAPage ? "sign-in" : "photos.zip")
    let local = scratch.root.appending(path: "photos.zip")
    try Data(count: 9).write(to: local)
    let failed = try await Self.fail(file, from: local, isPrivate: isPrivate, in: center)
    try await Self.until("the failed row") { try await library.downloads().first { $0.id == failed }?.state == .failed }
    server.asked.removeAll()
    try await library.retryDownload(id: failed)
    let retried = try #require(model.selectedTab)
    #expect(retried.id != earlier.id && retried.isPrivate == isPrivate)
    if place == .onlyIncognitoTab {
      for id in [earlier.id, neighbour] { model.closeTab(id: id) }
      web.sync(with: model.tabs)
    }
    let tab = try window.show(web.show(retried))

    let starts = answer == .download
    if answer == .showsAPage {
      try await StopBeforeStartTests.until("the page") { tab.lastCommittedURL == file }
    } else {
      try await StopBeforeStartTests.until("the question") { !tab.state.requests.isEmpty }
      let request = try #require(tab.state.requests.first)
      switch answer {
      case .download: request.answer(.accepted)
      case .cancel: request.answer(.declined)
      default: tab.webViewWebContentProcessDidTerminate(try #require(tab.webView))
      }
    }
    let closes = answer == .download || answer == .cancel ? place != .onlyIncognitoTab : false
    if starts {
      try await Self.until("the download") { center.items.contains { $0.phase == .running } }
      try await Self.until("the old row to go") { try await !library.downloads().contains { $0.id == failed } }
    }
    if closes {
      try await Self.until("the tab to close") { !model.tabs.tabs.contains { $0.id == retried.id } }
    } else {
      try await Task.sleep(for: .milliseconds(300))
    }

    let others = place == .onlyIncognitoTab ? [] : [earlier.id, neighbour]
    #expect(Set(model.tabs.tabs.map(\.id)) == Set(others + (closes ? [] : [retried.id])))
    #expect(model.tabs.selectedId == (closes ? earlier.id : retried.id))
    #expect(runtime.client?.tabs.snapshot().archivedCount == 0)
    #expect(model.isIncognito == isPrivate)
    #expect(try await library.downloads().contains { $0.id == failed } == !starts)

    web.sync(with: model.tabs)
    #expect((web.existingTab(retried.id) == nil) == closes)
    if starts {
      server.sendTheRest()
      try await StopBeforeStartTests.until("the file") { center.items.contains { center.finishedFile(for: $0.id) != nil } }
      let done = try #require(center.items.first { center.finishedFile(for: $0.id) != nil })
      #expect(done.received == Int64(FileServer.half.count * 2))
      #expect(server.asked == ["/photos.zip"])
    }
    web.closeAllPages()
    await runtime.close()
  }
}

@Suite("A download that opens in a new tab leaves no empty tab behind", .serialized, .loadsPages, .timeLimit(.minutes(2)))
struct NewTabDownloadTests {
  typealias Answer = RetryClearsUpTests.Answer
  enum Way: Sendable { case link, linkInBackground, address }

  @Test("A link or address that is a download leaves no tab once it is answered", arguments: [(Way.link, false), (.link, true), (.linkInBackground, false), (.address, false)])
  func newTab(way: Way, isPrivate: Bool) async throws {
    for answer in way == .link ? Answer.allCases : [.download, .cancel] { try await Self.newTab(way: way, isPrivate: isPrivate, answer: answer) }
  }

  private static func newTab(way: Way, isPrivate: Bool, answer: Answer) async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let server = try await FileServer()
    defer { server.stop() }
    let (runtime, _) = await scratch.openRuntime()
    let center = DownloadCenter(directory: scratch.root.appending(path: "Downloads"), privateRoot: scratch.root.appending(path: "Private"))
    let web = WebSession(snapshots: TabSnapshotStore(directory: nil), downloads: center, sessions: SessionStateStore(directory: nil))
    let model = AppModel(core: runtime)
    web.attach(model)
    LiveLibrarySource.clearsUpRetries(of: web, in: runtime, recorder: DownloadRecorder(runtime: runtime, forwardingTo: nil))
    let port = try #require(server.listener.port).rawValue
    let site = try #require(URL(string: "http://127.0.0.1:\(port)/"))
    let file = site.appending(path: answer == .showsAPage ? "sign-in" : "photos.zip")

    model.isIncognito = isPrivate
    let page = try runtime.validateExternalUrl(site.absoluteString, source: .typed)
    #expect(model.openPage(page, isPrivate: isPrivate))
    let opener = try #require(model.selectedTab)
    let window = try PageWindow()
    defer { window.close() }
    let openerTab = try window.show(web.show(opener))
    try await StopBeforeStartTests.until("the first page") { openerTab.lastCommittedURL != nil && !openerTab.state.isLoading }
    #expect(model.openPage(page, isPrivate: isPrivate))
    let neighbour = try #require(model.selectedTab?.id)
    #expect(model.selectTab(id: opener.id))

    switch way {
    case .link:
      _ = try await openerTab.webView?.evaluateJavaScript("const a = document.createElement('a'); a.href = '\(file)'; a.target = '_blank'; document.body.append(a); a.click(); 1")
    case .linkInBackground:
      web.openInNewTab(file, from: openerTab, background: true)
    case .address:
      #expect(model.openPage(try runtime.validateExternalUrl(file.absoluteString, source: .typed), isPrivate: isPrivate))
    }
    let known = [opener.id, neighbour]
    try await StopBeforeStartTests.until("the new tab") { model.tabs.tabs.contains { !known.contains($0.id) } }
    let opened = try #require(model.tabs.tabs.first { !known.contains($0.id) })
    let tab = try window.show(web.show(opened))
    #expect((model.tabs.selectedId == opened.id) == (way != .linkInBackground))

    if answer == .showsAPage {
      try await StopBeforeStartTests.until("the page") { tab.lastCommittedURL == file }
    } else {
      try await StopBeforeStartTests.until("the question") { !tab.state.requests.isEmpty }
      #expect(model.tabs.tabs.count == 3)
      let request = try #require(tab.state.requests.first)
      switch answer {
      case .download: request.answer(.accepted)
      case .cancel: request.answer(.declined)
      default: tab.webViewWebContentProcessDidTerminate(try #require(tab.webView))
      }
    }
    let closes = answer == .download || answer == .cancel
    if closes {
      try await RetryClearsUpTests.until("the tab to close") { !model.tabs.tabs.contains { $0.id == opened.id } }
      if way != .address { #expect(model.tabs.selectedId == opener.id) }
    } else {
      try await Task.sleep(for: .milliseconds(300))
    }
    #expect(Set(model.tabs.tabs.map(\.id)) == Set(known + (closes ? [] : [opened.id])))
    #expect(runtime.client?.tabs.snapshot().archivedCount == 0)
    #expect(model.isIncognito == isPrivate)
    if answer == .download {
      web.sync(with: model.tabs)
      server.sendTheRest()
      try await StopBeforeStartTests.until("the file") { center.items.contains { center.finishedFile(for: $0.id) != nil } }
      #expect(server.asked.filter { $0 == "/photos.zip" }.count == 1)
    }
    web.closeAllPages()
    await runtime.close()
  }
}

@Suite("A tab with something to go back to stays after a download", .serialized, .loadsPages, .timeLimit(.minutes(2)))
struct TabsThatStayTests {
  @Test("A tab with a page behind it, and the only Incognito tab, stay after a download")
  func tabsThatStay() async throws {
    for isPrivate in [false, true] {
      let scratch = try Scratch()
      defer { scratch.remove() }
      let server = try await FileServer()
      defer { server.stop() }
      let (runtime, _) = await scratch.openRuntime()
      let center = DownloadCenter(directory: scratch.root.appending(path: "Downloads"), privateRoot: scratch.root.appending(path: "Private"))
      let web = WebSession(snapshots: TabSnapshotStore(directory: nil), downloads: center, sessions: SessionStateStore(directory: nil))
      let model = AppModel(core: runtime)
      web.attach(model)
      model.isIncognito = isPrivate
      let port = try #require(server.listener.port).rawValue
      let site = try #require(URL(string: "http://127.0.0.1:\(port)/")), file = site.appending(path: "photos.zip")
      #expect(model.openPage(try runtime.validateExternalUrl((isPrivate ? file : site).absoluteString, source: .typed), isPrivate: isPrivate))
      let opened = try #require(model.selectedTab), tab = web.show(opened)
      let window = try PageWindow()
      defer { window.close() }
      try window.show(tab)
      if !isPrivate {
        try await StopBeforeStartTests.until("the page") { tab.lastCommittedURL == site && !tab.state.isLoading }
        tab.load(file)
      }
      try await StopBeforeStartTests.until("the question") { !tab.state.requests.isEmpty }
      try #require(tab.state.requests.first).answer(.accepted)
      try await RetryClearsUpTests.until("the download") { center.items.contains { $0.phase == .running } }
      try await Task.sleep(for: .milliseconds(300))
      #expect(model.tabs.tabs.map(\.id) == [opened.id])
      web.closeAllPages()
      await runtime.close()
    }
  }

  @Test("A tab that Ardia restored with its earlier pages stays after a download")
  func restoredTabStays() async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let server = try await FileServer()
    defer { server.stop() }
    let (runtime, _) = await scratch.openRuntime()
    let center = DownloadCenter(directory: scratch.root.appending(path: "Downloads"), privateRoot: scratch.root.appending(path: "Private"))
    let sessions = SessionStateStore(directory: scratch.root.appending(path: "Sessions"))
    let model = AppModel(core: runtime)
    let port = try #require(server.listener.port).rawValue
    let site = try #require(URL(string: "http://127.0.0.1:\(port)/sign-in"))
    let before = WebSession(snapshots: TabSnapshotStore(directory: nil), downloads: center, sessions: sessions)
    before.attach(model)
    #expect(model.openPage(try runtime.validateExternalUrl(site.absoluteString, source: .typed)))
    let opened = try #require(model.selectedTab), first = before.show(opened)
    let window = try PageWindow()
    defer { window.close() }
    try window.show(first)
    try await StopBeforeStartTests.until("the page") { first.lastCommittedURL == site && !first.state.isLoading }
    #expect(first.saveState() != nil)
    await sessions.flushed()

    server.files.insert("/sign-in")
    let after = WebSession(snapshots: TabSnapshotStore(directory: nil), downloads: center, sessions: sessions)
    after.attach(model)
    let tab = after.show(opened)
    try window.show(tab)
    try await StopBeforeStartTests.until("the question") { !tab.state.requests.isEmpty }
    #expect(tab.lastCommittedURL == nil)
    try #require(tab.state.requests.first).answer(.accepted)
    try await RetryClearsUpTests.until("the download") { center.items.contains { $0.phase == .running } }
    try await Task.sleep(for: .milliseconds(300))
    #expect(model.tabs.tabs.map(\.id) == [opened.id])
    before.closeAllPages()
    after.closeAllPages()
    await runtime.close()
  }
}
