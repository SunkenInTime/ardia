import ArdiaCoreKit
import ArdiaDeck
import ArdiaDesign
import ArdiaLibrary
import ArdiaSettings
import ArdiaShell
import ArdiaTestSupport
@testable import ArdiaWeb
import Foundation
import Testing
import UIKit
import UniformTypeIdentifiers
import WebKit
@testable import ArdiaRuntime

@Suite("Adapters over the real core", .timeLimit(.minutes(1)))
struct AdapterTests {
  @Test func livePageFollowsTheCurrentLayout() {
    let web = WebSession(
      snapshots: TabSnapshotStore(directory: nil), downloads: DownloadCenter(directory: nil), sessions: SessionStateStore(directory: nil))
    let core = CoreTab(id: "video", url: "", title: "", isPrivate: true, lastActiveMs: 1)
    let phone = UUID()
    let duo = UUID()
    let page = web.show(core, owner: phone).state
    web.parkLive(owner: phone)
    #expect(!page.isLive)
    web.show(core, owner: duo)
    page.zap = ElementZapSession()
    web.parkLive()
    web.parkLive(owner: phone)
    #expect(page.isLive)
    #expect(page.isZapping)
    web.parkLive(owner: duo)
    #expect(!page.isLive)
    #expect(!page.isZapping)
    web.show(core, owner: phone)
    #expect(page.isLive)
  }

