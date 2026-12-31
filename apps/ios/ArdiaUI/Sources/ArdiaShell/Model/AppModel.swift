import ArdiaDesign
import Foundation
import Observation
import SwiftUI

nonisolated public enum Mover: Sendable {
  case person, app
}

@Observable
public final class AppModel {
  public let core: any CoreServices
  public let haptics: Haptics
  public let toasts: ToastCenter

  public private(set) var shell: ShellState
  public private(set) var tabs: CoreTabsSnapshot {
    didSet { if !hadTabs, !tabs.tabs.isEmpty { hadTabs = true } }
  }
  public private(set) var scenePhase: ScenePhase = .inactive
  public private(set) var memoryWarnings = 0
  public private(set) var pageReveals = 0
  public private(set) var openedAsDefaultBrowser = false
  public private(set) var heldLink: ReceivedLink?
  public private(set) var lastRefusal: LinkRefusal?
  public var searchAnchors: [SearchAnchorID: ResolvedSearchAnchor] = [:]
  public var toastAnchor: ToastAnchor = .none
  public var isMiniPlayerShowing = false
  public var miniPlayerDock = MiniPlayerDock.resting
  public var miniPlayerEverySpace = false
  public var spaceScope = SpaceScope.unsplit
  public var swipesByUse = false
  public var syncedLook: SpaceLook = .defaultLook
  public var chosenLook: SpaceLook?
  public var macLook: SpaceLook?
  public var preferredDark: Bool?
  public var appIconPreviewName = "AppIconPreview-default"
  public var spaceLook: SpaceLook { chosenLook ?? macLook ?? syncedLook }
  public var isIncognito = false
  public private(set) var isSearchClosing = false
  public private(set) var isClosingPrivateCover = false
  var incognitoViews: Set<UUID> = []
  public private(set) var searchEpoch = 0
  public private(set) var searchResumeRequests = 0
  public var onboardingStep: Int?
  public private(set) var outboxWaiting: UInt32 = 0
  public private(set) var presentationOrigin: PresentationOrigin?
  public private(set) var awaitingHydration: Bool

  @ObservationIgnored private let intake: LinkIntake
  @ObservationIgnored private let background: any BackgroundWork
  @ObservationIgnored private let now: () -> ContinuousClock.Instant
  @ObservationIgnored private let wallClockMs: () -> Int64
  @ObservationIgnored private var recentOpens = RecentOpens()
  @ObservationIgnored var pinnedTabs = PinnedTabs()
  @ObservationIgnored private var hydrationPending = true
  @ObservationIgnored private var launchLinks: [ReceivedLink] = []
  @ObservationIgnored private var linkEpoch = 0
  @ObservationIgnored private var launchHasDestination = false
  @ObservationIgnored private var launchSearchWaiting = false
  private var hadTabs: Bool
  @ObservationIgnored private(set) var personMoves = 0
  private var restoredSurface: Surface?
  @ObservationIgnored private(set) var modeBeforeDetour: Bool?
  @ObservationIgnored private var detourHidesCover = false
  @ObservationIgnored public var selectedTabLoader: ((ValidatedUrl) -> Bool)?
  @ObservationIgnored public var pageCommands: (any PageCommands)?
  @ObservationIgnored public var refreshSpaceScope: () -> Void = {}
  @ObservationIgnored public var deckShowsIncognito: () -> Bool = { false }
  @ObservationIgnored public var isSyncEnabled: () -> Bool = { false }
  @ObservationIgnored public var makeSettingsSearch: () -> (any SettingsSearching)? = { nil }
  @ObservationIgnored public var canSearchByVoice: () -> Bool = { true }
  @ObservationIgnored public var fetchArchivedTab: (String) async -> String? = { _ in nil }
  @ObservationIgnored public var restoreArchivedTab: (_ tabID: String, _ selecting: Bool) -> Bool = { _, _ in false }
  @ObservationIgnored public var airTraffic: AirTrafficStore?
  @ObservationIgnored public var followSpace: (_ tabID: String?, _ atLaunch: Bool) -> Void = { _, _ in }
  @ObservationIgnored public var moveTabToSpace: (_ tabID: String, _ spaceID: String) -> Bool = { _, _ in false }

