import ArdiaDesign
import SwiftUI

nonisolated enum SearchMorph {
  static let glyphFadeEnd = 0.45
  static let contentFadeStart = glyphFadeEnd
  static let contentFadeEnd = 0.85
  static let glyphShrink = 0.72
  static let companionStart = 0.55
  static let foldContentStart = 0.8
  static let tintFadeEnd = 0.6
  static let travel = Motion.snap
  static let keyboardFallback: Duration = .milliseconds(300)

  static func reselectsOnLanding(landed: Bool, editsPage: Bool, opened: String, typed: String) -> Bool {
    landed && editsPage && !opened.isEmpty && typed == opened
  }

  static func ramp(_ progress: Double, from start: Double, to end: Double) -> Double {
    guard end > start else { return progress >= end ? 1 : 0 }
    let t = min(max((progress - start) / (end - start), 0), 1)
    return t * t * (3 - 2 * t)
  }

  static func glyphOpacity(_ progress: Double) -> Double {
    1 - ramp(progress, from: 0, to: glyphFadeEnd)
  }

  static func glyphScale(_ progress: Double) -> Double {
    1 - (1 - glyphShrink) * ramp(progress, from: 0, to: glyphFadeEnd)
  }

  static func contentOpacity(_ progress: Double) -> Double {
    ramp(progress, from: contentFadeStart, to: contentFadeEnd)
  }

  static func companionOpacity(_ progress: Double) -> Double {
    ramp(progress, from: companionStart, to: 1)
  }

  static func companionContentOpacity(_ progress: Double, folding: Bool) -> Double {
    ramp(progress, from: folding ? foldContentStart : companionStart, to: 1)
  }

  static func commandRise(_ progress: Double, reduceMotion: Bool) -> DuoMetrics.Rise {
    DuoMetrics.commandBarRise(CGFloat(reduceMotion ? progress : companionOpacity(progress)), reduceMotion: reduceMotion)
  }

  static func fieldInPanel(hasPanel: Bool, machine: MorphMachine) -> Bool {
    hasPanel && machine.acceptsInput
  }

  static func fieldFill(_ progress: Double, inPanel: Bool) -> Double {
    inPanel ? companionOpacity(progress) : 0
  }

  static func anchorTint(_ progress: Double) -> Double {
    1 - ramp(progress, from: 0, to: tintFadeEnd)
  }

  static func glyphLeading(_ progress: Double, capsuleWidth: CGFloat, glyphWidth: CGFloat?, rest: CGFloat?, landing: CGFloat) -> CGFloat {
    let start = rest ?? max((capsuleWidth - (glyphWidth ?? 0)) / 2, 0)
    let travel = ramp(progress, from: 0, to: glyphFadeEnd)
    return start + (landing - start) * travel
  }
}

struct MorphingField<Content: View, Glyph: View>: View, Animatable {
  var progress: CGFloat
  var lead: CGRect
  var field: CGRect
  let glyphWidth: CGFloat?
  let glyphRest: CGFloat?
  let insidePanel: Bool
  let catchesFold: Bool
  let glass: (Double) -> Glass
  let anchorScheme: ColorScheme?
  let ends: SearchAnchorEnds?
  let content: Content
  let glyph: Glyph
  @Environment(\.glassClarity) private var clarity
  @Environment(\.colorScheme) private var scheme

  private var handsOverLook: Bool { anchorScheme.map { $0 != scheme } ?? false }

  var animatableData: AnimatablePair<CGFloat, AnimatablePair<CGRect.AnimatableData, CGRect.AnimatableData>> {
    get { AnimatablePair(progress, AnimatablePair(lead.animatableData, field.animatableData)) }
    set {
      progress = newValue.first
      lead.animatableData = newValue.second.first
      field.animatableData = newValue.second.second
    }
  }