  @Test("The deck lists open tabs, closes one with undo and moves tabs")
  func deck() async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let (runtime, _) = await scratch.openRuntime()
    let model = AppModel(core: runtime)
    let source = LiveDeckSource(runtime: runtime, model: model, tabsInUse: { [] })
    try runtime.apply(.open(url: "https://a.example/", isPrivate: false, fromAnotherApp: false), nowMs: 1)
    try runtime.apply(.open(url: "https://b.example/", isPrivate: false, fromAnotherApp: false), nowMs: 2)
    try runtime.apply(.open(url: "https://c.example/", isPrivate: true, fromAnotherApp: false), nowMs: 3)
    let tabs = source.snapshot.tabs
    #expect(Set(tabs.filter { !$0.isPrivate }.map(\.url)) == ["https://a.example/", "https://b.example/"])
    #expect(tabs.filter(\.isPrivate).count == 1)
    let first = try #require(tabs.first { $0.url == "https://a.example/" })
    let second = try #require(tabs.first { $0.url == "https://b.example/" })
    #expect(source.perform(.move(id: second.id, before: first.id)))
    #expect(runtime.tabsSnapshot().tabs.filter { !$0.isPrivate }.map(\.url) == ["https://b.example/", "https://a.example/"])
    #expect(first.host == "a.example")
    _ = try await runtime.commitNavigation(
      CoreNavigationCommit(
        tabId: second.id, navigationId: 1, url: "https://xn--bcher-kva.example/", title: "Bücher", faviconUrl: nil, transition: .link,
        canGoBack: false, canGoForward: false, committedMs: 4))
    let renamed = try #require(source.snapshot.tabs.first { $0.id == second.id })
    #expect(renamed.title == "Bücher")
    #expect(renamed.host == "bücher.example")
    #expect(runtime.readableUrl("https://xn--bcher-kva.example/a?b") == "https://bücher.example/a?b")
    #expect(runtime.readableUrl("https://xn--80ak6aa92e.com/") == "https://xn--80ak6aa92e.com/")
    #expect(source.perform(.close(ids: [first.id])))
    #expect(!source.snapshot.tabs.contains { $0.id == first.id })
    #expect(source.snapshot.canReopen)
    #expect(source.perform(.reopenLastClosed))
    #expect(source.snapshot.tabs.contains { $0.url == "https://a.example/" })
    #expect(source.perform(.closeAllPrivate))
    #expect(!source.snapshot.tabs.contains { $0.isPrivate })
    await runtime.close()
  }

  @Test("Undoing a close from another Space returns the deck to the restored tab's Space")
  func undoAcrossSpaces() async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let (runtime, _) = await scratch.openRuntime()
    let client = try #require(runtime.client)
    let model = AppModel(core: runtime)
    let source = LiveDeckSource(runtime: runtime, model: model, tabsInUse: { [] })
    _ = try client.tabs.setSpaces(spaces: TabSpaces(current: nil, defaultId: "home", known: ["home", "work"]))
    let open = { (url: String, space: String, now: Int64) throws -> String? in
      let request = OpenRequest(
        url: url, title: nil, origin: .typed, isPrivate: false, after: nil, selecting: true, spaceId: space, received: nil, pinnedKey: nil)
      return try runtime.applyMobile(.open(request: request), nowMs: now).opened?.id
    }
    let home = try #require(try open("https://home.example/", "home", 1))
    let work = try #require(try open("https://work.example/", "work", 2))
    model.refreshTabs()
    #expect(source.snapshot.currentSpaceId == "home")
    #expect(source.perform(.close(ids: [home])))
    #expect(source.perform(.selectSpace(id: "work")))
    #expect(source.snapshot.tabs(on: .normal).map(\.id) == [work])

    #expect(source.perform(.reopenLastClosed))
    #expect(source.snapshot.currentSpaceId == "home")
    #expect(source.snapshot.tabs(on: .normal).contains { $0.id == home })
    #expect(source.snapshot.selectedId == home)
    await runtime.close()
  }

  @Test("An archived tab comes back in one step and is the one shown")
  func restoreAnArchivedTab() async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let (runtime, _) = await scratch.openRuntime()
    let model = AppModel(core: runtime)
    let source = LiveDeckSource(runtime: runtime, model: model, tabsInUse: { [] })
    try runtime.apply(.open(url: "https://archived.example/", isPrivate: false, fromAnotherApp: false), nowMs: 1)
    try runtime.apply(.open(url: "https://shown.example/", isPrivate: false, fromAnotherApp: false), nowMs: 2)
    model.refreshTabs()
    let archived = try #require(source.snapshot.tabs.first { $0.url == "https://archived.example/" })
    #expect(source.perform(.close(ids: [archived.id])))
    #expect(!source.snapshot.tabs.contains { $0.id == archived.id })
    #expect(!source.restoreClosed(id: archived.id, selecting: true))
    #expect(await source.fetchClosed(id: archived.id.lowercased()) == archived.id)
    #expect(source.restoreClosed(id: archived.id, selecting: true))
    #expect(model.tabs.selectedId == archived.id)
    #expect(source.snapshot.tabs.count == 2)
    await runtime.close()
  }

  nonisolated struct EveryLinkSigned: LinkSigning {
    func isSigned(_ components: URLComponents) -> Bool { true }
  }

  @Test("The same archived link twice shows the tab whichever read ends first", arguments: [[0, 1], [1, 0]])
  func openTheSameArchivedLinkTwice(order: [Int]) async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let (runtime, _) = await scratch.openRuntime()
    let held = ClearOnLeavingTests.HeldWork()
    let model = AppModel(core: runtime, signer: EveryLinkSigned(), background: held)
    let source = LiveDeckSource(runtime: runtime, model: model, tabsInUse: { [] })
    model.fetchArchivedTab = { id in await source.fetchClosed(id: id) }
    model.restoreArchivedTab = { id, selecting in source.restoreClosed(id: id, selecting: selecting) }
    let archived = try #require(try runtime.apply(.open(url: "https://archived.example/", isPrivate: false, fromAnotherApp: false), nowMs: 1).selectedId)
    try runtime.apply(.open(url: "https://shown.example/", isPrivate: false, fromAnotherApp: false), nowMs: 2)
    model.refreshTabs()
    #expect(source.perform(.close(ids: [archived])))
    let link = try #require(URL(string: "ardiarust://tab/\(archived)?sig=signed"))
    model.receive(url: link)
    model.receive(url: link)
    for read in order { await held.work[read]() }
    #expect(model.tabs.selectedId == archived)
    #expect(model.shell.surface == .browsing)
    #expect(model.tabs.tabs.count == 2)
    await runtime.close()
  }

  @Test("An archived tab comes back behind when the person chose another Space while it was read")
  func chooseAnotherSpaceWhileAnArchivedTabIsRead() async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let (runtime, _) = await scratch.openRuntime()
    let client = try #require(runtime.client)
    let held = ClearOnLeavingTests.HeldWork()
    let model = AppModel(core: runtime, signer: EveryLinkSigned(), background: held)
    let source = LiveDeckSource(runtime: runtime, model: model, tabsInUse: { [] })
    model.fetchArchivedTab = { id in await source.fetchClosed(id: id) }
    model.restoreArchivedTab = { id, selecting in source.restoreClosed(id: id, selecting: selecting) }
    _ = try client.tabs.setSpaces(spaces: TabSpaces(current: nil, defaultId: "home", known: ["home", "work"]))
    let archived = try #require(try runtime.apply(.open(url: "https://archived.example/", isPrivate: false, fromAnotherApp: false), nowMs: 1).selectedId)
    let shown = try #require(try runtime.apply(.open(url: "https://shown.example/", isPrivate: false, fromAnotherApp: false), nowMs: 2).selectedId)
    model.refreshTabs()
    #expect(source.perform(.close(ids: [archived])))
    model.receive(url: try #require(URL(string: "ardiarust://tab/\(archived)?sig=signed")))
    #expect(source.perform(.selectSpace(id: "work")))
    let shell = model.shell
    await held.finish()
    #expect(source.snapshot.currentSpaceId == "work")
    #expect(model.tabs.selectedId == shown)
    #expect(model.shell == shell)
    #expect(model.tabs.tabs.contains { $0.id == archived })
    await runtime.close()
  }

  @Test("Keyboard undo of a close across Spaces opens the selected tab in the Space the deck shows")
  func keyboardUndoAcrossSpaces() async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let (runtime, _) = await scratch.openRuntime()
    let client = try #require(runtime.client)
    let model = AppModel(core: runtime)
    let source = LiveDeckSource(runtime: runtime, model: model, tabsInUse: { [] })
    let keys = BrowserKeyCommands(controller: DeckController(app: model, source: source))
    _ = try client.tabs.setSpaces(spaces: TabSpaces(current: nil, defaultId: "home", known: ["home", "work"]))
    let open = { (url: String, space: String, now: Int64) throws -> String? in
      let request = OpenRequest(
        url: url, title: nil, origin: .typed, isPrivate: false, after: nil, selecting: true, spaceId: space, received: nil, pinnedKey: nil)
      return try runtime.applyMobile(.open(request: request), nowMs: now).opened?.id
    }
    let work = try #require(try open("https://work.example/", "work", 1))
    let home = try #require(try open("https://home.example/", "home", 2))
    model.refreshTabs()
    #expect(source.snapshot.tabs.filter { [home, work].contains($0.id) }.map(\.id) == [work, home])
    #expect(source.perform(.close(ids: [home, work])))
    #expect(source.perform(.selectSpace(id: "work")))
    model.refreshTabs()

    keys.perform(.reopenClosedTab)
    let shown = source.snapshot
    #expect(shown.currentSpaceId == "home")
    #expect(model.tabs.selectedId == home)
    let selected = try #require(shown.tabs.first { $0.id == model.tabs.selectedId })
    #expect(selected.spaceId == shown.currentSpaceId)
    await runtime.close()
  }

  @Test("A new tab opens in the Space being viewed and a private tab has none")
  func newTabOpensInTheViewedSpace() async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let (runtime, _) = await scratch.openRuntime()
    let client = try #require(runtime.client)
    let model = AppModel(core: runtime)
    let source = LiveDeckSource(runtime: runtime, model: model, tabsInUse: { [] })
    _ = try client.tabs.setSpaces(spaces: TabSpaces(current: nil, defaultId: "home", known: ["home", "work"]))
    model.refreshTabs()
    #expect(source.perform(.selectSpace(id: "work")))
    let id = try #require(try runtime.apply(.open(url: "https://a.example/", isPrivate: false, fromAnotherApp: false), nowMs: 1).selectedId)
    #expect(runtime.tabsSnapshot().tabs.first { $0.id == id }?.spaceId == "work")
    let privateId = try #require(try runtime.apply(.open(url: "https://b.example/", isPrivate: true, fromAnotherApp: false), nowMs: 2).selectedId)
    #expect(runtime.tabsSnapshot().tabs.first { $0.id == privateId }?.spaceId == nil)
    await runtime.close()
  }

  @Test("A link opens in the Space of the page it is on, whichever Space is being viewed")
  func linkOpensInTheSpaceOfItsPage() async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let (runtime, _) = await scratch.openRuntime()
    let client = try #require(runtime.client)
    let model = AppModel(core: runtime)
    let source = LiveDeckSource(runtime: runtime, model: model, tabsInUse: { [] })
    let web = WebSession(
      snapshots: TabSnapshotStore(directory: nil), downloads: DownloadCenter(directory: nil), sessions: SessionStateStore(directory: nil))
    web.attach(model)
    _ = try client.tabs.setSpaces(spaces: TabSpaces(current: nil, defaultId: "home", known: ["home", "work"]))
    let request = OpenRequest(
      url: "https://work.example/", title: nil, origin: .typed, isPrivate: false, after: nil, selecting: true, spaceId: "work",
      received: nil, pinnedKey: nil)
    _ = try runtime.applyMobile(.open(request: request), nowMs: 1)
    model.refreshTabs()
    let page = web.show(try #require(model.selectedTab), owner: UUID())
    let space = { (url: String) in runtime.tabsSnapshot().tabs.first { $0.url == url }?.spaceId }

    web.openInNewTab(try #require(URL(string: "https://unviewed.example/")), from: page, background: true)
    #expect(model.tabs.selectedId == page.id)
    #expect(space("https://unviewed.example/") == "work")
    #expect(source.perform(.selectSpace(id: "home")))
    web.openInNewTab(try #require(URL(string: "https://viewed.example/")), from: page, background: true)
    #expect(model.tabs.selectedId == page.id)
    #expect(space("https://viewed.example/") == "work")
    #expect(source.snapshot.currentSpaceId == "home")
    web.peek(try #require(URL(string: "https://peek.example/")), from: page)
    let peek = try #require(web.peek).tab
    web.openInNewTab(try #require(URL(string: "https://peeked.example/")), from: peek, background: true)
    #expect(model.tabs.selectedId == page.id)
    #expect(space("https://peeked.example/") == "work")
    web.closePeek()
    await runtime.close()
  }

  @Test("The Space being viewed follows the page, at launch and when another tab is opened or picked")
  func viewedSpaceFollowsThePage() async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let (runtime, _) = await scratch.openRuntime()
    let client = try #require(runtime.client)
    _ = try client.tabs.setSpaces(spaces: TabSpaces(current: nil, defaultId: "home", known: ["home", "work"]))
    let request = OpenRequest(
      url: "https://work.example/", title: nil, origin: .typed, isPrivate: false, after: nil, selecting: true, spaceId: "work",
      received: nil, pinnedKey: nil)
    let work = try #require(try runtime.applyMobile(.open(request: request), nowMs: 1).opened?.id)

    let model = AppModel(core: runtime)
    let source = LiveDeckSource(runtime: runtime, model: model, tabsInUse: { [] })
    #expect(source.snapshot.currentSpaceId == "work")
    let deck = DeckController(app: model, source: source)
    #expect(model.spaceScope.current == "work")
    let open = { (url: String, isPrivate: Bool) throws -> CoreTab? in
      model.openPage(try runtime.validateExternalUrl(url, source: .typed), isPrivate: isPrivate)
      return model.selectedTab
    }
    #expect(try open("https://launch.example/", false)?.spaceId == "work")

    #expect(source.perform(.selectSpace(id: "home")))
    model.handle(.resync)
    #expect(source.snapshot.currentSpaceId == "home")
    let home = try #require(try open("https://home.example/", false))
    #expect(home.spaceId == "home")
    deck.deck.refresh()
    #expect(model.spaceScope.current == "home")
    model.selectTab(id: work)
    #expect(source.snapshot.currentSpaceId == "work")
    #expect(model.spaceScope.current == "work")
    #expect(try open("https://picked.example/", false)?.spaceId == "work")

    _ = try open("https://private.example/", true)
    #expect(source.snapshot.currentSpaceId == "work")
    #expect(source.perform(.selectSpace(id: "home")))
    model.closeTab(id: home.id)
    #expect(source.snapshot.currentSpaceId == "home")

    #expect(source.perform(.moveToSpace(id: work, spaceId: "deleted")))
    #expect(source.perform(.selectSpace(id: "work")))
    model.selectTab(id: work)
    #expect(source.currentSpaceId == "home")
    await runtime.close()
  }

  @Test("A tab opened before sync has loaded the spaces keeps the space being viewed")
  func newTabKeepsItsSpaceBeforeTheSpacesLoad() async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let (runtime, _) = await scratch.openRuntime()
    let client = try #require(runtime.client)
    #expect(client.tabs.spaces().isEmpty)
    runtime.setNewTabSpace("work")
    let opened = try runtime.apply(.open(url: "https://mail.example/", isPrivate: false, fromAnotherApp: true), nowMs: 1)
    #expect(opened.selected?.spaceId == "work")
    await runtime.close()
  }

  @Test("Closing the page on screen shows the space of the page that takes its place, and closing it from Tabs doesn't")
  func viewedSpaceFollowsTheReplacementPage() async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let (runtime, _) = await scratch.openRuntime()
    let client = try #require(runtime.client)
    _ = try client.tabs.setSpaces(spaces: TabSpaces(current: nil, defaultId: "home", known: ["home", "work"]))
    let model = AppModel(core: runtime)
    let source = LiveDeckSource(runtime: runtime, model: model, tabsInUse: { [] })
    let open = { (space: String) throws -> CoreTab in
      #expect(source.perform(.selectSpace(id: space)))
      model.openPage(try runtime.validateExternalUrl("https://\(space).example/", source: .typed))
      return try #require(model.selectedTab)
    }
    let home = try open("home")
    var work = try open("work")
    #expect(source.snapshot.currentSpaceId == "work")
    model.closeTab(id: work.id)
    #expect(model.tabs.selectedId == home.id)
    #expect(source.snapshot.currentSpaceId == "home")

    work = try open("work")
    model.send(.openDeck)
    model.closeTab(id: work.id)
    #expect(source.snapshot.currentSpaceId == "work")
    await runtime.close()
  }

  @Test("Close Duplicates keeps the copy in use and closes the others")
  func closeDuplicatesKeepsTheCopyInUse() async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let (runtime, _) = await scratch.openRuntime()
    let model = AppModel(core: runtime)
    var inUse: Set<String> = []
    let source = LiveDeckSource(runtime: runtime, model: model, tabsInUse: { inUse })
    let open = { (url: String, now: Int64) throws -> String in
      let request = OpenRequest(
        url: url, title: nil, origin: .typed, isPrivate: false, after: nil, selecting: true, spaceId: nil, received: nil, pinnedKey: nil)
      return try #require(try runtime.applyMobile(.open(request: request), nowMs: now).opened?.id)
    }
    let playing = try open("https://same.example/", 1)
    let idle = try open("https://same.example/", 2)
    _ = try open("https://other.example/", 3)
    #expect(source.duplicateTabIDs() == [playing])
    inUse = [playing]
    #expect(source.duplicateTabIDs() == [idle])
    #expect(source.closeDuplicates() == [idle])
    await runtime.close()
  }

  @Test("Inactive tabs archive only after someone picks an interval, and a tab in use stays open")
  func archiveInactiveTabsNeedsAChosenInterval() async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let (runtime, _) = await scratch.openRuntime()
    let client = try #require(runtime.client)
    let model = AppModel(core: runtime)
    var inUse: Set<String> = []
    let source = LiveDeckSource(runtime: runtime, model: model, tabsInUse: { inUse }, wallClockMs: { 400 * 86_400_000 })
    let open = { (url: String, now: Int64) throws -> String in
      try #require(try runtime.apply(.open(url: url, isPrivate: false, fromAnotherApp: false), nowMs: now).selectedId)
    }
    let playing = try open("https://playing.example/", 1)
    _ = try open("https://idle.example/", 2)
    let selected = try open("https://selected.example/", 3)
    #expect(!source.archiveInactiveTabs())
    #expect(runtime.tabsSnapshot().tabs.count == 3)
    try client.settings.set(key: .autoArchiveInterval, value: .text("week"))
    inUse = [playing]
    #expect(source.archiveInactiveTabs())
    #expect(Set(model.tabs.tabs.map(\.id)) == [playing, selected])
    #expect(!source.archiveInactiveTabs())
    await runtime.close()
  }

  @Test("Moving a tab to a Space succeeds only when the tab lands there")
  func moveToSpaceReportsTheStoredOutcome() async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let (runtime, _) = await scratch.openRuntime()
    let model = AppModel(core: runtime)
    let source = LiveDeckSource(runtime: runtime, model: model, tabsInUse: { [] })
    let id = try #require(try runtime.apply(.open(url: "https://a.example/", isPrivate: false, fromAnotherApp: false), nowMs: 1).selectedId)
    #expect(source.perform(.moveToSpace(id: id, spaceId: "work")))
    #expect(runtime.tabsSnapshot().tabs.first { $0.id == id }?.spaceId == "work")
    #expect(source.perform(.close(ids: [id])))
    #expect(!source.perform(.moveToSpace(id: id, spaceId: "home")))
    #expect(!source.perform(.moveToSpace(id: "missing", spaceId: "work")))
    await runtime.close()
  }

  @Test("The cached deck matches a fresh read after public navigation, private navigation and an external close")
  func deckNavigation() async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let (runtime, _) = await scratch.openRuntime()
    let client = try #require(runtime.client)
    let model = AppModel(core: runtime)
    let source = LiveDeckSource(runtime: runtime, model: model, tabsInUse: { [] })
    try runtime.apply(.open(url: "https://a.example/", isPrivate: false, fromAnotherApp: false), nowMs: 1)
    try runtime.apply(.open(url: "https://private.example/", isPrivate: true, fromAnotherApp: false), nowMs: 2)
    let initial = source.snapshot
    let tab = try #require(initial.tabs.first { !$0.isPrivate })
    let privateTab = try #require(initial.tabs.first { $0.isPrivate })
    #expect(source.fullReads == 1)
    var events = runtime.mobileEvents().makeAsyncIterator()

    let commit = try await runtime.commitNavigation(
      CoreNavigationCommit(
        tabId: tab.id, navigationId: 1, url: "https://next.example/page", title: "Next", faviconUrl: nil, transition: .link,
        canGoBack: true, canGoForward: false, committedMs: 3))
    let change = await tabsChange(at: commit.revision, in: &events) ?? nil
    #expect(change?.upserted.map(\.id) == [tab.id])
    let patched = source.snapshot
    #expect(source.fullReads == 1)
    #expect(patched == LiveDeckSource(runtime: runtime, model: model, tabsInUse: { [] }).snapshot)
    let updated = try #require(patched.tabs.first { $0.id == tab.id })
    #expect(updated.title == "Next")
    #expect(updated.url == "https://next.example/page")
    #expect(updated.host == "next.example")

    let privateCommit = try await runtime.commitNavigation(
      CoreNavigationCommit(
        tabId: privateTab.id, navigationId: 1, url: "https://private.example/next", title: "Private", faviconUrl: nil, transition: .link,
        canGoBack: true, canGoForward: false, committedMs: 4))
    let privateChange = await tabsChange(at: privateCommit.revision, in: &events)
    #expect(privateChange == .some(nil))
    #expect(source.snapshot == LiveDeckSource(runtime: runtime, model: model, tabsInUse: { [] }).snapshot)
    #expect(source.fullReads == 2)

    let closed = try client.tabs.apply(action: .close(id: tab.id), nowMs: 5)
    let closeChange = await tabsChange(at: closed.revision, in: &events)
    #expect(closeChange == .some(nil))
    #expect(source.snapshot == LiveDeckSource(runtime: runtime, model: model, tabsInUse: { [] }).snapshot)
    #expect(source.fullReads == 3)
    await runtime.close()
  }

  private func tabsChange(at revision: UInt64, in events: inout AsyncStream<MobileEvent>.Iterator) async -> TabsChange?? {
    while let event = await events.next(isolation: #isolation) {
      if case .tabsChanged(revision, let change) = event { return change }
    }
    return nil
  }

  @Test("History pages by day and deletes visits")
  func history() async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let (runtime, _) = await scratch.openRuntime()
    let now = Date().unixMilliseconds
    let tabId = try #require(try runtime.apply(.open(url: "https://a.example/", isPrivate: false, fromAnotherApp: false), nowMs: now).selectedId)
    for (index, url) in ["https://a.example/", "https://b.example/", "https://c.example/"].enumerated() {
      _ = try await runtime.commitNavigation(
        CoreNavigationCommit(
          tabId: tabId, navigationId: UInt64(index + 1), url: url, title: url, faviconUrl: nil, transition: .link, canGoBack: index > 0,
          canGoForward: false, committedMs: now - Int64(index) * 1000))
    }
    let library = LiveLibrarySource(runtime: runtime, downloadsDirectory: nil, actions: .none)
    let visits = try await library.history(query: "")
    #expect(visits.count == 3)
    let filtered = try await library.history(query: "b.example")
    #expect(filtered.map(\.url) == ["https://b.example/"])
    try await library.deleteVisits(ids: filtered.map(\.id))
    #expect(try await library.history(query: "").map(\.url).sorted() == ["https://a.example/", "https://c.example/"])
    await runtime.close()
  }

  @Test("Talk to Me choices saved by an older version carry over, and the old copy stays until a later launch")
  func talkToMeCarryOver() async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let (runtime, _) = await scratch.openRuntime()
    let settings = try #require(runtime.client?.settings)
    let defaults = ScratchDefaults()
    let (on, voice, speed) = ("ArdiaTalkToMeOn", "ArdiaTalkToMeVoice", "ArdiaTalkToMeSpeed")
    let explicit = { Set(settings.all().filter(\.isExplicit).map(\.name)).intersection(["talkToMe.enabled", "talkToMe.voice", "talkToMe.speed"]) }

    SettingsBridge.carryTalkToMe(settings, defaults: defaults)
    SettingsBridge.updateOldTalkToMe(.talkToMe, to: .bool(true), defaults: defaults)
    #expect(settings.get(key: .talkToMe) == .bool(false))
    #expect(explicit().isEmpty)
    #expect(defaults.object(forKey: on) == nil)

    for (oldOn, oldVoice, oldSpeed) in [("loud", "Nobody", 1.3), ("loud", 7, "fast")] as [(Any, Any, Any)] {
      defaults.set(oldOn, forKey: on)
      defaults.set(oldVoice, forKey: voice)
      defaults.set(oldSpeed, forKey: speed)
      SettingsBridge.carryTalkToMe(settings, defaults: defaults)
      #expect(explicit().isEmpty)
    }

    defaults.set(true, forKey: on)
    defaults.set("Maeve", forKey: voice)
    defaults.set(1.1, forKey: speed)
    try settings.set(key: .talkToMeVoice, value: .text("Miles"))
    SettingsBridge.carryTalkToMe(settings, defaults: defaults)
    #expect(settings.get(key: .talkToMe) == .bool(true))
    #expect(settings.get(key: .talkToMeVoice) == .text("Miles"))
    #expect(settings.get(key: .talkToMeSpeed) == .number(1.1))
    #expect(defaults.object(forKey: on) as? Bool == true)
    #expect(defaults.object(forKey: voice) == nil)
    #expect(defaults.object(forKey: speed) as? Double == 1.1)

    SettingsBridge.updateOldTalkToMe(.talkToMe, to: .bool(false), defaults: defaults)
    #expect(defaults.object(forKey: on) as? Bool == false)
    SettingsBridge.carryTalkToMe(settings, defaults: defaults)
    #expect(settings.get(key: .talkToMe) == .bool(true))
    #expect(defaults.object(forKey: on) == nil)
    #expect(defaults.object(forKey: speed) == nil)
    await runtime.close()
  }

  @Test("Settings round trip through the core with value conversions")
  func settings() async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let (runtime, _) = await scratch.openRuntime()
    let client = try #require(runtime.client)
    let keys = SettingsBridge.coreKeys(client.settings)
    #expect(keys[.autoArchiveInterval] != nil)
    #expect(keys[.searchEngine] != nil)
    let popOut = try #require(keys[.autoPictureInPicture])
    #expect(SettingsBridge.appValue(client.settings.get(key: popOut), for: .autoPictureInPicture) == .bool(true))
    try client.settings.set(key: popOut, value: .bool(false))
    #expect(SettingsBridge.appValue(client.settings.get(key: popOut), for: .autoPictureInPicture) == .bool(false))
    let keepsPlaying = try #require(keys[.keepsPlaying])
    #expect(SettingsBridge.appValue(client.settings.get(key: keepsPlaying), for: .keepsPlaying) == .bool(true))
    let media = try #require(keys[.mediaSkipSeconds])
    try client.settings.set(key: media, value: try #require(SettingsBridge.coreValue(.number(30), for: .mediaSkipSeconds)))
    #expect(SettingsBridge.appValue(client.settings.get(key: media), for: .mediaSkipSeconds) == .number(30))
    let telemetry = try #require(keys[.telemetrySharing])
    try client.settings.set(key: telemetry, value: try #require(SettingsBridge.coreValue(.bool(true), for: .telemetrySharing)))
    #expect(SettingsBridge.appValue(client.settings.get(key: telemetry), for: .telemetrySharing) == .bool(true))
    let tint = try #require(keys[.barTint])
    #expect(SettingsBridge.unchosen(client.settings) == [.barTint])
    try client.settings.set(key: tint, value: .text("none"))
    #expect(SettingsBridge.unchosen(client.settings).isEmpty)
    let collapse = try #require(keys[.collapseBottomBar])
    #expect(SettingsBridge.appValue(client.settings.get(key: collapse), for: .collapseBottomBar) == .bool(true))
    try client.settings.set(key: collapse, value: .bool(false))
    #expect(SettingsBridge.appValue(client.settings.get(key: collapse), for: .collapseBottomBar) == .bool(false))
    let swipe = try #require(keys[.swipeNavigation])
    #expect(SettingsBridge.appValue(client.settings.get(key: swipe), for: .swipeNavigation) == .text("screenEdges"))
    for value in ["anywhere", "disabled", "screenEdges"] {
      try client.settings.set(key: swipe, value: .text(value))
      #expect(SettingsBridge.appValue(client.settings.get(key: swipe), for: .swipeNavigation) == .text(value))
    }
    await runtime.close()
  }

  @Test func readerPreferencesCarryOnceAndKeepExplicitSettings() async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let (runtime, _) = await scratch.openRuntime()
    let settings = try #require(runtime.client?.settings)
    let defaults = ScratchDefaults()
    try settings.set(key: .readerSizeStep, value: .number(4))
    try settings.set(key: .readerSerif, value: .bool(true))
    try settings.set(key: .readerTheme, value: .text("sepia"))
    defaults.set(5, forKey: "reader.step")
    defaults.set(false, forKey: "reader.serif")
    defaults.set("invalid", forKey: "reader.theme")
    await SettingsBridge.carryReaderPreferences(settings, defaults: defaults) { _ in throw ScratchProblem.sqlite }
    #expect(defaults.object(forKey: "reader.step.carried") == nil)
    #expect(defaults.object(forKey: "reader.serif.carried") == nil)
    await SettingsBridge.carryReaderPreferences(settings, defaults: defaults)
    let keys = SettingsBridge.coreKeys(settings)
    #expect(keys[.readerSizeStep] == .readerSizeStep)
    #expect(keys[.readerSerif] == .readerSerif)
    #expect(keys[.readerTheme] == .readerTheme)
    #expect(settings.get(key: .readerSizeStep) == .number(5))
    #expect(settings.get(key: .readerSerif) == .bool(false))
    #expect(defaults.object(forKey: "reader.step") as? Int == 5)
    #expect(defaults.object(forKey: "reader.serif") as? Bool == false)
    #expect(defaults.string(forKey: "reader.theme") == "invalid")
    #expect(defaults.object(forKey: "reader.theme.carried") == nil)
    #expect(defaults.bool(forKey: "reader.step.carried"))
    #expect(defaults.bool(forKey: "reader.serif.carried"))
    await runtime.close()

    let (second, _) = await scratch.openRuntime()
    let saved = try #require(second.client?.settings)
    #expect(saved.get(key: .readerSizeStep) == .number(5))
    #expect(saved.get(key: .readerSerif) == .bool(false))
    #expect(saved.get(key: .readerTheme) == .text("sepia"))
    try saved.set(key: .readerSizeStep, value: .number(6))
    defaults.set("dark", forKey: "reader.theme")
    await SettingsBridge.carryReaderPreferences(saved, defaults: defaults)
    #expect(saved.get(key: .readerSizeStep) == .number(6))
    #expect(defaults.object(forKey: "reader.step") == nil)
    #expect(defaults.object(forKey: "reader.step.carried") == nil)
    #expect(defaults.object(forKey: "reader.serif") == nil)
    #expect(defaults.string(forKey: "reader.theme") == "dark")
    await second.close()

    let (third, _) = await scratch.openRuntime()
    let retried = try #require(third.client?.settings)
    #expect(retried.get(key: .readerTheme) == .text("dark"))
    await SettingsBridge.carryReaderPreferences(retried, defaults: defaults)
    #expect(defaults.object(forKey: "reader.theme") == nil)
    #expect(defaults.object(forKey: "reader.theme.carried") == nil)
    await third.close()
  }

  @Test("A person's own search engine is saved, chosen, searched with and removed")
  func customEngine() async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let (runtime, _) = await scratch.openRuntime()
    let client = try #require(runtime.client)
    let omnibox = LiveOmnibox(runtime: runtime)
    let saved = try omnibox.saveSiteSearch(.engine, id: nil, name: "Docs", keyword: "docs", url: "https://docs.example/?q=%s", brandColor: "")
    let engine = try #require(omnibox.siteSearches(.engine).first)
    #expect(saved == .saved(engine))
    try client.settings.set(key: .searchEngine, value: .text(engine.id))
    runtime.configureOmnibox(client)
    #expect(omnibox.currentEngine() == OmniboxEngine(id: engine.id, name: "Docs"))
    #expect(omnibox.resolve("rust core") == "https://docs.example/?q=rust%20core")
    #expect(omnibox.remoteRequest("rust core") == nil)
    #expect(LiveSettings.row(client.omnibox.currentEngine()).detail == "docs.example")
    #expect(try #require(client.omnibox.engines().first.map(LiveSettings.row)).detail == nil)
    #expect(try omnibox.removeSiteSearch(.engine, id: engine.id))
    #expect(omnibox.currentEngine().id == "google")
    await runtime.close()
  }

  @Test("A sync folder and local store keep data inside their roots")
  func syncStorage() throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let folder = CoordinatedSyncFolder(root: scratch.root.appending(path: "folder"), securityScoped: false)
    try FileManager.default.createDirectory(at: scratch.root.appending(path: "folder"), withIntermediateDirectories: true)
    try folder.createDirectory(path: "devices")
    try folder.write(path: "devices/one.nns", bytes: Data("hello".utf8))
    #expect(try folder.read(path: "devices/one.nns", maxBytes: 64) == Data("hello".utf8))
    #expect(try folder.list(path: "devices").map(\.name) == ["one.nns"])
    #expect(throws: (any Error).self) { try folder.read(path: "devices/one.nns", maxBytes: 2) }
    #expect(throws: (any Error).self) { try folder.read(path: "../escape", maxBytes: 64) }
    try folder.remove(path: "devices/one.nns")
    #expect(throws: (any Error).self) { try folder.remove(path: "devices/one.nns") }

    let store = ProtectedLocalStore(directory: scratch.root.appending(path: "local"))
    #expect(try store.read(file: .state) == nil)
    try store.write(file: .state, bytes: Data([1, 2, 3]))
    #expect(try store.read(file: .state) == Data([1, 2, 3]))
    try store.setAside(file: .state, reason: "damaged")
    #expect(try store.read(file: .state) == nil)
    #expect(throws: (any Error).self) { try store.setAside(file: .journal, reason: "../bad") }

    let pairings = SyncPairingStore(directory: scratch.root.appending(path: "pairing"))
    #expect(try pairings.load() == nil)
    let pairing = SyncPairing(deviceId: "dev-1", deviceName: "Phone", folderBookmark: Data([9]), folderName: "Ardia", folderIdentity: "abc")
    try pairings.save(pairing)
    #expect(try pairings.load() == pairing)
    pairings.remove()
    #expect(try pairings.load() == nil)
  }

  @Test("Private downloads stay out of the store and regular library yet remain previewable, retryable and removable in Incognito until it ends")
  func privateDownloadsInApp() async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let (runtime, _) = await scratch.openRuntime()
    let downloads = scratch.root.appending(path: "Downloads", directoryHint: .isDirectory)
    let privateRoot = scratch.root.appending(path: "PrivateDownloads", directoryHint: .isDirectory)
    let source = scratch.root.appending(path: "secret.pdf")
    try Data(count: 2048).write(to: source)
    let started = Date(timeIntervalSince1970: 1_700_000_000)
    var wallClock = started
    var uptime: TimeInterval = 100
    let center = DownloadCenter(directory: downloads, privateRoot: privateRoot, wallClock: { wallClock }, now: { uptime })
    let web = WebSession(snapshots: TabSnapshotStore(directory: nil), downloads: center, sessions: SessionStateStore(directory: nil))
    let recorder = DownloadRecorder(runtime: runtime, forwardingTo: nil)
    center.observer = recorder
    let model = AppModel(core: runtime)
    let regularTabID = try #require(try runtime.apply(.open(url: "https://regular.example/", isPrivate: false, fromAnotherApp: false), nowMs: 1).selectedId)
    let privateTabID = try #require(try runtime.apply(.open(url: "https://private.example/", isPrivate: true, fromAnotherApp: false), nowMs: 2).selectedId)
    model.refreshTabs()
    let library = LiveLibrarySource(
      runtime: runtime,
      downloadsDirectory: downloads,
      actions: LibraryActions(
        cancelDownload: { center.cancel(activityID: $0) },
        retryDownload: { _, _ in false },
        retryPrivateDownload: { LiveLibrarySource.retryPrivateDownload($0, model: model, web: web) },
        spaces: { SpacesState(sync: .off) },
        privateDownloads: { LiveLibrarySource.privateItems(from: center, showingPrivate: model.isShowingPrivate) },
        removePrivateDownloads: { LiveLibrarySource.removePrivateDownloads($0, showingPrivate: model.isShowingPrivate, from: center) }
      )
    )
    let persistedOnly = LiveLibrarySource(runtime: runtime, downloadsDirectory: downloads, actions: .none)
    let window = try PageWindow()
    defer { window.close() }
    let webView = try window.show(WKWebView(frame: .zero, configuration: WKWebViewConfiguration()))
    let first = await webView.startDownload(using: URLRequest(url: source))
    center.track(first, isPrivate: true)
    let firstID = try #require(center.items.first?.id)
    let response = URLResponse(url: source, mimeType: "application/pdf", expectedContentLength: 2048, textEncodingName: nil)
    let firstTarget = try #require(await center.download(first, decideDestinationUsing: response, suggestedFilename: "secret.pdf"))
    try Data(count: 2048).write(to: firstTarget)
    uptime += 5
    wallClock += 605
    center.downloadDidFinish(first)

    model.isIncognito = false
    #expect(model.selectTab(id: regularTabID))
    #expect(!model.isShowingPrivate)
    #expect(try await library.downloads().isEmpty)
    try await library.removeDownloads(ids: [firstID.uuidString.lowercased()])
    #expect(FileManager.default.fileExists(atPath: firstTarget.path(percentEncoded: false)))

    #expect(LiveNotifications.enterPrivateContext(model))
    #expect(model.isShowingPrivate)
    #expect(model.selectedTab?.id == privateTabID)
    _ = try runtime.apply(.open(url: "https://second.example/", isPrivate: true, fromAnotherApp: false), nowMs: 3)
    model.refreshTabs()
    let other = try #require(model.tabs.tabs.filter(\.isPrivate).last)
    #expect(model.selectTab(id: other.id))
    model.send(.openDeck)
    model.isIncognito = false
    #expect(model.isShowingPrivate && !model.showsPrivatePage)
    #expect(LiveNotifications.enterPrivateContext(model))
    #expect(model.showsPrivatePage)
    #expect(model.selectedTab?.id == other.id)
    model.send(.present(.library(.downloads)))
    model.send(.openDeck)
    model.isIncognito = false
    #expect(model.isShowingPrivate && !model.showsPrivatePage)
    var offers: [WalletQueue.Offer] = []
    center.onPass = {
      offers.append($0)
      return true
    }
    let pass = firstTarget.deletingLastPathComponent().appending(path: "ticket.pkpass")
    #expect(LiveNotifications.openPass(pass, kind: .single, isPrivate: false, model: model, downloads: center))
    #expect(!model.showsPrivatePage)
    #expect(LiveNotifications.openPass(pass, kind: .single, isPrivate: true, model: model, downloads: center))
    #expect(model.showsPrivatePage)
    #expect(offers.map(\.isPrivate) == [false, true])
    center.onPass = nil

    let listed = try await library.downloads()
    #expect(listed.count == 1)
    #expect(listed.first?.id == firstID.uuidString.lowercased())
    #expect(listed.first?.isPrivate == true)
    #expect(listed.first?.state == .finished)
    #expect(listed.first?.startedAt == started)
    #expect(listed.first?.finishedAt == wallClock)
    wallClock += 600
    #expect(try await library.downloads() == listed)
    #expect(listed.first?.fileURL == firstTarget.resolvingSymlinksInPath().standardizedFileURL)
    #expect(try await persistedOnly.downloads().isEmpty)
    #expect(LiveNotifications.finishedFile(for: firstID, in: center) == firstTarget.resolvingSymlinksInPath().standardizedFileURL)
    #expect(LiveNotifications.finishedFile(for: firstID, in: center, allowPrivate: false) == nil)

    try await library.removeDownloads(ids: [firstID.uuidString.lowercased()])
    #expect(try await library.downloads().isEmpty)
    #expect(LiveNotifications.finishedFile(for: firstID, in: center) == nil)
    #expect(!FileManager.default.fileExists(atPath: firstTarget.path(percentEncoded: false)))

    let second = await webView.startDownload(using: URLRequest(url: source))
    center.track(second, isPrivate: true)
    let secondID = try #require(center.items.first?.id)
    let secondTarget = try #require(await center.download(second, decideDestinationUsing: response, suggestedFilename: "second.pdf"))
    try Data(count: 2048).write(to: secondTarget)
    center.downloadDidFinish(second)
    #expect(try await library.downloads().map(\.id) == [secondID.uuidString.lowercased()])

    let failed = await webView.startDownload(using: URLRequest(url: source))
    center.track(failed, isPrivate: true)
    let failedID = try #require(center.items.last?.id)
    let remote = try #require(URL(string: "https://downloads.example/retry.pdf"))
    let remoteResponse = URLResponse(url: remote, mimeType: "application/pdf", expectedContentLength: 2048, textEncodingName: nil)
    _ = await center.download(failed, decideDestinationUsing: remoteResponse, suggestedFilename: "retry.pdf")
    center.download(failed, didFailWithError: URLError(.notConnectedToInternet), resumeData: nil)

    model.isIncognito = false
    #expect(model.selectTab(id: regularTabID))
    #expect(!model.isShowingPrivate)
    #expect(try await library.downloads().isEmpty)
    await #expect(throws: LibraryProblem.unavailable) {
      try await library.retryDownload(id: failedID.uuidString.lowercased())
    }

    #expect(model.selectTab(id: privateTabID))
    #expect(model.isShowingPrivate)
    model.send(.present(.library(.downloads)))
    let listedWithFailed = try await library.downloads()
    #expect(listedWithFailed.first(where: { $0.id == failedID.uuidString.lowercased() })?.state == .failed)
    try await library.retryDownload(id: failedID.uuidString.lowercased())
    #expect(model.isIncognito)
    #expect(model.tabs.tabs.contains { $0.isPrivate && $0.url == remote.absoluteString })
    #expect(!model.tabs.tabs.contains { !$0.isPrivate && $0.url == remote.absoluteString })
    #expect(model.shell.sheet == nil)

    _ = try runtime.applyMobile(.closeAllPrivate, nowMs: 3)
    model.isIncognito = false
    model.refreshTabs()
    #expect(!LiveNotifications.enterPrivateContext(model))
    center.forgetPrivate()
    #expect(try await library.downloads().isEmpty)
    #expect(LiveNotifications.finishedFile(for: secondID, in: center) == nil)
    #expect(!FileManager.default.fileExists(atPath: secondTarget.path(percentEncoded: false)))
    await #expect(throws: LibraryProblem.unavailable) {
      try await library.retryDownload(id: failedID.uuidString.lowercased())
    }
    await center.waitForCleanup()
    await runtime.close()
  }

  @Test("Regular downloads keep their failure reason through the store and show its localized detail")
  func downloadFailureReasons() async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let (runtime, _) = await scratch.openRuntime()
    let client = try #require(await runtime.openedClient())
    let recorder = DownloadRecorder(runtime: runtime, forwardingTo: nil)
    for reason in DownloadFailureReason.allCases {
      let item = DownloadCenter.Item(id: UUID(), name: "report.pdf", isPrivate: false, startedAt: 1, phase: .failed(reason))
      let record = try #require(recorder.record(for: item))
      let saved = try await client.downloads.put(record: record)
      let row = try #require(LiveLibrarySource.items([saved], savedIn: nil).first)
      if reason == .cancelled {
        #expect(saved.state == .cancelled)
        #expect(saved.failure == nil)
        #expect(DownloadText.detail(row) == String(localized: "Cancelled"))
      } else {
        #expect(saved.failure == reason.rawValue)
        #expect(DownloadText.detail(row) == reason.detail)
      }
    }
    await runtime.close()
  }

  @Test("Retry opens a failed download's address in a normal tab, and refuses one saved without an address")
  func retryNormalDownload() async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let (runtime, _) = await scratch.openRuntime()
    let model = AppModel(core: runtime)
    let web = ClearOnLeavingTests.session(in: nil)
    let library = LiveLibrarySource(
      runtime: runtime, downloadsDirectory: nil,
      actions: LibraryActions(
        cancelDownload: { _ in }, retryDownload: { LiveLibrarySource.retryDownload($0, from: $1, model: model, web: web) }, spaces: { SpacesState(sync: .off) }))
    let recorder = DownloadRecorder(runtime: runtime, forwardingTo: nil)
    let remote = try #require(URL(string: "https://files.example/report.pdf?id=7"))
    func fail(_ source: URL?) -> String {
      let item = DownloadCenter.Item(
        id: UUID(), name: "report.pdf", isPrivate: false, startedAt: 1, phase: .failed(.network), site: "files.example", sourceURL: source)
      recorder.downloadChanged(item)
      return item.id.uuidString.lowercased()
    }
    let addressed = fail(remote)
    let unaddressed = fail(nil)
    for _ in 0..<500 where try await library.downloads().count < 2 {
      try await Task.sleep(for: .milliseconds(10))
    }
    model.isIncognito = true
    model.send(.present(.library(.downloads)))
    await #expect(throws: LibraryProblem.unavailable) { try await library.retryDownload(id: unaddressed) }
    #expect(model.tabs.tabs.isEmpty)
    #expect(model.shell.sheet == .library(.downloads))
    try await library.retryDownload(id: addressed)
    #expect(model.tabs.tabs.map(\.url) == [remote.absoluteString])
    #expect(model.tabs.tabs.allSatisfy { !$0.isPrivate })
    #expect(!model.isIncognito)
    #expect(model.shell.sheet == nil)
    await runtime.close()
  }

  @Test("A download the page asked for with a form keeps no address to retry")
  func formDownloadsAreNotRetried() async throws {
    #expect(DownloadCenter.isRepeatable(nil))
    let scratch = try Scratch()
    defer { scratch.remove() }
    let file = scratch.root.appending(path: "export.csv")
    try Data(count: 16).write(to: file)
    let answer = try #require(URL(string: "https://files.example/export"))
    let response = URLResponse(url: answer, mimeType: "text/csv", expectedContentLength: 16, textEncodingName: nil)
    let window = try PageWindow()
    defer { window.close() }
    let webView = try window.show(WKWebView(frame: .zero, configuration: WKWebViewConfiguration()))
    let cases: [(method: String, kept: URL?)] = [("GET", answer), ("POST", nil)]
    for (method, kept) in cases {
      let center = DownloadCenter(directory: scratch.root, privateRoot: nil)
      var request = URLRequest(url: file)
      request.httpMethod = method
      #expect(DownloadCenter.isRepeatable(request) == (kept != nil))
      let download = await webView.startDownload(using: request)
      center.track(download, isPrivate: false)
      _ = await center.download(download, decideDestinationUsing: response, suggestedFilename: "export.csv")
      #expect(center.items.first?.sourceURL == kept)
    }
  }
}