  public init(
    core: any CoreServices,
    haptics: Haptics = Haptics(),
    signer: any LinkSigning = UnsignedLinks(),
    background: any BackgroundWork = ImmediateBackgroundWork(),
    now: @escaping () -> ContinuousClock.Instant = { .now },
    wallClockMs: @escaping () -> Int64 = { Int64(Date().timeIntervalSince1970 * 1000) },
    toastClock: any Clock<Duration> = ContinuousClock()
  ) {
    self.core = core
    self.haptics = haptics
    self.background = background
    self.now = now
    self.wallClockMs = wallClockMs
    toasts = ToastCenter(haptics: haptics, clock: toastClock)
    intake = LinkIntake(core: core, signer: signer)
    let opening = core.isOpening
    let snapshot = core.tabsSnapshot()
    tabs = snapshot
    hadTabs = !snapshot.tabs.isEmpty
    shell = ShellState(surface: snapshot.selected?.hasPage == true ? .browsing : .start)
    awaitingHydration = opening
  }

  public static let linkDeadline: Duration = .seconds(8)
  public static let hydrationWait: Duration = .milliseconds(250)

  public var holdsStartForHydration: Bool {
    awaitingHydration && shell.surface == .start && shell.search == nil && shell.sheet == nil && shell.cover == nil && !shell.isOnboarding
  }

  public func stopAwaitingHydration() {
    if awaitingHydration { awaitingHydration = false }
  }

  public static func preview(surface: Surface = .start) -> AppModel {
    let model = AppModel(core: PreviewCoreServices.demo())
    if surface == .deck { model.send(.openDeck) }
    if surface == .browsing, let first = model.tabs.tabs.first { model.selectTab(id: first.id) }
    return model
  }

  public var selectedTab: CoreTab? { tabs.selected }

  public func personActed() {
    personMoves += 1
  }

  public func present(_ route: SheetRoute, from source: PresentationSourceID) {
    presentationOrigin = PresentationOrigin(presentation: .sheet(route), source: source)
    send(.present(route))
  }

  public func present(_ route: CoverRoute, from source: PresentationSourceID) {
    presentationOrigin = PresentationOrigin(presentation: .cover(route), source: source)
    send(.presentCover(route))
  }

  public func presentationSource(for presentation: ShellState.Presentation) -> PresentationSourceID? {
    presentationOrigin?.presentation == presentation ? presentationOrigin?.source : nil
  }

  public func revealSelectedPage() {
    pageReveals += 1
  }

  public func beginSearchClose() -> Int {
    personActed()
    isSearchClosing = true
    return searchEpoch
  }

  public func resumeSearch(_ epoch: Int) -> Bool {
    guard isSearchClosing, epoch == searchEpoch else { return false }
    isSearchClosing = false
    return true
  }

  private func resumesFold(_ requested: SearchSession) -> Bool {
    guard var folding = shell.search else { return false }
    if requested == folding { return true }
    folding.incognito = isIncognito
    return requested == folding
  }

  public func finishSearchClose(_ epoch: Int) {
    guard isSearchClosing, epoch == searchEpoch else { return }
    send(.closeSearch, by: .app)
  }

  public func openSearch(_ session: SearchSession, by mover: Mover = .person) {
    if shell.search != nil, isIncognito != session.incognito {
      isSearchClosing = false
      searchEpoch += 1
    }
    enterDetour(incognito: session.incognito)
    send(.openSearch(session), by: mover)
  }

  public func editAddress(_ url: String, from anchor: SearchAnchorID? = .address, incognito: Bool) {
    send(.openSearch(SearchSession(anchor: anchor, query: core.readableUrl(url), incognito: incognito)))
  }

  public func handOverSearch(to route: CoverRoute) {
    send(.presentCover(route))
    send(.closeSearch)
  }

  private func enterDetour(incognito: Bool) {
    detourHidesCover = shell.cover != nil && isShowingPrivate
    modeBeforeDetour = modeBeforeDetour ?? isIncognito
    isIncognito = incognito
  }

  private func settleMode(after event: ShellEvent, from surface: Surface) {
    if shell.isDetour {
      modeBeforeDetour = modeBeforeDetour ?? isIncognito
      if event.opensSearch, shell.search?.incognito == true { isIncognito = true }
    } else if let mode = modeBeforeDetour {
      modeBeforeDetour = nil
      if event.cancelsDetour, shell.surface != .start { isIncognito = mode }
    }
    if event == .showSelectedTab(hasPage: true) || (surface != .browsing && shell.surface == .browsing) { followSelectedPage() }
  }

