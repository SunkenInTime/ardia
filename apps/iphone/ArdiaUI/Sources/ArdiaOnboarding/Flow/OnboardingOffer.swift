nonisolated public struct OnboardingOffer: Hashable, Sendable {
  public var defaultBrowser: Bool
  public var sync: Bool
  public var searchEngine: Bool

  public init(defaultBrowser: Bool, sync: Bool, searchEngine: Bool = true) {
    self.defaultBrowser = defaultBrowser
    self.sync = sync
    self.searchEngine = searchEngine
  }

  public func offers(_ step: OnboardingStep) -> Bool {
    switch step {
    case .defaultBrowser: defaultBrowser
    case .sync: sync
    case .searchEngine: searchEngine
    case .welcome, .appearance, .blocking, .allSet: true
    }
  }
}