private final class ShownPage: PageCommands {
  let pageInfo: PageInfo?
  let pageHasApp = false

  init(_ tab: CoreTab, url: String, title: String) {
    pageInfo = PageInfo(
      tabID: tab.id, url: URL(string: url), title: title, host: "", isPrivate: tab.isPrivate,
      isNotSecure: false, isLoading: false, hasFailed: false, canGoBack: false, canGoForward: false, canFind: true, shareableURL: nil,
      isReaderAvailable: false, isReaderShown: false, zoomPercent: 100, canZoomIn: true, canZoomOut: true, isDesktopSite: false,
      canPrint: true, canSummarize: false)
  }

  func find() {}
  func reload() {}
  func stop() {}
  func goBack() {}
  func goForward() {}
  func share() {}
  func toggleReader() {}
  func zoom(_ change: PageZoomChange) {}
  func setDesktopSite(_ enabled: Bool) {}
  func print() {}
  func summarize() {}
  func openInApp() {}
}

@Suite("Adapter rules with fakes")
struct AdapterRuleTests {
  private func deckTab(_ id: String, page: String, position: Double = 1, lastActiveMs: Int64 = 1) -> MobileTab {
    MobileTab(
      id: id, url: "https://\(page).example/", title: page, createdMs: 1, lastActiveMs: lastActiveMs, archivedAtMs: nil,
      position: position, spaceId: "unknown", faviconUrl: nil, themeColor: nil, snapshotFile: nil, origin: .typed,
      receivedKey: nil, receivedFromDevice: nil, pinnedKey: nil, isPrivate: false)
  }

