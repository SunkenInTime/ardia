import Foundation
import SwiftUI
import Testing
@testable import ArdiaDesign

struct IncognitoEyesTests {
  private let frame = CGRect(x: 0, y: 0, width: 139, height: 83.5)

  @Test func theEyesFillTheirFrame() {
    let eyes = EyesShape(progress: 1).path(in: frame).boundingRect
    #expect(abs(eyes.minX) < 0.5 && abs(eyes.minY) < 0.5)
    #expect(abs(eyes.width - frame.width) < 0.5 && abs(eyes.height - frame.height) < 0.5)
  }

  @Test func theLookAroundStartsAndEndsLookingLeft() {
    #expect(EyeGaze.at(0) == CGPoint(x: -1, y: 0))
    #expect(EyeGaze.at(0.6) == CGPoint(x: 1, y: 1))
    #expect(EyeGaze.at(1) == CGPoint(x: -1, y: 0))
  }

  @Test func theWidgetControlDrawsTheSameSymbolAsTheApp() throws {
    let iphone = URL(filePath: #filePath).deletingLastPathComponent().appending(path: "../../..").standardizedFileURL
    let symbol = "Symbols.xcassets/\(ArdiaSymbol.eyes).symbolset/\(ArdiaSymbol.eyes).svg"
    let app = try Data(contentsOf: iphone.appending(path: "ArdiaUI/Sources/ArdiaDesign/Resources/\(symbol)"))
    let widgets = try Data(contentsOf: iphone.appending(path: "Extensions/Widgets/\(symbol)"))
    #expect(app == widgets)
  }
}
