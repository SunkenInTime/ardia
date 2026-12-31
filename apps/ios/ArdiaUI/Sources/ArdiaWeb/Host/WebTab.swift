#if canImport(UIKit) && canImport(WebKit)
import ArdiaDesign
import ArdiaShell
import Foundation
import UIKit
import WebKit

public final class WebTab: NSObject {
  public let state: PageState
  public var webView: WKWebView? { state.isLoaded ? loadedView : nil }
  private var loadedView: WKWebView? {
    didSet { state.isLoaded = loadedView != nil }
  }
  public private(set) var lastShown = ContinuousClock.now
  public private(set) var isPeek: Bool
  weak var session: WebSession?
  weak var pageContainer: PageContainerView?

  private var observations: [NSKeyValueObservation] = []
  private var wasCapturing = false
  private var scrollTracker = ScrollDirectionTracker()
  private var recovery = PageProcessRecovery()
  private var stoppedLoad = StoppedLoad()
  private var refreshHold = PullRefreshHold()
  private var refreshTimeout: Task<Void, Never>?
  private var snapshotTask: Task<Void, Never>?
  private var snapshotTicket = 0
  private var screenProbe: Task<Void, Never>?
  private var findWatch: Task<Void, Never>?
  var desktopSiteHost: String?
  var retry: DownloadRetry?
  var openedFrom: String?
  private var processEnds = 0
  private var pendingURL: URL?
  private var insets = UIEdgeInsets.zero
  private var heldInsets: UIEdgeInsets?
  private var endRoom: CGFloat = 0
  private var steadyOffsetY: CGFloat?
  private var applyingInsets = false
  private var pendingState: Data?
  private var restoringDroppedState: Data?
  private var refusedSite: UntrustedSite?
  private var committedGeneration = 0
  private var startedGeneration = 0
  private let mediaProxy = ScriptMessageProxy()
  let loginProxy = ScriptMessageProxy()
  let zapProxy = ScriptMessageProxy()
  var zapTask: Task<Void, Never>?
  var zapWrites: Task<Void, Never>?
  var zapEdits = 0
  var hasInstalledZap = false
  var loginArmed = LoginArming()
  var readerTask: Task<Void, Never>?
  var summaryTask: Task<Void, Never>?
  var edgeSwipe: PastHistorySwipe?
  private var navigationCounter: UInt64 = 0
  private var savedNavigation: UInt64?
  private var isPageSaved: Bool { savedNavigation == navigationCounter && pageURL == lastCommittedURL }
  private var pendingTransition: CoreTransition?
  private var isProvisional = false
  private var hasAllowedPage = false
  private var loadStart = LoadStart<WKNavigation>()
  private var approvedTraversal: URL?
  private var historyRepair: HistoryRepair?
  let lostStep = LostStepWatch()
  var lastSwipe: ContinuousClock.Instant?
  private var movedStep = HistoryStep()
  private var reopenedLoad: WKNavigation?
  private var historyStep: (navigation: WKNavigation, item: WKBackForwardListItem)?
  private(set) var lastCommittedURL: URL?
  public var pageURL: URL? {
    if historyRepair != nil { return state.url }
    if restoringDroppedState != nil { return webView?.backForwardList.currentItem?.url }
    return stoppedLoad.showsCommitted ? webView?.committedURL : webView?.url
  }
  var lastNavigationCommit: Task<Void, Never>?
  private var restoring: Task<Void, Never>?
  private var blockerWait: Task<Void, Never>?
  private var progressGate = ProgressGate()
  private var progressFlush: Task<Void, Never>?
  private var mediaAnchor: (report: MediaReport, at: Double)?
  private(set) var reportedMedia: MediaReport?
  private(set) var mediaFrame: WKFrameInfo?
  private var automaticPiPFrame: WKFrameInfo?

  init(id: String, isPrivate: Bool, url: URL?, title: String, session: WebSession, isPeek: Bool = false) {
    state = PageState(tabID: id, isPrivate: isPrivate, url: url, title: title)
    pendingURL = url
    self.isPeek = isPeek
    self.session = session
    super.init()
    mediaProxy.receive = { [weak self] message in self?.receiveMedia(message) }
    loginProxy.receive = { [weak self] message in self?.receiveLogin(message) }
    zapProxy.receive = { [weak self] message in self?.receiveZap(message) }
    lostStep.goAgain = { [weak self] item in
      guard let self, self.webView?.isLoading == true, self.historyRepair == nil, self.state.requests.isEmpty else { return }
      self.afterHistoryRepair { [weak self] in
        self?.lostStep.triesAgain()
        self?.requested($0.go(to: item), to: item)
      }
    }
    if !isPrivate, !isPeek { restoreState(from: session.sessions) }
  }

  func becomeTab(id: String) {
    guard isPeek else { return }
    isPeek = false
    state.tabID = id
    if navigationCounter > 0 { session?.commitNavigation(self, navigationId: navigationCounter, transition: .link) }
  }

  private func restoreState(from sessions: SessionStateStore) {
    let id = id
    restoring = Task { [weak self] in
      let saved = await sessions.load(id)
      guard !Task.isCancelled, let self else { return }
      self.restoring = nil
      guard self.webView?.url == nil else { return }
      if let saved, self.pendingState == nil { self.pendingState = saved }
      if self.state.isLive, let view = self.webView { self.startPending(in: view) }
    }
  }

  public var id: String { state.tabID }
  public var isPrivate: Bool { state.isPrivate }
  var isCapturing: Bool { webView.map { $0.cameraCaptureState != .none || $0.microphoneCaptureState != .none } ?? false }

  public func makeLive() {
    lastShown = .now
    state.isLive = true
    guard let view = ensureWebView(), restoring == nil else { return }
    guard !startPending(in: view) else { return }
    if recovery.pageShown() == .reload { restartAfterProcessEnded(in: view) }
  }

  @discardableResult
  private func startPending(in view: WKWebView) -> Bool {
    guard pendingState != nil || pendingURL != nil else { return false }
    guard let blocker = session?.blocker, !blocker.isReady else {
      performPending(in: view)
      return true
    }
    if blockerWait != nil { return true }
    blockerWait = Task { [weak self, weak view] in
      await blocker.waitUntilReady()
      guard !Task.isCancelled, let self, let view, self.webView === view else { return }
      self.blockerWait = nil
      self.performPending(in: view)
    }
    return true
  }

  private func performPending(in view: WKWebView) {
    let host = (pendingURL ?? state.url)?.host()
    session?.blocker.prepare(view.configuration.userContentController, forHost: host, isPrivate: isPrivate)
    if let restore = pendingState {
      pendingState = nil
      pendingTransition = .restored
      let saved = StoppedLoad.restoration(of: restore)
      restoringDroppedState = saved.useCurrentItem ? restore : nil
      view.interactionState = saved.state
      loadStart = .restoring()
      if view.url == nil, let pendingURL {
        restoringDroppedState = nil
        session?.blocker.prepare(view.configuration.userContentController, forHost: pendingURL.host(), isPrivate: isPrivate)
        requested(view.load(URLRequest(url: pendingURL)))
      }
      pendingURL = nil
      return
    }
    guard let pendingURL else { return }
    self.pendingURL = nil
    requested(view.load(URLRequest(url: pendingURL)))
  }

  public func park() {
    finishElementZap()
    state.isLive = false
    lastShown = .now
    captureSnapshot()
  }

  public func load(_ url: URL) {
    guard NavigationPolicy.isWebPage(url) else { return }
    session?.model?.personActed()
    state.failure = nil
    restoringDroppedState = nil
    pendingTransition = .typed
    restoring?.cancel()
    restoring = nil
    blockerWait?.cancel()
    blockerWait = nil
    if let webView {
      if let blocker = session?.blocker, !blocker.isReady, webView.url == nil {
        pendingURL = url
        pendingState = nil
        state.url = url
        updateSecurity(url: url, hasOnlySecureContent: false)
        startPending(in: webView)
        return
      }
      pendingURL = nil
      pendingState = nil
      afterHistoryRepair { [weak self, weak session = session, isPrivate = isPrivate] in
        session?.blocker.prepare($0.configuration.userContentController, forHost: url.host(), isPrivate: isPrivate)
        self?.requested($0.load(URLRequest(url: url)))
      }
    } else {
      pendingURL = url
      pendingState = nil
      state.url = url
      updateSecurity(url: url, hasOnlySecureContent: false)
    }
  }

