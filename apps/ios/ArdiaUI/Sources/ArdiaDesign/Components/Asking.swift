import SwiftUI

public struct AskingView: View {
  public var body: some View {
    Color.clear
      .allowsHitTesting(false)
      .accessibilityHidden(true)
  }
}

extension View {
  public func asks<Question: View>(@ViewBuilder _ question: (AskingView) -> Question) -> some View {
    background { question(AskingView()).tint(nil) }
  }
}