  private func followSelection(from previous: String?) {
    guard shell.surface == .browsing, tabs.selectedId != previous else { return }
    followSpace(tabs.selectedId, false)
    followSelectedPage()
  }

  private func followSelectedPage() {
    guard let selected = tabs.selected, selected.hasPage else { return }
    followMode(of: selected)
  }

  public func followMode(of tab: CoreTab) {
    followMode(incognito: tab.isPrivate)
  }

  public func followMode(incognito: Bool) {
    if modeBeforeDetour == nil {
      isIncognito = incognito
    } else {
      modeBeforeDetour = incognito
    }
  }

  public var startsWithoutTabs: Bool {
    !hadTabs && restoredSurface != .deck
  }

  public var startOpensSearch: Bool {
    startsWithoutTabs && shell.surface == .start && shell.search == nil && !shell.isPresenting && !shell.isOnboarding
  }

  public func openSearchOnLaunch() {
    launchSearchWaiting = true
    openWaitingLaunchSearch()
  }

  private func openWaitingLaunchSearch() {
    guard launchSearchWaiting, scenePhase == .active else { return }
    launchSearchWaiting = false
    hydrate()
    guard !launchHasDestination, !shell.isPresenting, !shell.isOnboarding else { return }
    openSearch(SearchSession(anchor: nil, incognito: isIncognito), by: .app)
  }

  public func send(_ event: ShellEvent, by mover: Mover = .person) {
    if mover == .person { personActed() }
    if mover == .person, event == .openDeck { restoredSurface = nil }
    if event == .dismissAll || event == .dismissForNavigation || event.opensSearch { launchHasDestination = true }
    if isSearchClosing, case .openSearch(let requested) = event, resumesFold(requested) {
      isSearchClosing = false
      if requested != shell.search { shell.handle(event) }
      settleMode(after: event, from: shell.surface)
      searchResumeRequests += 1
      return
    }
    let wasOnboarding = shell.isOnboarding
    let surface = shell.surface
    let hadCover = shell.cover != nil
    let wasPrivate = isShowingPrivate || detourHidesCover
    detourHidesCover = false
    var next = shell
    next.handle(event)
    if next != shell { shell = next }
    settleMode(after: event, from: surface)
    if hadCover, shell.cover == nil {
      isClosingPrivateCover = wasPrivate
    } else if event == .coverDismissed || shell.cover != nil {
      isClosingPrivateCover = false
    }
    if isSearchClosing, shell.search == nil || event.opensSearch {
      isSearchClosing = false
      searchEpoch += 1
    }
    if event.endsPresentation, let origin = presentationOrigin, !origin.isShowing(in: shell) { presentationOrigin = nil }
    if wasOnboarding, !shell.isOnboarding, let held = heldLink {
      heldLink = nil
      launchLinks.removeAll()
      dispatch(held)
    }
  }

  @discardableResult
  public func selectTab(id: String?) -> Bool {
    do {
      tabs = try core.apply(.select(id: id), nowMs: wallClockMs())
      followSpace(id, false)
      send(.showSelectedTab(hasPage: tabs.selected?.hasPage == true))
      return true
    } catch {
      reportStorage(error)
      return false
    }
  }

  public func closeTab(id: String, by mover: Mover = .person) {
    close(id, by: mover, after: nil)
  }

  public func closeTab(id: String, goingBackTo earlier: String?) {
    let goesBack = tabs.selectedId == id && (earlier == nil || tabs.tabs.contains { $0.id == earlier })
    close(id, by: .app, after: goesBack ? .select(id: earlier) : nil)
  }

  private func close(_ id: String, by mover: Mover, after first: CoreTabAction?) {
    let previous = tabs
    do {
      if let first { tabs = try core.apply(first, nowMs: wallClockMs()) }
      tabs = try core.apply(.close(id: id), nowMs: wallClockMs())
      send(.tabsChanged(selectedHasPage: tabs.selected?.hasPage == true, lostLastTab: tabs.lostLastTab(since: previous)), by: mover)
      followSelection(from: previous.selectedId)
    } catch {
      reportStorage(error)
    }
  }

