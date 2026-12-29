import Foundation
import SwiftUI
import Testing
@testable import ArdiaDesign

struct IncognitoEyesTests {
  private let frame = CGRect(x: 0, y: 0, width: 139, height: 83.5)

  @Test func theEyesFillTheirFrame() {
    let eyes = EyesShape(time: EyePose.rest(rocks: false)).path(in: frame).boundingRect
    #expect(abs(eyes.minX) < 0.5 && abs(eyes.minY) < 0.5)
    #expect(abs(eyes.width - frame.width) < 0.5 && abs(eyes.height - frame.height) < 0.5)
  }

  @Test func theLookAroundStartsAndEndsLookingLeft() {
    let plain = EyePose(at: EyePose.rest(rocks: false))
    #expect(plain == EyePose(at: 0))
    #expect(plain.gaze == CGPoint(x: -1, y: 0) && plain.squint == 0 && plain.brow == 0)
    #expect(EyePose(at: 0.72).gaze == CGPoint(x: 1, y: 1))
  }

  @Test func onlyRockModeRaisesABrow() {
    #expect(!EnvironmentValues().incognitoRockMode)
    #expect(EyePose(at: EyePose.rest(rocks: true)).brow == 1)
    #expect(BrowsShape(time: EyePose.rest(rocks: false)).path(in: frame).isEmpty)
    let brows = BrowsShape(time: EyePose.rest(rocks: true)).path(in: frame).boundingRect
    #expect(brows.minX > -2 && brows.maxX < frame.maxX + 6)
  }

  @Test func theWidgetControlDrawsTheSameSymbolAsTheApp() throws {
    let iphone = URL(filePath: #filePath).deletingLastPathComponent().appending(path: "../../..").standardizedFileURL
    let symbol = "Symbols.xcassets/\(ArdiaSymbol.eyes).symbolset/\(ArdiaSymbol.eyes).svg"
    let app = try Data(contentsOf: iphone.appending(path: "ArdiaUI/Sources/ArdiaDesign/Resources/\(symbol)"))
    let widgets = try Data(contentsOf: iphone.appending(path: "Extensions/Widgets/\(symbol)"))
    #expect(app == widgets)
  }
}