  public func reload() {
    recovery.personReloaded()
    if let failing = state.failure?.failingURL {
      state.isRetrying = true
      load(failing)
      return
    }
    state.failure = nil
    guard restoring == nil else { return }
    guard let webView else { return makeLive() }
    if pageURL == nil {
      if blockerWait != nil { return }
      if pendingState != nil || pendingURL != nil {
        startPending(in: webView)
        return
      }
      guard let url = state.url else { return }
      if let blocker = session?.blocker, !blocker.isReady {
        pendingURL = url
        startPending(in: webView)
        return
      }
      session?.blocker.prepare(webView.configuration.userContentController, forHost: url.host(), isPrivate: isPrivate)
      requested(webView.load(URLRequest(url: url)))
    } else {
      afterHistoryRepair { [weak self] in self?.requested($0.reload()) }
    }
  }

  public func stopLoading() {
    restoringDroppedState = nil
    lostStep.replaced()
    movedStep.stop()
    if let blockerWait {
      blockerWait.cancel()
      self.blockerWait = nil
      pendingState = nil
      pendingURL = nil
    }
    hasAllowedPage = false
    guard historyRepair == nil else {
      historyRepair?.next = nil
      state.isLoading = false
      return
    }
    if let webView, loadStart.holdStop(isLoading: webView.isLoading, progress: webView.estimatedProgress) {
      state.isLoading = false
      state.isRetrying = false
      endRefresh()
      if isProvisional { pressStop() }
      return
    }
    pressStop()
  }

  private func pressStop() {
    stoppedLoad.stopPressed()
    sendStop()
  }

  @discardableResult
  func requested(_ navigation: WKNavigation?, traversalTarget: URL? = nil) -> WKNavigation? {
    guard let navigation else { return nil }
    loadStart.requested(navigation, traversalTarget: traversalTarget)
    showLoading()
    return navigation
  }

  private func showLoading() {
    if webView?.isLoading == true, !stoppedLoad.isDropped, !state.isLoading { loadingChanged(true) }
  }

  private func sendStop() {
    guard let webView else { return }
    let wasLoading = webView.isLoading
    webView.stopLoading()
    if stoppedLoad.stopSent(stillLoading: webView.isLoading) {
      showDroppedLoad()
    } else if wasLoading {
      repairHistory(in: webView)
    }
  }

  private func handedOver() {
    guard stoppedLoad.progressFilled() else { return }
    Task { if stoppedLoad.owesStop { sendStop() } }
  }

  private func showDroppedLoad() {
    loadEnded()
    loadingChanged(false)
  }

  private func loadEnded() {
    lostStep.ended()
    isProvisional = false
    recovery.loadFailed()
    state.isRetrying = false
    endRefresh()
  }

  private func followWebView(_ webView: WKWebView) {
    loadingChanged(webView.isLoading)
    progressChanged(webView.estimatedProgress)
    urlChanged(pageURL)
  }

  private func repairHistory(in webView: WKWebView, next: ((WKWebView) -> Void)? = nil, retries: Bool = true) {
    guard !webView.isLoading, committedGeneration > 0,
      let unreached = webView.backForwardList.currentItem, unreached.url != webView.url else { return }
    historyRepair = HistoryRepair(unreached: unreached, retries: retries, next: next)
    if webView.go(to: unreached) == nil { historyRepair = nil }
  }

  func afterHistoryRepair(_ step: @escaping (WKWebView) -> Void) {
    guard let webView else { return }
    lostStep.replaced()
    movedStep.ended()
    stoppedLoad.loadAsked()
    guard let historyRepair else { return step(webView) }
    historyRepair.next = step
    state.isLoading = true
  }

  private func endHistoryRepairOnceListIsBack() {
    guard let repair = historyRepair else { return }
    Task { [weak self] in
      self?.webView?.callAsyncJavaScript("", arguments: [:], in: nil, in: .defaultClient) { [weak self] _ in
        if let self, self.historyRepair === repair { self.endHistoryRepair(retries: repair.retries) }
      }
    }
  }

  private func endHistoryRepair(retries: Bool = false) {
    guard let repair = historyRepair, let webView else { return }
    historyRepair = nil
    if retries { repairHistory(in: webView, next: repair.next, retries: false) }
    guard historyRepair == nil else { return }
    followWebView(webView)
    repair.next?(webView)
  }

  private func stopUnshownPage(ifCanStep canStep: Bool) {
    guard let webView, canStep, isProvisional || hasAllowedPage || webView.isLoading && webView.estimatedProgress <= 0.1 else { return }
    hasAllowedPage = false
    stoppedLoad.stopPressed()
    webView.stopLoading()
    if stoppedLoad.stopSent(stillLoading: webView.isLoading) { showDroppedLoad() }
    stoppedLoad.loadAsked()
  }

  func requested(_ navigation: WKNavigation?, to item: WKBackForwardListItem?) {
    lostStep.expects(item)
    requested(navigation, traversalTarget: item?.url)
    if let navigation, let item { historyStep = (navigation, item) }
  }

  private func finishHistoryStep(_ navigation: WKNavigation?, in webView: WKWebView) {
    guard let step = historyStep, step.navigation === navigation else { return }
    historyStep = nil
    guard webView.committedURL == step.item.url, webView.backForwardList.currentItem !== step.item else { return }
    afterHistoryRepair { [weak self] in self?.requested($0.go(to: step.item), traversalTarget: step.item.url) }
  }

  public func goBack() {
    session?.model?.personActed()
    state.failure = nil
    afterHistoryRepair { [weak self] in
      let target = $0.backForwardList.backItem
      self?.stopUnshownPage(ifCanStep: $0.canGoBack)
      self?.requested($0.goBack(), to: target)
    }
  }

  public func goForward() {
    session?.model?.personActed()
    state.failure = nil
    afterHistoryRepair { [weak self] in
      let target = $0.backForwardList.forwardItem
      self?.stopUnshownPage(ifCanStep: $0.canGoForward)
      self?.requested($0.goForward(), to: target)
    }
  }

  public func visitDespiteCertificate() {
    if let url = acceptCertificateException() { load(url) }
  }

  func acceptCertificateException() -> URL? {
    guard let refusedSite, let url = state.failure?.failingURL else { return nil }
    session?.allowCertificate(refusedSite, isPrivate: isPrivate)
    if session?.certificateExceptions.covers(state.url, isPrivate: isPrivate) == true {
      state.security = .notSecure
    }
    self.refusedSite = nil
    state.failure = nil
    return url
  }

  public func presentFind(query: String? = nil) {
    guard let webView, state.failure == nil else { return }
    webView.isFindInteractionEnabled = true
    if let query, let interaction = webView.findInteraction {
      interaction.searchText = String(query.prefix(200))
    }
    webView.findInteraction?.presentFindNavigator(showingReplace: false)
    state.isFindPresented = true
    expandBar()
    findWatch?.cancel()
    findWatch = Task { [weak self] in
      for await _ in NotificationCenter.default.notifications(named: UIResponder.keyboardDidChangeFrameNotification).map({ _ in () }) {
        guard let self else { return }
        if self.webView?.findInteraction?.isFindNavigatorVisible != true { break }
      }
      guard !Task.isCancelled else { return }
      self?.state.isFindPresented = false
    }
  }

  public func dismissFind() {
    webView?.findInteraction?.dismissFindNavigator()
  }

  public func floatVideo() {
    guard !state.isFloatingVideo, reportedMedia?.state == .playing, reportedMedia?.isVideo == true,
      !state.isMiniPlayerDismissed, webView != nil else { return }
    state.videoCropUnavailable = false
    state.videoDeparture = .attached
  }

  func requestVideoPictureInPicture() {
    guard let webView, let mediaFrame, let id = state.videoDeparture.request(for: reportedMedia) else { return }
    automaticPiPFrame = mediaFrame
    let world = WKContentWorld.world(name: PageScripts.mediaWorldName)
    webView.callAsyncJavaScript(PageScripts.requestAutomaticPiP, arguments: ["id": id], in: mediaFrame, in: world) { _ in }
  }

  public func stopFloatingVideo() {
    guard state.isFloatingVideo else { return }
    let id = state.videoDeparture.requestID
    state.videoDeparture = .inline
    defer { automaticPiPFrame = nil }
    guard let id, let webView, let automaticPiPFrame else { return }
    let world = WKContentWorld.world(name: PageScripts.mediaWorldName)
    webView.callAsyncJavaScript(PageScripts.cancelAutomaticPiP, arguments: ["id": id], in: automaticPiPFrame, in: world) { _ in }
  }

  func prepareVideoDeparture(deadline: Double) -> (() -> Void)? {
    guard let webView, let mediaFrame, let media = reportedMedia, media.state == .playing, media.isVideo, !media.inPictureInPicture else { return nil }
    let world = WKContentWorld.world(name: PageScripts.mediaWorldName)
    webView.callAsyncJavaScript(PageScripts.prepareVideoDeparture, arguments: ["deadline": deadline], in: mediaFrame, in: world) { _ in }
    return { [weak webView] in
      webView?.callAsyncJavaScript("window.__ardiaCancelDeparture?.();", arguments: [:], in: mediaFrame, in: world) { _ in }
    }
  }

