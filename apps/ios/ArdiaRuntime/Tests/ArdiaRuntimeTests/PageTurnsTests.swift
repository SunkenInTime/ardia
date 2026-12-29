import Testing

@Suite("Suites that load pages take turns", .timeLimit(.minutes(1)))
struct PageTurnsTests {
  enum Step: Equatable {
    case pagesCome, clearingComes, leaves(Int)
  }

  final class Walk {
    let slots: Int
    let turns: PageTurns
    var isAlone: [Bool] = []
    var started: [Int] = []
    var running: [Int] = []
    var clearedTooSoon = false

    init(slots: Int) {
      self.slots = slots
      turns = PageTurns(slots: slots)
    }

    func take(_ step: Step) {
      switch step {
      case .pagesCome, .clearingComes:
        let number = isAlone.count
        isAlone.append(step == .clearingComes)
        turns.enter(alone: isAlone[number]) { [self] in
          if isAlone[number], waiting(alone: false) != nil { clearedTooSoon = true }
          started.append(number)
          running.append(number)
        }
      case .leaves(let place):
        turns.leave(alone: isAlone[running.remove(at: place)])
      }
    }

    func waiting(alone: Bool) -> Int? {
      isAlone.indices.first { isAlone[$0] == alone && !started.contains($0) }
    }

    var problem: String? {
      let clearing = running.contains { isAlone[$0] }
      for alone in [false, true] {
        let turns = started.filter { isAlone[$0] == alone }
        if turns != isAlone.indices.filter({ isAlone[$0] == alone }).prefix(turns.count).map(\.self) { return "started out of order: \(started)" }
      }
      if clearedTooSoon { return "clearing started while pages were waiting: \(started)" }
      if running.count > (clearing ? 1 : slots) { return "too many at once: \(running)" }
      guard let next = waiting(alone: false) ?? waiting(alone: true) else { return nil }
      let fits = isAlone[next] ? running.isEmpty : !clearing && running.count < slots
      return fits ? "\(next) waits although it fits" : nil
    }
  }

  @Test("Every order of coming and leaving keeps clearing alone and after waiting pages, the slots full and both queues in order", arguments: 1...4)
  func everyOrder(slots: Int) {
    var walks: [[Step]] = [[]], tried = 0
    for _ in 0..<6 {
      var longer: [[Step]] = []
      for steps in walks {
        let before = Walk(slots: slots)
        steps.forEach(before.take)
        for next in [.pagesCome, .clearingComes] + before.running.indices.map(Step.leaves) {
          let walk = Walk(slots: slots)
          var problem: String?
          for step in steps + [next] where problem == nil {
            walk.take(step)
            problem = walk.problem
          }
          while problem == nil, !walk.running.isEmpty {
            walk.take(.leaves(0))
            problem = walk.problem
          }
          if problem == nil, walk.started.count != walk.isAlone.count { problem = "somebody never started" }
          if let problem {
            Issue.record("\(steps + [next]): \(problem)")
            return
          }
          tried += 1
          longer.append(steps + [next])
        }
      }
      walks = longer
    }
    #expect(tried > 300)
  }

  @Test("A suite runs inside its turn and gives it back, also when it fails", arguments: [false, true], [false, true])
  func holdGivesBack(alone: Bool, fails: Bool) async {
    let turns = PageTurns(slots: 2)
    var failed = false
    do {
      try await turns.hold(alone: alone) {
        await MainActor.run {
          var isFree = false
          turns.enter(alone: true) { isFree = true }
          #expect(!isFree)
        }
        if fails { throw CancellationError() }
      }
    } catch {
      failed = true
    }
    #expect(failed == fails)
    turns.leave(alone: true)
    var isFree = false
    turns.enter(alone: true) { isFree = true }
    #expect(isFree)
  }
}
