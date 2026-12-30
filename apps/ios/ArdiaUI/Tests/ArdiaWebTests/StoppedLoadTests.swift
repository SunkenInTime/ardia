import Foundation
import Testing
@testable import ArdiaWeb

@Suite struct StoppedLoadTests {
  enum Event: CaseIterable {
    case started, progressFilled, stopStillLoading, stopEnded, loadAsked, settled, committed, finished, finishedStillLoading

    static let beforeCommit: [Event] = [.started, .progressFilled, .stopStillLoading, .stopEnded, .loadAsked, .settled]
  }

  struct Seen {
    var dropped = false
    var owes = false
    var arriving = false
    var showsCommitted = false
    var useCurrentItem = false
  }

  static func expected(_ history: [Event]) -> Seen {
    let start = history.lastIndex(of: .started)
    let load = Array(history[(start.map { $0 + 1 } ?? 0)...])
    if let commit = load.lastIndex(of: .committed) { return expected(load, from: commit + 1) }
    guard start != nil else { return Seen() }
    let filled = load.firstIndex(of: .progressFilled) ?? load.count
    let lost = load.indices.first { $0 > filled && load[$0] == .stopStillLoading }
    let isOver = load.indices.contains { load[$0] == .settled || (load[$0] == .stopEnded && $0 < lost ?? load.count) }
    let asked = load.lastIndex(of: .loadAsked) ?? 0
    let owes = filled < load.count && lost == nil && load.indices.contains { $0 >= asked && $0 < filled && load[$0] == .stopStillLoading }
    let dropped = !isOver && lost != nil
    return Seen(dropped: dropped, owes: !isOver && owes, showsCommitted: dropped, useCurrentItem: dropped)
  }

  static func expected(_ load: [Event], from commit: Int) -> Seen {
    let end = load[commit...].firstIndex { [.finished, .finishedStillLoading, .stopEnded, .settled].contains($0) } ?? load.count
    let isNewerAsked = load[..<end].last { [.loadAsked, .stopStillLoading, .stopEnded, .settled].contains($0) } == .loadAsked
    guard end < load.count else { return Seen(arriving: true, showsCommitted: !isNewerAsked) }
    let isLeftover = load[end] == .finishedStillLoading && !isNewerAsked && !load[end...].contains(.settled)
    return Seen(dropped: isLeftover, showsCommitted: isLeftover)
  }

  static func walk(_ load: StoppedLoad, _ history: [Event], of events: [Event], left: Int, seen: inout Int) {
    seen += 1
    let now = expected(history)
    if load.isDropped != now.dropped || load.owesStop != now.owes || load.showsCommitted != now.showsCommitted { Issue.record("wrong after \(history)") }
    let state = Data([0, 1, 255])
    let saved = load.savedState(state)
    let restored = StoppedLoad.restoration(of: saved)
    if restored.state != state || restored.useCurrentItem != now.useCurrentItem || (!now.useCurrentItem && saved != state) {
      Issue.record("wrong session after \(history)")
    }
    guard left > 0 else { return }
    for event in events {
      var next = load
      let isRight = switch event {
      case .started: next.started() == (now.dropped || now.arriving)
      case .progressFilled: next.progressFilled() == next.owesStop
      case .loadAsked: asksForLoad(&next) == load.isDropped && !next.owesStop
      case .settled: next.settled() == load.isDropped && next == StoppedLoad()
      case .committed: next.committed() == load.isDropped
      case .finished, .finishedStillLoading: next.finished(stillLoading: event == .finishedStillLoading) == (next.isDropped && !load.isDropped)
      case .stopStillLoading, .stopEnded: stop(&next, stillLoading: event == .stopStillLoading) == (next.isDropped && !load.isDropped)
      }
      if !isRight { Issue.record("wrong answer to \(event) after \(history)") }
      walk(next, history + [event], of: events, left: left - 1, seen: &seen)
    }
  }

  static func asksForLoad(_ load: inout StoppedLoad) -> Bool {
    load.loadAsked()
    return load.isDropped
  }

  static func stop(_ load: inout StoppedLoad, stillLoading: Bool) -> Bool {
    load.stopPressed()
    return load.stopSent(stillLoading: stillLoading)
  }

  @Test func `every order of events ends only a load WebKit let go`() {
    var seen = 0
    Self.walk(StoppedLoad(), [], of: Event.beforeCommit, left: 6, seen: &seen)
    #expect(seen == 55_987)
    seen = 0
    Self.walk(StoppedLoad(), [], of: Event.allCases, left: 5, seen: &seen)
    #expect(seen == 66_430)
  }
}