  public func send(_ command: MediaCommand) {
    guard let webView else { return }
    let world = WKContentWorld.world(name: PageScripts.mediaWorldName)
    let script = PageScripts.mediaCommand(command, skipSeconds: session?.mediaPreferences.skipSeconds ?? MediaPreferences.standardSkip)
    let frame = mediaFrame
    webView.callAsyncJavaScript(script, arguments: [:], in: frame, in: world) { [weak webView] result in
      guard !command.needsVideo, frame != nil, case .failure = result else { return }
      webView?.callAsyncJavaScript(script, arguments: [:], in: nil, in: world) { _ in }
    }
  }

  public func exitFullscreen() {
    guard webView?.fullscreenState == .inFullscreen else { return }
    webView?.closeAllMediaPresentations {}
  }

  func unload() {
    guard let webView else { return }
    captureSnapshot()
    if let url = pageURL {
      pendingState = saveState(forUnload: true)
      pendingURL = url
      if pendingState == nil, isPageSaved, let session { restoreState(from: session.sessions) }
    } else if pendingURL == nil {
      pendingURL = state.url
    }
    stopViewWork()
    teardown(webView)
    state.isLoading = false
    if state.media != nil {
      resetMedia()
      session?.mediaChanged(self)
    }
  }

  func discard() {
    readerTask?.cancel()
    summaryTask?.cancel()
    restoring?.cancel()
    restoring = nil
    blockerWait?.cancel()
    blockerWait = nil
    stopViewWork()
    snapshotTicket &+= 1
    if let webView { teardown(webView) }
  }

  private func stopViewWork() {
    lostStep.replaced()
    findWatch?.cancel()
    findWatch = nil
    if state.isFindPresented { state.isFindPresented = false }
    state.cancelRequests()
    snapshotTask?.cancel()
    refreshTimeout?.cancel()
    refreshTimeout = nil
    refreshHold.release()
    progressFlush?.cancel()
    progressFlush = nil
    screenProbe?.cancel()
    screenProbe = nil
    if state.isOnScreen { state.isOnScreen = false }
  }

  @discardableResult
  func saveState(forUnload: Bool = false) -> Data? {
    if let restoringDroppedState { return forUnload ? restoringDroppedState : nil }
    let persistent = !isPrivate && !isPeek
    guard persistent || forUnload, historyRepair == nil, !(stoppedLoad.isDropped && isPageSaved), let webView, webView.url != nil,
      let state = webView.interactionState as? Data else { return nil }
    let data = stoppedLoad.savedState(state)
    if persistent, session?.sessions.save(data, for: id) == true {
      savedNavigation = webView.url == lastCommittedURL ? navigationCounter : nil
    }
    return data
  }

  private func scheduleSnapshot() {
    snapshotTask?.cancel()
    guard !isPeek else { return }
    snapshotTask = Task { [weak self, weak webView] in
      try? await Task.sleep(for: .milliseconds(450))
      guard !Task.isCancelled, let self, let webView, self.webView === webView, webView.window != nil else { return }
      if Self.interacting(with: webView.scrollView) {
        self.scheduleSnapshot()
        return
      }
      let generation = self.startedGeneration
      let ticket = self.snapshotTicket
      webView.callAsyncJavaScript(PageScripts.previewIdle, arguments: [:], in: nil, in: .defaultClient) { [weak self, weak webView] _ in
        guard let self, let webView, self.webView === webView, webView.window != nil,
          self.startedGeneration == generation, self.snapshotTicket == ticket else { return }
        if Self.interacting(with: webView.scrollView) {
          self.scheduleSnapshot()
        } else {
          self.captureSnapshot()
        }
      }
    }
  }

  private static func interacting(with scroll: UIScrollView) -> Bool {
    scroll.isTracking || scroll.isDragging || scroll.isDecelerating || scroll.isZooming || scroll.isZoomBouncing
  }

  public func captureLiveSnapshot() {
    captureSnapshot()
  }

  func captureSnapshot() {
    snapshotTask?.cancel()
    snapshotTask = nil
    guard !isPeek, state.hasPainted, let webView, webView.bounds.width > 0 else { return }
    let configuration = WKSnapshotConfiguration()
    let scale = webView.traitCollection.displayScale > 0 ? webView.traitCollection.displayScale : 3
    configuration.snapshotWidth = NSNumber(value: Double(min(webView.bounds.width, CGFloat(TabSnapshotStore.pixelWidth) / scale)))
    configuration.afterScreenUpdates = false
    let id = id
    snapshotTicket &+= 1
    let ticket = snapshotTicket
    session?.snapshots.expectCapture(for: id)
    webView.takeSnapshot(with: configuration) { [weak self] image, _ in
      guard let self, self.snapshotTicket == ticket else { return }
      guard let image else {
        self.session?.snapshots.captureFailed(for: id)
        return
      }
      self.session?.snapshots.store(image, for: id, isPrivate: self.isPrivate)
    }
  }

  func movedToWindow(_ inWindow: Bool, returningFromFullscreen: Bool = false) {
    screenProbe?.cancel()
    screenProbe = nil
    if returningFromFullscreen, inWindow, state.hasPainted {
      if !state.isOnScreen { state.isOnScreen = true }
      return
    }
    if state.isOnScreen { state.isOnScreen = false }
    if inWindow { probeScreen() }
  }

  private func probeScreen() {
    guard screenProbe == nil, !state.isOnScreen, let webView, webView.window != nil, state.hasPainted else { return }
    screenProbe = Task { [weak self, weak webView] in
      guard !Task.isCancelled else { return }
      if let id = self?.id, self?.session?.snapshots.snapshot(for: id) != nil {
        await PageReveal.wait(forFrames: { ready in
          webView?.callAsyncJavaScript(PageScripts.paintedFrames, arguments: [:], in: nil, in: .defaultClient) { _ in ready() }
        })
      }
      guard let self, !Task.isCancelled else { return }
      self.screenProbe = nil
      self.state.isOnScreen = true
    }
  }

  func setInsets(top: CGFloat, bottom: CGFloat, endRoom: CGFloat? = nil, held: UIEdgeInsets? = nil) {
    self.endRoom = endRoom ?? bottom
    heldInsets = held.flatMap { PageSideInsets(safeArea: $0).laysOutInsideSides ? nil : $0 }
    let wanted = UIEdgeInsets(top: top, left: 0, bottom: bottom, right: 0)
    let previousTop = insets.top
    insets = wanted
    guard let webView else { return }
    apply(wanted, to: webView, previousTop: previousTop)
  }

  func safeAreaChanged() {
    guard let webView else { return }
    apply(insets, to: webView, previousTop: insets.top)
  }

  private func apply(_ wanted: UIEdgeInsets, to webView: WKWebView, previousTop: CGFloat) {
    guard webView.fullscreenState == .notInFullscreen, !applyingInsets else { return }
    applyingInsets = true
    defer { applyingInsets = false }
    if webView.obscuredContentInsets != wanted { webView.obscuredContentInsets = wanted }
    let viewportInset = UIEdgeInsets(top: 0, left: 0, bottom: wanted.bottom, right: 0)
    if webView.minimumViewportInset != viewportInset { webView.setMinimumViewportInset(viewportInset, maximumViewportInset: viewportInset) }
    let scroll = webView.scrollView
    let safeArea = (webView.superview === pageContainer ? pageContainer?.safeAreaInsets : nil) ?? webView.safeAreaInsets
    let sides = PageSideInsets(safeArea: safeArea)
    let adjustment = heldInsets == nil ? sides.adjustment : .never
    let changesAdjustment = scroll.contentInsetAdjustmentBehavior != adjustment
    let offset = scroll.contentOffset
    let previousEnd = Self.endOffsetY(of: scroll)
    if changesAdjustment { scroll.contentInsetAdjustmentBehavior = adjustment }
    let previousContentInsetTop = scroll.contentInset.top
    let systemBottom = scroll.adjustedContentInset.bottom - scroll.contentInset.bottom
    let contentInset = heldInsets.map { UIEdgeInsets(top: wanted.top, left: $0.left, bottom: max($0.bottom, endRoom), right: $0.right) }
      ?? sides.contentInset(top: wanted.top, endRoom: endRoom, systemBottom: systemBottom)
    let indicatorTop = sides.indicatorTop(wanted: wanted.top)
    let wasAtTop = scroll.contentOffset.y <= -previousTop + 1
    if scroll.contentInset != contentInset {
      scroll.contentInset = contentInset
    }
    if changesAdjustment, scroll.contentOffset != offset { scroll.contentOffset = offset }
    if scroll.verticalScrollIndicatorInsets.top != indicatorTop {
      scroll.verticalScrollIndicatorInsets.top = indicatorTop
    }
    if wanted.top != previousTop, wasAtTop {
      scroll.contentOffset.y = -wanted.top
    } else if let restored = PageSideInsets.restoredOffsetY(
      current: scroll.contentOffset.y,
      previousSteady: steadyOffsetY,
      wantedTop: wanted.top,
      previousContentInsetTop: previousContentInsetTop,
      newContentInsetTop: contentInset.top,
      interacting: Self.interacting(with: scroll)
    ) {
      scroll.contentOffset.y = restored
    } else if heldInsets == nil, let end = PageSideInsets.followedEndY(
      current: scroll.contentOffset.y,
      top: wanted.top,
      previousEnd: previousEnd,
      newEnd: Self.endOffsetY(of: scroll),
      interacting: Self.interacting(with: scroll)
    ) {
      scroll.contentOffset.y = end
    }
    if abs(scroll.adjustedContentInset.top - wanted.top) <= 0.5 {
      steadyOffsetY = scroll.contentOffset.y
    }
  }