  var body: some View {
    let frame = SearchGeometry.morphFrame(from: lead, to: field, progress: progress)
    let p = Double(progress)
    let filled = SearchMorph.fieldFill(p, inPanel: insidePanel)
    let anchorLook = handsOverLook ? SearchMorph.anchorTint(p) : 0
    content
      .frame(width: field.width, height: field.height)
      .opacity(SearchMorph.contentOpacity(p))
      .frame(width: frame.width, height: frame.height, alignment: .leading)
      .overlay(alignment: .leading) {
        glyph
          .frame(width: glyphWidth)
          .scaleEffect(SearchMorph.glyphScale(p))
          .opacity(SearchMorph.glyphOpacity(p))
          .padding(.leading, SearchMorph.glyphLeading(
            p,
            capsuleWidth: frame.width,
            glyphWidth: glyphWidth,
            rest: glyphRest,
            landing: SearchGeometry.glyphLanding
          ))
          .environment(\.colorScheme, handsOverLook ? anchorScheme ?? scheme : scheme)
          .allowsHitTesting(false)
          .accessibilityHidden(true)
      }
      .overlay {
        if let ends {
          HStack(spacing: 0) {
            endSymbol(ends.leading, size: ends.leadingSize, slot: frame.height)
            Spacer(minLength: 0)
            endSymbol(ends.trailing, size: ends.trailingSize, slot: frame.height)
          }
          .foregroundStyle(.primary)
          .opacity(SearchMorph.glyphOpacity(p))
          .environment(\.colorScheme, handsOverLook ? anchorScheme ?? scheme : scheme)
          .allowsHitTesting(false)
          .accessibilityHidden(true)
        }
      }
      .clipShape(.capsule)
      .contentShape(.capsule)
      .background {
        Capsule().fill(.fill.secondary).opacity(filled)
      }
      .background {
        ZStack {
          Capsule().fill(.clear).clarityGlass(glass(p), clarity: clarity, in: .capsule).opacity(1 - anchorLook)
          if handsOverLook {
            Capsule().fill(.clear).clarityGlass(glass(p), clarity: clarity, in: .capsule)
              .environment(\.colorScheme, anchorScheme ?? scheme)
              .opacity(anchorLook)
          }
        }
        .opacity(1 - filled)
      }
      .background {
        if catchesFold {
          let target = SearchGeometry.foldTarget(frame)
          Color.clear
            .frame(width: target.width, height: target.height)
            .contentShape(.capsule)
        }
      }
      .position(x: frame.midX, y: frame.midY)
  }
}

extension MorphingField {
  fileprivate func endSymbol(_ name: String, size: CGFloat, slot: CGFloat) -> some View {
    Image(systemName: name)
      .font(.system(size: size, weight: .medium))
      .frame(width: slot, height: slot)
  }
}

struct MorphContentOpacity: ViewModifier, Animatable {
  var progress: CGFloat
  let folding: Bool

  var animatableData: CGFloat {
    get { progress }
    set { progress = newValue }
  }

  func body(content: Content) -> some View {
    content.opacity(SearchMorph.companionContentOpacity(Double(progress), folding: folding))
  }
}

struct MorphOpacity: ViewModifier, Animatable {
  var progress: CGFloat

  var animatableData: CGFloat {
    get { progress }
    set { progress = newValue }
  }

  func body(content: Content) -> some View {
    content.opacity(SearchMorph.companionOpacity(Double(progress)))
  }
}

struct MorphRise: ViewModifier, Animatable {
  var progress: CGFloat
  let reduceMotion: Bool

  var animatableData: CGFloat {
    get { progress }
    set { progress = newValue }
  }

  func body(content: Content) -> some View {
    let rise = SearchMorph.commandRise(Double(progress), reduceMotion: reduceMotion)
    content
      .scaleEffect(rise.scale, anchor: .top)
      .opacity(rise.opacity)
  }
}

struct CursorWatch: Equatable {
  private(set) var armed = false
  private(set) var moved = false

  mutating func focusBegan() { self = CursorWatch() }

  mutating func arm(focused: Bool) {
    if focused { armed = true }
  }

  mutating func selectionChanged(coversText: Bool, ours: Bool) {
    guard armed, !ours, !coversText else { return }
    moved = true
  }
}
