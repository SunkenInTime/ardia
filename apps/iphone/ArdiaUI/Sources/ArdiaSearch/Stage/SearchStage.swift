import ArdiaDesign
import ArdiaShell
import SwiftUI
#if canImport(UIKit)
import UIKit
#endif

struct SearchStage: View {
  @Environment(\.searchGlassClarity) private var searchClarity
  @Environment(\.glassClarity) private var clarity
  let model: AppModel
  let session: SearchSession
  let rider: KeyboardRider
  let commandBar: Bool
  @Environment(\.screenSpace) private var screenSpace

  @State private var query: SearchQuery
  @State private var machine = MorphMachine()
  @State private var morph: CGFloat = 0
  @State private var crossfade: Double = 0
  @State private var closeEpoch: Int?
  @State private var restingAnchor: RestingAnchor?
  @State private var landedLayout: PhoneSearchLayout?
  @State private var backdropShown = false
  @State private var wantsFocus = true
  @State private var drag: CGFloat = 0
  @State private var dragOrigin: CGFloat = 0
  @State private var listScroll = SearchListScroll.rest
  @State private var pinned = false
  @State private var dragSwallowsTap = false
  @State private var tapRelease: Task<Void, Never>?
  @State private var awaitsKeyboard = false
  @State private var departing = false
  @State private var selectAllToken = 0
  @State private var landingToken = 0
  @State private var pendingDelete: String?

  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
  @Environment(\.colorSchemeContrast) private var contrast
  @Environment(\.dynamicTypeSize) private var dynamicTypeSize
  @Environment(\.colorScheme) private var scheme

  init(model: AppModel, session: SearchSession, rider: KeyboardRider, commandBar: Bool = false) {
    self.model = model
    self.session = session
    self.rider = rider
    self.commandBar = commandBar
    let page = session.anchor == .address ? model.selectedTab.flatMap { tab in
      tab.hasPage ? SearchContext.CurrentPage(url: tab.url, title: tab.title, tabID: tab.id) : nil
    } : nil
    _query = State(initialValue: SearchQuery(
      core: model.core,
      makeSettingsSearch: model.makeSettingsSearch,
      context: SearchContext(currentPage: page, browseForMeAvailable: true),
      incognito: SearchQuery.privacy(for: session, appIncognito: model.isIncognito)
    ))
  }

  private var fontScale: CGFloat { Typography.fontScale(for: dynamicTypeSize) }
  private var fieldHeight: CGFloat { SearchGeometry.fieldHeight(fontScale: fontScale) }
  private var incognito: Bool { query.incognito }
  private var fieldScheme: ColorScheme { incognito ? .dark : scheme }
  private var usesSearchTint: Bool { !commandBar && !reduceTransparency && contrast == .standard }
  private var accent: Color {
    RGBA(SpaceInk.accent(for: model.spaceLook, dark: fieldScheme == .dark).ink).color
  }

