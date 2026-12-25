import Testing
@testable import ArdiaDesign

@Suite struct BarPreferencesTests {
  @Test func `the bar follows the page and takes the Space tint by default`() {
    let preferences = BarPreferences()
    #expect(preferences.matchesPage)
    #expect(preferences.tinted)
    #expect(BarPreferences(tinted: false).glassTint(for: SpaceLook(preset: .plum), incognito: false) == nil)
  }

  @Test func `a tinted bar takes the Space glass tint outside Incognito`() {
    let tinted = BarPreferences(tinted: true)
    let plum = SpaceLook(preset: .plum)
    #expect(tinted.glassTint(for: plum, incognito: false) == SpaceInk.glassTint(for: plum, incognito: false))
    #expect(tinted.glassTint(for: plum, incognito: false) != nil)
    #expect(tinted.glassTint(for: plum, incognito: true) == nil)
    #expect(tinted.glassTint(for: SpaceLook(preset: .neutral), incognito: false) == nil)
  }
}
