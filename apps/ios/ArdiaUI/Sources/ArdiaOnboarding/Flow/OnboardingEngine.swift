struct OnboardingEngine: Identifiable, Equatable {
  let id: String
  let name: String
  var site: String?

  static let offered: [OnboardingEngine] = [
    OnboardingEngine(id: "google", name: "Google"),
    OnboardingEngine(id: "duckduckgo", name: "DuckDuckGo"),
    OnboardingEngine(id: "kagi", name: "Kagi"),
    OnboardingEngine(id: "brave", name: "Brave"),
    OnboardingEngine(id: "perplexity", name: "Perplexity"),
    OnboardingEngine(id: "startpage", name: "Startpage"),
  ]
}
