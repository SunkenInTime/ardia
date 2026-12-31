import ArdiaDesign
import ArdiaShell
import ArdiaWeb
import Foundation
import Observation
import os

@Observable
public final class LiveContentRuleSource: ContentRuleSource {
  static let myFiltersId = "my-filters"
  private static let log = Logger(subsystem: AppIdentity.current.bundleRoot, category: "blocker")

  private let runtime: CoreRuntime
  private let bundledDirectory: URL?
  private let lists: () async -> [CoreFilterList]
  private let exemptHosts: () -> [String]
  private var rules: LiveContentRules?
  private var installedCounts: [String: ContentRulesManifest.Counts]?
  @ObservationIgnored private var newestCall: UInt64 = 0

  init(runtime: CoreRuntime, bundledDirectory: URL?, lists: @escaping () async -> [CoreFilterList], exemptHosts: @escaping () -> [String]) {
    self.runtime = runtime
    self.bundledDirectory = bundledDirectory
    self.lists = lists
    self.exemptHosts = exemptHosts
  }

  public var storePrefix: String? { rules?.prefix }

  public func ruleLists(isPrivate: Bool) async -> [ContentRuleListSpec] {
    newestCall &+= 1
    let call = newestCall
    guard await runtime.openedClient() != nil else {
      if call == newestCall { rules = nil }
      return []
    }
    let wanted = await lists()
    guard call == newestCall else { return [] }
    guard !wanted.isEmpty else {
      rules = nil
      return []
    }
    do {
      let made = try await runtime.contentRules(
        bundledDir: bundledDirectory?.path(percentEncoded: false), lists: wanted, turn: runtime.nextRulesTurn())
      guard call == newestCall else { return [] }
      if made !== rules { rules = made }
    } catch {
      if call == newestCall { rules = nil }
      return []
    }
    return (rules?.chunks() ?? []).compactMap { ContentRuleListSpec(identifier: $0.identifier, version: $0.version, json: "") }
  }

  public func json(for identifier: String) async -> String? {
    rules?.json(identifier: identifier)
  }

  public func refusedRules(in identifier: String, compiles: @MainActor (String) async -> Bool?) async -> (refused: [String], untested: [String])? {
    await rules?.refused(in: identifier, compiles: compiles)
  }

  public func leaveOut(refused: [String], untested: [String], in identifier: String) {
    guard let chunk = rules?.chunks().first(where: { $0.identifier == identifier }) else { return }
    runtime.leaveOut(refused: refused, untested: untested, of: chunk.listId)
  }

  public func reportInstalled(_ installed: Set<String>) {
    let counts = rules?.manifest.counts(installed: installed) ?? [:]
    if installedCounts != counts { installedCounts = counts }
  }

  public func finished(installed: Set<String>) {
    reportInstalled(installed)
    for (id, counts) in installedCounts ?? [:] where counts.skipped > 0 {
      Self.log.notice("\(counts.skipped, privacy: .public) rules of \(id, privacy: .public) are left out")
    }
  }

  public func blockersEnabled(forHost host: String?, isPrivate: Bool) -> Bool {
    guard let host, !host.isEmpty else { return true }
    return SiteBlockers(host: host, trustedHosts: exemptHosts()).enabled
  }

  private var counts: [String: ContentRulesManifest.Counts] {
    installedCounts ?? rules?.manifest.counts(installed: nil) ?? [:]
  }

  func ruleCount(for listId: String) -> Int? {
    guard let active = counts[listId]?.active, active > 0 else { return nil }
    return Int(clamping: active)
  }

  func leftOutCount(for listId: String) -> Int {
    Int(clamping: counts[listId]?.skipped ?? 0)
  }
}
