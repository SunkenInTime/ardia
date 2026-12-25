nonisolated struct StoppedLoad: Hashable, Sendable {
  private enum Stage: Hashable, Sendable {
    case idle, provisional, handedOver, dropped
  }

  private var stage = Stage.idle
  private var isStopped = false

  var isDropped: Bool { stage == .dropped }
  var owesStop: Bool { stage == .handedOver && isStopped }

  mutating func started() -> Bool {
    let wasDropped = settled()
    stage = .provisional
    return wasDropped
  }

  mutating func progressFilled() -> Bool {
    if stage == .provisional { stage = .handedOver }
    return owesStop
  }

  mutating func loadAsked() {
    isStopped = false
  }

  mutating func stopPressed() {
    isStopped = stage != .idle
  }

  mutating func stopSent(stillLoading: Bool) -> Bool {
    if !stillLoading, !isDropped { settled() }
    guard stillLoading, owesStop else { return false }
    stage = .dropped
    return true
  }

  @discardableResult
  mutating func settled() -> Bool {
    let wasDropped = isDropped
    self = StoppedLoad()
    return wasDropped
  }
}
