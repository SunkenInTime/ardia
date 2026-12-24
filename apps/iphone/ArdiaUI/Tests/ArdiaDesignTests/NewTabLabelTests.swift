import Testing

nonisolated struct NewTabLabelTests {
  static let newTabLabel = #"\.accessibilityLabel\([^)]*"New Tab""#
  static let incognitoAwareLabel = #"\.accessibilityLabel\(\s*incognito\s*\?\s*"New Incognito Tab"\s*:\s*"New Tab""#

  @Test func `new tab buttons on the deck and start page name incognito`() throws {
    let files = try DesignTokenGuardTests.sourceFiles().filter {
      $0.relativePath.hasPrefix("ArdiaDeck/") || $0.relativePath.hasPrefix("ArdiaStart/")
    }
    let labels = try DesignTokenGuardTests.matchCounts(Self.newTabLabel, in: files)
    let incognitoAware = try DesignTokenGuardTests.matchCounts(Self.incognitoAwareLabel, in: files)
    #expect(labels["ArdiaDeck/Views/DeckBottomBar.swift"] != nil)
    #expect(labels == incognitoAware)
  }
}
