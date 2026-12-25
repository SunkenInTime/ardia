import SwiftUI

nonisolated public struct BarPreferences: Hashable, Sendable {
  public var matchesPage: Bool
  public var tinted: Bool

  public init(matchesPage: Bool = true, tinted: Bool = true) {
    self.matchesPage = matchesPage
    self.tinted = tinted
  }

  public func glassTint(for look: SpaceLook, incognito: Bool) -> RGBA? {
    tinted ? SpaceInk.glassTint(for: look, incognito: incognito) : nil
  }
}

nonisolated extension EnvironmentValues {
  @Entry public var barPreferences = BarPreferences()
}
