import Foundation
import Testing
@testable import ArdiaWeb

@Suite struct LoadStartTests {
  private final class Load {}

  private enum Kind: CaseIterable { case address, backToPage, backWithinPage, page }

  private struct Entry {
    let load = Load()
    let kind: Kind
    var askedAt: Int?
    var requestedAt: Int
    var hasStarted = false

    var countsFrom: Int? { kind == .page ? askedAt : requestedAt }
    var canReplace: Bool { kind == .address || askedAt != nil }
  }

  private struct World {
    var start = LoadStart<Load>()
    var entries: [Entry] = []
    var lastStop: Int?
    var clock = 0
    var trace = ""

    func target(_ index: Int) -> URL? {
      switch entries[index].kind {
      case .backToPage, .backWithinPage: URL(string: "https://step\(index).example/")
      case .address, .page: nil
      }
    }

    func shouldStop(_ index: Int) -> Bool {
      guard let lastStop, let from = entries[index].countsFrom, from < lastStop else { return false }
      return !entries.contains { $0.canReplace && $0.countsFrom.map { $0 > lastStop } == true }
    }

    var stopIsNewest: Bool {
      guard let lastStop else { return false }
      return !entries.contains { $0.canReplace && $0.countsFrom.map { $0 > lastStop } == true }
    }

    var nextAsk: Int? { entries.firstIndex { $0.askedAt == nil && $0.kind != .backWithinPage } }

    var startable: [Int] {
      let newestStarted = entries.lastIndex(where: \.hasStarted) ?? -1
      let newestPage = entries.lastIndex { $0.kind == .page && $0.askedAt != nil }
      return entries.indices.filter {
        $0 > newestStarted && entries[$0].askedAt != nil && (entries[$0].kind != .page || $0 == newestPage)
      }
    }
  }

  private static func explore(_ world: World, actions: Int, reach: (World) -> Void = { _ in }, visit: (World, Int, Bool) -> Void) {
    reach(world)
    func step(_ name: String, _ change: (inout World) -> Void) -> World {
      var next = world
      next.clock += 1
      next.trace += name + " "
      change(&next)
      return next
    }
    if actions > 0 {
      let pageWaitsForAsk = world.entries.contains { $0.kind == .page && $0.askedAt == nil }
      for kind in Kind.allCases where kind != .address || !pageWaitsForAsk {
        let next = step("\(kind)") { world in
          world.entries.append(Entry(kind: kind, requestedAt: world.clock))
          let index = world.entries.count - 1
          if kind != .page { world.start.requested(world.entries[index].load, traversalTarget: world.target(index)) }
        }
        explore(next, actions: actions - 1, reach: reach, visit: visit)
      }
      if world.start.isWaiting {
        let next = step("stop") { world in
          _ = world.start.holdStop(isLoading: true, progress: 0)
          world.lastStop = world.clock
        }
        explore(next, actions: actions - 1, reach: reach, visit: visit)
      }
    }
    if let index = world.nextAsk {
      let next = step("ask\(index)") { world in
        world.entries[index].askedAt = world.clock
        world.start.asked(traversalTarget: world.target(index))
      }
      explore(next, actions: actions, reach: reach, visit: visit)
    }
    for index in world.startable {
      var stopped = false
      let next = step("start\(index)") { world in
        stopped = world.start.startsStopped(world.entries[index].load)
        world.entries[index].hasStarted = true
      }
      visit(world, index, stopped)
      explore(next, actions: actions, reach: reach, visit: visit)
    }
  }

  @Test("A held Stop ends exactly the loads asked for before it that nothing newer has replaced, in every order of up to four steps, when the page's own load is asked about before the next address")
  func everyOrder() {
    var starts = 0
    var wrong: [String] = []
    Self.explore(World(), actions: 4) { world, index, stopped in
      starts += 1
      if stopped != world.shouldStop(index), wrong.count < 12 { wrong.append("\(world.trace)-> start\(index) stopped=\(stopped)") }
    }
    #expect(starts > 10_000)
    #expect(wrong.isEmpty, "\(wrong.joined(separator: "\n"))")
  }

  @Test("Progress never sends a held Stop once a load newer than it has replaced it, and no Stop is forgotten before its load starts")
  func progressSparesNewerLoads() {
    var wrong: [String] = []
    Self.explore(World(), actions: 4, reach: { world in
      if world.start.stopsNewestLoad, !world.stopIsNewest, wrong.count < 12 { wrong.append("spares: \(world.trace)") }
      let owed = world.startable.contains { world.shouldStop($0) }
      if owed, !world.start.holdsStop, wrong.count < 12 { wrong.append("forgets: \(world.trace)") }
    }, visit: { _, _, _ in })
    #expect(wrong.isEmpty, "\(wrong.joined(separator: "\n"))")
  }
}
