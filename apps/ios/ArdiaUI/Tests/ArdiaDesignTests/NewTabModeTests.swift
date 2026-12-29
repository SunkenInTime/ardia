import Foundation
import Testing

nonisolated struct NewTabModeTests {
  static let newTabActionPattern = #"\bnewTab:\s*\{[^{}]*\}"#
  static let pageModeNewTabPattern = #"\bnewTab:\s*\{[^{}]*\bisPrivate\b[^{}]*\}"#

  @Test func `new tab never follows the mode of the page`() throws {
    let files = try DesignTokenGuardTests.sourceFiles()
    let actions = try DesignTokenGuardTests.matchCounts(Self.newTabActionPattern, in: files)
    #expect(actions["ArdiaBrowsing/BrowsingRoot.swift"] == 1, "Point newTabActionPattern at the page bar's New Tab action")
    let offenders = try DesignTokenGuardTests.matchCounts(Self.pageModeNewTabPattern, in: files)
    #expect(offenders.isEmpty, "New Tab must open a regular search in: \(offenders.keys.sorted().joined(separator: ", "))")
  }
}
