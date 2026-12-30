nonisolated struct StoppedLoad: Hashable, Sendable {
  private enum Stage: Hashable, Sendable {
    case idle, provisional, handedOver, committed, dropped
  }

  private var stage = Stage.idle
  private var isStopped = false
  private var isNewerAsked = false

  var isDropped: Bool { stage == .dropped }
  var showsCommitted: Bool { isDropped || (stage == .committed && !isNewerAsked) }
  var owesStop: Bool { stage == .handedOver && isStopped }

  mutating func started() -> Bool {
    let hadCommitted = isDropped || stage == .committed
    settled()
    stage = .provisional
    return hadCommitted
  }

  mutating func committed() -> Bool {
    defer { stage = .committed }
    return isDropped
  }

  mutating func finished(stillLoading: Bool) -> Bool {
    guard stage == .committed else { return false }
    stage = stillLoading && !isNewerAsked ? .dropped : .idle
    return isDropped
  }

  mutating func progressFilled() -> Bool {
    if stage == .provisional { stage = .handedOver }
    return owesStop
  }

  mutating func loadAsked() {
    isStopped = false
    isNewerAsked = true
  }

  mutating func stopPressed() {
    isStopped = stage != .idle
    isNewerAsked = false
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
