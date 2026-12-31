import Testing

final class PageTurns {
  static let shared = PageTurns(slots: 6)
  let slots: Int
  private var free: Int
  private var waiting: [(isAlone: Bool, start: () -> Void)] = []

  init(slots: Int) {
    self.slots = slots
    free = slots
  }

  func enter(alone: Bool, start: @escaping () -> Void) {
    waiting.append((alone, start))
    startWaiting()
  }

  func leave(alone: Bool) {
    free += alone ? slots : 1
    startWaiting()
  }

  private func startWaiting() {
    while let next = waiting.firstIndex(where: { !$0.isAlone }) ?? waiting.indices.first {
      let needs = waiting[next].isAlone ? slots : 1
      guard free >= needs else { return }
      free -= needs
      waiting.remove(at: next).start()
    }
  }

  func hold(alone: Bool, _ body: @concurrent @Sendable () async throws -> Void) async throws {
    await withCheckedContinuation { turn in enter(alone: alone) { turn.resume() } }
    defer { leave(alone: alone) }
    try await body()
  }
}

struct PageTurn: SuiteTrait, TestScoping {
  let isAlone: Bool

  func provideScope(for test: Test, testCase: Test.Case?, performing function: @concurrent @Sendable () async throws -> Void) async throws {
    try await PageTurns.shared.hold(alone: isAlone, function)
  }
}

extension Trait where Self == PageTurn {
  static var loadsPages: PageTurn { PageTurn(isAlone: false) }
  static var clearsWebsiteData: PageTurn { PageTurn(isAlone: true) }
  static var clearsRuleStore: PageTurn { PageTurn(isAlone: true) }
}
