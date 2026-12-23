import ArdiaDesign
import CoreGraphics
import SwiftUI

nonisolated public struct BarGeometry: Hashable, Sendable {
  public static let pillHeight: CGFloat = 30
  public static let pillMaxWidth: CGFloat = 240
  public static let pillHitHeight: CGFloat = 44
  public static let foldScale: CGFloat = 0.62
  public static let pageSlotAboveBar: CGFloat = 12
  public static let besideWidth: CGFloat = 64
  public static let besideGap: CGFloat = 8

  public let screen: CGSize
  public let insets: BarInsets
  public let safeLeading: CGFloat
  public let safeTrailing: CGFloat
  public let control: CGFloat
  public let strip: BarStrip?

  public init(screen: CGSize, hinge: ScreenSpace.Hinge, safeLeading: CGFloat = 0, safeTrailing: CGFloat = 0, safeBottom: CGFloat = 0, model: String? = nil, fontScale: CGFloat = 1) {
    self.screen = screen
    insets = BarInsets(screen: screen, safeBottom: safeBottom, model: model)
    self.safeLeading = safeLeading
    self.safeTrailing = safeTrailing
    let control = Self.control(fontScale: fontScale)
    self.control = control
    strip = BarStrip(hinge: hinge, safeLeading: safeLeading, safeTrailing: safeTrailing, control: control)
  }

  public static let textGrowthShare: CGFloat = 0.6

  public static func control(fontScale: CGFloat) -> CGFloat {
    let scale = min(max(fontScale, 1), DynamicTypeCap.chrome)
    return (BarInsets.control * (1 + (scale - 1) * textGrowthShare)).rounded()
  }

  public var gap: CGFloat { insets.gap }
  public var leadingInset: CGFloat {
    if let strip, !strip.isTrailing { return strip.rowInset }
    return insets.sideInset(safeSide: safeLeading)
  }
  public var trailingInset: CGFloat {
    if let strip, strip.isTrailing { return strip.rowInset }
    return insets.sideInset(safeSide: safeTrailing)
  }
  public var bannerSides: EdgeInsets {
    guard strip != nil else { return EdgeInsets() }
    return EdgeInsets(top: 0, leading: safeLeading, bottom: 0, trailing: safeTrailing)
  }
  public var centerY: CGFloat { screen.height - insets.bottom - control / 2 }

  public var row: CGRect {
    CGRect(
      x: leadingInset,
      y: screen.height - insets.bottom - control,
      width: max(screen.width - leadingInset - trailingInset, control * 3 + gap * 2),
      height: control
    )
  }

  public var plusButton: CGRect {
    CGRect(x: strip?.buttonX(in: screen.width) ?? row.maxX - control, y: row.minY, width: control, height: control)
  }

  public var tabsButton: CGRect { plusButton }

  public static let navSlotMinWidth: CGFloat = 44

  public var navSlot: CGFloat { max(Self.navSlotMinWidth, control - 4) }

  public func navButton(forward: Bool) -> CGRect {
    if let strip {
      let height = forward ? control + navSlot : control
      return CGRect(x: plusButton.minX, y: row.maxY - strip.raise - height, width: control, height: height)
    }
    let width = forward ? navSlot * 2 : control
    return CGRect(x: row.minX, y: row.minY, width: width, height: control)
  }

  public var deckRaisedButton: CGRect? {
    guard strip != nil else { return nil }
    let size = BarInsets.control
    return CGRect(x: tabsButton.midX - size / 2, y: row.maxY - size * 2 - BarStrip.buttonGap, width: size, height: size)
  }

  public var pullGhostDrop: CGFloat {
    guard let deckRaisedButton else { return 0 }
    return deckRaisedButton.midY - navButton(forward: false).midY
  }

  public func address(forward: Bool) -> CGRect {
    guard strip == nil else { return row }
    let nav = navButton(forward: forward)
    return CGRect(x: nav.maxX + gap, y: row.minY, width: max(plusButton.minX - gap - nav.maxX - gap, 0), height: control)
  }

  public var address: CGRect { address(forward: false) }

  public func pill(width contentWidth: CGFloat, shift: CGFloat = 0) -> CGRect {
    let width = min(max(contentWidth, Self.pillHeight), Self.pillMaxWidth)
    return CGRect(x: (screen.width - width) / 2 + shift, y: screen.height - insets.bottom - Self.pillHeight, width: width, height: Self.pillHeight)
  }

  public static func pillShift(besideShowing: Bool) -> CGFloat {
    besideShowing ? -(besideWidth + besideGap) / 2 : 0
  }

  public func beside(pillWidth: CGFloat) -> CGRect {
    let pill = pill(width: pillWidth, shift: Self.pillShift(besideShowing: true))
    return CGRect(x: pill.maxX + Self.besideGap, y: pill.minY, width: Self.besideWidth, height: Self.pillHeight)
  }

  public var sideSlide: CGFloat { control + gap }

  public var barTop: CGFloat { row.minY }

  public var toastAnchorBottom: CGFloat { insets.bottom + control }

  public var pageBottomSlot: CGFloat { insets.barTopFromBottom + Self.pageSlotAboveBar }

  public var foldedPageBottomSlot: CGFloat { insets.bottom + Self.pillHeight + Spacing.tight }
}
