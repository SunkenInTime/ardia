import CoreGraphics
#if canImport(UIKit)
import UIKit
#endif

nonisolated struct PageSideInsets: Equatable {
  var top: CGFloat
  var left: CGFloat
  var bottom: CGFloat
  var right: CGFloat

  init(top: CGFloat = 0, left: CGFloat = 0, bottom: CGFloat = 0, right: CGFloat = 0) {
    self.top = top
    self.left = left
    self.bottom = bottom
    self.right = right
  }

  var laysOutInsideSides: Bool { left > 0 || right > 0 }

  func contentTop(wanted: CGFloat) -> CGFloat {
    wanted - top
  }

  func contentBottom(endRoom: CGFloat, systemBottom: CGFloat = 0) -> CGFloat {
    max(endRoom - max(bottom, systemBottom), 0)
  }

  func indicatorTop(wanted: CGFloat) -> CGFloat {
    max(contentTop(wanted: wanted), 0)
  }

  static func followedEndY(current: CGFloat, top: CGFloat, previousEnd: CGFloat, newEnd: CGFloat, interacting: Bool) -> CGFloat? {
    guard !interacting, newEnd > previousEnd + 0.5, current > -top + 1, current >= previousEnd - 1 else { return nil }
    return newEnd
  }

  static func restoredOffsetY(
    current: CGFloat,
    previousSteady: CGFloat?,
    wantedTop: CGFloat,
    previousContentInsetTop: CGFloat,
    newContentInsetTop: CGFloat,
    interacting: Bool
  ) -> CGFloat? {
    guard !interacting, newContentInsetTop > previousContentInsetTop, let previousSteady else { return nil }
    let target = max(previousSteady, -wantedTop)
    guard target < current - 0.5 else { return nil }
    return target
  }
}

#if canImport(UIKit)
extension PageSideInsets {
  init(safeArea: UIEdgeInsets) {
    self.init(top: safeArea.top, left: safeArea.left, bottom: safeArea.bottom, right: safeArea.right)
  }

  var adjustment: UIScrollView.ContentInsetAdjustmentBehavior { .always }

  func contentInset(top wanted: CGFloat, endRoom: CGFloat = 0, systemBottom: CGFloat = 0) -> UIEdgeInsets {
    UIEdgeInsets(
      top: contentTop(wanted: wanted), left: 0, bottom: contentBottom(endRoom: endRoom, systemBottom: systemBottom), right: 0
    )
  }
}
#endif