  private static func endOffsetY(of scroll: UIScrollView) -> CGFloat {
    scroll.contentSize.height - scroll.bounds.height + scroll.adjustedContentInset.bottom
  }

  public func expandBar() {
    let offset = webView.map { scrollMetrics(for: $0.scrollView).offset } ?? 0
    scrollTracker.reset(offset: offset)
    if state.scrollDirection != .up { state.scrollDirection = .up }
  }

  func applySwipeNavigation(_ mode: SwipeNavigationMode) {
    webView?.allowsBackForwardNavigationGestures = mode != .disabled
    edgeSwipe?.apply(mode)
  }

  private func ensureWebView() -> WKWebView? {
    if let webView { return webView }
    guard let session else { return nil }
    let warm = session.takeWarmView(isPrivate: isPrivate)
    let configuration = warm?.configuration ?? session.configuration(isPrivate: isPrivate)
    let controller = configuration.userContentController
    let world = WKContentWorld.world(name: PageScripts.mediaWorldName)
    controller.addUserScript(WKUserScript(source: PageScripts.mediaReporter, injectionTime: .atDocumentEnd, forMainFrameOnly: false, in: world))
    controller.add(mediaProxy, contentWorld: world, name: PageScripts.mediaHandler)
    controller.add(zapProxy, contentWorld: .world(name: ElementZapScript.worldName), name: ElementZapScript.handler)
    if !isPrivate {
      let passwords = WKContentWorld.world(name: PasswordScripts.worldName)
      controller.addUserScript(
        WKUserScript(source: PasswordScripts.tracker(armed: loginArmed.token), injectionTime: .atDocumentEnd, forMainFrameOnly: true, in: passwords)
      )
      controller.add(loginProxy, contentWorld: passwords, name: PasswordScripts.handler)
    }
    session.blocker.prepare(controller, forHost: state.url?.host(), isPrivate: isPrivate)
    let view = warm ?? WKWebView(frame: .zero, configuration: configuration)
    let swipeMode = session.swipeNavigation
    view.overrideUserInterfaceStyle = session.pageStyle
    view.navigationDelegate = self
    view.uiDelegate = self
    view.allowsBackForwardNavigationGestures = swipeMode != .disabled
    view.allowsLinkPreview = true
    view.isFindInteractionEnabled = true
    view.scrollView.delegate = self
    view.scrollView.contentInsetAdjustmentBehavior = .always
    view.scrollView.topEdgeEffect.isHidden = true
    view.scrollView.bottomEdgeEffect.isHidden = true
    view.backgroundColor = state.backgroundColor.map(Self.color) ?? .systemBackground
    #if DEBUG
    view.isInspectable = session.isInspectable
    #endif
    let refresh = UIRefreshControl()
    refresh.addTarget(self, action: #selector(pulledToRefresh(_:)), for: .valueChanged)
    view.scrollView.refreshControl = refresh
    apply(insets, to: view, previousTop: 0)
    session.configureWebView?(view, isPrivate)
    edgeSwipe = PastHistorySwipe(tab: self, view: view, mode: swipeMode)
    loadedView = view
    observe(view)
    installPinchToSummarize()
    return view
  }

  private func teardown(_ view: WKWebView) {
    blockerWait?.cancel()
    blockerWait = nil
    historyRepair = nil
    restoringDroppedState = nil
    movedStep.ended()
    stopFloatingVideo()
    observations.forEach { $0.invalidate() }
    observations.removeAll()
    pageContainer = nil
    state.isFullscreen = false
    if view.fullscreenState != .notInFullscreen {
      view.closeAllMediaPresentations { [weak view] in view?.removeFromSuperview() }
    }
    hasAllowedPage = false
    isProvisional = false
    view.stopLoading()
    view.navigationDelegate = nil
    view.uiDelegate = nil
    view.scrollView.delegate = nil
    view.configuration.userContentController.removeScriptMessageHandler(forName: PageScripts.mediaHandler, contentWorld: .world(name: PageScripts.mediaWorldName))
    view.configuration.userContentController.removeScriptMessageHandler(forName: ElementZapScript.handler, contentWorld: .world(name: ElementZapScript.worldName))
    zapTask?.cancel()
    if state.zap != nil { state.zap = nil }
    if !isPrivate {
      view.configuration.userContentController.removeScriptMessageHandler(forName: PasswordScripts.handler, contentWorld: .world(name: PasswordScripts.worldName))
    }
    edgeSwipe?.detach()
    edgeSwipe = nil
    session?.blocker.forget(view.configuration.userContentController)
    view.removeFromSuperview()
    loadedView = nil
    stoppedLoad.settled()
    loadStart = LoadStart()
    steadyOffsetY = nil
    heldInsets = nil
    committedGeneration = 0
    state.hasPainted = false
    hasInstalledZap = false
  }

  private func captureChanged() {
    guard isCapturing != wasCapturing else { return }
    wasCapturing = isCapturing
    session?.mediaChanged(self)
  }

  private func observe(_ view: WKWebView) {
    func watch<Value>(_ keyPath: KeyPath<WKWebView, Value>, _ update: @escaping @MainActor (WebTab, WKWebView) -> Void) {
      observations.append(view.observe(keyPath, options: [.initial, .new]) { [weak self] observed, _ in
        MainActor.assumeIsolated {
          guard let self, self.webView === observed else { return }
          update(self, observed)
        }
      })
    }
    watch(\.isLoading) { tab, view in tab.loadingChanged(view.isLoading && !tab.stoppedLoad.isDropped) }
    watch(\.estimatedProgress) { tab, view in
      tab.lostStep.progressed(to: view.estimatedProgress)
      tab.progressChanged(view.estimatedProgress)
      if view.estimatedProgress >= 1 { tab.handedOver() }
      if tab.loadStart.stopsNewestLoad, !tab.movedStep.isReopenStopped, view.isLoading, view.estimatedProgress > progressBeforeLoadStarts {
        tab.loadStart = LoadStart()
        tab.pressStop()
      }
    }
    watch(\.url) { tab, view in
      tab.urlChanged(tab.pageURL)
      if view.isLoading, let url = view.url, tab.movedStep.returned(to: url) {
        tab.handedOver()
        tab.askIfLost(in: view)
      }
    }
    watch(\.title) { tab, view in
      let title = Self.title(of: view)
      if tab.state.title != title, !title.isEmpty || view.url != nil {
        tab.state.title = title
        if tab.navigationCounter > 0, !title.isEmpty {
          tab.urlChanged(tab.pageURL)
          tab.session?.commitNavigation(tab, navigationId: tab.navigationCounter, transition: .other)
        }
      }
    }
    watch(\.hasOnlySecureContent) { tab, _ in tab.securityChanged() }
    watch(\.cameraCaptureState) { tab, _ in tab.captureChanged() }
    watch(\.microphoneCaptureState) { tab, _ in tab.captureChanged() }
    watch(\.canGoBack) { tab, view in tab.state.canGoBack = view.canGoBack }
    watch(\.canGoForward) { tab, view in tab.state.canGoForward = view.canGoForward }
    watch(\.themeColor) { tab, view in tab.themeChanged(view.themeColor) }
    watch(\.underPageBackgroundColor) { tab, view in
      guard view.url != nil || tab.state.backgroundColor == nil else { return }
      view.backgroundColor = view.underPageBackgroundColor
      let rgb = Self.rgb(view.underPageBackgroundColor.resolvedColor(with: view.traitCollection))
      if tab.state.backgroundColor != rgb { tab.state.backgroundColor = rgb }
    }
    watch(\.fullscreenState) { tab, view in
      let fullscreen = view.fullscreenState != .notInFullscreen
      guard tab.state.isFullscreen != fullscreen else { return }
      tab.state.isFullscreen = fullscreen
      if !fullscreen { tab.returnFromFullscreen(view) }
    }
  }

  private static func title(of view: WKWebView) -> String {
    PageRequestCopy.pageTitle(view.title ?? "")
  }

  private func returnFromFullscreen(_ view: WKWebView) {
    Task { @MainActor [weak self, weak view] in
      guard let self, let view, self.webView === view else { return }
      self.pageContainer?.showInline(view, returningFromFullscreen: true)
    }
  }

  private func progressChanged(_ value: Double) {
    guard historyRepair == nil else { return }
    switch progressGate.offer(value, at: ProcessInfo.processInfo.systemUptime) {
    case .show(let shown):
      progressFlush?.cancel()
      progressFlush = nil
      if state.progress != shown { state.progress = shown }
    case .hold(let delay):
      progressFlush?.cancel()
      progressFlush = Task { [weak self] in
        try? await Task.sleep(for: .seconds(delay))
        guard let self, !Task.isCancelled else { return }
        self.progressFlush = nil
        if let shown = self.progressGate.flush(at: ProcessInfo.processInfo.systemUptime), self.state.progress != shown { self.state.progress = shown }
      }
    case .skip:
      break
    }
  }

  private func loadingChanged(_ loading: Bool) {
    if historyRepair != nil {
      if !loading { endHistoryRepairOnceListIsBack() }
      return
    }
    if !loading, restoringDroppedState != nil, let webView {
      Task { [weak self, weak webView] in
        guard let self, let webView, self.webView === webView, self.restoringDroppedState != nil, !webView.isLoading else { return }
        self.restoringDroppedState = nil
        let history = webView.interactionState
        webView.interactionState = history
      }
      return
    }
    if loading, !state.isLoading { state.loadGeneration &+= 1 }
    state.isLoading = loading
    if !loading {
      urlChanged(pageURL)
      state.isRetrying = false
      endRefreshIfDue()
    }
  }

  private func urlChanged(_ url: URL?) {
    guard historyRepair == nil, let url else { return }
    if state.url != url {
      state.url = url
      session?.pageMoved(self)
    }
    commitMoveInPlace()
    securityChanged()
  }

  private func askIfLost(in view: WKWebView) {
    let redirect = movedStep.redirect
    view.evaluateJavaScript("1", in: nil, in: .defaultClient) { [weak self, weak view] answer in
      guard case .success = answer, let self, let view, self.webView === view,
        let lost = self.movedStep.redirect, lost == redirect else { return }
      let isStopped = self.movedStep.isStopped
      guard lost.httpMethod == "GET", let url = lost.url else {
        self.movedStep.ended()
        return self.stopLoading()
      }
      self.isProvisional = false
      self.afterHistoryRepair { [weak self] in
        self?.movedStep.reopened(url, isStopped: isStopped)
        self?.reopenedLoad = self?.requested($0.load(URLRequest(url: url)), traversalTarget: url)
      }
    }
  }

  private func commitMoveInPlace() {
    guard historyRepair == nil, navigationCounter > 0, let webView, let url = stoppedLoad.isDropped ? pageURL : webView.url,
      url != lastCommittedURL else { return }
    let entries = webView.backForwardList
    let isCurrentEntry = !isProvisional && url != approvedTraversal && url == webView.committedURL && entries.currentItem?.url == url
    if !webView.isLoading || isCurrentEntry {
      saveMoveInPlace(to: url)
    } else if (entries.backList + entries.forwardList).contains(where: { $0.url == url }) {
      saveMoveOnceOnPage(to: url, in: webView)
    }
  }

  private func isMoveInPage(to url: URL?, in webView: WKWebView) -> Bool {
    guard let url, url.fragment() != nil, let page = webView.backForwardList.currentItem?.url else { return false }
    return url.absoluteString.prefix { $0 != "#" } == page.absoluteString.prefix { $0 != "#" }
  }

  private func saveMoveInPlace(to url: URL) {
    lostStep.replaced()
    navigationCounter &+= 1
    lastCommittedURL = url
    session?.commitNavigation(self, navigationId: navigationCounter, transition: .link)
  }

  private func saveMoveOnceOnPage(to url: URL, in webView: WKWebView) {
    let generation = committedGeneration
    Task { [weak self, weak webView] in
      webView?.callAsyncJavaScript("return location.href", arguments: [:], in: nil, in: .defaultClient) { [weak self, weak webView] result in
        guard let self, let webView, self.webView === webView, self.committedGeneration == generation,
          let address = try? result.get() as? String, address == url.absoluteString, url == webView.committedURL,
          url != self.lastCommittedURL else { return }
        self.saveMoveInPlace(to: url)
        self.commitMoveInPlace()
      }
    }
  }

  private func securityChanged() {
    guard historyRepair == nil, let webView else { return }
    updateSecurity(url: stoppedLoad.showsCommitted ? state.url : webView.url, hasOnlySecureContent: webView.hasOnlySecureContent)
  }

  func refreshPendingSecurity() {
    guard committedGeneration == 0, state.security == .none,
      let url = webView?.url ?? state.url, url.scheme?.lowercased() == "https" else { return }
    updateSecurity(url: url, hasOnlySecureContent: false)
  }

  func updateSecurity(url: URL?, hasOnlySecureContent: Bool) {
    let security = PageSecurity.of(
      url: url,
      hasOnlySecureContent: hasOnlySecureContent,
      hasCertificateException: session?.certificateExceptions.covers(url, isPrivate: isPrivate) ?? false,
      beforeFirstCommit: committedGeneration == 0
    )
    if state.security != security { state.security = security }
  }

  static func color(_ rgb: RGB) -> UIColor {
    UIColor(red: rgb.red, green: rgb.green, blue: rgb.blue, alpha: 1)
  }

  func continueBackground(from opener: WebTab) {
    guard !isPeek, opener.isPrivate == isPrivate, state.backgroundColor == nil, !state.hasPainted,
      let color = opener.state.backgroundColor else { return }
    state.backgroundColor = color
    loadedView?.backgroundColor = Self.color(color)
  }

  static func rgb(_ color: UIColor) -> RGB? {
    var red: CGFloat = 0
    var green: CGFloat = 0
    var blue: CGFloat = 0
    var alpha: CGFloat = 0
    guard color.getRed(&red, green: &green, blue: &blue, alpha: &alpha), alpha > 0.5 else { return nil }
    return RGB(red: Double(red), green: Double(green), blue: Double(blue)).clamped
  }

  private func themeChanged(_ color: UIColor?) {
    guard let color else {
      state.themeColor = nil
      state.tone = nil
      return
    }
    var red: CGFloat = 0
    var green: CGFloat = 0
    var blue: CGFloat = 0
    var alpha: CGFloat = 0
    guard color.getRed(&red, green: &green, blue: &blue, alpha: &alpha), alpha > 0.5 else { return }
    let rgb = RGB(red: Double(red), green: Double(green), blue: Double(blue)).clamped
    state.themeColor = rgb
    state.tone = PageTone.of(red: rgb.red, green: rgb.green, blue: rgb.blue)
  }

  private func receiveMedia(_ message: WKScriptMessage) {
    guard let webView, message.webView === webView, message.world.name == PageScripts.mediaWorldName else { return }
    if message.body as? String == "videoFullscreenEnded" {
      returnFromFullscreen(webView)
      return
    }
    guard let report = MediaReport.parse(message.body) else { return }
    let next = MediaReport.shown(report, replacing: reportedMedia)
    if next != nil { mediaFrame = message.frameInfo }
    let wasFloating = reportedMedia?.inPictureInPicture == true
    let previousRequest = reportedMedia?.automaticRequestID
    if state.isMiniPlayerDismissed, next == nil || next?.title != reportedMedia?.title { state.isMiniPlayerDismissed = false }
    reportedMedia = next
    let now = ProcessInfo.processInfo.systemUptime
    switch MediaReport.change(from: mediaAnchor?.report, to: next, elapsed: now - (mediaAnchor?.at ?? now)) {
    case .none:
      return
    case .seek:
      mediaAnchor = next.map { ($0, now) }
      session?.mediaSeeked(self)
    case .presentation:
      mediaAnchor = next.map { ($0, now) }
      state.media = next
      session?.mediaChanged(self)
    }
    if wasFloating, next?.inPictureInPicture != true {
      guard previousRequest == nil || previousRequest == state.videoDeparture.requestID else { return }
      state.videoDeparture = .inline
      automaticPiPFrame = nil
      session?.pictureInPictureEnded(self, stillPlaying: next?.state == .playing)
    }
  }

  func resetMedia() {
    stopFloatingVideo()
    mediaAnchor = nil
    reportedMedia = nil
    mediaFrame = nil
    state.media = nil
    if state.isMiniPlayerDismissed { state.isMiniPlayerDismissed = false }
  }

  @objc private func pulledToRefresh(_ control: UIRefreshControl) {
    session?.haptics?.play(.impact)
    refreshHold.pulled(generation: startedGeneration)
    reload()
    refreshTimeout?.cancel()
    refreshTimeout = Task { [weak self] in
      try? await Task.sleep(for: PullRefreshHold.startGrace)
      guard let self, !Task.isCancelled else { return }
      if self.refreshHold.endsUnstarted(generation: self.startedGeneration) { self.endRefresh() }
    }
  }

  private func endRefreshIfDue() {
    if refreshHold.ends(loading: state.isLoading, committed: committedGeneration > (refreshHold.pulledAt ?? .max), generation: startedGeneration) {
      endRefresh()
    }
  }

  private func endRefresh() {
    refreshTimeout?.cancel()
    refreshHold.release()
    webView?.scrollView.refreshControl?.endRefreshing()
  }

  private func restartAfterProcessEnded(in view: WKWebView) {
    recovery.reloadStarted()
    if pageURL != nil {
      requested(view.reload())
    } else if let url = state.url {
      requested(view.load(URLRequest(url: url)))
    }
  }

  func handle(_ request: PageRequest) {
    lostStep.ended()
    state.enqueue(request)
  }

  static func transition(for type: WKNavigationType, previous: CoreTransition?) -> CoreTransition {
    switch type {
    case .linkActivated: .link
    case .formSubmitted, .formResubmitted: .formSubmit
    case .backForward: previous == .restored ? .restored : .backForward
    case .reload: .other
    case .other: previous ?? .other
    @unknown default: .other
    }
  }

  static func trust(in value: Any?) -> SecTrust? {
    guard let value else { return nil }
    let object = value as CFTypeRef
    guard CFGetTypeID(object) == SecTrustGetTypeID() else { return nil }
    return unsafeDowncast(object, to: SecTrust.self)
  }

  static func leafCertificate(of trust: SecTrust?) -> Data? {
    guard let trust, let chain = SecTrustCopyCertificateChain(trust) as? [SecCertificate], let leaf = chain.first else { return nil }
    return SecCertificateCopyData(leaf) as Data
  }
}

extension WebTab: WKNavigationDelegate {
  public func webView(
    _ webView: WKWebView, decidePolicyFor navigationAction: WKNavigationAction, preferences: WKWebpagePreferences,
    decisionHandler: @escaping @MainActor @Sendable (WKNavigationActionPolicy, WKWebpagePreferences) -> Void
  ) {
    if webView === self.webView, navigationAction.targetFrame?.isMainFrame ?? true { movedStep.pageAsked() }
    Task {
      let (policy, preferences) = await decide(navigationAction, preferences: preferences, in: webView)
      decisionHandler(policy, preferences)
    }
  }

