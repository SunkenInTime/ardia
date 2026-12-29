import ArdiaDesign
import CoreGraphics

nonisolated enum SearchGeometry {
  static let fieldBaseHeight: CGFloat = 47.5
  static let fieldMinimumHeight: CGFloat = 45
  static let fieldGap: CGFloat = Spacing.tight
  static let keyboardCornerRadius: CGFloat = 32
  static let keyboardTuck: CGFloat = 2 * keyboardCornerRadius
  static let fieldLeading: CGFloat = Spacing.small
  static let fieldTrailing: CGFloat = Spacing.tight
  static let accessorySpacing: CGFloat = Spacing.tight
  static let accessoryGlyph: CGFloat = 20 * SymbolSlot.pointsPerSide
  static let accessorySlot: CGFloat = HitTarget.minimum
  static let accessoryLead: CGFloat = Spacing.small
  static let accessoryCenterDistance: CGFloat = accessorySlot - accessoryLead / 2
  static let panelInset: CGFloat = Spacing.small
  static let pinsTop: CGFloat = Spacing.small
  static let rowsTop: CGFloat = Spacing.tight
  static let aboveField: CGFloat = Spacing.tight
  static let belowField: CGFloat = Spacing.small
  static let phoneTopMargin: CGFloat = 88
  static let phoneRowsHeight: CGFloat = 5.5 * RowMetrics.minHeight
  static let phoneRowsFloor: CGFloat = 2 * RowMetrics.minHeight
  static let phoneShortTopMargin: CGFloat = Spacing.tight
  static let tuckDrop: CGFloat = 36
  static let hostLeading: CGFloat = 13
  static let noAnchorWidthShare: CGFloat = 0.6
  static let departLift: CGFloat = 120
  static let glyphLanding: CGFloat = fieldLeading + 3
  static let symbolGlyph: CGFloat = 18

  static func fieldHeight(fontScale: CGFloat) -> CGFloat {
    max(fieldBaseHeight * min(max(fontScale, 1), DynamicTypeCap.chrome), fieldMinimumHeight)
  }

  static func pinsReserve(hasPins: Bool) -> CGFloat {
    hasPins ? pinsTop + PinMetrics.height : 0
  }

  static func phoneRows(container: CGSize, height: CGFloat, safeTop: CGFloat, pinsReserve: CGFloat) -> CGFloat {
    let available = roomForRows(container: container, height: height, safeTop: safeTop) - pinsReserve
    if available >= phoneRowsFloor { return min(phoneRowsHeight, available) }
    return max(min(phoneRowsFloor, available + phoneTopMargin - phoneShortTopMargin), 0)
  }

  static func phoneLayout(container: CGSize, height: CGFloat, safeTop: CGFloat, pinsReserve: CGFloat) -> PhoneSearchLayout {
    let pinsAbove = pinsFitAboveField(container: container, height: height, safeTop: safeTop)
    let rows = phoneRows(container: container, height: height, safeTop: safeTop, pinsReserve: pinsAbove ? pinsReserve : 0)
    return PhoneSearchLayout(rows: rows, pinsAbove: pinsAbove)
  }

  static func pinsFitAboveField(container: CGSize, height: CGFloat, safeTop: CGFloat) -> Bool {
    roomForRows(container: container, height: height, safeTop: safeTop) - pinsReserve(hasPins: true) >= phoneRowsFloor
  }

  private static func roomForRows(container: CGSize, height: CGFloat, safeTop: CGFloat) -> CGFloat {
    container.height - safeTop - phoneTopMargin - height - rowsTop - aboveField - belowField
  }

  static func fieldFrame(container: CGSize, height: CGFloat) -> CGRect {
    CGRect(
      x: panelInset,
      y: max(container.height - belowField - height, 0),
      width: max(container.width - 2 * panelInset, 0),
      height: height
    )
  }

  static func leadFrame(anchor: CGRect?, field: CGRect) -> CGRect {
    if let anchor, anchor.width > 0, anchor.height > 0 {
      return anchor
    }
    let width = field.width * noAnchorWidthShare
    return CGRect(x: field.midX - width / 2, y: field.minY + tuckDrop, width: width, height: field.height)
  }

  static let foldSlop: CGFloat = HitTarget.minimum / 2

  static func foldTarget(_ frame: CGRect) -> CGRect {
    frame.insetBy(dx: -foldSlop, dy: -foldSlop)
  }

  static func morphFrame(from lead: CGRect, to field: CGRect, progress: CGFloat) -> CGRect {
    CGRect(
      x: lead.minX + (field.minX - lead.minX) * progress,
      y: lead.minY + (field.minY - lead.minY) * progress,
      width: max(lead.width + (field.width - lead.width) * progress, 0),
      height: max(lead.height + (field.height - lead.height) * progress, 0)
    )
  }
}

nonisolated struct PhoneSearchLayout: Equatable, Sendable {
  let rows: CGFloat
  let pinsAbove: Bool

  static func shown(live: PhoneSearchLayout, landed: PhoneSearchLayout?, tracks: Bool) -> PhoneSearchLayout {
    tracks ? live : landed ?? live
  }
}
