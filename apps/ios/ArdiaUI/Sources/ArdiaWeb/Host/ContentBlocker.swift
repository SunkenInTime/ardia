#if canImport(WebKit)
import Foundation
import WebKit

public final class ContentBlocker {
  public static let defaultReadyTimeout: Duration = .seconds(1)
  private static let knownGood = #"[{"action":{"type":"block"},"trigger":{"url-filter":"ardia\\.invalid"}}]"#

  public var source: any ContentRuleSource {
    didSet {
      guard oldValue !== source else { return }
      refreshGeneration &+= 1
      isReady = source is NoContentRules
      if isReady { finishWaiters() }
    }
  }
  public var readyTimeout: Duration
  public private(set) var isReady: Bool
  private var refreshGeneration: UInt64 = 0
  private var compiled: [String: WKContentRuleList] = [:]
  private var current: [ContentRuleListSpec] = []
  private var installedOn: [ObjectIdentifier: (controller: WKUserContentController, enabled: Bool)] = [:]
  private var waiters: [UUID: CheckedContinuation<Void, Never>] = [:]

  public init(source: any ContentRuleSource = NoContentRules(), readyTimeout: Duration = defaultReadyTimeout) {
    self.source = source
    self.readyTimeout = readyTimeout
    self.isReady = source is NoContentRules
  }

  public func waitUntilReady(timeout: Duration? = nil) async {
    let limit = timeout ?? readyTimeout
    guard !isReady, limit > .zero else { return }
    let id = UUID()
    var timer: Task<Void, Never>?
    await withTaskCancellationHandler {
      await withCheckedContinuation { continuation in
        if isReady || Task.isCancelled {
          continuation.resume()
          return
        }
        waiters[id] = continuation
        timer = Task { [weak self] in
          try? await Task.sleep(for: limit)
          self?.resumeWaiter(id)
        }
      }
    } onCancel: {
      Task { @MainActor [weak self] in
        self?.resumeWaiter(id)
      }
    }
    timer?.cancel()
  }

  public func refresh(isPrivate: Bool) async {
    refreshGeneration &+= 1
    let generation = refreshGeneration
    let activeSource = source
    func isCurrent() -> Bool {
      generation == refreshGeneration && activeSource === source && !Task.isCancelled
    }
    defer {
      if isCurrent() { markReady() }
    }
    var specs = await activeSource.ruleLists(isPrivate: isPrivate)
    guard isCurrent(), let store = WKContentRuleListStore.default() else { return }
    let check = (activeSource.storePrefix ?? "") + "check-" + UUID().uuidString
    @MainActor func compiles(_ json: String) async -> Bool? {
      guard isCurrent(), json.utf8.count <= ContentRuleListSpec.longestJSON else { return nil }
      let made = try? await store.compileContentRuleList(forIdentifier: check, encodedContentRuleList: json)
      if made != nil { try? await store.removeContentRuleList(forIdentifier: check) }
      return isCurrent() ? made != nil : nil
    }
    let startsEmpty = current.isEmpty
    var failed: [String: Bool] = [:]
    var lists: [String: WKContentRuleList] = [:]
    while let spec = specs.first(where: { lists[$0.storeIdentifier] == nil && failed[$0.storeIdentifier] == nil })
      ?? specs.first(where: { failed[$0.storeIdentifier] == false })
    {
      guard isCurrent() else { return }
      if failed[spec.storeIdentifier] == false {
        failed[spec.storeIdentifier] = true
        if startsEmpty {
          install(lists, from: specs)
          activeSource.reportInstalled(Set(lists.keys))
        }
        markReady()
        guard let found = await refusedRules(in: spec.identifier, of: activeSource, compiles: compiles), isCurrent() else { continue }
        activeSource.leaveOut(refused: found.refused, untested: found.untested, in: spec.identifier)
        specs = await activeSource.ruleLists(isPrivate: isPrivate)
        lists = lists.filter { list in specs.contains { $0.storeIdentifier == list.key } }
      } else if let ready = compiled[spec.storeIdentifier] {
        lists[spec.storeIdentifier] = ready
      } else if let found = try? await store.contentRuleList(forIdentifier: spec.storeIdentifier) {
        lists[spec.storeIdentifier] = found
      } else if let json = spec.json.isEmpty ? await activeSource.json(for: spec.identifier) : spec.json,
        json.utf8.count <= ContentRuleListSpec.longestJSON,
        let made = try? await store.compileContentRuleList(forIdentifier: spec.storeIdentifier, encodedContentRuleList: json)
      {
        lists[spec.storeIdentifier] = made
      } else {
        failed[spec.storeIdentifier] = false
      }
    }
    guard isCurrent() else { return }
    if let prefix = activeSource.storePrefix, !prefix.isEmpty, let stored = await store.availableIdentifiers() {
      guard isCurrent() else { return }
      for stale in stored where stale.hasPrefix(prefix) && lists[stale] == nil {
        guard isCurrent() else { return }
        try? await store.removeContentRuleList(forIdentifier: stale)
      }
    }
    guard isCurrent() else { return }
    install(lists, from: specs)
    activeSource.finished(installed: Set(lists.keys))
  }

  private func install(_ lists: [String: WKContentRuleList], from specs: [ContentRuleListSpec]) {
    compiled = lists
    current = specs.filter { lists[$0.storeIdentifier] != nil }
    for entry in installedOn.values {
      apply(to: entry.controller, enabled: entry.enabled)
    }
  }

  private func refusedRules(in identifier: String, of source: any ContentRuleSource, compiles: @MainActor (String) async -> Bool?) async -> (refused: [String], untested: [String])? {
    guard await compiles(Self.knownGood) == true,
      let found = await source.refusedRules(in: identifier, compiles: compiles), !found.refused.isEmpty,
      await compiles(Self.knownGood) == true
    else { return nil }
    return found
  }

  private func resumeWaiter(_ id: UUID) {
    waiters.removeValue(forKey: id)?.resume()
  }

  private func markReady() {
    guard !isReady else { return }
    isReady = true
    finishWaiters()
  }

  private func finishWaiters() {
    let pending = waiters
    waiters.removeAll()
    for continuation in pending.values {
      continuation.resume()
    }
  }

  public func prepare(_ controller: WKUserContentController, forHost host: String?, isPrivate: Bool) {
    let enabled = source.blockersEnabled(forHost: host, isPrivate: isPrivate)
    let key = ObjectIdentifier(controller)
    if let entry = installedOn[key], entry.enabled == enabled { return }
    installedOn[key] = (controller, enabled)
    apply(to: controller, enabled: enabled)
  }

  public func forget(_ controller: WKUserContentController) {
    installedOn[ObjectIdentifier(controller)] = nil
  }

  func installedRuleIdentifiers(on controller: WKUserContentController) -> [String] {
    guard let entry = installedOn[ObjectIdentifier(controller)], entry.enabled else { return [] }
    return current.map(\.storeIdentifier)
  }

  private func apply(to controller: WKUserContentController, enabled: Bool) {
    controller.removeAllContentRuleLists()
    guard enabled else { return }
    for spec in current {
      if let list = compiled[spec.storeIdentifier] { controller.add(list) }
    }
  }
}
#endif
