import SwiftUI

nonisolated public enum SwipeNavigationMode: String, CaseIterable, Hashable, Sendable {
  case screenEdges
  case anywhere
  case disabled
}

nonisolated extension EnvironmentValues {
  @Entry public var collapseBottomBar = true
  @Entry public var incognitoRockMode = false
}
