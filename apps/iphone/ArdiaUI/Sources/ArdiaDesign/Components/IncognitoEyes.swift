import SwiftUI

public struct IncognitoEyes: View {
  public enum Size {
    public static let inline: CGFloat = 16
    public static let control: CGFloat = 20
    public static let card: CGFloat = 44
    public static let cover: CGFloat = 56
  }

  public enum Entrance {
    case still
    case glance
  }

  let size: CGFloat

  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @State private var progress: Double

  public init(size: CGFloat, entrance: Entrance = .still) {
    self.size = size
    _progress = State(initialValue: entrance == .glance ? 0 : 1)
  }

  public var body: some View {
    EyesShape(progress: progress)
      .fill(style: FillStyle(eoFill: true))
      .frame(width: size * 1.2, height: size * 1.2 * EyeGrid.aspect)
      .accessibilityHidden(true)
      .onAppear(perform: glance)
  }

  private func glance() {
    guard progress < 1 else { return }
    withAnimation(reduceMotion ? nil : .linear(duration: EyeGaze.seconds)) { progress = 1 }
  }
}

nonisolated enum EyeGaze {
  static let seconds = 1.2

  static func at(_ progress: Double) -> CGPoint {
    let time = progress * seconds
    func eased(_ start: Double, _ end: Double) -> Double {
      1 - pow(1 - min(max((time - start) / (end - start), 0), 1), 3)
    }
    let right = eased(0.35, 0.49) - eased(1, 1.14)
    return CGPoint(x: -1 + 2 * right, y: right)
  }
}

nonisolated enum EyeGrid {
  static let box = CGRect(x: 1.05, y: 3.85, width: 13.9, height: 8.35)
  static let aspect = box.height / box.width

  static func transform(into rect: CGRect) -> CGAffineTransform {
    let scale = min(rect.width / box.width, rect.height / box.height)
    return CGAffineTransform(translationX: rect.midX, y: rect.midY)
      .scaledBy(x: scale, y: scale)
      .translatedBy(x: -box.midX, y: -box.midY)
  }
}

nonisolated struct EyesShape: Shape {
  var progress: Double

  var animatableData: Double {
    get { progress }
    set { progress = newValue }
  }

  func path(in rect: CGRect) -> Path {
    let gaze = EyeGaze.at(progress)
    var path = Path()
    for left in [1.05, 8.55] {
      let right = left + 6.4
      path.move(to: CGPoint(x: left, y: 4.95))
      path.addCurve(to: CGPoint(x: left + 1.1, y: 3.85), control1: CGPoint(x: left, y: 4.3), control2: CGPoint(x: left + 0.45, y: 3.85))
      path.addLine(to: CGPoint(x: right - 1.1, y: 3.85))
      path.addCurve(to: CGPoint(x: right, y: 4.95), control1: CGPoint(x: right - 0.45, y: 3.85), control2: CGPoint(x: right, y: 4.3))
      path.addLine(to: CGPoint(x: right, y: 9))
      path.addArc(center: CGPoint(x: left + 3.2, y: 9), radius: 3.2, startAngle: .zero, endAngle: .degrees(180), clockwise: false)
      path.closeSubpath()
      let pupil = CGPoint(x: left + 3.2 + 0.9 * gaze.x, y: 6.7 + 0.8 * gaze.y)
      path.addEllipse(in: CGRect(x: pupil.x - 1.35, y: pupil.y - 1.5, width: 2.7, height: 3))
    }
    return path.applying(EyeGrid.transform(into: rect))
  }
}

#Preview("Incognito Eyes") {
  VStack(spacing: Spacing.large) {
    IncognitoEyes(size: IncognitoEyes.Size.card, entrance: .glance)
    IncognitoEyes(size: IncognitoEyes.Size.inline)
  }
  .padding()
}