  @discardableResult
  public func openPage(_ url: ValidatedUrl, isPrivate: Bool = false, openerId: String? = nil) -> Bool {
    openPage(url, isPrivate: isPrivate, openerId: openerId, inBackground: false)
  }

  private func openPage(_ url: ValidatedUrl, isPrivate: Bool, openerId: String?, inBackground: Bool) -> Bool {
    do {
      let previous = selectedTab?.id
      tabs = try core.apply(
        .open(url: url.url, isPrivate: isPrivate, fromAnotherApp: url.fromAnotherApp, openerId: openerId), nowMs: wallClockMs())
      if inBackground, let previous {
        do {
          tabs = try core.apply(.select(id: previous), nowMs: wallClockMs())
        } catch {
          reportStorage(error)
          followSpace(tabs.selectedId, false)
        }
      } else {
        followSpace(tabs.selectedId, false)
      }
      send(.showSelectedTab(hasPage: tabs.selected?.hasPage == true))
      return true
    } catch {
      reportStorage(error)
      return false
    }
  }

  public func openPageInBackground(_ url: ValidatedUrl, isPrivate: Bool, openerId: String? = nil) {
    let previous = tabs.selectedId
    let mode = modeBeforeDetour ?? isIncognito
    guard openPage(url, isPrivate: isPrivate, openerId: openerId, inBackground: true), let previous, tabs.selectedId == previous else { return }
    isIncognito = mode
  }

  public func loadInSelectedTab(_ url: ValidatedUrl, isPrivate: Bool = false) {
    guard let selected = selectedTab, selected.isPrivate == isPrivate, selectedTabLoader?(url) == true else {
      openPage(url, isPrivate: isPrivate)
      return
    }
    send(.showSelectedTab(hasPage: true))
  }

  @discardableResult
  public func receive(url: URL) -> Result<ReceivedLink, LinkRefusal> {
    route(intake.receive(url: url))
  }

  @discardableResult
  public func receive(userActivity: NSUserActivity) -> Result<ReceivedLink, LinkRefusal> {
    guard userActivity.activityType == NSUserActivityTypeBrowsingWeb else { return .failure(.unknownRoute) }
    return route(intake.receive(handoff: userActivity.webpageURL))
  }

  private func route(_ result: Result<ReceivedLink, LinkRefusal>) -> Result<ReceivedLink, LinkRefusal> {
    switch result {
    case .failure(let refusal):
      lastRefusal = refusal
      return result
    case .success(let received):
      if case .open(let url) = received.link, !recentOpens.admit(url.url, at: now()) {
        lastRefusal = .duplicate
        return .failure(.duplicate)
      }
      linkEpoch += 1
      launchHasDestination = true
      if received.origin == .defaultBrowser { openedAsDefaultBrowser = true }
      if shell.isOnboarding, !received.link.isInbox {
        heldLink = received
      } else {
        dispatch(received)
      }
      return result
    }
  }

  private func dispatch(_ received: ReceivedLink) {
    if !received.link.isInbox, !launchLinks.isEmpty || (received.needsOpenCore && core.isOpening) {
      launchLinks.append(received)
      return
    }
    perform(received)
  }

  private func perform(_ received: ReceivedLink) {
    switch received.link {
    case .search(let query):
      if let query, received.origin.actsForThePerson, searchNow(query) { return }
      openRegularSearch(query: query ?? "")
    case .voiceSearch:
      if canSearchByVoice() {
        send(.closeSearch)
        enterDetour(incognito: false)
        send(.presentCover(.voiceSearch))
      } else {
        openRegularSearch()
      }
    case .incognito:
      openSearch(SearchSession(anchor: nil, incognito: true))
    case .open(let url):
      send(.dismissForNavigation)
      openRouted(url)
    case .tab(let id):
      if hydrationPending { refreshTabs() }
      openTab(id: id, origin: received.origin)
    case .macTabs:
      send(.closeSearch)
      send(isSyncEnabled() ? .present(.spaces) : .present(.settings(page: "sync")))
    case .downloads:
      send(.closeSearch)
      send(.present(.library(.downloads)))
    case .inbox:
      guard received.origin.actsForThePerson else {
        lastRefusal = .badParameter
        return
      }
      personActed()
      let epoch = linkEpoch
      let received = now()
      ingestOutbox { [weak self] report in
        guard let self, report.applied > 0, !self.shell.isOnboarding, self.isStillCurrent(epoch: epoch, receivedAt: received) else { return }
        self.send(.dismissAll)
        self.send(.openDeck)
      }
    }
  }

