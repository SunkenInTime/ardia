import ArdiaDesign
import CoreGraphics
import Foundation

nonisolated public enum SwipeNavigationAction: Hashable, Sendable {
  case goBack
  case goForward
  case closeTab

  public var isForward: Bool { self == .goForward }

  public func sign(isRTL: Bool = false) -> Double {
    let ltr: Double = isForward ? -1 : 1
    return isRTL ? -ltr : ltr
  }
}

nonisolated public struct PastHistorySwipeRules: Hashable, Sendable {
  public enum Decision: Hashable, Sendable {
    case undecided
    case swipe
    case refuse
  }

  public static let edgeWidth = 24.0
  public static let decideAfter = 10.0
  public static let horizontalRatio = 1.6
  public static let commitAt = 75.0
  public static let hysteresis = 12.0
  public static let flickDistance = 50.0
  public static let flickSpeed = 600.0
  public static let historyPeekReach = 48.0
  public static let parallax = 0.33
  public static let shade = 0.12

  public static func startsAtEdge(x: Double) -> Bool { x >= 0 && x <= edgeWidth }

  public static func decide(dx: Double, dy: Double) -> Decision {
    guard max(abs(dx), abs(dy)) >= decideAfter else { return .undecided }
    return dx > 0 && abs(dx) > horizontalRatio * abs(dy) ? .swipe : .refuse
  }

  public static func horizontalDirection(dx: Double, dy: Double, velocityX: Double = 0, velocityY: Double = 0) -> Double? {
    if dx != 0 || dy != 0 {
      return abs(dx) > horizontalRatio * abs(dy) ? dx : nil
    }
    return abs(velocityX) > 0 && abs(velocityX) > horizontalRatio * abs(velocityY) ? velocityX : nil
  }

  public static func action(
    mode: SwipeNavigationMode,
    dx: Double,
    dy: Double,
    velocityX: Double = 0,
    velocityY: Double = 0,
    startX: Double,
    width: Double = 0,
    isRTL: Bool = false,
    canGoBack: Bool,
    canGoForward: Bool,
    canClosePastHistory: Bool
  ) -> SwipeNavigationAction? {
    let leadingDX = isRTL ? -dx : dx
    let leadingVelocityX = isRTL ? -velocityX : velocityX
    let edgeDistance = isRTL ? width - startX : startX
    switch mode {
    case .disabled:
      return nil
    case .screenEdges:
      guard !canGoBack, canClosePastHistory, leadingDX >= 0, startsAtEdge(x: edgeDistance),
        decide(dx: leadingDX, dy: dy) != .refuse else { return nil }
      return .closeTab
    case .anywhere:
      guard let direction = horizontalDirection(dx: leadingDX, dy: dy, velocityX: leadingVelocityX, velocityY: velocityY) else { return nil }
      if direction > 0 {
        if canGoBack { return .goBack }
        return canClosePastHistory && startsAtEdge(x: edgeDistance) ? .closeTab : nil
      }
      return canGoForward ? .goForward : nil
    }
  }

  public static func visualOffset(for action: SwipeNavigationAction, distance: Double, isRTL: Bool = false) -> Double {
    let clamped = max(distance, 0)
    let magnitude: Double = switch action {
    case .closeTab: clamped
    case .goBack, .goForward: Double(Fling.resisted(CGFloat(clamped), dimension: CGFloat(historyPeekReach)))
    }
    return magnitude * action.sign(isRTL: isRTL)
  }

  public static func distance(for action: SwipeNavigationAction, visualOffset: Double, isRTL: Bool = false) -> Double {
    let shown = max(visualOffset * action.sign(isRTL: isRTL), 0)
    switch action {
    case .closeTab:
      return shown
    case .goBack, .goForward:
      let clamped = min(shown, historyPeekReach - 0.001)
      guard clamped > 0 else { return 0 }
      return historyPeekReach * clamped / (Double(Fling.rubber) * (historyPeekReach - clamped))
    }
  }

  public static func isArmed(distance: Double, wasArmed: Bool) -> Bool {
    wasArmed ? distance >= commitAt - hysteresis : distance >= commitAt
  }

  public static func commits(distance: Double, velocity: Double, wasArmed: Bool) -> Bool {
    if distance > flickDistance && velocity > flickSpeed { return true }
    return isArmed(distance: distance, wasArmed: wasArmed) && velocity > -50
  }

  public static func progress(distance: Double, width: Double) -> Double {
    guard width > 0 else { return 0 }
    return min(max(distance / width, 0), 1)
  }
}
