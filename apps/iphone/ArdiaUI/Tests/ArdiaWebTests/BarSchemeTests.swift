import SwiftUI
import Testing
@testable import ArdiaWeb

@Suite struct BarSchemeTests {
  @Test func `matching the page takes the page tone over the app scheme`() {
    #expect(BarScheme.scheme(isPrivate: false, tone: .dark, matchesPage: true, app: .light) == .dark)
    #expect(BarScheme.scheme(isPrivate: false, tone: .light, matchesPage: true, app: .dark) == .light)
    #expect(BarScheme.scheme(isPrivate: false, tone: nil, matchesPage: true, app: .dark) == .dark)
  }

  @Test func `with Match Bar to Page off the bar follows the app scheme`() {
    #expect(BarScheme.scheme(isPrivate: false, tone: .dark, matchesPage: false, app: .light) == .light)
    #expect(BarScheme.scheme(isPrivate: false, tone: .light, matchesPage: false, app: .dark) == .dark)
  }

  @Test func `Incognito keeps the bar dark either way`() {
    #expect(BarScheme.scheme(isPrivate: true, tone: .light, matchesPage: true, app: .light) == .dark)
    #expect(BarScheme.scheme(isPrivate: true, tone: .light, matchesPage: false, app: .light) == .dark)
  }
}
