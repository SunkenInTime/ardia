nonisolated struct MorphMachine: Equatable {
  enum Phase: Equatable {
    case opening
    case open
    case closing
    case departing
    case gone
  }

  enum Effect: Equatable {
    case expand
    case fold
    case depart
    case handBack
    case none
  }

  private(set) var phase = Phase.opening
  private(set) var generation = 0

  var target: Double {
    switch phase {
    case .opening, .open: 1
    case .closing, .departing, .gone: 0
    }
  }

  var isFolding: Bool { phase == .closing }
  var isLive: Bool { phase == .opening || phase == .open }
  var tracksLayout: Bool { phase == .open || (phase == .opening && generation == 0) }
  var acceptsInput: Bool { phase != .departing && phase != .gone }

  mutating func close() -> Effect {
    guard isLive else { return .none }
    phase = .closing
    generation += 1
    return .fold
  }

  mutating func reopen() -> Effect {
    guard phase == .closing || phase == .gone else { return .none }
    phase = .opening
    generation += 1
    return .expand
  }

  mutating func depart() -> Effect {
    guard isLive else { return .none }
    phase = .departing
    generation += 1
    return .depart
  }

  mutating func settled(_ generation: Int) -> Effect {
    guard generation == self.generation else { return .none }
    switch phase {
    case .opening:
      phase = .open
      return .none
    case .closing:
      phase = .gone
      return .handBack
    case .open, .departing, .gone:
      return .none
    }
  }
}
