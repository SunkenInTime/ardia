import Testing
@testable import ArdiaWeb

@Suite struct StoppedLoadTests {
  enum Event: CaseIterable {
    case started, progressFilled, stopStillLoading, stopEnded, loadAsked, settled
  }

  static func expected(_ history: [Event]) -> (dropped: Bool, owes: Bool) {
    guard let start = history.lastIndex(of: .started) else { return (false, false) }
    let load = Array(history[(start + 1)...])
    let filled = load.firstIndex(of: .progressFilled) ?? load.count
    let lost = load.indices.first { $0 > filled && load[$0] == .stopStillLoading }
    let isOver = load.indices.contains { load[$0] == .settled || (load[$0] == .stopEnded && $0 < lost ?? load.count) }
    let asked = load.lastIndex(of: .loadAsked) ?? 0
    let owes = filled < load.count && lost == nil && load.indices.contains { $0 >= asked && $0 < filled && load[$0] == .stopStillLoading }
    return (!isOver && lost != nil, !isOver && owes)
  }

  static func walk(_ load: StoppedLoad, _ history: [Event], left: Int, seen: inout Int) {
    seen += 1
    let (dropped, owes) = expected(history)
    if load.isDropped != dropped || load.owesStop != owes { Issue.record("wrong after \(history)") }
    guard left > 0 else { return }
    for event in Event.allCases {
      var next = load
      let isRight = switch event {
      case .started: next.started() == load.isDropped
      case .progressFilled: next.progressFilled() == next.owesStop
      case .loadAsked: asksForLoad(&next) == load.isDropped && !next.owesStop
      case .settled: next.settled() == load.isDropped && next == StoppedLoad()
      case .stopStillLoading, .stopEnded: stop(&next, stillLoading: event == .stopStillLoading) == (next.isDropped && !load.isDropped)
      }
      if !isRight { Issue.record("wrong answer to \(event) after \(history)") }
      walk(next, history + [event], left: left - 1, seen: &seen)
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

  @Test func `every order of events ends only a stopped load whose old process let go`() {
    var seen = 0
    Self.walk(StoppedLoad(), [], left: 6, seen: &seen)
    #expect(seen == 55_987)
  }
}