  private func openRegularSearch(query: String = "") {
    openSearch(SearchSession(anchor: nil, query: query, incognito: false))
  }

  @discardableResult
  public func openRouted(_ url: ValidatedUrl) -> AirTrafficTarget? {
    let target = airTraffic?.target(for: url.url)
    switch target {
    case .incognito:
      openPage(url, settingIncognito: true)
    case .space(let spaceID):
      guard openPage(url, settingIncognito: false), let tabID = tabs.selectedId else { return target }
      if !moveTabToSpace(tabID, spaceID) { toasts.show(.spaceUnavailable()) }
    case nil:
      openPage(url, settingIncognito: false)
    }
    return target
  }

  @discardableResult
  private func openPage(_ url: ValidatedUrl, settingIncognito incognito: Bool) -> Bool {
    let previous = isIncognito
    isIncognito = incognito
    guard openPage(url, isPrivate: incognito) else {
      isIncognito = previous
      return false
    }
    return true
  }

  private func isStillCurrent(epoch: Int, receivedAt: ContinuousClock.Instant) -> Bool {
    epoch == linkEpoch && now() - receivedAt <= Self.linkDeadline
  }

  private func searchNow(_ query: String) -> Bool {
    guard let omnibox = core.omnibox else { return false }
    let resolved = omnibox.resolve("?" + query)
    guard !resolved.isEmpty, let url = try? core.validateExternalUrl(resolved, source: .deepLinkSigned), url.kind == .web else { return false }
    send(.dismissForNavigation)
    openPage(url)
    return true
  }

  private func openTab(id: String, origin: LinkOrigin) {
    if let open = tabs.tabs.first(where: { $0.id.lowercased() == id }) {
      guard !open.isPrivate || origin.actsForThePerson else {
        lastRefusal = .badParameter
        return
      }
      send(.dismissForNavigation)
      if selectTab(id: open.id) { isIncognito = open.isPrivate }
      return
    }
    guard origin.actsForThePerson else {
      lastRefusal = .badParameter
      return
    }
    personActed()
    let asked = personMoves
    background.run(named: "ardia.restore") { [weak self, fetch = fetchArchivedTab] in
      let stored = await fetch(id)
      self?.finishRestoring(id: id, origin: origin, stored: stored, asked: asked)
    }
  }

  private func finishRestoring(id: String, origin: LinkOrigin, stored: String?, asked: Int) {
    let stillHere = asked == personMoves
    refreshTabs()
    if tabs.tabs.contains(where: { $0.id.lowercased() == id }) {
      if stillHere { openTab(id: id, origin: origin) }
      return
    }
    guard let stored, restoreArchivedTab(stored, stillHere) else { return }
    guard stillHere else { return refreshTabs() }
    send(.dismissAll)
    isIncognito = false
    refreshTabs()
    followSpace(tabs.selectedId, false)
    send(.showSelectedTab(hasPage: tabs.selected?.hasPage == true))
  }

  public func ingestOutbox(then finished: @escaping (OutboxReport) -> Void = { _ in }) {
    let core = core
    background.run(named: "ardia.inbox") { [weak self] in
      do throws(CoreError) {
        let report = try await core.ingestOutboxReport()
        self?.outboxWaiting = report.waiting
        if report.applied > 0 { self?.refreshTabs() }
        finished(report)
        if report.needsSyncCycle || (report.waiting > 0 && self?.isSyncEnabled() == true) {
          await core.runSyncCycle()
        }
      } catch {
        self?.reportStorage(error)
      }
    }
  }

  public func scenePhaseChanged(_ phase: ScenePhase) {
    let previous = scenePhase
    scenePhase = phase
    switch phase {
    case .background:
      linkEpoch += 1
      personActed()
      checkpoint(named: "ardia.checkpoint")
    case .active where previous == .background:
      refreshTabs()
    default:
      break
    }
    openWaitingLaunchSearch()
  }

  public func protectedDataWillBecomeUnavailable() {
    checkpoint(named: "ardia.checkpoint.locking")
  }

  public func didReceiveMemoryWarning() {
    memoryWarnings += 1
    core.trimMemory()
  }

