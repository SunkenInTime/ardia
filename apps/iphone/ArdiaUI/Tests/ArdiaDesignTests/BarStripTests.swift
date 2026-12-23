import ArdiaDesign
import CoreGraphics
import SwiftUI
import Testing

struct BarStripTests {
  private static let width: CGFloat = 466

  private static func strip(_ hinge: ScreenSpace.Hinge = .closed, leading: CGFloat = 0, trailing: CGFloat = 0, control: CGFloat = 48) -> BarStrip? {
    BarStrip(hinge: hinge, safeLeading: leading, safeTrailing: trailing, control: control)
  }

  @Test func `the closed Duo centers its buttons 48 from the strip's edge and ends the row 12 short of the strip`() throws {
    let strip = try #require(Self.strip(trailing: 84))
    #expect(strip.isTrailing)
    #expect(strip.buttonX(in: Self.width) == 394)
    #expect(strip.raise == 55)
    let sides = strip.sides(edge: 16)
    #expect(sides == EdgeInsets(top: 0, leading: 16, bottom: 0, trailing: 24))
    #expect(Self.width - sides.trailing - strip.rowReserve == 370)
    #expect(Self.width - strip.rowInset == 370)
  }

  @Test func `a strip on the leading side mirrors everything`() throws {
    let strip = try #require(Self.strip(leading: 84))
    #expect(!strip.isTrailing)
    #expect(strip.buttonX(in: Self.width) == 24)
    let sides = strip.sides(edge: 16)
    #expect(sides == EdgeInsets(top: 0, leading: 24, bottom: 0, trailing: 16))
    #expect(sides.leading + strip.rowReserve == 96)
  }

  @Test func `a narrow strip centers its buttons so they never leave it, and one narrower than a button is no strip`() throws {
    let narrow = try #require(Self.strip(trailing: 60))
    #expect(narrow.buttonX(in: Self.width) == Self.width - 60)
    #expect(Self.strip(trailing: 47) == nil)
    #expect(Self.strip(trailing: 57, control: 58) == nil)
  }

  @Test(arguments: [ScreenSpace.Hinge.none, .partiallyOpen, .fullyOpen])
  func `only the closed Duo has a strip`(hinge: ScreenSpace.Hinge) {
    #expect(Self.strip(hinge, trailing: 84) == nil)
    #expect(Self.strip(hinge, leading: 62, trailing: 62) == nil)
  }
}
