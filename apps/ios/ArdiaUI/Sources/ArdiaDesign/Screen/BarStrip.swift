import CoreGraphics
import SwiftUI

nonisolated public struct BarStrip: Hashable, Sendable {
  public static let axis: CGFloat = 48
  public static let buttonGap: CGFloat = 7
  public static let rowGap: CGFloat = 12

  public let isTrailing: Bool
  public let inset: CGFloat
  public let farInset: CGFloat
  public let control: CGFloat

  public init?(hinge: ScreenSpace.Hinge, safeLeading: CGFloat, safeTrailing: CGFloat, control: CGFloat) {
    let inset = max(safeLeading, safeTrailing)
    guard hinge == .closed, inset >= control else { return nil }
    isTrailing = safeTrailing >= safeLeading
    self.inset = inset
    farInset = min(safeLeading, safeTrailing)
    self.control = control
  }

  public var buttonInset: CGFloat { min(Self.axis, inset - control / 2) - control / 2 }

  public var rowInset: CGFloat { inset + Self.rowGap }

  public var rowReserve: CGFloat { rowInset - buttonInset }

  public var raise: CGFloat { control + Self.buttonGap }

  public func buttonX(in width: CGFloat) -> CGFloat {
    isTrailing ? width - buttonInset - control : buttonInset
  }

  public func sides(edge: CGFloat) -> EdgeInsets {
    side(near: buttonInset, far: farInset + edge)
  }

  public func rowMidX(in width: CGFloat, edge: CGFloat) -> CGFloat {
    let nudge = (farInset + edge - rowInset) / 2
    return width / 2 + (isTrailing ? nudge : -nudge)
  }

  var rowPadding: EdgeInsets { side(near: rowReserve, far: 0) }

  private func side(near: CGFloat, far: CGFloat) -> EdgeInsets {
    EdgeInsets(top: 0, leading: isTrailing ? far : near, bottom: 0, trailing: isTrailing ? near : far)
  }
}

extension AnyLayout {
  public static func bar(strip: BarStrip?, gap: CGFloat) -> AnyLayout {
    guard let strip else { return AnyLayout(HStackLayout(spacing: gap)) }
    return AnyLayout(ZStackLayout(alignment: strip.isTrailing ? .bottomTrailing : .bottomLeading))
  }
}

extension View {
  public func besideBarStrip(_ strip: BarStrip?) -> some View {
    padding(strip?.rowPadding ?? EdgeInsets())
  }

  public func raisedInBarStrip(_ strip: BarStrip?) -> some View {
    padding(.bottom, strip?.raise ?? 0)
  }
}
