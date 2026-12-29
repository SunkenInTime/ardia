import Foundation
import SwiftUI
import Synchronization
import Testing
@testable import ArdiaShell

final class RoutingCore: CoreServices {
  let base = PreviewCoreServices(tabs: PreviewCoreServices.demo().tabsSnapshot().tabs, makeID: { UUID().uuidString })
  let searches: (any OmniboxServices)?
  let report: OutboxReport
  let ingests = Mutex(0)
  let ingestTakes = Mutex(Duration.zero)
  let clock = Mutex(ContinuousClock.now)

  init(report: OutboxReport, searches: Bool) {
    self.report = report
    self.searches = searches ? PreviewOmnibox() : nil
  }

  func validateExternalUrl(_ text: String, source: UrlSource) throws(CoreError) -> ValidatedUrl {
    try base.validateExternalUrl(text, source: source)
  }

  func displayUrl(_ url: String) -> DisplayUrl { base.displayUrl(url) }
  var tabsRevision: UInt64 { base.tabsRevision }
  func tabsSnapshot() -> CoreTabsSnapshot { base.tabsSnapshot() }
  func apply(_ action: CoreTabAction, nowMs: Int64) throws(CoreError) -> CoreTabsSnapshot { try base.apply(action, nowMs: nowMs) }
  func ingestOutbox() async throws(CoreError) -> UInt32 { report.applied }

  func ingestOutboxReport() async throws(CoreError) -> OutboxReport {
    ingests.withLock { $0 += 1 }
    let takes = ingestTakes.withLock { $0 }
    clock.withLock { $0 += takes }
    return report
  }

  func checkpoint() async throws(CoreError) { try await base.checkpoint() }
  func trimMemory() { base.trimMemory() }
  func close() async { await base.close() }
  func events() -> AsyncStream<CoreEvent> { base.events() }
  var omnibox: (any OmniboxServices)? { searches }
}

struct DeepLinkRoutingTests {
  let core: RoutingCore
  let model: AppModel
  let finished: AsyncStream<Void>

  init(report: OutboxReport, searches: Bool) {
    core = RoutingCore(report: report, searches: searches)
    let (stream, continuation) = AsyncStream.makeStream(of: Void.self)
    finished = stream
    model = AppModel(
      core: core, signer: SignedWith(key: "secret"), background: AwaitedBackgroundWork(finished: continuation),
      now: { [core] in core.clock.withLock { $0 } }, toastClock: ManualClock())
  }

  init() {
    self.init(report: OutboxReport(), searches: true)
  }

