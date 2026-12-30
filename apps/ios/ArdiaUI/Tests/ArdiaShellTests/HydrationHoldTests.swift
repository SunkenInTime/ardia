import ArdiaDesign
import Foundation
import SwiftUI
import Synchronization
import Testing
@testable import ArdiaShell

final class OpeningCore: CoreServices {
  let base: PreviewCoreServices
  let opening = Mutex(true)

  init(tabs: [CoreTab] = [], selectedId: String? = nil) {
    base = PreviewCoreServices(tabs: tabs, selectedId: selectedId)
  }

  func finishOpening() { opening.withLock { $0 = false } }

  var isOpening: Bool { opening.withLock { $0 } }

  func validateExternalUrl(_ text: String, source: UrlSource) throws(CoreError) -> ValidatedUrl {
    try base.validateExternalUrl(text, source: source)
  }

  func displayUrl(_ url: String) -> DisplayUrl { base.displayUrl(url) }
  var tabsRevision: UInt64 { isOpening ? 0 : base.tabsRevision }
  func tabsSnapshot() -> CoreTabsSnapshot { isOpening ? .empty : base.tabsSnapshot() }
  func apply(_ action: CoreTabAction, nowMs: Int64) throws(CoreError) -> CoreTabsSnapshot {
    guard !isOpening else { throw .storage(code: .busy) }
    return try base.apply(action, nowMs: nowMs)
  }
  func ingestOutbox() async throws(CoreError) -> UInt32 { 0 }
  func checkpoint() async throws(CoreError) { try await base.checkpoint() }
  func trimMemory() { base.trimMemory() }
  func close() async { await base.close() }
  func events() -> AsyncStream<CoreEvent> { base.events() }
  var omnibox: (any OmniboxServices)? { nil }
}

struct HydrationHoldTests {
  let restoredTab = CoreTab(id: "restored", url: "https://ardia.dev/", title: "Ardia", isPrivate: false, lastActiveMs: 1)

  func model(_ core: any CoreServices) -> AppModel {
    AppModel(core: core, toastClock: ManualClock())
  }

  @Test func `cold launch routes external and Handoff links once in order even after the backdrop times out`() throws {
    let core = OpeningCore(tabs: [restoredTab], selectedId: restoredTab.id)
    let model = model(core)
    let rules = AirTrafficStore(defaults: try freshDefaults())
    rules.add(AirTrafficRule(condition: .site(host: "bank.example"), target: .incognito))
    model.airTraffic = rules
    let first = try #require(URL(string: "https://work.example/"))
    model.receive(url: first)
    model.handle(.resync)
    model.stopAwaitingHydration()
    let activity = NSUserActivity(activityType: NSUserActivityTypeBrowsingWeb)
    activity.webpageURL = URL(string: "https://bank.example/login")
    model.receive(userActivity: activity)
    #expect(model.receive(url: first) == .failure(.duplicate))
    #expect(model.toasts.current == nil)
    #expect(model.tabs.tabs.isEmpty)
    core.finishOpening()
    model.handle(.resync)
    model.handle(.resync)
    #expect(model.tabs.tabs.map(\.url) == [restoredTab.url, first.absoluteString, "https://bank.example/login"])
    #expect(model.selectedTab?.isPrivate == true)
    #expect(model.isIncognito)
    #expect(model.shell.surface == .browsing)
  }