  func decide(
    _ navigationAction: WKNavigationAction, preferences: WKWebpagePreferences, in webView: WKWebView
  ) async -> (WKNavigationActionPolicy, WKWebpagePreferences) {
    guard webView === self.webView else { return (.cancel, preferences) }
    let isMainFrame = navigationAction.targetFrame?.isMainFrame ?? true
    if isMainFrame, movedStep.refuses(navigationAction.request.url, isLink: navigationAction.navigationType != .other) {
      return (.cancel, preferences)
    }
    if isMainFrame, restoringDroppedState != nil {
      if navigationAction.navigationType == .other, let current = webView.backForwardList.currentItem, navigationAction.request.url != current.url {
        return (.cancel, preferences)
      }
      restoringDroppedState = nil
    }
    var stepTarget: WKBackForwardListItem?
    if isMainFrame {
      if navigationAction.navigationType == .backForward {
        stepTarget = lostStep.target(at: navigationAction.request.url, in: webView.backForwardList)
      } else {
        lostStep.replaced()
        if !isProvisional { lastSwipe = nil }
      }
    }
    if isMainFrame, let historyRepair {
      let isHistoryMove = [.backForward, .formResubmitted].contains(navigationAction.navigationType)
      let isRefused = isHistoryMove ? webView.backForwardList.currentItem === historyRepair.unreached : historyRepair.next != nil
      if isRefused { return (.cancel, preferences) }
      if let url = navigationAction.request.url, NavigationPolicy.isWebPage(url) { historyRepair.retries = false }
    }
    if isMainFrame, pendingTransition != .typed || navigationAction.navigationType != .other {
      pendingTransition = Self.transition(for: navigationAction.navigationType, previous: pendingTransition)
    }
    let request = NavigationRequest(
      url: navigationAction.request.url,
      isMainFrame: isMainFrame,
      shouldDownload: navigationAction.shouldPerformDownload,
      isUserInitiated: navigationAction.navigationType == .linkActivated || navigationAction.navigationType == .formSubmitted,
      isPrivate: isPrivate,
      isLinkTap: navigationAction.navigationType == .linkActivated,
      isRedirect: isMainFrame && isProvisional
    )
    if isMainFrame, request.isLinkTap, !request.isRedirect, state.isLive { session?.model?.personActed() }
    if NavigationPolicy.triesAppFirst(request, from: pageURL), let session, let url = request.url, await session.openInApp(url) {
      return (.cancel, preferences)
    }
    guard webView === self.webView else { return (.cancel, preferences) }
    switch NavigationPolicy.route(request) {
    case .blocked:
      return (.cancel, preferences)
    case .external(let app):
      if let target = request.url { askToOpenExternal(target, app: app) }
      return (.cancel, preferences)
    case .download:
      let target = request.url
      let name = DownloadName.shown(suggested: nil, url: target)
      let answer = await ask(.download(fileName: name, canView: false), host: target?.host() ?? state.barHost)
      guard webView === self.webView, case .accepted = answer else { return (.cancel, preferences) }
      return (.download, preferences)
    case .web:
      if isMainFrame, let session {
        session.blocker.prepare(webView.configuration.userContentController, forHost: request.url?.host(), isPrivate: isPrivate)
        session.prepareNavigation?(webView, request.url?.host(), isPrivate)
      }
      if isMainFrame {
        preferences.preferredContentMode = desktopSite(for: request.url) ? .desktop : .mobile
        let staysOnPage = navigationAction.navigationType != .reload && navigationAction.request.httpMethod == "GET"
        let isJump = staysOnPage && isMoveInPage(to: request.url, in: webView)
        if !isJump, !request.isRedirect || loadStart.isWaiting {
          loadStart.asked(traversalTarget: navigationAction.navigationType == .backForward && !request.isRedirect ? request.url : nil)
        }
        if navigationAction.navigationType == .backForward, !request.isRedirect { approvedTraversal = request.url }
        movedStep.allowed(navigationAction.request, isHistory: [.backForward, .formResubmitted].contains(navigationAction.navigationType))
        if let stepTarget, staysOnPage, !isJump, !request.isRedirect, committedGeneration > 0, historyRepair == nil, !loadStart.holdsStop {
          lostStep.allowed(stepTarget)
        }
        let isRedirect = request.isRedirect && request.url == webView.url
        if navigationAction.targetFrame != nil, !isRedirect, !isMoveInPage(to: request.url, in: webView) { hasAllowedPage = true }
      }
      return (.allow, preferences)
    }
  }

