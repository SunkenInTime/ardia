import Testing
@testable import ArdiaWeb

@Suite struct LostStepTests {
  enum Event: CaseIterable { case allowed, started, answered, noData, data, ended, triesAgain, replaced }

  static func apply(_ event: Event, to step: inout LostStep) {
    switch event {
    case .allowed: step.allowed()
    case .started: step.started()
    case .answered: step.answered()
    case .noData: step.progressed(to: progressBeforeLoadStarts)
    case .data: step.progressed(to: 0.5)
    case .ended: step.ended()
    case .triesAgain: step.triesAgain()
    case .replaced: step.replaced()
    }
  }

  static func wanted(after events: [Event]) -> LostStep.Stage {
    guard let from = events.lastIndex(of: .allowed) else { return .idle }
    let earlier = events[..<from], later = events[(from + 1)...]
    let isSecondTry = earlier.last { [.allowed, .triesAgain, .replaced].contains($0) } == .triesAgain
    if isSecondTry || later.contains(where: { [.ended, .triesAgain, .replaced].contains($0) }) { return .idle }
    guard let start = later.firstIndex(of: .started) else { return .allowed }
    guard let answer = later[start...].firstIndex(of: .answered) else { return .started }
    return later[answer...].contains(.data) ? .arrived : .answered
  }

  @Test("In every order of events, a step counts as lost only between its approval or its data and its end, and once")
  func everyOrder() {
    var orders: [[Event]] = [[]]
    for _ in 0..<5 {
      orders = orders.flatMap { order in Event.allCases.map { order + [$0] } }
      for order in orders {
        var step = LostStep()
        for event in order { Self.apply(event, to: &step) }
        if step.stage != Self.wanted(after: order) { Issue.record("\(order): \(step.stage)") }
      }
    }
    #expect(orders.count == 32_768)
  }
}
