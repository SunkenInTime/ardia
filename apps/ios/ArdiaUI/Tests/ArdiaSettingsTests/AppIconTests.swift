import Foundation
import Testing
@testable import ArdiaSettings

@Suite struct AppIconTests {
  nonisolated static let icons = AppIcon.Style.allCases.flatMap(AppIcon.choices(in:))
  private let catalog = URL(filePath: #filePath)
    .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
    .appending(path: "App/Assets.xcassets")

  @Test(arguments: icons)
  func alternateNameRoundTrips(icon: AppIcon) {
    #expect(AppIcon(alternateName: icon.alternateName) == icon)
  }

  @Test func onlyThePaintedDefaultIsThePrimaryIcon() {
    #expect(Self.icons.filter { $0.alternateName == nil } == [.standard])
    #expect(AppIcon(.standard, style: .minimal).alternateName == "AppIcon-default-flat")
    #expect(AppIcon(alternateName: "AppIcon-plum-flat") == AppIcon(.plum, style: .minimal))
  }

  @Test(arguments: [
    nil, "", "AppIcon-", "AppIcon-sunset", "plum", "AppIcon-plum-flat-flat",
    "AppIcon-tinted-sunset", "AppIcon-tinted-blue-flat",
  ])
  func unknownNamesFallBackToTheStandardIcon(name: String?) {
    #expect(AppIcon(alternateName: name) == .standard)
  }

  @Test func inheritedTintsAllowChoosingPlainDefault() throws {
    let entries = try FileManager.default.contentsOfDirectory(atPath: catalog.path)
    let tints = entries.filter { $0.hasPrefix("AppIcon-tinted-") && $0.hasSuffix(".appiconset") }
    try #require(!tints.isEmpty)
    for entry in tints {
      let name = String(entry.dropLast(".appiconset".count))
      var icon = AppIcon(alternateName: name)
      #expect(icon != .standard)
      #expect(icon.alternateName == name)
      #expect(icon.previewName == AppIcon.standard.previewName)
      #expect(!Self.icons.contains { $0.id == icon.id })
      icon.style = .minimal
      #expect(icon == AppIcon(.standard, style: .minimal))
      icon.style = .paint
      #expect(icon == .standard)
    }
  }

  @Test func everyChoiceHasItsIconAndPreviewInTheAppCatalog() throws {
    try #require(FileManager.default.fileExists(atPath: catalog.path))
    for icon in Self.icons {
      if let name = icon.alternateName {
        #expect(FileManager.default.fileExists(atPath: catalog.appending(path: "\(name).appiconset/Contents.json").path), "\(name)")
      }
      #expect(FileManager.default.fileExists(atPath: catalog.appending(path: "\(icon.previewName).imageset/Contents.json").path), "\(icon.previewName)")
    }
  }

  @Test func summaryNamesTheStyleOnlyWhenMinimal() {
    #expect(AppIcon(.plum).summary == "Plum")
    #expect(AppIcon(.plum, style: .minimal).summary == "Plum, Minimal")
  }
}