  func open(_ text: String) throws {
    model.receive(url: try #require(URL(string: text)))
  }

  func backgroundWorkFinished() async {
    for await _ in finished { break }
  }

  @Test(arguments: [
    ("ardiarust://search?q=swift", ReceivedLink(link: .search(query: "swift"), origin: .unsignedDeepLink)),
    ("ardiarust://SEARCH?q=swift&sig=secret", ReceivedLink(link: .search(query: "swift"), origin: .signedDeepLink)),
    ("ardiarust://search?q=%20%20", ReceivedLink(link: .search(query: nil), origin: .unsignedDeepLink)),
    ("ardiarust://voice", ReceivedLink(link: .search(query: nil), origin: .unsignedDeepLink)),
    ("ardiarust://voice?sig=secret", ReceivedLink(link: .voiceSearch, origin: .signedDeepLink)),
    ("ardiarust://incognito", ReceivedLink(link: .search(query: nil), origin: .unsignedDeepLink)),
    ("ardiarust://incognito?sig=secret", ReceivedLink(link: .incognito, origin: .signedDeepLink)),
    ("ardiarust://mac-tabs", ReceivedLink(link: .macTabs, origin: .unsignedDeepLink)),
    ("ardiarust://inbox", ReceivedLink(link: .inbox, origin: .unsignedDeepLink)),
    ("ardiarust://downloads", ReceivedLink(link: .downloads, origin: .unsignedDeepLink)),
    ("ardiarust://Downloads/?sig=secret", ReceivedLink(link: .downloads, origin: .signedDeepLink)),
    ("ardiarust://tab/DEMO-2", ReceivedLink(link: .tab(id: "demo-2"), origin: .unsignedDeepLink)),
  ])
  func `every app host parses to the Expo route`(text: String, expected: ReceivedLink) throws {
    let intake = LinkIntake(core: PreviewCoreServices(), signer: SignedWith(key: "secret"))
    #expect(try intake.receive(url: #require(URL(string: text))).get() == expected)
  }

  @Test func `an unsigned search only fills the search field`() throws {
    try open("ardiarust://search?q=swift%20testing")
    #expect(model.shell.search?.query == "swift testing")
    #expect(model.tabs.tabs.count == 2)
  }

  @Test func `a signed search runs at once in a new tab`() throws {
    model.send(.present(.archive))
    try open("ardiarust://search?q=swift%20testing&sig=secret")
    #expect(model.shell.search == nil)
    #expect(model.shell.sheet == nil)
    #expect(model.shell.surface == .browsing)
    #expect(model.selectedTab?.url == "https://www.google.com/search?q=swift%20testing")
  }

  @Test func `a signed search without an omnibox falls back to the field`() throws {
    let routing = DeepLinkRoutingTests(report: OutboxReport(), searches: false)
    try routing.open("ardiarust://search?q=swift&sig=secret")
    #expect(routing.model.shell.search?.query == "swift")
    #expect(routing.model.tabs.tabs.count == 2)
  }

  @Test func `unsigned voice and incognito only open the plain field`() throws {
    try open("ardiarust://voice")
    #expect(model.shell.cover == nil)
    #expect(model.shell.search?.incognito == false)
    try open("ardiarust://incognito")
    #expect(model.shell.search?.incognito == false)
    #expect(!model.isIncognito)
  }

  @Test func `signed incognito opens an incognito field and signed voice leaves incognito`() throws {
    try open("ardiarust://incognito?sig=secret")
    #expect(model.shell.search?.incognito == true)
    #expect(model.isIncognito)
    try open("ardiarust://voice?sig=secret")
    #expect(model.shell.cover == .voiceSearch)
    #expect(model.shell.search == nil)
    #expect(!model.isIncognito)
  }

  @Test(arguments: [
    "ardiarust://search", "ardiarust://search?sig=secret", "ardiarust://search?q=swift", "ardiarust://search?q=swift&sig=secret",
    "ardiarust://voice", "ardiarust://voice?sig=secret", "ardiarust://incognito",
  ])
  func `a plain search replaces an open incognito search and keeps an open regular one`(text: String) throws {
    let routing = DeepLinkRoutingTests(report: OutboxReport(), searches: false)
    let model = routing.model
    model.canSearchByVoice = { false }
    try routing.open("ardiarust://incognito?sig=secret")
    let incognitoEpoch = model.searchEpoch
    try routing.open(text)
    #expect(model.shell.search?.incognito == false)
    #expect(!model.isIncognito)
    #expect(model.searchEpoch != incognitoEpoch)
    let regularEpoch = model.searchEpoch
    try routing.open(text)
    #expect(model.searchEpoch == regularEpoch)
  }

  @Test func `an open link closes what covers the page`() throws {
    model.send(.present(.library(.history)))
    model.send(.present(.archive))
    try open("ardiarust://open?url=https%3A%2F%2Fexample.com%2F")
    #expect(model.shell.sheet == nil)
    #expect(model.shell.pending == nil)
    #expect(model.selectedTab?.url == "https://example.com/")
    #expect(model.shell.surface == .browsing)
  }

  @Test func `a tab link switches to an open tab`() throws {
    model.send(.present(.archive))
    try open("ardiarust://tab/demo-2")
    #expect(model.selectedTab?.id == "demo-2")
    #expect(model.shell.sheet == nil)
    #expect(model.shell.surface == .browsing)
  }

  @Test func `a tab link restores an archived tab`() async throws {
    var asked: [String] = []
    let core = core
    model.fetchArchivedTab = { $0.uppercased() }
    model.restoreArchivedTab = { id, selecting in
      #expect(selecting)
      asked.append(id)
      return (try? core.apply(.open(url: "https://restored.example/", isPrivate: false, fromAnotherApp: false), nowMs: 9)) != nil
    }
    var followed: [String?] = []
    model.followSpace = { id, _ in followed.append(id) }
    model.send(.present(.archive))
    try open("ardiarust://tab/archived-7?sig=secret")
    await backgroundWorkFinished()
    #expect(model.shell.sheet == nil)
    #expect(asked == ["ARCHIVED-7"])
    #expect(followed.last == .some(model.selectedTab?.id))
    #expect(model.selectedTab?.url == "https://restored.example/")
    #expect(model.shell.surface == .browsing)
  }

  nonisolated enum Went: CaseIterable, Sendable {
    case link, tab, address, sheet, sheetClosed, cover, search, searchClosing, deck, deckLeft, awayFromTheApp
  }

  func start(for went: Went) {
    model.selectedTabLoader = { _ in true }
    model.selectTab(id: "demo-1")
    switch went {
    case .sheetClosed: model.send(.present(.archive))
    case .searchClosing: model.send(.openSearch(SearchSession(anchor: nil)))
    case .deckLeft: model.send(.openDeck)
    default: break
    }
  }

  func go(_ went: Went) throws {
    switch went {
    case .link: try open("ardiarust://tab/demo-2")
    case .tab: model.selectTab(id: "demo-2")
    case .address: model.loadInSelectedTab(try core.validateExternalUrl("https://ardia.dev/docs", source: .typed))
    case .sheet: model.send(.present(.settings(page: nil)))
    case .sheetClosed: model.send(.dismissSheet)
    case .cover: model.send(.presentCover(.voiceSearch))
    case .search: model.send(.openSearch(SearchSession(anchor: nil)))
    case .searchClosing: _ = model.beginSearchClose()
    case .deck: model.send(.openDeck)
    case .deckLeft: model.send(.closeDeck(selectedHasPage: true))
    case .awayFromTheApp: model.scenePhaseChanged(.background)
    }
  }

  @Test(arguments: Went.allCases)
  func `an archived tab comes back behind when the person moved on while it was read`(went: Went) async throws {
    var selecting: [Bool] = []
    var shell: ShellState?
    var selected: String?
    model.fetchArchivedTab = { _ in
      do { try go(went) } catch { Issue.record(error) }
      shell = model.shell
      selected = model.selectedTab?.id
      return "archived-7"
    }
    model.restoreArchivedTab = { _, selects in
      selecting.append(selects)
      return true
    }
    start(for: went)
    try open("ardiarust://tab/archived-7?sig=secret")
    await backgroundWorkFinished()
    #expect(selecting == [false])
    #expect(model.shell == shell)
    #expect(model.selectedTab?.id == selected)
    #expect(!model.isIncognito)
  }

  @Test func `neither the app's own work nor a refused link counts as the person moving on`() async throws {
    var selecting: [Bool] = []
    model.fetchArchivedTab = { _ in
      model.handle(.resync)
      model.restore(ShellRestoration(surface: .deck, sheet: .archive, onboardingStep: nil))
      model.send(.sheetDismissed, by: .app)
      do {
        try open("ardiarust://tab/archived-8")
        try open("ardiarust://inbox")
      } catch { Issue.record(error) }
      return "archived-7"
    }
    model.restoreArchivedTab = { _, selects in
      selecting.append(selects)
      return true
    }
    try open("ardiarust://tab/archived-7?sig=secret")
    await backgroundWorkFinished()
    #expect(selecting == [true])
    #expect(model.shell.sheet == nil)
    #expect(model.shell.surface != .deck)
  }

  @Test func `an unsigned tab link cannot restore an archived tab or read the inbox`() async throws {
    var asked: [String] = []
    model.fetchArchivedTab = { id in
      asked.append(id)
      return id
    }
    try open("ardiarust://tab/archived-7")
    #expect(asked.isEmpty)
    #expect(model.lastRefusal == .badParameter)
    try open("ardiarust://inbox")
    #expect(core.ingests.withLock { $0 } == 0)
    #expect(model.shell.surface == .start)
  }

  @Test func `a tab link to a tab that is gone changes nothing`() async throws {
    model.send(.present(.archive))
    try open("ardiarust://tab/gone-1?sig=secret")
    await backgroundWorkFinished()
    #expect(model.shell.sheet == .archive)
    #expect(model.shell.surface == .start)
    #expect(model.toasts.current == nil)
    #expect(model.tabs.tabs.count == 2)
  }

  @Test(arguments: ["ardiarust://downloads/report.pdf", "ardiarust://downloads?url=https%3A%2F%2Fexample.com", "ardiarust://downloads?sig=secret&open=1"])
  func `a downloads link with anything extra is refused`(text: String) throws {
    let intake = LinkIntake(core: PreviewCoreServices(), signer: SignedWith(key: "secret"))
    #expect(throws: LinkRefusal.badParameter) { try intake.receive(url: #require(URL(string: text))).get() }
  }

  @Test func `a downloads link closes search and opens Downloads`() throws {
    model.send(.openSearch(SearchSession(anchor: nil, query: "swift")))
    try open("ardiarust://downloads")
    #expect(model.shell.search == nil)
    #expect(model.shell.sheet == .library(.downloads))
  }

  @Test func `an unsigned tab link never switches to a private tab`() throws {
    let snapshot = try core.apply(.open(url: "https://private.example/", isPrivate: true, fromAnotherApp: false), nowMs: 9)
    let privateID = try #require(snapshot.tabs.first(where: \.isPrivate)?.id)
    model.refreshTabs()
    model.selectTab(id: "demo-1")
    try open("ardiarust://tab/\(privateID)")
    #expect(model.selectedTab?.id == "demo-1")
    #expect(!model.isIncognito)
    #expect(model.lastRefusal == .badParameter)
    try open("ardiarust://tab/\(privateID)?sig=secret")
    #expect(model.selectedTab?.id == privateID)
    #expect(model.isIncognito)
  }

  @Test func `mac tabs open Spaces when sync is on and sync settings when it is off`() throws {
    try open("ardiarust://mac-tabs")
    #expect(model.shell.sheet == .settings(page: "sync"))
    let synced = DeepLinkRoutingTests()
    synced.model.isSyncEnabled = { true }
    try synced.open("ardiarust://mac-tabs")
    #expect(synced.model.shell.sheet == .spaces)
  }

  @Test func `the inbox opens the deck when it opened tabs`() async throws {
    let routing = DeepLinkRoutingTests(report: OutboxReport(applied: 2), searches: true)
    routing.model.send(.present(.archive))
    try routing.open("ardiarust://inbox?sig=secret")
    await routing.backgroundWorkFinished()
    #expect(routing.core.ingests.withLock { $0 } == 1)
    #expect(routing.model.shell.surface == .deck)
    #expect(routing.model.shell.sheet == nil)
  }

  @Test func `an inbox that takes longer than the link deadline leaves the screen alone`() async throws {
    let routing = DeepLinkRoutingTests(report: OutboxReport(applied: 2), searches: true)
    routing.core.ingestTakes.withLock { $0 = AppModel.linkDeadline + .milliseconds(1) }
    try routing.open("ardiarust://inbox?sig=secret")
    await routing.backgroundWorkFinished()
    #expect(routing.core.ingests.withLock { $0 } == 1)
    #expect(routing.model.shell.surface == .start)
  }

  @Test func `an inbox that finishes inside the deadline still opens the deck`() async throws {
    let routing = DeepLinkRoutingTests(report: OutboxReport(applied: 2), searches: true)
    routing.core.ingestTakes.withLock { $0 = AppModel.linkDeadline }
    try routing.open("ardiarust://inbox?sig=secret")
    await routing.backgroundWorkFinished()
    #expect(routing.model.shell.surface == .deck)
  }

  @Test func `a newer link wins over an inbox still being read`() async throws {
    let routing = DeepLinkRoutingTests(report: OutboxReport(applied: 2), searches: true)
    try routing.open("ardiarust://inbox?sig=secret")
    try routing.open("ardiarust://search?q=later")
    await routing.backgroundWorkFinished()
    #expect(routing.core.ingests.withLock { $0 } == 1)
    #expect(routing.model.shell.surface != .deck)
  }

  @Test func `an empty inbox stays where it is`() async throws {
    try open("ardiarust://inbox?sig=secret")
    await backgroundWorkFinished()
    #expect(core.ingests.withLock { $0 } == 1)
    #expect(model.shell.surface == .start)
  }

  @Test func `the inbox is read during onboarding but the deck waits`() async throws {
    let routing = DeepLinkRoutingTests(report: OutboxReport(applied: 1), searches: true)
    routing.model.send(.beginOnboarding)
    try routing.open("ardiarust://inbox?sig=secret")
    await routing.backgroundWorkFinished()
    #expect(routing.model.heldLink == nil)
    #expect(routing.core.ingests.withLock { $0 } == 1)
    #expect(routing.model.shell.surface == .start)
    #expect(routing.model.shell.isOnboarding)
  }

  @Test func `only the last link waits through onboarding`() throws {
    model.send(.beginOnboarding)
    try open("ardiarust://search?q=first")
    try open("ardiarust://mac-tabs")
    #expect(model.heldLink?.link == .macTabs)
    model.send(.finishOnboarding)
    #expect(model.shell.sheet == .settings(page: "sync"))
    #expect(model.shell.search == nil)
  }
}