  public func webView(_ webView: WKWebView, decidePolicyFor navigationResponse: WKNavigationResponse) async -> WKNavigationResponsePolicy {
    guard webView === self.webView else { return .cancel }
    let disposition = (navigationResponse.response as? HTTPURLResponse)?.value(forHTTPHeaderField: "Content-Disposition")
    guard ResponseDownload.wanted(canShow: navigationResponse.canShowMIMEType, isMainFrame: navigationResponse.isForMainFrame, disposition: disposition) else {
      if navigationResponse.isForMainFrame { lostStep.answered() }
      return .allow
    }
    guard navigationResponse.isForMainFrame else { return .download }
    let canView = navigationResponse.canShowMIMEType
    let name = DownloadName.shown(suggested: navigationResponse.response.suggestedFilename, url: navigationResponse.response.url)
    let earlierEnds = processEnds
    let answer = await ask(
      .download(fileName: name, canView: canView, mimeType: navigationResponse.response.mimeType),
      host: navigationResponse.response.url?.host() ?? state.barHost)
    guard webView === self.webView else { return .cancel }
    switch answer {
    case .accepted: return .download
    case .viewed: return canView ? .allow : .cancel
    default:
      if processEnds == earlierEnds { session?.downloadAnswered(self, starts: false) }
      return .cancel
    }
  }

