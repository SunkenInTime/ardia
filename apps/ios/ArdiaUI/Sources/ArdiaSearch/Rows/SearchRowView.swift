import ArdiaDesign
import ArdiaShell
import SwiftUI

nonisolated enum RowMetrics {
  static let minHeight: CGFloat = HitTarget.minimum
  static let spacing = Spacing.small
  static let verticalInset = Spacing.tight
  static let lineGap = Spacing.scale[2]
  static let corner: CGFloat = Radius.row
  static let tile: CGFloat = 28
  static let trailingSlot: CGFloat = HitTarget.minimum
  static let actionInset = Spacing.hairline
}

extension View {
  @ViewBuilder
  func liftShape(cornerRadius: CGFloat) -> some View {
    #if os(iOS)
    contentShape(.contextMenuPreview, .rect(cornerRadius: cornerRadius, style: .continuous))
      .contentShape(.dragPreview, .rect(cornerRadius: cornerRadius, style: .continuous))
    #else
    self
    #endif
  }
}

nonisolated enum SymbolSlot {
  static let pointsPerSide: CGFloat = 0.78
}

nonisolated enum SearchInk {
  static let primary = SemanticColor.text.scheme
  static let secondary = SemanticColor.supporting.scheme
  static let tertiary = ColorRoles.tertiaryInk
  static let rowIcon = SemanticColor.icon.scheme

  static func color(_ role: SchemeColor, scheme: ColorScheme, incognito: Bool) -> Color {
    role.resolved(for: incognito ? .dark : scheme).color
  }
}

nonisolated struct RowPlacement: Equatable, Sendable {
  let leadingInset: CGFloat
  let accessoryInset: CGFloat

  var textTrailing: CGFloat { leadingInset }

  static let phone = RowPlacement(
    leadingInset: SearchGeometry.fieldLeading,
    accessoryInset: SearchGeometry.fieldTrailing
  )
  static let commandBar = RowPlacement(leadingInset: Spacing.small, accessoryInset: 0)
}

struct SearchRowActions {
  var open: (SearchRow) -> Void
  var fill: (SearchRow) -> Void
  var copyLink: (String) -> Void
  var copyValue: (String) -> Void
  var share: (String) -> Void
  var openOtherSide: (SearchRow) -> Void
  var delete: (String) -> Void
}

struct SearchRowView: View, Equatable {
  let session: SearchSession
  let row: SearchRow
  let typedPrefix: Int?
  let incognito: Bool
  let highlighted: Bool
  let wraps: Bool
  let placement: RowPlacement
  let actions: SearchRowActions

  @Environment(\.colorScheme) private var scheme
  @ScaledMetric(relativeTo: .body) private var tile = RowMetrics.tile

  nonisolated static func == (lhs: SearchRowView, rhs: SearchRowView) -> Bool {
    lhs.session == rhs.session && lhs.row == rhs.row && lhs.typedPrefix == rhs.typedPrefix && lhs.incognito == rhs.incognito
      && lhs.highlighted == rhs.highlighted && lhs.wraps == rhs.wraps && lhs.placement == rhs.placement
  }

  var body: some View {
    HStack(spacing: 0) {
      Button { actions.open(row) } label: { content }
        .buttonStyle(ArdiaPressStyle(.row, highlighted: highlighted))
        .containerShape(.rect(cornerRadius: RowMetrics.corner))
        .liftShape(cornerRadius: RowMetrics.corner)
        .contextMenu { menu }
        .accessibilityHint(hint)
      if case .currentPage(let url, _) = row.kind {
        Button("Copy Link", systemImage: "link") { actions.copyLink(url) }
          .labelStyle(.iconOnly)
          .textRole(.supporting)
          .dynamicTypeSize(...DynamicTypeSize.xxxLarge)
          .foregroundStyle(ink(SearchInk.rowIcon))
          .frame(width: RowMetrics.trailingSlot, height: HitTarget.minimum)
          .contentShape(.rect)
          .buttonStyle(.ardiaGlyphOnGlass)
          .padding(.trailing, placement.accessoryInset)
      }
    }
  }

  private var content: some View {
    let detail = supportingText
    return HStack(spacing: RowMetrics.spacing) {
      leading
        .frame(width: min(tile, RowMetrics.tile * DynamicTypeCap.chrome), height: min(tile, RowMetrics.tile * DynamicTypeCap.chrome))
      VStack(alignment: .leading, spacing: RowMetrics.lineGap) {
        titleText
          .textRole(titleRole)
          .foregroundStyle(ink(SearchInk.primary))
          .lineLimit(wraps ? 3 : 1)
        if let detail {
          Text(detail)
            .textRole(.caption)
            .foregroundStyle(ink(SearchInk.secondary))
            .lineLimit(wraps ? 3 : 1)
        }
      }
      .multilineTextAlignment(.leading)
      .frame(maxWidth: .infinity, alignment: .leading)
      trailing.dynamicTypeSize(...DynamicTypeSize.xxxLarge)
    }
    .padding(.leading, placement.leadingInset)
    .padding(.trailing, trailingInset)
    .padding(.vertical, RowMetrics.verticalInset)
    .frame(minHeight: RowMetrics.minHeight)
    .contentShape(.rect)
    .accessibilityElement(children: .combine)
    .accessibilityLabel(accessibilityLabel(detail: detail))
  }

