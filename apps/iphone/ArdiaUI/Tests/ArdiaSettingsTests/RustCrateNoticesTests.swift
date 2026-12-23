import Testing
@testable import ArdiaSettings

@Suite struct RustCrateNoticesTests {
  @Test func phononNoticesCoverItsCratesWithEveryText() throws {
    let notices = try RustCrateNotices.phonon.get()
    #expect(Set(notices.crates.map(\.name)).isSuperset(of: ["ptts", "tokenizers", "std"]))
    #expect(Set(notices.crates.map(\.id)).count == notices.crates.count)
    for crate in notices.crates {
      #expect(!crate.texts.isEmpty && notices.texts(for: crate).count == crate.texts.count, "\(crate.id)")
    }
  }
}
