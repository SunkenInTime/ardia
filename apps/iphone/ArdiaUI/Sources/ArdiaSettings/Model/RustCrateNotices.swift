import Foundation

nonisolated struct RustCrateNotices: Decodable, Sendable {
  struct Crate: Decodable, Hashable, Sendable, Identifiable {
    let name: String
    let version: String
    let license: String
    let source: String
    let texts: [Int]

    var id: String { "\(name) \(version)" }
  }

  struct LicenseText: Decodable, Hashable, Sendable {
    let file: String
    let text: String
  }

  let crates: [Crate]
  let texts: [LicenseText]

  static let phonon = Result { try RustCrateNotices(resource: "PhononCrateNotices", bundle: .module) }

  init(resource: String, bundle: Bundle) throws {
    guard let url = bundle.url(forResource: resource, withExtension: "json") else {
      throw CocoaError(.fileNoSuchFile)
    }
    self = try JSONDecoder().decode(RustCrateNotices.self, from: Data(contentsOf: url))
  }

  func texts(for crate: Crate) -> [LicenseText] {
    crate.texts.compactMap { texts.indices.contains($0 - 1) ? texts[$0 - 1] : nil }
  }
}
