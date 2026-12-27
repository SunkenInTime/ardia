nonisolated struct LostStep: Hashable, Sendable {
  enum Stage: Hashable, Sendable {
    case idle, allowed, started, answered, arrived
  }

  private(set) var stage = Stage.idle
  private var isSecondTry = false

  mutating func allowed() {
    stage = isSecondTry ? .idle : .allowed
    isSecondTry = false
  }

  mutating func started() {
    if stage == .allowed { stage = .started }
  }

  mutating func answered() {
    if stage == .started { stage = .answered }
  }

  mutating func progressed(to progress: Double) {
    if stage == .answered, progress > progressBeforeLoadStarts { stage = .arrived }
  }

  mutating func ended() {
    stage = .idle
  }

  mutating func triesAgain() {
    stage = .idle
    isSecondTry = true
  }

  mutating func replaced() {
    self = LostStep()
  }
}