  public func webView(
    _ webView: WKWebView, shouldGoTo item: WKBackForwardListItem, willUseInstantBack: Bool, completionHandler: @escaping (Bool) -> Void
  ) {
    guard webView === self.webView else { return completionHandler(false) }
    if let lastSwipe, lastSwipe.duration(to: .now) < .seconds(1), historyRepair == nil, isProvisional || hasAllowedPage {
      stopUnshownPage(ifCanStep: true)
    }
    lastSwipe = nil
    completionHandler(true)
  }

  public func webView(_ webView: WKWebView, didStartProvisionalNavigation navigation: WKNavigation!) {
    guard webView === self.webView else { return }
    startedGeneration &+= 1
    lostStep.started()
    hasAllowedPage = false
    isProvisional = true
    approvedTraversal = nil
    let isReopenStopped = navigation === reopenedLoad && movedStep.reopenStarted()
    movedStep.started(from: committedGeneration > 0 ? lastCommittedURL : nil)
    state.failure = nil
    refusedSite = nil
    snapshotTask?.cancel()
    if stoppedLoad.started() { followWebView(webView) }
    endHistoryRepair()
    if loadStart.startsStopped(navigation) || isReopenStopped {
      pressStop()
    } else if !loadStart.holdsStop {
      showLoading()
    }
  }

  public func webView(_ webView: WKWebView, didCommit navigation: WKNavigation!) {
    guard webView === self.webView else { return }
    committedGeneration = startedGeneration
    lostStep.ended()
    isProvisional = false
    movedStep.left()
    navigationCounter &+= 1
    lastCommittedURL = webView.committedURL
    if stoppedLoad.committed() { followWebView(webView) }
    finishHistoryStep(navigation, in: webView)
    state.title = Self.title(of: webView)
    let transition = pendingTransition ?? .other
    pendingTransition = nil
    recovery.pageCommitted(host: lastCommittedURL?.host())
    state.hasPainted = true
    probeScreen()
    #if DEBUG
    if !isPrivate, !isPeek, let session, session.tracePageFrames {
      PageFrameTrace.start(in: webView, detectorsSkipped: webView.configuration.dataDetectorTypes.isEmpty)
    }
    #endif
    resetMedia()
    state.cancelRequests()
    pageChangedForFeatures()
    elementZapPageChanged()
    expandBar()
    urlChanged(pageURL)
    endRefreshIfDue()
    session?.pageCommitted(self)
    session?.commitNavigation(self, navigationId: navigationCounter, transition: transition)
    scheduleSnapshot()
  }

  public func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
    guard webView === self.webView else { return }
    if stoppedLoad.finished(stillLoading: webView.isLoading) { loadingChanged(false) }
    recovery.loadFinished(at: ProcessInfo.processInfo.systemUptime)
    saveState()
    findPageApp()
    reapplyHiddenElements()
    scheduleSnapshot()
  }

  public func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: any Error) {
    failed(webView, error, provisional: true)
  }

  public func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: any Error) {
    failed(webView, error, provisional: false)
  }

  private func failed(_ webView: WKWebView, _ error: any Error, provisional: Bool) {
    guard webView === self.webView else { return }
    let error = error as NSError
    if !webView.isLoading { movedStep.left() }
    if provisional { stoppedLoad.settled() } else if stoppedLoad.finished(stillLoading: webView.isLoading) { loadingChanged(false) }
    loadEnded()
    let failingURL = (error.userInfo[NSURLErrorFailingURLErrorKey] as? URL) ?? (provisional ? nil : pageURL)
    let certificate = Self.leafCertificate(of: Self.trust(in: error.userInfo[NSURLErrorFailingURLPeerTrustErrorKey]))
    guard let failure = PageFailure.from(domain: error.domain, code: error.code, failingURL: failingURL, hasCertificate: certificate != nil) else { return }
    showFailure(failure, certificate: certificate)
  }

  func showFailure(_ failure: PageFailure, certificate: Data?) {
    refusedSite = failure.canVisitAnyway ? UntrustedSite(url: failure.failingURL, certificate: certificate) : nil
    state.failure = refusedSite == nil && failure.kind == .notPrivate ? PageFailure(
      kind: failure.kind, title: failure.title, message: failure.message, failingURL: failure.failingURL, canVisitAnyway: false
    ) : failure
    state.hasPainted = true
    state.isOnScreen = true
    finishElementZap()
  }

  public func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
    guard webView === self.webView else { return }
    processEnds += 1
    lostStep.replaced()
    historyRepair?.next = nil
    endHistoryRepair()
    if state.media != nil {
      resetMedia()
      session?.mediaChanged(self)
    }
    state.cancelRequests()
    switch recovery.processEnded(shown: state.isLive, at: ProcessInfo.processInfo.systemUptime) {
    case .reload: restartAfterProcessEnded(in: webView)
    case .showFailure: state.failure = .crashed
    case .wait: break
    }
    stoppedLoad.settled()
  }

  public func webView(_ webView: WKWebView, navigationAction: WKNavigationAction, didBecome download: WKDownload) {
    session?.downloads.track(download, isPrivate: isPrivate, site: isPrivate ? nil : state.barHost)
    session?.downloadAnswered(self, starts: true)
  }

  public func webView(_ webView: WKWebView, navigationResponse: WKNavigationResponse, didBecome download: WKDownload) {
    let host = navigationResponse.response.url?.host() ?? state.barHost
    let mimeType = navigationResponse.response.mimeType
    let confirm: DownloadCenter.Confirmation = { [weak self] name in
      guard let self, case .accepted = await self.ask(.download(fileName: name, canView: false, mimeType: mimeType), host: host) else { return false }
      return true
    }
    session?.downloads.track(download, isPrivate: isPrivate, site: isPrivate ? nil : state.barHost, confirm: navigationResponse.isForMainFrame ? nil : confirm)
    session?.downloadAnswered(self, starts: true)
  }

  public func webView(
    _ webView: WKWebView, respondTo challenge: URLAuthenticationChallenge
  ) async -> (URLSession.AuthChallengeDisposition, URLCredential?) {
    let space = challenge.protectionSpace
    if space.authenticationMethod == NSURLAuthenticationMethodServerTrust {
      guard webView === self.webView, let trust = space.serverTrust,
        session?.certificateExceptions.allows(host: space.host, port: space.port, certificate: Self.leafCertificate(of: trust), isPrivate: isPrivate) == true
      else { return (.performDefaultHandling, nil) }
      return (.useCredential, URLCredential(trust: trust))
    }
    let asksForPassword = [NSURLAuthenticationMethodHTTPBasic, NSURLAuthenticationMethodHTTPDigest, NSURLAuthenticationMethodNTLM]
      .contains(space.authenticationMethod)
    guard webView === self.webView, asksForPassword, challenge.previousFailureCount < 3 else {
      return (asksForPassword ? .cancelAuthenticationChallenge : .performDefaultHandling, nil)
    }
    let answer = await ask(
      .httpAuthentication(realm: space.realm, isProxy: space.isProxy(), failedBefore: challenge.previousFailureCount > 0, isSecure: space.receivesCredentialSecurely),
      host: space.host
    )
    guard case .credential(let user, let password) = answer, !user.isEmpty else { return (.cancelAuthenticationChallenge, nil) }
    return (.useCredential, URLCredential(user: user, password: password, persistence: .forSession))
  }

  private func ask(_ kind: PageRequestKind, host: String) async -> PageRequestAnswer {
    await withCheckedContinuation { continuation in
      handle(PageRequest(kind: kind, host: host) { continuation.resume(returning: $0) })
    }
  }

  func askToOpenExternal(_ target: URL, app: ExternalApp) {
    handle(PageRequest(kind: .openExternal(url: target, app: app), host: state.barHost) { [weak self] answer in
      guard case .accepted = answer else { return }
      self?.session?.openExternal(target)
    })
  }
}

extension WebTab: WKUIDelegate {
  public func webView(
    _ webView: WKWebView, createWebViewWith configuration: WKWebViewConfiguration, for navigationAction: WKNavigationAction,
    windowFeatures: WKWindowFeatures
  ) -> WKWebView? {
    guard webView === self.webView, let url = navigationAction.request.url else { return nil }
    let request = NavigationRequest(url: url, isMainFrame: true, isUserInitiated: true, isPrivate: isPrivate)
    switch NavigationPolicy.route(request) {
    case .web:
      session?.openInNewTab(url, from: self, background: false)
    case .external(let app):
      askToOpenExternal(url, app: app)
    case .download, .blocked:
      break
    }
    return nil
  }

  public func webViewDidClose(_ webView: WKWebView) {
    guard webView === self.webView else { return }
    session?.closeRequested(self)
  }

  public func webView(_ webView: WKWebView, runJavaScriptAlertPanelWithMessage message: String, initiatedByFrame frame: WKFrameInfo) async {
    guard webView === self.webView else { return }
    _ = await ask(.alert(message: message), host: frame.securityOrigin.host)
  }

