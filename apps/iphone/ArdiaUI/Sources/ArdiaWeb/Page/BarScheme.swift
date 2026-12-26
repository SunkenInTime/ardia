import SwiftUI

nonisolated public enum BarScheme {
  public static func scheme(isPrivate: Bool, tone: PageTone?, matchesPage: Bool, app: ColorScheme) -> ColorScheme {
    if isPrivate { return .dark }
    guard matchesPage, let tone else { return app }
    return tone == .dark ? .dark : .light
  }
}
