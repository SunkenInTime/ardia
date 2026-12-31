import ArdiaShell
import CryptoKit
import Foundation
import Testing
import WebKit
@testable import ArdiaRuntime
@testable import ArdiaWeb

@Suite("Rules WebKit refuses", .serialized, .clearsRuleStore, .timeLimit(.minutes(5)))
struct RefusedRulesTests {
  static func rule(_ kind: String, _ filter: String) -> String {
    #"{"action":{"type":"\#(kind)"},"trigger":{"url-filter":"\#(filter)"}}"#
  }

  static func writeRules(_ lines: [String], id: String, in folder: URL) throws {
    let text = Data((lines.joined(separator: "\n") + "\n").utf8)
    let packed = try (text as NSData).compressed(using: .zlib) as Data
    try packed.write(to: folder.appending(path: id + ".rules"))
  }

  @Test("Every partial installation counts a shared exception once for its owner")
  func partialCounts() throws {
    let manifest = ContentRulesManifest(
      signature: "test", system: "test", refused: [], leftOut: ["ads": 1], exceptions: ["unbreak": 1],
      chunks: [
        .init(listId: "ads", identifier: "ads", version: "1", ruleCount: 4, ownRuleCount: 2),
        .init(listId: "unbreak", identifier: "network", version: "1", ruleCount: 3, ownRuleCount: 1),
        .init(listId: "unbreak", identifier: "cosmetic", version: "1", ruleCount: 1, ownRuleCount: 1),
      ])
    let cached = try JSONDecoder().decode(ContentRulesManifest.self, from: JSONEncoder().encode(manifest))
    for mask in 0..<8 {
      var installed: Set<String> = []
      if mask & 1 != 0 { installed.insert("ads-1") }
      if mask & 2 != 0 { installed.insert("network-1") }
      if mask & 4 != 0 { installed.insert("cosmetic-1") }
      let counts = cached.counts(installed: installed)
      let ads: UInt64 = mask & 1 != 0 ? 2 : 0
      let unbreak: UInt64 = (mask & 2 != 0 ? 1 : 0) + (mask & 4 != 0 ? 1 : 0) + (mask & 3 != 0 ? 1 : 0)
      #expect(counts["ads"] == ContentRulesManifest.Counts(active: ads, skipped: 3 - ads))
      #expect(counts["unbreak"] == ContentRulesManifest.Counts(active: unbreak, skipped: 3 - unbreak))
    }
  }

  @Test("A refresh that a newer one has overtaken keeps the rules the newer one left out")
  func overtakenRefresh() async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let folder = scratch.root.appending(path: "ContentRules", directoryHint: .isDirectory)
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    let unchecked = Self.rule("block", "two")
    try Self.writeRules(["b1\t" + Self.rule("block", "one"), "b1\t" + unchecked], id: "ads", in: folder)
    let path = folder.path(percentEncoded: false)
    let before = [CoreFilterList(id: "ads", source: .bundled)]
    let after = before + [CoreFilterList(id: "mine", source: .filters(text: "||ads.example^\n"))]

    let (runtime, _) = await scratch.openRuntime()
    let (overtaken, newest) = (runtime.nextRulesTurn(), runtime.nextRulesTurn())
    _ = try await runtime.contentRules(bundledDir: path, lists: after, turn: newest)
    let hash = SHA256.hash(data: Data(unchecked.utf8)).prefix(16).map { String(format: "%02x", $0) }.joined()
    runtime.leaveOut(refused: [], untested: [hash], of: "ads")
    _ = try await runtime.contentRules(bundledDir: path, lists: before, turn: overtaken)
    let rebuilt = try #require(try await runtime.contentRules(bundledDir: path, lists: after) as? LiveContentRules)
    #expect(rebuilt.manifest.leftOut == ["ads": 1])
    await runtime.close()
  }

  @Test("A refused rule is left out alone, counted for its list and remembered at the next launch")
  func oneRefusedRule() async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let folder = scratch.root.appending(path: "ContentRules", directoryHint: .isDirectory)
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    try Self.writeRules(
      ["b1\t" + Self.rule("block", "one"), "b1\t" + Self.rule("block", "("), "b1\t" + Self.rule("block", "two")], id: "ads", in: folder)
    try Self.writeRules(["a1\t" + Self.rule("ignore-previous-rules", "("), "b1\t" + Self.rule("block", "three")], id: "unbreak", in: folder)
    let lists = [CoreFilterList(id: "ads", source: .bundled), CoreFilterList(id: "unbreak", source: .bundled)]

    let (runtime, _) = await scratch.openRuntime()
    let source = LiveContentRuleSource(runtime: runtime, bundledDirectory: folder, lists: { lists }, exemptHosts: { [] })
    let blocker = ContentBlocker(source: source)
    let controller = WKUserContentController()
    blocker.prepare(controller, forHost: "example.test", isPrivate: false)
    await blocker.refresh(isPrivate: false)
    let installed = blocker.installedRuleIdentifiers(on: controller)
    #expect(installed.count == 2)
    #expect(source.ruleCount(for: "ads") == 2)
    #expect(source.leftOutCount(for: "ads") == 1)
    #expect(source.ruleCount(for: "unbreak") == 1)
    #expect(source.leftOutCount(for: "unbreak") == 1)
    await runtime.close()

    let (relaunched, _) = await scratch.openRuntime()
    let path = folder.path(percentEncoded: false)
    let saved = try #require(try await relaunched.contentRules(bundledDir: path, lists: lists) as? LiveContentRules)
    #expect(saved.chunks().map { $0.identifier + "-" + $0.version } == installed)
    #expect(saved.chunks().allSatisfy { saved.json(identifier: $0.identifier) == nil })
    #expect(saved.manifest.leftOut == ["ads": 1, "unbreak": 1])

    let more = lists + [CoreFilterList(id: "mine", source: .filters(text: "||ads.example^\n"))]
    let edited = try #require(try await relaunched.contentRules(bundledDir: path, lists: more) as? LiveContentRules)
    #expect(edited.manifest.leftOut == ["ads": 1, "unbreak": 1])
    #expect(Set(installed).isSubset(of: edited.chunks().map { $0.identifier + "-" + $0.version }))
    await relaunched.close()
    for identifier in installed {
      try? await WKContentRuleListStore.default()?.removeContentRuleList(forIdentifier: identifier)
    }
  }
}
