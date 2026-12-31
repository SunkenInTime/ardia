#if canImport(WebKit)
import Foundation
import Testing
import WebKit
@testable import ArdiaWeb

private final class RefusingRuleSource: ContentRuleSource {
  static let bad = #"{"trigger":{"url-filter":"("},"action":{"type":"block"}}"#

  let storePrefix: String? = "refused-\(UUID().uuidString)-"
  var rules: [String]
  var version = 1
  var others: [ContentRuleListSpec] = []
  var whileSearching: () async -> Void = {}
  private(set) var leftOut: [[String]] = []
  private(set) var partial: [Set<String>] = []
  private(set) var installed: [Set<String>] = []

  init(rules: [String]) {
    self.rules = rules
  }

  static func good(_ name: String) -> String {
    #"{"trigger":{"url-filter":"\#(name)"},"action":{"type":"block"}}"#
  }

  func ruleLists(isPrivate: Bool) async -> [ContentRuleListSpec] {
    let json = "[" + rules.joined(separator: ",") + "]"
    return [ContentRuleListSpec(identifier: (storePrefix ?? "") + "list", version: String(version), json: json)].compactMap { $0 } + others
  }

  func refusedRules(in identifier: String, compiles: @MainActor (String) async -> Bool?) async -> (refused: [String], untested: [String])? {
    await whileSearching()
    var refused: [String] = []
    for rule in rules {
      guard let compiled = await compiles("[\(rule)]") else { return nil }
      if !compiled { refused.append(rule) }
    }
    return (refused, [])
  }

  func leaveOut(refused: [String], untested: [String], in identifier: String) {
    leftOut.append(refused)
    rules.removeAll { refused.contains($0) }
    version += 1
  }

  func reportInstalled(_ installed: Set<String>) {
    partial.append(installed)
  }

  func finished(installed: Set<String>) {
    self.installed.append(installed)
  }

  func blockersEnabled(forHost host: String?, isPrivate: Bool) -> Bool { true }

  func stored() async -> [String] {
    let all = await WKContentRuleListStore.default()?.availableIdentifiers() ?? []
    return all.filter { $0.hasPrefix(storePrefix ?? "") }
  }

  func removeStored() async {
    for identifier in await stored() {
      try? await WKContentRuleListStore.default()?.removeContentRuleList(forIdentifier: identifier)
    }
  }
}

@Suite(.serialized) struct RefusedRulesTests {
  @Test func oneRefusedRuleLeavesTheRestOfItsGroupInstalled() async throws {
    let source = RefusingRuleSource(rules: [RefusingRuleSource.good("one"), RefusingRuleSource.bad, RefusingRuleSource.good("two")])
    let blocker = ContentBlocker(source: source)
    let controller = WKUserContentController()
    blocker.prepare(controller, forHost: "example.test", isPrivate: false)

    await blocker.refresh(isPrivate: false)

    let expected = try #require(await source.ruleLists(isPrivate: false).first).storeIdentifier
    #expect(source.leftOut == [[RefusingRuleSource.bad]])
    #expect(blocker.installedRuleIdentifiers(on: controller) == [expected])
    #expect(source.installed == [[expected]])
    #expect(await source.stored() == [expected])
    #expect(blocker.isReady)
    await source.removeStored()
  }

  @Test func healthyGroupsBlockAndPagesLoadWhileASearchIsRunning() async throws {
    let source = RefusingRuleSource(rules: [RefusingRuleSource.good("one"), RefusingRuleSource.bad])
    let healthy = try #require(
      ContentRuleListSpec(identifier: (source.storePrefix ?? "") + "healthy", version: "1", json: "[" + RefusingRuleSource.good("two") + "]"))
    source.others = [healthy]
    let blocker = ContentBlocker(source: source, readyTimeout: .seconds(30))
    let controller = WKUserContentController()
    blocker.prepare(controller, forHost: "example.test", isPrivate: false)
    var duringSearch: [String] = []
    source.whileSearching = { [weak blocker, weak source] in
      await blocker?.waitUntilReady()
      #expect(blocker?.isReady == true)
      #expect(source?.partial == [[healthy.storeIdentifier]])
      #expect(source?.installed.isEmpty == true)
      duringSearch = blocker?.installedRuleIdentifiers(on: controller) ?? []
    }

    await blocker.refresh(isPrivate: false)

    let expected = await source.ruleLists(isPrivate: false).map(\.storeIdentifier)
    #expect(duringSearch == [healthy.storeIdentifier])
    #expect(expected.count == 2)
    #expect(source.installed == [Set(expected)])
    #expect(blocker.installedRuleIdentifiers(on: controller) == expected)
    await source.removeStored()
  }

  @Test func aSearchOvertakenByANewerRefreshChangesNothing() async throws {
    let source = RefusingRuleSource(rules: [RefusingRuleSource.good("old"), RefusingRuleSource.bad])
    let blocker = ContentBlocker(source: source)
    let controller = WKUserContentController()
    blocker.prepare(controller, forHost: "example.test", isPrivate: false)
    source.whileSearching = { [weak source, weak blocker] in
      source?.rules = [RefusingRuleSource.good("new")]
      source?.version = 9
      await blocker?.refresh(isPrivate: false)
    }

    await blocker.refresh(isPrivate: false)

    let expected = try #require(await source.ruleLists(isPrivate: false).first).storeIdentifier
    #expect(source.leftOut.isEmpty)
    #expect(blocker.installedRuleIdentifiers(on: controller) == [expected])
    #expect(source.installed == [[expected]])
    #expect(await source.stored() == [expected])
    await source.removeStored()
  }
}
#endif