  private func deckChange(
    _ tab: MobileTab, revision: UInt64 = 2, selectedId: String = "a", removedIds: [String] = [], opened: MobileTab? = nil
  ) -> TabsChange {
    TabsChange(
      revision: revision, opened: opened, reopenedIds: [], endedPageIds: [], selectedId: selectedId, upserted: [tab],
      removedIds: removedIds, clearArchived: false, archivedCount: 1, canReopen: true, spaces: nil)
  }

  @Test("Consecutive navigations preserve deck order and the resolved space")
  func patchDeck() throws {
    let order = [deckTab("b", page: "second", position: 2), deckTab("a", page: "first")]
    var snapshot = DeckSnapshot(tabs: order.map { LiveDeckSource.tab($0, host: "original") }, selectedId: "a")
    snapshot.tabs[1].spaceId = "default"
    let next = deckTab("a", page: "next")
    let last = deckTab("a", page: "last")
    let change = deckChange(next)
    func host(_ url: String) -> String { URL(string: url)?.host() ?? "" }
    let patched = try #require(LiveDeckSource.patch(order: order, snapshot: snapshot, revision: 1, changes: [change], host: host))
    #expect(patched.order == [order[0], next])
    #expect(patched.snapshot.tabs[0] == snapshot.tabs[0])
    #expect(patched.snapshot.tabs[1].title == "next")
    #expect(patched.snapshot.tabs[1].url == next.url)
    #expect(patched.snapshot.tabs[1].host == "next.example")
    #expect(patched.snapshot.tabs[1].spaceId == "default")
    #expect(patched.snapshot.canReopen)

    let changes = [change, deckChange(last, revision: 3)]
    let chained = try #require(LiveDeckSource.patch(order: order, snapshot: snapshot, revision: 1, changes: changes, host: host))
    #expect(chained.order == [order[0], last])
    #expect(chained.snapshot.tabs.map(\.title) == ["second", "last"])
  }

