import ArdiaDesign
import ArdiaShell
import SwiftUI

struct SearchPinActions {
  var open: (PinnedLink) -> Void
  var copyLink: (String) -> Void
  var share: (String) -> Void
  var cleanLink: (URL) -> URL
}

nonisolated struct SearchListScroll: Equatable, Sendable {
  var scrolls = false
  var hiddenAbove = false

  static let rest = SearchListScroll()

  init(scrolls: Bool = false, hiddenAbove: Bool = false) {
    self.scrolls = scrolls
    self.hiddenAbove = hiddenAbove
  }

  init(contentHeight: CGFloat, containerHeight: CGFloat, offset: CGFloat, insetTop: CGFloat, insetBottom: CGFloat) {
    scrolls = contentHeight + insetTop + insetBottom - containerHeight > Self.slack
    hiddenAbove = offset + insetTop > Self.slack
  }

  static let slack: CGFloat = 1
}

struct SearchCompanion: View {
  let session: SearchSession
  let query: SearchQuery
  let width: CGFloat
  let allowsPins: Bool
  let menusLive: Bool
  let fontScale: CGFloat
  let placement: RowPlacement
  let inset: CGFloat
  let listTop: CGFloat
  var upwardLimit: CGFloat? = nil
  let rowActions: SearchRowActions
  let pinActions: SearchPinActions
  let close: () -> Void
  var scrolled: (SearchListScroll) -> Void = { _ in }

  @State private var position = ScrollPosition(idType: String.self)
  @State private var contentHeight: CGFloat?
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  private var highlightedID: String? {
    guard let index = query.highlighted, query.rows.indices.contains(index) else { return nil }
    return query.rows[index].id
  }

  private var wraps: Bool { fontScale > LargeTextThreshold.wrapsSearchRows }

  private var showsPins: Bool { query.showsPins && allowsPins }

  private var opensUpward: Bool { upwardLimit != nil }

  private var fieldEdge: Edge { opensUpward ? .bottom : .top }

  private var estimatedHeight: CGFloat {
    let caption = query.showsIncognitoCaption ? RowMetrics.minHeight : 0
    let pins = showsPins ? PinMetrics.height + PinMetrics.side : 0
    return CGFloat(query.rows.count) * RowMetrics.minHeight + caption + pins
  }

  private var upwardHeight: CGFloat? {
    upwardLimit.map { min($0, (contentHeight ?? estimatedHeight).rounded(.up)) }
  }

  var body: some View {
    Group {
      if let upwardLimit {
        Color.clear
          .frame(height: upwardHeight)
          .overlay(alignment: .bottom) { scrollingSuggestions.frame(height: upwardLimit) }
          .clipped()
      } else {
        ZStack {
          if query.showsIncognitoCaption {
            incognitoCaption.frame(maxHeight: .infinity)
          }
          scrollingSuggestions
        }
      }
    }
    .padding(.top, listTop)
    .onChange(of: highlightedID) { _, id in
      if let id {
        position.scrollTo(id: id)
      } else {
        position.scrollTo(edge: fieldEdge)
      }
    }
    .onChange(of: query.text) { position.scrollTo(edge: fieldEdge) }
    .animation(Motion.fade, value: query.showsPins)
  }

  private var incognitoCaption: some View {
    Text("You’re browsing Incognito")
      .textRole(.supporting)
      .fontWeight(.medium)
      .multilineTextAlignment(.center)
      .foregroundStyle(IncognitoColors.caption.color)
      .padding(.horizontal, Spacing.page)
      .frame(maxWidth: .infinity)
      .transition(.opacity)
  }

  private var suggestions: some View {
    VStack(spacing: 0) {
      if opensUpward, query.showsIncognitoCaption {
        incognitoCaption.frame(minHeight: RowMetrics.minHeight)
      }
      if showsPins {
        SearchPinsRow(
          pins: query.idle.pins,
          width: width - 2 * inset,
          columnLimit: .max,
          incognito: query.incognito,
          menusLive: menusLive,
          actions: pinActions
        )
        .padding(.bottom, PinMetrics.side)
        .transition(.opacity)
      }
      rows
    }
    .frame(maxWidth: .infinity)
    .padding(.horizontal, inset)
  }

  private var scrollingSuggestions: some View {
    ScrollView {
      suggestions
        .transaction(value: query.text) { if opensUpward { $0.animation = nil } }
        .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { settle($0) }
    }
    .defaultScrollAnchor(opensUpward ? .bottom : .top)
    .scrollPosition($position)
    .scrollBounceBehavior(.basedOnSize)
    .scrollDismissesKeyboard(.never)
    .scrollIndicators(.hidden)
    .scrollEdgeEffectStyle(.soft, for: opensUpward ? .top : .bottom)
    .transaction(value: allowsPins) { $0.animation = nil }
    .onTapGesture(perform: close)
    .onScrollGeometryChange(for: SearchListScroll.self) { geometry in
      SearchListScroll(
        contentHeight: geometry.contentSize.height,
        containerHeight: geometry.containerSize.height,
        offset: geometry.contentOffset.y,
        insetTop: geometry.contentInsets.top,
        insetBottom: geometry.contentInsets.bottom
      )
    } action: { _, now in
      scrolled(now)
    }
  }