  public func forgetSession() {
    tabs = core.tabsSnapshot()
    hadTabs = !tabs.tabs.isEmpty
    restoredSurface = nil
    send(.dismissAll)
    isIncognito = false
    send(.showSelectedTab(hasPage: false))
  }

  public func refreshTabs() {
    guard hydrationPending || core.tabsRevision != tabs.revision else { return }
    reloadTabs()
  }

  private func reloadTabs() {
    let next = core.tabsSnapshot()
    guard next != tabs else { return }
    let previous = tabs
    tabs = next
    send(.tabsChanged(selectedHasPage: next.selected?.hasPage == true, lostLastTab: next.lostLastTab(since: previous)), by: .app)
    followSelection(from: previous.selectedId)
  }

  public func listen() async {
    for await event in core.events() {
      handle(event)
    }
  }

  public func handle(_ event: CoreEvent) {
    switch event {
    case .resync:
      hydrate()
      refreshSpaceScope()
    case .spacesChanged:
      refreshSpaceScope()
    case .tabsChanged(let revision):
      if hydrationPending || revision > tabs.revision { refreshTabs() }
    case .storageProblem(let code):
      if !core.isOpening, !launchLinks.isEmpty { hydrate() }
      toasts.show(.storageProblem(code))
    case .outboxWaiting(let count):
      outboxWaiting = count
    case .historyChanged, .iconsUnlisted, .bookmarksChanged, .downloadsChanged, .settingsChanged, .outboxIngested, .outboxDropped:
      break
    }
  }

  private func hydrate() {
    let opening = core.isOpening
    reloadTabs()
    if hydrationPending { followSpace(tabs.selectedId, true) }
    if !opening {
      stopAwaitingHydration()
      let links = launchLinks
      launchLinks.removeAll()
      if shell.isOnboarding {
        heldLink = heldLink ?? links.last
      } else {
        links.forEach(perform)
      }
      if restoredSurface == .deck, tabs.tabs.isEmpty { restoredSurface = nil }
    }
    guard hydrationPending, tabs.revision > 0 || !tabs.tabs.isEmpty else { return }
    hydrationPending = false
    let wanted = restoredSurface ?? (tabs.selected?.hasPage == true ? .browsing : .start)
    restoredSurface = nil
    guard shell.surface == .start, shell.search == nil, !shell.isOnboarding else { return }
    switch wanted {
    case .deck: send(.openDeck, by: .app)
    case .browsing: send(.showSelectedTab(hasPage: tabs.selected?.hasPage == true), by: .app)
    case .start: break
    }
  }

  public var restoration: ShellRestoration {
    ShellRestoration(surface: shell.surface, sheet: shell.sheet, onboardingStep: onboardingStep)
  }

  public func restore(_ restoration: ShellRestoration?) {
    guard let restoration else { return }
    onboardingStep = restoration.onboardingStep
    restoredSurface = restoration.surface
    let hasPage = tabs.selected?.hasPage == true
    switch restoration.surface {
    case .deck:
      if !tabs.tabs.isEmpty { send(.openDeck, by: .app) }
    case .browsing, .start: send(.showSelectedTab(hasPage: hasPage), by: .app)
    }
    if let sheet = restoration.sheet { send(.present(sheet), by: .app) }
  }

  public func apply(_ options: LaunchOptions) {
    if options.onboarding { send(.beginOnboarding) }
    if let surface = options.surface {
      switch surface {
      case .deck: send(.openDeck)
      case .browsing: selectTab(id: tabs.tabs.first?.id)
      case .start: selectTab(id: nil)
      }
    }
    if let sheet = options.sheet { send(.present(sheet)) }
    if options.incognito { isIncognito = true }
    if let search = options.search { send(.openSearch(SearchSession(anchor: search.anchor, query: search.query, incognito: isIncognito))) }
    if let toast = options.demoToast() {
      toasts.show(toast)
      if options.demo { toasts.hold() }
    }
  }

  private func checkpoint(named name: String) {
    let core = core
    background.run(named: name) { [weak self] in
      do throws(CoreError) {
        try await core.checkpoint()
      } catch {
        self?.reportStorage(error)
      }
    }
  }

  private func reportStorage(_ error: CoreError) {
    switch error {
    case .storage, .closed, .internal:
      toasts.show(.unsavedChanges())
    case .invalidInput, .tooLarge, .sync, .cancelled:
      break
    }
  }
}