  @Test("The deck rejects gaps and changes that could alter its membership, selection or order")
  func rejectDeckChanges() {
    let order = [deckTab("b", page: "second", position: 2), deckTab("a", page: "first")]
    let snapshot = DeckSnapshot(tabs: order.map { LiveDeckSource.tab($0, host: "original") }, selectedId: "a")
    let next = deckTab("a", page: "next")
    let unknown = deckTab("c", page: "third")
    for change in [
      deckChange(next, revision: 3), deckChange(next, selectedId: "b"), deckChange(next, removedIds: ["b"]),
      deckChange(next, opened: unknown), deckChange(deckTab("a", page: "next", lastActiveMs: 2)),
      deckChange(deckTab("a", page: "next", position: 3)), deckChange(unknown),
    ] {
      let result = LiveDeckSource.patch(order: order, snapshot: snapshot, revision: 1, changes: [change], host: { $0 })
      #expect(result == nil)
    }
  }

  @Test("A resync supersedes tab changes and the newest revision wins")
  func coalescing() {
    var coalescer = EventCoalescer()
    coalescer.add(.tabsChanged(revision: 3))
    coalescer.add(.tabsChanged(revision: 5))
    #expect(coalescer.drain() == [.tabsChanged(revision: 5)])
    coalescer.add(.iconsUnlisted)
    coalescer.add(.iconsUnlisted)
    #expect(coalescer.drain() == [.iconsUnlisted])
    #expect(CoreMapping.event(.spacesChanged) == .spacesChanged)
    coalescer.add(.spacesChanged)
    coalescer.add(.spacesChanged)
    #expect(coalescer.drain() == [.spacesChanged])
    coalescer.add(.tabsChanged(revision: 6))
    coalescer.add(.resync)
    #expect(coalescer.drain().first == .resync)
    #expect(coalescer.drain().isEmpty)
  }