  private func settle(_ height: CGFloat) {
    guard opensUpward, height != contentHeight else { return }
    guard contentHeight != nil else {
      contentHeight = height
      return
    }
    withAnimation(Motion.snap.animation(reduceMotion: reduceMotion)) { contentHeight = height }
  }

  private var rows: some View {
    let ranked = Array(query.rows.enumerated())
    let typed = query.text
    let highlighted = query.highlighted
    let incognito = query.incognito
    return VStack(spacing: 0) {
      ForEach(opensUpward ? ranked.reversed() : ranked, id: \.element.id) { index, row in
        SearchRowView(
          session: session,
          row: row,
          typedPrefix: row.typedPrefixLength(for: typed),
          incognito: incognito,
          highlighted: highlighted == index,
          wraps: wraps,
          placement: placement,
          actions: rowActions
        )
        .equatable()
        .accessibilitySortPriority(1 / Double(index + 1))
      }
    }
    .scrollTargetLayout()
  }
}

struct SearchFieldControls {
  var field: SearchFieldActions
  var clear: () -> Void
  var voice: () -> Void
  var toggleIncognito: () -> Void
}

struct SearchFieldContent: View {
  let query: SearchQuery
  let wantsFocus: Bool
  let selectAllToken: Int
  let landingToken: Int
  let fontScale: CGFloat
  let accent: Color
  let controls: SearchFieldControls

  @Environment(\.colorScheme) private var scheme

  var body: some View {
    HStack(spacing: SearchGeometry.accessorySpacing) {
      if let scope = query.scope {
        SearchScopePill(scope: scope, incognito: query.incognito, accent: accent) { _ = controls.field.leaveScope() }
      }
      SearchInputLayout {
        SearchTextField(
          text: query.text,
          completion: query.completion,
          wantsFocus: wantsFocus,
          selectsAllOnFocus: query.context.currentPage != nil,
          selectAllToken: selectAllToken,
          landingToken: landingToken,
          fontSize: FixedFont.searchField.scaledSize(fontScale: fontScale),
          incognito: query.incognito,
          accent: accent,
          placeholder: query.placeholder,
          offersScope: query.offeredScope != nil,
          actions: controls.field
        )
        .frame(maxWidth: .infinity)
        .accessibilitySortPriority(2)
        accessories
        Text(verbatim: query.text.isEmpty ? query.placeholder : "")
          .fixedFont(.searchField)
          .fixedSize()
          .hidden()
      }
    }
    .animation(Motion.fade, value: query.scope)
  }

  private var accessoryInk: Color {
    SearchInk.color(SearchInk.tertiary, scheme: scheme, incognito: query.incognito)
  }

  private var accessories: some View {
    HStack(spacing: 0) {
      if let offered = query.offeredScope, query.scope == nil {
        SearchScopeOffer(scope: offered, incognito: query.incognito) { _ = controls.field.acceptScope() }
      }
      if !query.text.isEmpty {
        SearchFieldAccessoryButton(
          title: "Clear Text",
          systemImage: "xmark.circle.fill",
          ink: accessoryInk,
          action: controls.clear
        )
      }
      IncognitoToggle(
        isOn: query.incognito,
        showsAccessory: query.text.isEmpty && fontScale <= LargeTextThreshold.hidesVoiceButton,
        voice: controls.voice,
        toggle: controls.toggleIncognito
      )
    }
    .animation(Motion.fade, value: query.offeredScope)
  }
}

private struct SearchInputLayout: Layout {
  func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
    let width = proposal.width ?? (subviews[2].sizeThatFits(.unspecified).width
      + SearchGeometry.accessorySpacing + subviews[1].sizeThatFits(.unspecified).width)
    return CGSize(width: min(width, .greatestFiniteMagnitude), height: HitTarget.minimum)
  }

  func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
    let field = subviews[0]
    let accessories = subviews[1]
    let placeholder = subviews[2]
    let available = max(0, bounds.width - SearchGeometry.accessorySpacing)
    let remaining = max(0, available - placeholder.sizeThatFits(.unspecified).width)
    let accessoryProposal = ProposedViewSize(width: remaining, height: bounds.height)
    let width = accessories.sizeThatFits(accessoryProposal).width
    accessories.place(at: CGPoint(x: bounds.maxX, y: bounds.midY), anchor: .trailing, proposal: accessoryProposal)
    field.place(
      at: CGPoint(x: bounds.minX, y: bounds.midY),
      anchor: .leading,
      proposal: ProposedViewSize(width: max(0, available - width), height: bounds.height)
    )
    placeholder.place(at: bounds.origin, proposal: .unspecified)
  }
}