  @Test func `a cold tab link selects from the restored snapshot`() throws {
    let core = OpeningCore(tabs: [restoredTab])
    let model = model(core)
    model.receive(url: try #require(URL(string: "ardiarust://tab/restored")))
    core.finishOpening()
    model.handle(.resync)
    #expect(model.selectedTab?.id == restoredTab.id)
    #expect(model.shell.surface == .browsing)
  }

  @Test func `the last of two archived tab links queued at launch is the one shown`() async throws {
    let core = OpeningCore(tabs: [restoredTab], selectedId: restoredTab.id)
    let (finished, work) = AsyncStream.makeStream(of: Void.self)
    let model = AppModel(
      core: core, signer: SignedWith(key: "secret"), background: AwaitedBackgroundWork(finished: work), toastClock: ManualClock())
    var selecting: [String: Bool] = [:]
    model.fetchArchivedTab = { $0 }
    model.restoreArchivedTab = { id, selects in
      selecting[id] = selects
      return true
    }
    for id in ["first", "second"] {
      model.receive(url: try #require(URL(string: "ardiarust://tab/\(id)?sig=secret")))
    }
    core.finishOpening()
    model.handle(.resync)
    for await _ in finished.prefix(2) {}
    #expect(selecting == ["first": false, "second": true])
  }

  @Test func `finishing onboarding before the core opens keeps the incoming link`() throws {
    let core = OpeningCore()
    let model = model(core)
    model.send(.beginOnboarding)
    model.receive(url: try #require(URL(string: "https://work.example/")))
    model.send(.finishOnboarding)
    #expect(model.toasts.current == nil)
    core.finishOpening()
    model.handle(.resync)
    #expect(model.selectedTab?.url == "https://work.example/")
  }

  @Test func `a link held during onboarding outranks an older link queued before it began`() throws {
    let core = OpeningCore()
    let model = model(core)
    model.receive(url: try #require(URL(string: "https://older.example/")))
    model.send(.beginOnboarding)
    model.receive(url: try #require(URL(string: "https://newer.example/")))
    core.finishOpening()
    model.handle(.resync)
    #expect(model.tabs.tabs.isEmpty)
    model.send(.finishOnboarding)
    #expect(model.selectedTab?.url == "https://newer.example/")
    #expect(!model.tabs.tabs.contains { $0.url == "https://older.example/" })
  }

  @Test func `a link held during onboarding outranks an older queued link when onboarding finishes before the core opens`() throws {
    let core = OpeningCore()
    let model = model(core)
    model.receive(url: try #require(URL(string: "https://older.example/")))
    model.send(.beginOnboarding)
    model.receive(url: try #require(URL(string: "https://newer.example/")))
    model.send(.finishOnboarding)
    #expect(model.tabs.tabs.isEmpty)
    core.finishOpening()
    model.handle(.resync)
    #expect(model.tabs.tabs.map(\.url) == ["https://newer.example/"])
    #expect(model.selectedTab?.url == "https://newer.example/")
  }

  @Test func `a link arriving between core installation and resync stays last`() throws {
    let core = OpeningCore()
    let model = model(core)
    model.receive(url: try #require(URL(string: "https://first.example/")))
    core.finishOpening()
    model.receive(url: try #require(URL(string: "https://last.example/")))
    model.handle(.resync)
    #expect(model.tabs.tabs.count == 2)
    #expect(model.selectedTab?.url == "https://last.example/")
  }

  @Test func `a core that is still opening holds the start page until its resync restores the tab`() {
    let core = OpeningCore(tabs: [restoredTab], selectedId: "restored")
    let model = model(core)
    #expect(model.shell.surface == .start)
    #expect(model.awaitingHydration)
    #expect(model.holdsStartForHydration)
    model.handle(.resync)
    #expect(model.awaitingHydration)
    core.finishOpening()
    model.handle(.resync)
    #expect(!model.awaitingHydration)
    #expect(!model.holdsStartForHydration)
    #expect(model.shell.surface == .browsing)
    #expect(model.selectedTab?.id == "restored")
  }

  @Test(arguments: [false, true], [false, true])
  func `Tabs comes back after a relaunch only when there are tabs`(slowCore: Bool, hasTabs: Bool) {
    let core = OpeningCore(tabs: hasTabs ? [restoredTab] : [])
    if !slowCore { core.finishOpening() }
    let model = model(core)
    model.restore(ShellRestoration(surface: .deck, sheet: nil, onboardingStep: nil))
    #expect(model.shell.surface == (hasTabs && !slowCore ? .deck : .start))
    model.handle(.resync)
    if slowCore {
      model.stopAwaitingHydration()
      #expect(!model.startOpensSearch)
    }
    core.finishOpening()
    model.handle(.resync)
    #expect(model.shell.surface == (hasTabs ? .deck : .start))
    #expect(model.startOpensSearch == !hasTabs)
  }

  @Test(arguments: [false, true], [false, true])
  func `Tabs opened with no tabs stays when the core reports there are still none`(afterStartup: Bool, restoredDeck: Bool) throws {
    let core = OpeningCore()
    if afterStartup { core.finishOpening() }
    let model = model(core)
    if restoredDeck { model.restore(ShellRestoration(surface: .deck, sheet: nil, onboardingStep: nil)) }
    if afterStartup { model.handle(.resync) }
    model.send(.openDeck)
    let opened = try core.base.apply(.open(url: restoredTab.url, isPrivate: false, fromAnotherApp: false), nowMs: 1)
    _ = try core.base.apply(.close(id: try #require(opened.selectedId)), nowMs: 2)
    core.finishOpening()
    model.handle(.resync)
    #expect(model.tabs.revision == core.tabsRevision)
    #expect(model.tabs.tabs.isEmpty)
    #expect(model.shell.surface == .deck)
  }

  @Test func `an empty core releases the hold on resync and shows the start page`() {
    let core = OpeningCore()
    let model = model(core)
    #expect(model.awaitingHydration)
    core.finishOpening()
    model.handle(.resync)
    #expect(!model.awaitingHydration)
    #expect(model.shell.surface == .start)
  }

  @Test func `opening and leaving Tabs before the core loads supersedes a saved deck`() {
    let core = OpeningCore(tabs: [restoredTab], selectedId: restoredTab.id)
    let model = model(core)
    model.restore(ShellRestoration(surface: .deck, sheet: nil, onboardingStep: nil))
    model.send(.openDeck)
    model.send(.closeDeck(selectedHasPage: false))
    core.finishOpening()
    model.handle(.resync)
    #expect(model.shell.surface == .browsing)
    #expect(model.selectedTab == restoredTab)
  }

  @Test func `the hydration wait running out shows the start page`() {
    let model = model(OpeningCore(tabs: [restoredTab], selectedId: "restored"))
    #expect(model.holdsStartForHydration)
    model.stopAwaitingHydration()
    #expect(!model.awaitingHydration)
    #expect(!model.holdsStartForHydration)
    #expect(model.shell.surface == .start)
    #expect(AppModel.hydrationWait == .milliseconds(250))
  }

  @Test func `cores that open synchronously never hold the start page`() {
    let model = model(PreviewCoreServices.demo())
    #expect(!model.awaitingHydration)
    #expect(!model.holdsStartForHydration)
  }

  @Test func `onboarding and search show through the hold`() {
    let model = model(OpeningCore())
    model.send(.beginOnboarding)
    #expect(model.awaitingHydration)
    #expect(!model.holdsStartForHydration)
    model.send(.finishOnboarding)
    model.send(.openSearch(SearchSession(anchor: .address, query: "", incognito: false)))
    #expect(!model.holdsStartForHydration)
  }

  enum LaunchStart: CaseIterable { case plain, link, restoredSheet }

  @Test(arguments: LaunchStart.allCases) func `launch search waits for the scene, opens once over the restored page and yields to a destination`(start: LaunchStart) throws {
    let core = OpeningCore(tabs: [restoredTab], selectedId: restoredTab.id)
    let model = model(core)
    if start == .link { model.receive(url: try #require(URL(string: "https://work.example/"))) }
    if start == .restoredSheet { model.restore(ShellRestoration(surface: .browsing, sheet: .archive, onboardingStep: nil)) }
    core.finishOpening()
    model.openSearchOnLaunch()
    #expect(model.shell.search == nil)
    model.scenePhaseChanged(.active)
    #expect(model.shell.search == (start == .plain ? SearchSession(anchor: nil) : nil))
    #expect(model.shell.surface == .browsing)
    #expect(model.shell.sheet == (start == .restoredSheet ? .archive : nil))
    model.receive(url: try #require(URL(string: "ardiarust://mac-tabs")))
    #expect(model.shell.search == nil)
    model.scenePhaseChanged(.background)
    model.scenePhaseChanged(.active)
    #expect(model.shell.search == nil)
  }
}
