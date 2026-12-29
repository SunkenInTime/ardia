import WebKit

final class LostStepWatch {
  var patienceToStart = Duration.seconds(3)
  var patienceToShow = Duration.seconds(1)
  var goAgain: (WKBackForwardListItem) -> Void = { _ in }
  private(set) var secondTries = 0
  private var step = LostStep()
  private var expected: WKBackForwardListItem?
  private var item: WKBackForwardListItem?
  private var timer: Task<Void, Never>?

  func expects(_ item: WKBackForwardListItem?) { expected = item }

  func target(at url: URL?, in list: WKBackForwardList) -> WKBackForwardListItem? {
    ended()
    defer { expected = nil }
    if let expected, expected.url == url { return expected }
    let visits = (list.backList + [list.currentItem].compactMap(\.self) + list.forwardList).filter { $0.url == url }
    return visits.count == 1 ? visits[0] : nil
  }

  func allowed(_ item: WKBackForwardListItem) {
    self.item = item
    change { $0.allowed() }
  }

  func started() { change { $0.started() } }
  func answered() { change { $0.answered() } }
  func progressed(to progress: Double) { change { $0.progressed(to: progress) } }
  func ended() { change { $0.ended() } }

  func replaced() {
    expected = nil
    change { $0.replaced() }
  }

  func triesAgain() {
    secondTries += 1
    change { $0.triesAgain() }
  }

  private func change(_ event: (inout LostStep) -> Void) {
    let earlier = step
    event(&step)
    guard step != earlier || step.stage == .allowed else { return }
    timer?.cancel()
    timer = nil
    switch step.stage {
    case .allowed: wait(patienceToStart)
    case .arrived: wait(patienceToShow)
    case .idle: item = nil
    case .started, .answered: break
    }
  }

  private func wait(_ patience: Duration) {
    timer = Task { [weak self] in
      try? await Task.sleep(for: patience)
      guard !Task.isCancelled, let self, let item = self.item else { return }
      self.ended()
      self.goAgain(item)
    }
  }
}