  private var isBrowseForMe: Bool {
    if case .browseForMe = row.kind { return true }
    return false
  }

  private var titleRole: TextRole {
    switch row.kind {
    case .query: .body
    case .page, .macTab, .currentPage, .calculator, .browseForMe, .settings: .label
    }
  }

  private var trailingInset: CGFloat {
    switch row.kind {
    case .browseForMe, .macTab: placement.accessoryInset
    case .currentPage: RowMetrics.actionInset
    case .query, .page, .calculator, .settings: placement.textTrailing
    }
  }

  @ViewBuilder
  private var leading: some View {
    if isBrowseForMe, let symbol = row.symbol {
      Image(systemName: symbol)
        .textRole(.supporting)
        .fontWeight(.semibold)
        .dynamicTypeSize(...DynamicTypeSize.xxxLarge)
        .foregroundStyle(ink(BadgeTone.accent.ink))
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(ink(BadgeTone.accent.fill), in: .circle)
        .accessibilityHidden(true)
    } else if let symbol = row.symbol {
      Image(systemName: symbol)
        .textRole(.supporting)
        .dynamicTypeSize(...DynamicTypeSize.xxxLarge)
        .foregroundStyle(ink(SearchInk.secondary))
        .accessibilityHidden(true)
    } else {
      Favicon(image: nil, pageURL: row.pageURL, isPrivate: incognito, size: min(tile, RowMetrics.tile * DynamicTypeCap.chrome))
    }
  }

  @ViewBuilder
  private var trailing: some View {
    switch row.kind {
    case .browseForMe:
      Image(systemName: "arrow.forward")
        .textRole(.supporting)
        .fontWeight(.semibold)
        .foregroundStyle(ink(BadgeTone.accent.ink))
        .frame(width: RowMetrics.trailingSlot)
        .accessibilityHidden(true)
    case .macTab(_, _, let device):
      Image(systemName: "laptopcomputer")
        .textRole(.supporting)
        .symbolRenderingMode(.monochrome)
        .foregroundStyle(ink(SearchInk.rowIcon))
        .frame(width: RowMetrics.trailingSlot)
        .accessibilityLabel(device)
    case .currentPage:
      Image(systemName: "arrow.up.backward")
        .textRole(.supporting)
        .foregroundStyle(ink(SearchInk.rowIcon))
        .accessibilityHidden(true)
    default:
      EmptyView()
    }
  }

  private var supportingText: String? {
    switch row.kind {
    case .page(let url, let title, nil), .currentPage(let url, let title):
      guard !title.isEmpty, let host = ReadableHost.of(url), host != title else { return nil }
      return host
    case .macTab(let url, let title, _):
      guard let host = ReadableHost.of(url), host != title else { return nil }
      return host
    case .browseForMe:
      return nil
    default:
      return row.detail
    }
  }

  private var titleText: Text {
    let title = row.title
    guard let prefix = typedPrefix else { return Text(title) }
    let head = String(title.prefix(prefix))
    let tail = String(title.dropFirst(prefix))
    return Text("\(Text(head).foregroundStyle(ink(SearchInk.secondary)))\(Text(tail).font(TextRole.label.font))")
  }

  private func ink(_ role: SchemeColor) -> Color {
    SearchInk.color(role, scheme: scheme, incognito: incognito)
  }

  private func accessibilityLabel(detail: String?) -> String {
    switch row.kind {
    case .currentPage(_, let title): "Edit " + [title.isEmpty ? row.title : title, detail].compactMap(\.self).joined(separator: ", ")
    case .macTab(_, _, let device): [row.title, detail, device].compactMap(\.self).joined(separator: ", ")
    default: [row.title, detail].compactMap(\.self).joined(separator: ", ")
    }
  }

  private var hint: String {
    if isBrowseForMe { return "Searches the web and summarizes what it finds." }
    if case .currentPage = row.kind { return "Puts this page’s address in the search field." }
    return ""
  }

  @ViewBuilder
  private var menu: some View {
    switch row.kind {
    case .query(let text, _, _, let remembered):
      if incognito {
        Button("Search in New Tab", systemImage: "square.on.square") { actions.openOtherSide(row) }
      } else {
        Button { actions.openOtherSide(row) } label: { Label("Search in Incognito Tab", symbol: ArdiaSymbol.eyes) }
      }
      if remembered {
        Button("Delete", systemImage: "trash", role: .destructive) { actions.delete(text) }
      }
    case .page(let url, _, _), .macTab(let url, _, _), .currentPage(let url, _):
      if incognito {
        Button("Open in New Tab", systemImage: "square.on.square") { actions.openOtherSide(row) }
      } else {
        Button { actions.openOtherSide(row) } label: { Label("Open in Incognito Tab", symbol: ArdiaSymbol.eyes) }
      }
      Button("Copy Link", systemImage: "link") { actions.copyLink(url) }
      Button("Share", systemImage: "square.and.arrow.up") { actions.share(url) }
    case .calculator(_, let value):
      Button("Copy", systemImage: "doc.on.doc") { actions.copyValue(value) }
    case .browseForMe, .settings:
      EmptyView()
    }
  }
}