  public func webView(_ webView: WKWebView, runJavaScriptConfirmPanelWithMessage message: String, initiatedByFrame frame: WKFrameInfo) async -> Bool {
    guard webView === self.webView else { return false }
    if case .accepted = await ask(.confirm(message: message), host: frame.securityOrigin.host) { return true }
    return false
  }

  public func webView(
    _ webView: WKWebView, runJavaScriptTextInputPanelWithPrompt prompt: String, defaultText: String?, initiatedByFrame frame: WKFrameInfo
  ) async -> String? {
    guard webView === self.webView else { return nil }
    if case .text(let text) = await ask(.prompt(message: prompt, defaultText: defaultText ?? ""), host: frame.securityOrigin.host) {
      return String(text.prefix(PageRequestCopy.longestMessage * 4))
    }
    return nil
  }

  public func webView(
    _ webView: WKWebView, decideMediaCapturePermissionsFor origin: WKSecurityOrigin, initiatedBy frame: WKFrameInfo, type: WKMediaCaptureType
  ) async -> WKPermissionDecision {
    guard webView === self.webView, state.isLive, let site = SitePermissionOrigin(scheme: origin.protocol, host: origin.host, port: origin.port)
    else { return .deny }
    let camera = type != .microphone
    let microphone = type != .camera
    return await decide(SitePermissionMemory.kinds(camera: camera, microphone: microphone), site: site, kind: .capture(camera: camera, microphone: microphone))
  }

  @available(iOS 27.0, *)
  public func webView(_ webView: WKWebView, requestGeolocationPermissionFor origin: WKSecurityOrigin, initiatedBy frame: WKFrameInfo) async -> WKPermissionDecision {
    guard webView === self.webView, state.isLive, let site = SitePermissionOrigin(scheme: origin.protocol, host: origin.host, port: origin.port)
    else { return .deny }
    return await decide([.location], site: site, kind: .location)
  }

  private func decide(_ kinds: Set<SitePermissionKind>, site: SitePermissionOrigin, kind: PageRequestKind) async -> WKPermissionDecision {
    let memory = SitePermissionMemory(sites: session?.sites)
    if memory.isRemembered(kinds, for: site, isPrivate: isPrivate) { return .grant }
    guard case .accepted = await ask(kind, host: site.host) else { return .deny }
    memory.remember(kinds, for: site, isPrivate: isPrivate)
    return .grant
  }

  public func webView(_ webView: WKWebView, contextMenuConfigurationFor elementInfo: WKContextMenuElementInfo) async -> UIContextMenuConfiguration? {
    guard webView === self.webView, let url = elementInfo.linkURL, NavigationPolicy.isWebPage(url) else { return nil }
    let isPrivate = isPrivate
    let dataStore = webView.configuration.websiteDataStore
    return UIContextMenuConfiguration(
      identifier: url as NSURL,
      previewProvider: { LinkPreviewController(url: url, dataStore: dataStore, isPrivate: isPrivate) },
      actionProvider: { [weak self] suggested in self?.linkMenu(for: url, suggested: suggested) }
    )
  }

  public func webView(
    _ webView: WKWebView, contextMenuForElement elementInfo: WKContextMenuElementInfo,
    willCommitWithAnimator animator: any UIContextMenuInteractionCommitAnimating
  ) {
    guard webView === self.webView, let url = elementInfo.linkURL else { return }
    animator.preferredCommitStyle = .pop
    animator.addCompletion { [weak self] in self?.load(url) }
  }

  private func linkMenu(for url: URL, suggested: [UIMenuElement]) -> UIMenu {
    let peek = UIAction(title: String(localized: "Peek"), image: UIImage(systemName: "eye")) { [weak self] _ in
      guard let self else { return }
      self.session?.peek(url, from: self)
    }
    let newTab = UIAction(
      title: isPrivate ? String(localized: "Open in New Incognito Tab") : String(localized: "Open in New Tab"),
      image: UIImage(systemName: "plus.square.on.square")
    ) { [weak self] _ in
      guard let self else { return }
      self.session?.openInNewTab(url, from: self, background: false)
    }
    let background = UIAction(title: String(localized: "Open in Background"), image: UIImage(systemName: "square.on.square")) { [weak self] _ in
      guard let self else { return }
      self.session?.openInNewTab(url, from: self, background: true)
    }
    let copy = UIAction(title: String(localized: "Copy Link"), image: UIImage(systemName: "link")) { [weak self] _ in
      guard let self else { return }
      self.session?.copyLink(url, isPrivate: self.isPrivate)
    }
    let share = UIAction(title: String(localized: "Share"), image: UIImage(systemName: "square.and.arrow.up")) { [weak self] _ in
      self?.session?.share(url)
    }
    let download = UIAction(title: String(localized: "Download Linked File"), image: UIImage(systemName: "arrow.down.circle")) { [weak self] _ in
      self?.downloadLinkedFile(url)
    }
    let own: Set<String> = [peek.title, newTab.title, background.title, copy.title, share.title, download.title]
    let others = suggested.filter { element in
      guard let action = element as? UIAction else { return true }
      return !own.contains(action.title) && !action.title.localizedCaseInsensitiveContains("open")
        && !action.title.localizedCaseInsensitiveContains("copy link") && !action.title.localizedCaseInsensitiveContains("share")
    }
    return UIMenu(children: [
      UIMenu(options: .displayInline, children: (isPeek ? [] : [peek]) + [newTab, background]),
      UIMenu(options: .displayInline, children: [copy, share, download]),
    ] + others)
  }

  private func downloadLinkedFile(_ url: URL) {
    guard let webView, NavigationPolicy.isWebPage(url) else { return }
    let name = DownloadName.shown(suggested: nil, url: url)
    let referrer = DownloadReferrer.value(from: pageURL, to: url)
    handle(PageRequest(kind: .download(fileName: name, canView: false), host: url.host() ?? state.barHost) { [weak self, weak webView] answer in
      guard case .accepted = answer, let webView, let self else { return }
      var request = URLRequest(url: url)
      request.setValue(referrer, forHTTPHeaderField: "Referer")
      webView.startDownload(using: request) { [weak self] download in
        guard let self else { return }
        self.session?.downloads.track(download, isPrivate: self.isPrivate, site: self.isPrivate ? nil : self.state.barHost)
      }
    })
  }
}

extension WebTab: UIScrollViewDelegate {
  private func scrollMetrics(for scrollView: UIScrollView) -> ScrollMetrics {
    ScrollMetrics.measure(
      contentOffsetY: Double(scrollView.contentOffset.y),
      boundsHeight: Double(scrollView.bounds.height),
      adjustedTop: Double(scrollView.adjustedContentInset.top),
      adjustedBottom: Double(scrollView.adjustedContentInset.bottom),
      obscuredTop: Double(insets.top)
    )
  }

  public func scrollViewDidScroll(_ scrollView: UIScrollView) {
    guard scrollView === webView?.scrollView else { return }
    if !applyingInsets, abs(scrollView.adjustedContentInset.top - insets.top) <= 0.5 {
      steadyOffsetY = scrollView.contentOffset.y
    }
    guard scrollView.isTracking || scrollView.isDecelerating else {
      scrollTracker.reanchor(offset: scrollMetrics(for: scrollView).offset)
      return
    }
    let velocity = scrollView.isTracking ? -Double(scrollView.panGestureRecognizer.velocity(in: scrollView).y) : 0
    updateScrollDirection(in: scrollView, velocity: velocity)
  }

  public func scrollViewDidChangeAdjustedContentInset(_ scrollView: UIScrollView) {
    guard scrollView === webView?.scrollView, !applyingInsets else { return }
    safeAreaChanged()
  }

  func updateScrollDirection(in scrollView: UIScrollView, velocity: Double) {
    let metrics = scrollMetrics(for: scrollView)
    if let direction = scrollTracker.offer(offset: metrics.offset, contentHeight: Double(scrollView.contentSize.height), viewportHeight: metrics.viewport, velocity: velocity) {
      state.scrollDirection = direction
    }
  }

  public func scrollViewDidScrollToTop(_ scrollView: UIScrollView) {
    expandBar()
  }
}

private final class HistoryRepair {
  let unreached: WKBackForwardListItem
  var retries: Bool
  var next: ((WKWebView) -> Void)?

  init(unreached: WKBackForwardListItem, retries: Bool, next: ((WKWebView) -> Void)?) {
    self.unreached = unreached
    self.retries = retries
    self.next = next
  }
}

final class ScriptMessageProxy: NSObject, WKScriptMessageHandler {
  var receive: ((WKScriptMessage) -> Void)?

  func userContentController(_ userContentController: WKUserContentController, didReceive message: WKScriptMessage) {
    receive?(message)
  }
}
#endif