  @Test("Sync folder paths reject escapes", arguments: ["/abs", "../up", "a/../b", "a//b", "./a", "a/."])
  func unsafePaths(path: String) {
    #expect(!CoordinatedSyncFolder.isSafe(path))
  }

  @Test("Sync folder paths accept plain relative names", arguments: ["", "devices", "devices/one.nns", "a-b_c/d.e"])
  func safePaths(path: String) {
    #expect(CoordinatedSyncFolder.isSafe(path))
  }

  @Test("Only plain codes are logged in public")
  func logCodes() {
    #expect(CoreLogBridge.isPlainCode("store.open"))
    #expect(!CoreLogBridge.isPlainCode("https://example.com/secret"))
    #expect(!CoreLogBridge.isPlainCode("Title With Spaces"))
    #expect(!CoreLogBridge.isPlainCode(String(repeating: "a", count: 65)))
  }

  @Test("Setting conversions refuse values the core would reject")
  func settingConversions() {
    #expect(SettingsBridge.coreValue(.number(12), for: .mediaSkipSeconds) == nil)
    #expect(SettingsBridge.coreValue(.number(.nan), for: .autoArchiveInterval) == nil)
    #expect(SettingsBridge.appValue(.text("off"), for: .telemetrySharing) == .bool(false))
    #expect(SettingsBridge.hosts(SettingsBridge.hostsValue(["a.example", "b.example"])) == ["a.example", "b.example"])
    #expect(SettingsBridge.hosts(.text("not json")) == [])
  }

