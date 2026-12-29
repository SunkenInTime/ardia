#if os(iOS)
import ArdiaDesign
import SwiftUI

struct DeckGlassCircle<Label: View>: View {
  let size: CGFloat
  let incognito: Bool
  let tint: RGBA?
  var handedOff = false
  @ViewBuilder let label: Label
  @Environment(\.glassClarity) private var clarity

  var body: some View {
    label
      .handedOff(handedOff)
      .frame(width: size, height: size)
      .contentShape(.circle)
      .materializedGlass(true, GlassTokens.glass(clarity: clarity, interactive: true, tint: tint, incognito: incognito), in: .circle, handedOff: handedOff, clarity: clarity)
  }
}
#endif