  var body: some View {
    GeometryReader { proxy in
      let bar = commandBarPlacement(container: proxy)
      let safeTop = max(screenSpace.safeInsets.top - proxy.frame(in: .global).minY, 0)
      let live = SearchGeometry.phoneLayout(container: proxy.size, height: fieldHeight, safeTop: safeTop, pinsReserve: pinsReserve)
      let tracks = machine.tracksLayout
      let layout = PhoneSearchLayout.shown(live: live, landed: landedLayout, tracks: tracks)
      let field = bar.map { CGRect(x: $0.left, y: $0.top, width: $0.width, height: fieldHeight) }
        ?? SearchGeometry.fieldFrame(container: proxy.size, height: fieldHeight)
      let stageLeft = proxy.frame(in: .global).minX
      let lead = SearchGeometry.leadFrame(anchor: anchorFrame?.offsetBy(dx: -stageLeft, dy: 0), field: field)
      ZStack(alignment: .bottom) {
        backdrop
        ZStack(alignment: .topLeading) {
          if let bar {
            commandPanel(bar, field: field, height: proxy.size.height)
          } else {
            phonePanel(container: proxy.size, field: field, rows: layout.rows, pinsAbove: layout.pinsAbove)
              .offset(y: reduceMotion ? 0 : (lead.minY - field.minY) * (1 - morph))
              .simultaneousGesture(dismissDrag(height: proxy.size.height, overList: true))
          }
          if reduceMotion, crossfade < 1 {
            anchorGhost(lead: lead, field: field)
              .opacity(1 - crossfade)
              .allowsHitTesting(false)
          }
          travellingField(progress: reduceMotion ? 1 : morph, lead: lead, field: field, height: proxy.size.height)
            .opacity(reduceMotion ? crossfade : 1)
        }
        .frame(width: proxy.size.width, height: proxy.size.height, alignment: .topLeading)
        .offset(y: departing && !reduceMotion ? -SearchGeometry.departLift : SearchDismiss.offset(for: drag))
        .opacity(departing ? 0 : 1)
        .allowsHitTesting(machine.acceptsInput)
        .incognitoGlassScheme(incognito)
      }
      .onChange(of: tracks ? live : nil, initial: true) { _, landed in
        if let landed { landedLayout = landed }
      }
    }
    .ignoresSafeArea(.container, edges: commandBar ? DuoMetrics.commandBarIgnoredEdges(in: screenSpace) : .top)
    .ignoresSafeArea(.keyboard)
    .accessibilityAddTraits(.isModal)
    .accessibilityAction(.escape) { close(fromDrag: false) }
    .asks {
      $0.confirmationDialog(
        "Delete This Search?",
        isPresented: Binding(get: { pendingDelete != nil }, set: { if !$0 { pendingDelete = nil } }),
        titleVisibility: .visible,
        presenting: pendingDelete
      ) { text in
        Button("Delete", role: .destructive) {
          model.haptics.play(.warning)
          Task { await query.forget(text) }
        }
      } message: { text in
        Text("“\(text)” will be removed from your history on this iPhone.")
      }
    }
    .onAppear(perform: open)
    .onChange(of: model.searchResumeRequests) {
      turnAround(requestedIncognito: SearchQuery.privacy(for: session, appIncognito: model.isIncognito))
    }
    .onChange(of: model.scenePhase) { dragSwallowsTap = false }
    .onChange(of: session.query) { _, text in
      query.update(text)
      if query.context.currentPage != nil { selectAllToken += 1 }
    }
    #if canImport(UIKit)
    .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardWillShowNotification)) { _ in
      launchOpen()
      keyboardReturned()
    }
    #endif
    .onChange(of: model.isIncognito) { _, on in if on { query.setIncognito(true) } }
    .onChange(of: query.scope) { was, now in
      if was == nil, now != nil { model.haptics.play(.selection) }
    }
    .task { await query.start() }
    .hidesInAppSwitcher(whileShowingIncognito: incognito)
  }

  private func commandBarPlacement(container proxy: GeometryProxy) -> DuoMetrics.CommandBarPlacement? {
    guard commandBar else { return nil }
    return DuoMetrics.commandBarPlacement(
      availableWidth: proxy.size.width,
      safeTop: screenSpace.safeInsets.top,
      keyboardTop: proxy.size.height,
      stageTop: proxy.frame(in: .global).minY
    )
  }

  private var hasPhonePanel: Bool { !commandBar }

  private var pinsReserve: CGFloat {
    guard !query.incognito, query.context.currentPage == nil else { return 0 }
    return SearchGeometry.pinsReserve(hasPins: !query.idle.pins.isEmpty)
  }

  private var pinActions: SearchPinActions {
    SearchPinActions(open: openPin, copyLink: copyLink, share: share, cleanLink: { model.core.cleanLink($0).url })
  }

  private var opened: Bool { machine.phase != .opening || morph > 0 }

  private var panelGlass: Glass {
    guard usesSearchTint else { return clarity.glass }
    return clarity.glass.tint(GlassTokens.searchPanelCloud.resolved(for: fieldScheme).color)
  }

  private func companion(width: CGFloat, placement: RowPlacement, inset: CGFloat, listTop: CGFloat, listsPins: Bool, upwardLimit: CGFloat? = nil) -> some View {
    SearchCompanion(
      session: session,
      query: query,
      width: width,
      allowsPins: opened && listsPins,
      menusLive: machine.phase == .open,
      fontScale: fontScale,
      placement: placement,
      inset: inset,
      listTop: listTop,
      upwardLimit: upwardLimit,
      rowActions: rowActions,
      pinActions: pinActions,
      close: { close(fromDrag: false) },
      scrolled: { listScroll = $0 }
    )
  }

  private func phonePanel(container: CGSize, field: CGRect, rows: CGFloat, pinsAbove: Bool) -> some View {
    let gap = SearchGeometry.panelInset
    let tuck = SearchGeometry.keyboardTuck
    let panel = RoundedRectangle(cornerRadius: SearchGeometry.keyboardCornerRadius, style: .continuous)
    let showsPins = query.showsPins && opened && pinsAbove
    return VStack(spacing: 0) {
      if showsPins {
        SearchPinsRow(
          pins: query.idle.pins,
          width: container.width - 2 * gap,
          columnLimit: PinMetrics.phoneColumns,
          incognito: query.incognito,
          menusLive: machine.phase == .open,
          actions: pinActions
        )
        .padding(.horizontal, gap)
        .padding(.top, SearchGeometry.pinsTop)
        .transition(.asymmetric(insertion: .opacity, removal: .identity))
        .zIndex(1)
      }
      companion(width: container.width, placement: .phone, inset: gap, listTop: SearchGeometry.rowsTop, listsPins: !pinsAbove, upwardLimit: rows)
      Color.clear.frame(height: SearchGeometry.aboveField + field.height + SearchGeometry.belowField)
    }
    .frame(width: container.width)
    .modifier(MorphContentOpacity(progress: reduceMotion ? 1 : morph, folding: machine.isFolding))
    .padding(.bottom, tuck)
    .clipShape(panel)
    .clarityGlass(panelGlass, clarity: clarity, in: panel)
    .padding(.bottom, -tuck)
    .modifier(MorphOpacity(progress: reduceMotion ? 1 : morph))
    .opacity((reduceMotion ? crossfade : 1) * companionOpacity(height: container.height))
    .allowsHitTesting(machine.isLive)
    .frame(width: container.width, height: container.height, alignment: .bottom)
    .animation(Motion.snap.animation(reduceMotion: reduceMotion), value: showsPins)
  }

  private func commandPanel(_ bar: DuoMetrics.CommandBarPlacement, field: CGRect, height: CGFloat) -> some View {
    let panel = RoundedRectangle(cornerRadius: Radius.panel, style: .continuous)
    let below = max(bar.maxHeight - field.height - SearchGeometry.fieldGap, 0)
    return companion(width: bar.width, placement: .commandBar, inset: Spacing.page, listTop: Spacing.tight, listsPins: true)
      .opacity(companionOpacity(height: height))
      .allowsHitTesting(machine.isLive)
      .frame(width: bar.width, height: below)
      .padding(.top, field.height + SearchGeometry.fieldGap)
      .background {
        panel.fill(Material.searchBackdrop(clarity: searchClarity))
      }
      .clipShape(panel)
      .modifier(MorphRise(progress: reduceMotion ? crossfade : morph, reduceMotion: reduceMotion))
      .frame(width: bar.width, height: bar.maxHeight, alignment: .top)
      .position(x: bar.left + bar.width / 2, y: bar.top + bar.maxHeight / 2)
  }

  private var backdrop: some View {
    ZStack {
      SearchBackdrop(shown: backdropShown, incognito: incognito, reduceMotion: reduceMotion, dimmed: usesSearchTint)
        .opacity(backdropOpacity)
      Button { close(fromDrag: false) } label: {
        Color.clear.contentShape(.rect)
      }
      .buttonStyle(.ardiaGlyphOnGlass)
      .accessibilityLabel("Close Search")
      .accessibilitySortPriority(-1)
    }
    .ignoresSafeArea()
  }

  private var backdropOpacity: Double {
    guard drag > 0 else { return 1 }
    return max(1 - drag / 400, 0)
  }

  private func companionOpacity(height: CGFloat) -> Double {
    guard drag > 0 else { return 1 }
    return max(1 - drag / (height + SearchDismiss.upwardLimit), 0)
  }

  private var anchorFrame: CGRect? {
    RestingAnchor.frame(restingAnchor, screen: screenSpace.size, live: liveAnchor)
  }

  private var liveAnchor: CGRect? {
    session.anchor.flatMap { model.searchAnchors[$0]?.frame }
  }

  private var anchorTint: RGBA? {
    session.anchor.flatMap { model.searchAnchors[$0]?.tint }
  }

  private var anchorScheme: ColorScheme? {
    session.anchor.flatMap { model.searchAnchors[$0]?.scheme }
  }

  private func fieldGlass(progress: Double) -> Glass {
    let search = usesSearchTint ? GlassTokens.searchFieldTint.resolved(for: fieldScheme).color : nil
    let fade = SearchMorph.anchorTint(progress)
    guard !incognito, session.anchor != nil, fade > 0 else {
      if let search { return clarity.glass.tint(search) }
      return GlassTokens.glass(clarity: clarity, interactive: false, tint: nil, incognito: incognito)
    }
    let resting = anchorTint?.color ?? .clear
    return clarity.glass.tint(resting.mix(with: search ?? .clear, by: 1 - fade))
  }

  private var anchorGlyph: SearchAnchorGlyph? {
    session.anchor.flatMap { model.searchAnchors[$0]?.glyph }
  }

  @ViewBuilder
  private var leadGlyph: some View {
    switch anchorGlyph {
    case .symbol(let name):
      Image(systemName: name)
        .fixedFont(.init(size: SearchGeometry.symbolGlyph, weight: .medium, cap: DynamicTypeCap.chrome))
        .foregroundStyle(SemanticColor.text.scheme.style)
    case .host(let host):
      Text(host).fixedFont(.barHost).foregroundStyle(SemanticColor.text.scheme.style).lineLimit(1)
    case .some(.none), nil:
      EmptyView()
    }
  }

  private var glyphWidth: CGFloat? {
    if case .symbol = anchorGlyph { return SearchGeometry.symbolGlyph }
    return nil
  }

  private var glyphRest: CGFloat? {
    if case .host = anchorGlyph {
      return session.anchor.flatMap { model.searchAnchors[$0]?.glyphLeading } ?? SearchGeometry.hostLeading
    }
    return nil
  }

  private func travellingField(progress: CGFloat, lead: CGRect, field: CGRect, height: CGFloat) -> some View {
    MorphingField(
      progress: progress,
      lead: lead,
      field: field,
      glyphWidth: glyphWidth,
      glyphRest: glyphRest,
      insidePanel: SearchMorph.fieldInPanel(hasPanel: hasPhonePanel, machine: machine),
      catchesFold: machine.isFolding,
      glass: fieldGlass,
      anchorScheme: incognito ? nil : anchorScheme,
      ends: session.anchor.flatMap { model.searchAnchors[$0]?.ends },
      content: fieldContent,
      glyph: leadGlyph
    )
    .gesture(TapGesture().onEnded(reopen), including: machine.isFolding ? .all : .subviews)
    .simultaneousGesture(dismissDrag(height: height))
  }

  private func anchorGhost(lead: CGRect, field: CGRect) -> some View {
    MorphingField(
      progress: 0,
      lead: lead,
      field: field,
      glyphWidth: glyphWidth,
      glyphRest: glyphRest,
      insidePanel: false,
      catchesFold: false,
      glass: fieldGlass,
      anchorScheme: incognito ? nil : anchorScheme,
      ends: session.anchor.flatMap { model.searchAnchors[$0]?.ends },
      content: Color.clear,
      glyph: leadGlyph
    )
  }

  private var fieldContent: some View {
    SearchFieldContent(
      query: query,
      wantsFocus: wantsFocus,
      selectAllToken: selectAllToken,
      landingToken: landingToken,
      fontScale: fontScale,
      accent: accent,
      controls: fieldControls
    )
    .padding(.leading, SearchGeometry.fieldLeading)
    .padding(.trailing, SearchGeometry.fieldTrailing)
    .allowsHitTesting(machine.isLive)
  }

  private var fieldControls: SearchFieldControls {
    SearchFieldControls(
      field: SearchFieldActions(
        change: { text, edit in query.update(text, isDeletion: edit == .deleted, isPaste: edit == .pasted) },
        submit: { apply(query.commitTyped()) },
        escape: { close(fromDrag: false) },
        arrow: { up in query.moveHighlight(up: up, rowsBelowField: commandBar) },
        accept: { query.acceptCompletion() },
        dismissCompletion: { query.dismissCompletion() },
        acceptScope: {
          guard query.acceptOfferedScope() else { return false }
          wantsFocus = true
          return true
        },
        leaveScope: {
          guard query.leaveScope() else { return false }
          wantsFocus = true
          return true
        }
      ),
      clear: {
        query.update("", isDeletion: true)
        wantsFocus = true
      },
      voice: {
        model.isIncognito = incognito
        model.present(.voiceSearch, from: .voice)
      },
      toggleIncognito: {
        let next = !incognito
        query.setIncognito(next)
        model.isIncognito = next
      }
    )
  }

  private var rowActions: SearchRowActions {
    SearchRowActions(
      open: { row in
        guard !dragSwallowsTap else { return }
        apply(query.commit(row))
      },
      fill: { row in
        guard !dragSwallowsTap else { return }
        apply(query.commit(row))
      },
      copyLink: copyLink,
      copyValue: { value in
        copy(value)
      },
      share: share,
      openOtherSide: { row in
        guard !dragSwallowsTap else { return }
        switch query.commit(row) {
        case .open(let url, let side): apply(.open(url, incognito: !side))
        case .switchTab: if let url = row.pageURL, let validated = try? model.core.validateExternalUrl(url, source: .typed) { apply(.open(validated, incognito: !incognito)) }
        case .fillField: if let url = row.pageURL, let validated = try? model.core.validateExternalUrl(url, source: .typed) { apply(.open(validated, incognito: !incognito)) }
        case let other: apply(other)
        }
      },
      delete: { text in pendingDelete = text }
    )
  }

  private func dismissDrag(height containerHeight: CGFloat, overList: Bool = false) -> some Gesture {
    DragGesture(minimumDistance: SearchDismiss.activation, coordinateSpace: .global)
      .onChanged { value in
        guard machine.isLive else { return }
        guard abs(value.translation.width) < SearchDismiss.horizontalFailure || abs(value.translation.height) > abs(value.translation.width) else { return }
        let pull = value.translation.height
        if overList, listScroll.scrolls, !pinned {
          if listScroll.hiddenAbove { dragOrigin = pull }
          guard !listScroll.hiddenAbove, pull > dragOrigin else { return }
        }
        tapRelease?.cancel()
        dragSwallowsTap = true
        if !pinned {
          pinned = true
          rider.pin()
        }
        drag = pull - dragOrigin
        if drag > SearchDismiss.keyboardRelease, wantsFocus { wantsFocus = false }
      }
      .onEnded { value in
        let height = value.translation.height - dragOrigin
        dragOrigin = 0
        releaseTapAfterDrag()
        guard machine.isLive, pinned || drag != 0 else { return }
        if SearchDismiss.shouldDismiss(translation: height, velocity: value.velocity.height, height: containerHeight) {
          close(fromDrag: true, velocity: value.velocity.height)
        } else {
          let animation = Motion.snap.animation(reduceMotion: reduceMotion)
          withAnimation(animation) { drag = 0 }
          if wantsFocus {
            unpin(animation: animation)
          } else {
            awaitsKeyboard = true
            wantsFocus = true
            let generation = machine.generation
            Task { @MainActor in
              try? await Task.sleep(for: SearchDismiss.keyboardReturnFallback)
              guard generation == machine.generation else { return }
              keyboardReturned()
            }
          }
        }
      }
  }

  private func open() {
    guard model.shell.search == session else { return }
    restingAnchor = liveAnchor.map { RestingAnchor(frame: $0, screen: screenSpace.size) }
    if !session.query.isEmpty {
      query.update(session.query)
      if query.context.currentPage != nil { selectAllToken += 1 }
    }
    wantsFocus = true
    let generation = machine.generation
    if reduceMotion {
      backdropShown = true
      morph = 1
      withAnimation(Motion.fade) { crossfade = 1 } completion: { settle(generation) }
      return
    }
    crossfade = 1
    Task {
      try? await Task.sleep(for: SearchMorph.keyboardFallback)
      if generation == machine.generation { launchOpen() }
    }
  }

  private func launchOpen() {
    guard machine.phase == .opening, morph == 0, !reduceMotion else { return }
    travel()
  }

  private func travel(animation: Animation? = nil) {
    let generation = machine.generation
    let target = CGFloat(machine.target)
    backdropShown = target == 1
    withAnimation(animation ?? SearchMorph.travel.animation, completionCriteria: target == 0 ? .removed : .logicallyComplete) {
      morph = target
      if target == 0 { drag = 0 }
    } completion: {
      settle(generation)
    }
  }

  private func settle(_ generation: Int) {
    let wasOpening = machine.phase == .opening
    let effect = machine.settled(generation)
    if SearchMorph.reselectsOnLanding(
      landed: wasOpening && machine.phase == .open,
      editsPage: query.context.currentPage != nil,
      opened: session.query,
      typed: query.text
    ) {
      landingToken += 1
    }
    guard effect == .handBack, let closeEpoch else { return }
    var transaction = Transaction()
    transaction.disablesAnimations = true
    withTransaction(transaction) { model.finishSearchClose(closeEpoch) }
  }

  private func close(fromDrag: Bool, velocity: CGFloat = 0) {
    guard model.shell.search == session, machine.close() == .fold else { return }
    query.cancel()
    wantsFocus = false
    awaitsKeyboard = false
    backdropShown = false
    closeEpoch = model.beginSearchClose()
    if fromDrag { model.haptics.play(.commit) }
    if reduceMotion {
      unpin(animation: Motion.fade)
      let generation = machine.generation
      withAnimation(Motion.fade) {
        crossfade = 0
        drag = 0
      } completion: {
        settle(generation)
      }
      return
    }
    let fold = fromDrag
      ? Motion.layout.animation(velocity: velocity, over: max(SearchDismiss.foldDistance - drag, 1))
      : SearchMorph.travel.animation
    unpin(animation: fold)
    travel(animation: fold)
  }

  private func reopen() {
    guard let closeEpoch, model.resumeSearch(closeEpoch) else { return }
    turnAround(requestedIncognito: nil)
  }

  private func turnAround(requestedIncognito: Bool?) {
    guard machine.reopen() == .expand else { return }
    closeEpoch = nil
    query.resume(requestedIncognito: requestedIncognito)
    wantsFocus = true
    if reduceMotion {
      backdropShown = true
      let generation = machine.generation
      withAnimation(Motion.fade) { crossfade = 1 } completion: { settle(generation) }
      return
    }
    travel()
  }

  private func releaseTapAfterDrag() {
    guard dragSwallowsTap else { return }
    tapRelease = Task { @MainActor in
      try? await Task.sleep(for: SearchDismiss.tapSwallow)
      guard !Task.isCancelled else { return }
      dragSwallowsTap = false
    }
  }

  private func keyboardReturned() {
    guard awaitsKeyboard else { return }
    awaitsKeyboard = false
    unpin(animation: Motion.snap.animation(reduceMotion: reduceMotion))
  }

  private func unpin(animation: Animation) {
    guard pinned else { return }
    pinned = false
    rider.release(animation: animation)
  }

  private func apply(_ outcome: SearchOutcome) {
    switch outcome {
    case .open(let url, let incognito):
      depart {
        if session.anchor == .address {
          model.loadInSelectedTab(url, isPrivate: incognito)
        } else {
          model.openPage(url, isPrivate: incognito)
        }
      }
    case .switchTab(let id):
      depart { model.selectTab(id: id) }
    case .copy(let value):
      copy(value)
      model.toasts.show(Toast(key: "copied", title: String(localized: "Copied \(value)"), systemImage: "equal.circle", outcome: .success))
    case .settings(let page):
      depart {
        model.send(.closeSearch)
        model.send(.present(.settings(page: page)))
      }
    case .browseForMe(let text):
      let isPrivate = incognito
      depart {
        guard BrowseForMeRequests.shared.browse(text, isPrivate: isPrivate) else { return model.send(.closeSearch) }
        model.isIncognito = isPrivate
        model.handOverSearch(to: .browseForMe)
      }
    case .fillField(let url):
      query.update(url)
      wantsFocus = true
    case .refused:
      model.haptics.play(.error)
      model.toasts.show(Toast(key: "refused", title: "Ardia Can’t Open This Address", systemImage: "exclamationmark.triangle", outcome: .error))
    case .nothing:
      break
    }
  }

  private func depart(then action: () -> Void) {
    guard machine.isLive, model.shell.search == session else { return }
    action()
    guard model.shell.search == nil, machine.depart() == .depart else { return }
    query.cancel()
    wantsFocus = false
    backdropShown = false
    withAnimation(reduceMotion ? Motion.fade : Motion.depart.animation) {
      departing = true
    }
  }

  private func openPin(_ link: PinnedLink) {
    guard !dragSwallowsTap else { return }
    if model.pinnedTab(for: link) == nil {
      guard let validated = try? model.core.validateExternalUrl(link.url, source: .sync), validated.kind == .web else { return apply(.refused) }
    }
    depart { _ = model.openPinned(link) }
  }

  private func copyLink(_ value: String) {
    #if canImport(UIKit)
    guard value.utf8.count <= SearchInput.longestPaste, let url = URL(string: value) else { return incognito ? () : copy(value) }
    LinkPasteboard.copy(model.core.cleanLink(url), isPrivate: incognito)
    #endif
  }

  private func copy(_ value: String) {
    #if canImport(UIKit)
    UIPasteboard.general.string = SearchInput.clamp(value, toUTF8: SearchInput.longestPaste)
    #endif
  }

  private func share(_ url: String) {
    model.send(.present(.share(url: url)))
  }
}

nonisolated struct RestingAnchor: Equatable {
  let frame: CGRect
  let screen: CGSize

  static func frame(_ resting: RestingAnchor?, screen: CGSize, live: CGRect?) -> CGRect? {
    guard let resting, resting.screen == screen else { return live }
    return resting.frame
  }
}
