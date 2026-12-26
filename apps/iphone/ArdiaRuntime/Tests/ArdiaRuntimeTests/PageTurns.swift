import Testing

final class PageTurns {
  static let shared = PageTurns(slots: 2)
  let slots: Int
  private var free: Int
  private var waiting: [(needs: Int, start: () -> Void)] = []

  init(slots: Int) {
    self.slots = slots
    free = slots
  }

  func enter(alone: Bool, start: @escaping () -> Void) {
    waiting.append((alone ? slots : 1, start))
    startWaiting()
  }

  func leave(alone: Bool) {
    free += alone ? slots : 1
    startWaiting()
  }

  private func startWaiting() {
    while let next = waiting.first, free >= next.needs {
      waiting.removeFirst()
      free -= next.needs
      next.start()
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
}
