import SwiftUI

nonisolated public enum ArdiaSymbol {
  public static let eyes = "ardia.eyes"

  static func isDrawn(_ name: String) -> Bool {
    name.hasPrefix("ardia.")
  }
}

extension Image {
  public init(symbol name: String) {
    if ArdiaSymbol.isDrawn(name) {
      self.init(name, bundle: .module)
    } else {
      self.init(systemName: name)
    }
  }
}

extension Label where Title == Text, Icon == Image {
  public init(_ title: LocalizedStringKey, symbol: String) {
    self.init { Text(title) } icon: { Image(symbol: symbol) }
  }

  @_disfavoredOverload
  public init(_ title: String, symbol: String) {
    self.init { Text(title) } icon: { Image(symbol: symbol) }
  }
}