  @Test("Errors become short messages with no codes", arguments: [
    ArdiaShell.CoreError.storage(code: .full), .storage(code: .corrupt), .storage(code: .changeDropped), .sync(code: .wrongPhrase), .cancelled, .internal(code: "x9"),
  ])
  func messages(error: ArdiaShell.CoreError) {
    let text = UserMessage.text(for: error)
    #expect(!text.isEmpty)
    #expect(text.count < 80)
    #expect(text.rangeOfCharacter(from: .decimalDigits) == nil)
  }

  @Test("Downloads in private tabs are never recorded and progress is throttled")
  func downloads() {
    var uptime: TimeInterval = 100
    let recorder = DownloadRecorder(runtime: CoreRuntime(), forwardingTo: nil, uptime: { uptime })
    let id = UUID()
    func record(isPrivate: Bool, phase: DownloadCenter.Item.Phase = .running) -> DownloadRecord? {
      recorder.record(id: id, name: "../report.pdf", isPrivate: isPrivate, startedAt: 90, received: 10, expected: 100, phase: phase, source: URL(string: "javascript:x"))
    }
    #expect(record(isPrivate: true) == nil)
    let first = record(isPrivate: false)
    #expect(first?.state == .running)
    #expect(first?.sourceUrl == "")
    #expect(first?.fileName.contains("/") == false)
    uptime += 0.5
    #expect(record(isPrivate: false) == nil)
    #expect(record(isPrivate: false, phase: .failed(.cancelled))?.state == .cancelled)
    uptime += 3
    #expect(record(isPrivate: false) == nil)
  }

  @Test("A pass waits for activation and an idle Wallet before requesting notifications", arguments: [false, true], [false, true])
  func walletOffer(initiallyActive: Bool, canAddPasses: Bool) {
    let presenter = WalletPresenter()
    presenter.isActive = initiallyActive
    var idle = false
    presenter.onIdle = { idle = true }
    let offer = WalletQueue.Offer(file: URL(filePath: "/ticket.pkpass"), isPrivate: false)
    #expect(presenter.offer(offer, canAddPasses: canAddPasses) == canAddPasses)
    #expect(idle == (initiallyActive && !canAddPasses))
    presenter.isActive = true
    #expect(idle == !canAddPasses)
  }

  @Test("A refused offer during dismissal waits for the Wallet animation to finish")
  func walletDismissal() {
    let presenter = WalletPresenter()
    presenter.isActive = true
    var idle = false
    presenter.onIdle = { idle = true }
    presenter.dismissSheet { finish in
      let offer = WalletQueue.Offer(file: URL(filePath: "/ticket.pkpass"), isPrivate: false)
      #expect(!presenter.offer(offer, canAddPasses: false))
      #expect(!idle)
      finish()
    }
    #expect(idle)
  }

