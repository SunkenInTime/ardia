import ArdiaDesign
import ArdiaShell
import SwiftUI

nonisolated enum PinMetrics {
  static let height: CGFloat = HitTarget.minimum + Spacing.hairline
  static let icon: CGFloat = 24
  static let narrowest: CGFloat = HitTarget.minimum
  static let spacing: CGFloat = SearchGeometry.panelInset
  static let side: CGFloat = SearchGeometry.panelInset
  static let corner: CGFloat = SearchGeometry.keyboardCornerRadius - side
  static let phoneColumns = 5

  static func columns(width: CGFloat, limit: Int = .max) -> Int {
    min(max(Int(((width + spacing) / (narrowest + spacing)).rounded(.down)), 1), max(limit, 1))
  }
}

struct SearchPinsRow: View {
  let pins: [OmniboxPin]
  let width: CGFloat
  let columnLimit: Int
  let incognito: Bool
  let menusLive: Bool
  let actions: SearchPinActions

  var body: some View {
    HStack(spacing: PinMetrics.spacing) {
      ForEach(pins.prefix(PinMetrics.columns(width: width, limit: columnLimit))) { pin in
        tile(pin)
          .frame(maxWidth: .infinity)
      }
    }
  }

  @ViewBuilder
  private func tile(_ pin: OmniboxPin) -> some View {
    switch pin.kind {
    case .link(let url):
      let link = PinnedLink(key: pin.id, url: url)
      Button { actions.open(link) } label: { face(pin) }
        .buttonStyle(.ardiaFilled)
        .liftShape(cornerRadius: PinMetrics.corner)
        .draggableLink(url) { actions.cleanLink($0) }
        .contextMenu {
          Button("Open", systemImage: "arrow.up.forward") { actions.open(link) }
          Button("Copy Link", systemImage: "link") { actions.copyLink(url) }
          Button("Share", systemImage: "square.and.arrow.up") { actions.share(url) }
        }
        .accessibilityLabel(pin.title.isEmpty ? SearchRow.host(of: url) : pin.title)
    case .folder(let links):
      face(pin)
        .overlay {
          if menusLive {
            Menu {
              ForEach(links, id: \.url) { link in
                Button(link.title) {
                  actions.open(PinnedLink(key: PinnedLink.folderKey(pin: pin.id, url: link.url), url: link.url))
                }
              }
            } label: {
              Color.clear.contentShape(.rect(cornerRadius: PinMetrics.corner))
            }
            .menuIndicator(.hidden)
            .menuStyle(.button)
            .buttonStyle(.ardiaFilled)
            .liftShape(cornerRadius: PinMetrics.corner)
            .accessibilityLabel(pin.title)
            .accessibilityHint("Shows the tabs in this folder.")
          }
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel(pin.title)
    }
  }

  private func face(_ pin: OmniboxPin) -> some View {
    let shape = RoundedRectangle(cornerRadius: PinMetrics.corner, style: .continuous)
    return Group {
      switch pin.kind {
      case .link(let url):
        Favicon(image: nil, pageURL: url, isPrivate: incognito, size: PinMetrics.icon)
      case .folder:
        Image(systemName: "folder.fill")
          .font(.title3)
          .foregroundStyle(.secondary)
      }
    }
    .frame(maxWidth: .infinity, minHeight: PinMetrics.height, maxHeight: PinMetrics.height)
    .background(.fill.tertiary, in: shape)
    .contentShape(shape)
  }
}