  @Test("Wallet downloads keep their pass type across a restart even without a file extension")
  func recordedWalletPass() async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let (runtime, _) = await scratch.openRuntime()
    let client = try #require(await runtime.openedClient())
    let directory = scratch.root.appending(path: "Downloads", directoryHint: .isDirectory)
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    let file = directory.appending(path: "tickets")
    try Data(count: 32).write(to: file)
    let recorder = DownloadRecorder(runtime: runtime, forwardingTo: nil)
    let item = DownloadCenter.Item(
      id: UUID(), name: "tickets", isPrivate: false, startedAt: 1, received: 32, phase: .finished(file), walletPass: .bundle)
    let record = try #require(recorder.record(for: item))
    _ = try await client.downloads.put(record: record)
    let library = LiveLibrarySource(runtime: runtime, downloadsDirectory: directory, actions: .none)
    let downloads = DownloadCenter(directory: directory)
    var offered: WalletQueue.Offer?
    downloads.onPass = {
      offered = $0
      return true
    }
    #expect(await LiveNotifications.openSavedPass(item.id, library: library, downloads: downloads))
    #expect(offered == .init(file: file.resolvingSymlinksInPath().standardizedFileURL, isPrivate: false, kind: .bundle))
    for newer in 1...Int64(LiveLibrarySource.pageLimit) {
      let other = DownloadRecord(
        id: UUID().uuidString.lowercased(), sourceUrl: "", fileName: "report \(newer).pdf", mimeType: nil, expectedBytes: nil, receivedBytes: 1,
        state: .finished, failure: nil, startedMs: record.startedMs + newer, finishedMs: record.startedMs + newer)
      _ = try await client.downloads.put(record: other)
    }
    #expect(try await !library.downloads().contains { $0.id == record.id })
    offered = nil
    #expect(await LiveNotifications.openSavedPass(item.id, library: library, downloads: downloads))
    #expect(offered?.kind == .bundle)
    #expect(await !LiveNotifications.openSavedPass(UUID(), library: library, downloads: downloads))
    await runtime.close()
  }

  @Test("A download is saved with its web address, and never with an address that only its page can open")
  func recordedAddress() {
    func saved(_ address: String, isPrivate: Bool = false) -> String? {
      let recorder = DownloadRecorder(runtime: CoreRuntime(), forwardingTo: nil)
      return recorder.record(
        for: DownloadCenter.Item(
          id: UUID(), name: "report.pdf", isPrivate: isPrivate, startedAt: 1, phase: .failed(.network), site: "files.example",
          sourceURL: URL(string: address)))?.sourceUrl
    }
    #expect(saved("https://files.example/report.pdf?id=7") == "https://files.example/report.pdf?id=7")
    #expect(saved("https://files.example/report.pdf", isPrivate: true) == nil)
    #expect(saved("blob:https://files.example/1f0c") == "")
    #expect(saved("data:text/plain,hello") == "")
  }

  @Test("A late progress write never lands after the download finished")
  func downloadWritesKeepTheirOrder() async throws {
    let written = WrittenDownloads()
    var uptime: TimeInterval = 100
    let recorder = DownloadRecorder(
      runtime: CoreRuntime(), forwardingTo: nil, uptime: { uptime }, wallClock: { .now },
      write: { record in
        if record.state == .running { try? await Task.sleep(for: .milliseconds(50)) }
        await written.append(record.state)
        return true
      })
    let id = UUID()
    let destination = URL(filePath: "/tmp/report.pdf")
    func item(_ phase: DownloadCenter.Item.Phase, received: Int64) -> DownloadCenter.Item {
      var item = DownloadCenter.Item(id: id, name: "report.pdf", isPrivate: false, startedAt: 90, site: "https://example.com/")
      item.received = received
      item.expected = 100
      item.phase = phase
      return item
    }
    recorder.downloadChanged(item(.running, received: 10))
    uptime += 3
    recorder.downloadChanged(item(.running, received: 90))
    recorder.downloadChanged(item(.finished(destination), received: 100))
    uptime += 3
    recorder.downloadChanged(item(.running, received: 100))
    for _ in 0..<100 where await written.states.count < 3 {
      try await Task.sleep(for: .milliseconds(10))
    }
    try await Task.sleep(for: .milliseconds(100))
    #expect(await written.states == [.running, .running, .finished])
  }

  @Test("A download keeps its first start time when the phone sleeps")
  func downloadStartSurvivesSleep() {
    var uptime: TimeInterval = 100
    var wallClock = Date(timeIntervalSince1970: 1_000)
    let recorder = DownloadRecorder(runtime: CoreRuntime(), forwardingTo: nil, uptime: { uptime }, wallClock: { wallClock })
    func startedMs(_ id: UUID, _ phase: DownloadCenter.Item.Phase) -> Int64? {
      recorder.record(for: DownloadCenter.Item(id: id, name: "report.pdf", isPrivate: false, startedAt: 90, phase: phase))?.startedMs
    }
    let slept = UUID()
    #expect(startedMs(slept, .running) == 990_000)
    #expect(startedMs(UUID(), .failed(.network)) == 990_000)
    uptime += 3
    wallClock += 600
    #expect(startedMs(slept, .running) == 990_000)
    #expect(startedMs(slept, .failed(.network)) == 990_000)
  }

  @Test("A retried download's old row goes only after the new one is saved")
  func replacedRowOutlivesAFailedSave() async throws {
    let steps = SavedSteps(failures: 2, failedRemovals: 1)
    var uptime: TimeInterval = 100
    let recorder = DownloadRecorder(
      runtime: CoreRuntime(), forwardingTo: nil, uptime: { uptime }, wallClock: { .now },
      write: { record in await steps.save(record.state) }, remove: { await steps.remove($0) })
    let (retried, other) = (UUID(), UUID())
    func item(_ id: UUID, _ phase: DownloadCenter.Item.Phase) -> DownloadCenter.Item {
      var item = DownloadCenter.Item(id: id, name: "report.pdf", isPrivate: false, startedAt: 90, site: "files.example")
      item.phase = phase
      return item
    }
    recorder.replace("failed", with: retried)
    recorder.downloadChanged(item(retried, .running))
    recorder.downloadChanged(item(other, .running))
    uptime += 3
    recorder.downloadChanged(item(other, .running))
    recorder.downloadChanged(item(retried, .running))
    uptime += 3
    recorder.downloadChanged(item(retried, .running))
    recorder.downloadChanged(item(retried, .failed(.network)))
    for _ in 0..<500 where await steps.all.count < 8 { try await Task.sleep(for: .milliseconds(10)) }
    #expect(await steps.all == ["not saved", "not saved", "saved", "saved", "kept failed", "saved", "removed failed", "saved"])
  }

  @Test("Expanding the bar resets travel and programmatic jumps preserve the folded or expanded state")
  func toolbarScrollAnchor() throws {
    let session = WebSession(
      snapshots: TabSnapshotStore(directory: nil), downloads: DownloadCenter(directory: nil), sessions: SessionStateStore(directory: nil))
    let tab = WebTab(id: "toolbar", isPrivate: true, url: nil, title: "", session: session)
    tab.makeLive()
    defer { withExtendedLifetime(session) { tab.discard() } }
    let view = try #require(tab.webView)
    view.frame = CGRect(x: 0, y: 0, width: 390, height: 800)
    view.layoutIfNeeded()
    let scroll = view.scrollView
    scroll.delegate = nil
    scroll.contentInset.top = 60
    scroll.contentSize = CGSize(width: 390, height: 8268)

    func jumpTo(_ y: CGFloat) -> ArdiaWeb.ScrollDirection {
      scroll.contentOffset.y = y
      tab.scrollViewDidScroll(scroll)
      return tab.state.scrollDirection
    }

    func scrollTo(_ y: CGFloat) -> ArdiaWeb.ScrollDirection {
      scroll.contentOffset.y = y
      tab.updateScrollDirection(in: scroll, velocity: 0)
      return tab.state.scrollDirection
    }

    #expect(scrollTo(500) == .down)
    tab.expandBar()
    #expect(tab.state.scrollDirection == .up)
    #expect(scrollTo(495) == .up)
    #expect(scrollTo(519) == .up)
    #expect(scrollTo(520) == .down)

    try #require(!scroll.isTracking && !scroll.isDecelerating)
    #expect(jumpTo(10) == .down)
    #expect(scrollTo(10 - 24) == .down)
    #expect(scrollTo(10 - 25) == .up)

    let saved: CGFloat = 2987
    #expect(jumpTo(saved - 25) == .up)
    #expect(scrollTo(saved - 1) == .up)
    #expect(scrollTo(saved) == .down)
    tab.expandBar()
    #expect(jumpTo(1786) == .up)
    #expect(scrollTo(1786 + 25) == .down)

    tab.expandBar()
    #expect(jumpTo(saved) == .up)
    #expect(scrollTo(saved - 5) == .up)
    let growth: CGFloat = 320
    scroll.contentSize.height += growth
    let compensated = saved - 5 + growth
    #expect(jumpTo(compensated) == .up)
    #expect(scrollTo(compensated - 5) == .up)
    #expect(scrollTo(compensated - 5 + 25) == .down)
  }

  @Test("Copying from the page menu keeps a private page on this device and confirms only in the menu")
  func pageMenuCopyLink() async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let (runtime, _) = await scratch.openRuntime()
    let defaults = ScratchDefaults()
    let model = AppModel(core: runtime)
    let sites = SiteStore(defaults: defaults)
    var copied: [(text: String, isPrivate: Bool)] = []
    let source = LivePageMenuSource(
      model: model, runtime: runtime, sync: SyncCoordinator(runtime: runtime, paths: scratch.paths, deviceName: "iPhone"),
      currentSpace: { nil }, web: WebSession(), sites: sites,
      nightShade: NightShadeController(sites: sites, globalMode: { .disabled }, webViews: { [] }),
      translation: TranslationPreferences(runtime: nil, defaults: defaults),
      copyLink: { copied.append(($0.text, $1)) })
    for (url, isPrivate) in [("https://open.example/?utm_source=mail", false), ("https://private.example/?fbclid=x", true)] {
      try runtime.apply(.open(url: url, isPrivate: isPrivate, fromAnotherApp: false), nowMs: Date().unixMilliseconds)
      model.refreshTabs()
      source.perform(.copyLink)
      source.perform(.copyLinkAsMarkdown)
    }
    let tab = try #require(model.selectedTab)
    _ = try await runtime.commitNavigation(
      CoreNavigationCommit(
        tabId: tab.id, navigationId: 1, url: "https://untitled.example/", title: "Old", faviconUrl: nil, transition: .link,
        canGoBack: false, canGoForward: false, committedMs: Date().unixMilliseconds))
    model.refreshTabs()
    #expect(model.selectedTab?.title == "Old")
    for (url, title) in [("https://untitled.example/", ""), ("https://failed.example/", "Old")] {
      let page = ShownPage(tab, url: url, title: title)
      model.pageCommands = page
      source.perform(.copyLinkAsMarkdown)
    }
    #expect(copied.map { "\($0.text) \($0.isPrivate)" } == [
      "https://open.example/ false",
      "[https://open.example/](https://open.example/) false",
      "https://private.example/ true",
      "[https://private.example/](https://private.example/) true",
      "[https://untitled.example/](https://untitled.example/) true",
      "[https://failed.example/](https://failed.example/) true",
    ])
    #expect(model.toasts.current == nil)
    await runtime.close()
  }

  @Test("Copied, shared and exported links lose only their trackers", arguments: [
    ("https://shop.example/item?id=7&utm_source=mail&fbclid=x#reviews", "https://shop.example/item?id=7#reviews"),
    ("https://youtu.be/abc?si=tracker&t=42", "https://youtu.be/abc?t=42"),
    ("https://files.example/a.zip?X-Amz-Expires=60&X-Amz-Signature=ab%2Fcd", "https://files.example/a.zip?X-Amz-Expires=60&X-Amz-Signature=ab%2Fcd"),
    ("file:///tmp/a.pdf?utm_source=mail", "file:///tmp/a.pdf?utm_source=mail"),
    ("mailto:a@b.example?utm_source=mail", "mailto:a@b.example?utm_source=mail"),
  ])
  func cleanLinks(link: String, clean: String) throws {
    let runtime = CoreRuntime()
    let url = try #require(URL(string: link))
    let copied = try #require(LinkPasteboard.items(for: runtime.cleanLink(url)).first)
    #expect((copied[UTType.url.identifier] as? URL)?.absoluteString == clean)
    #expect(copied[UTType.utf8PlainText.identifier] as? String == clean)
    let page = NSObject()
    let shared = runtime.cleanShareItems([url, page])
    #expect((shared.first as? URL)?.absoluteString == clean)
    #expect(shared.last as? NSObject === page)
    let tabs = [false, true].map { CoreTab(id: "\($0)", url: link, title: "", isPrivate: $0, lastActiveMs: 1) }
    #expect(LiveServices.exportedTabs(tabs, core: runtime) == clean)
  }

  @Test("A shared summary's title loses its trackers only when the title is an address", arguments: [
    ("https://news.example/?utm_source=mail", "https://news.example/"),
    ("https://news.example/?utm_source=mail - Breaking news", "https://news.example/?utm_source=mail - Breaking news"),
  ])
  func cleanSummaryTitle(title: String, clean: String) {
    let summary = PageSummaryResult(text: "Bread rises.", writer: .onDevice, note: "")
    let shared = summary.sharedText(title: CoreRuntime().cleanLinkTitle(title, url: "https://news.example/?utm_source=mail"))
    #expect(shared.components(separatedBy: "\n").first == clean)
  }

  @Test("Transient folder unavailability maps to notConnected while a missing folder stays folderUnreadable")
  func syncFolderErrorMapping() throws {
    #expect(CoreMapping.sync(.folderUnavailable) == .notConnected)
    #expect(CoreMapping.sync(.folderMissing) == .folderUnreadable)
    let scratch = try Scratch()
    defer { scratch.remove() }
    let bookmark = try scratch.root.bookmarkData(options: [], includingResourceValuesForKeys: nil, relativeTo: nil)
    let resolved = try #require(SyncPairing.resolveBookmark(bookmark))
    #expect(resolved.resolvingSymlinksInPath().standardizedFileURL == scratch.root.resolvingSymlinksInPath().standardizedFileURL)
  }
}

actor SavedSteps {
  var all: [String] = []
  private var failures: Int
  private var failedRemovals: Int

  init(failures: Int, failedRemovals: Int) {
    self.failures = failures
    self.failedRemovals = failedRemovals
  }

  func save(_ state: ArdiaMobile.DownloadState) -> Bool {
    failures -= 1
    all.append(failures < 0 ? "saved" : "not saved")
    return failures < 0
  }

  func remove(_ id: String) -> Bool {
    failedRemovals -= 1
    all.append(failedRemovals < 0 ? "removed \(id)" : "kept \(id)")
    return failedRemovals < 0
  }
}

actor WrittenDownloads {
  var states: [ArdiaMobile.DownloadState] = []

  func append(_ state: ArdiaMobile.DownloadState) {
    states.append(state)
  }
}
