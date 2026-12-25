import ArdiaDesign

nonisolated struct SwipeLifecycle: Hashable, Sendable {
  private(set) var mode: SwipeNavigationMode
  private(set) var touch = 0
  private(set) var pageKeepsTouch = true
  private(set) var action: SwipeNavigationAction?
  private(set) var isTracking = false
  private(set) var isCatching = false
  private var closesWhenSettled = false

  init(mode: SwipeNavigationMode) { self.mode = mode }

  var allowsAnywhere: Bool { mode == .anywhere && !isCatching && !pageKeepsTouch }
  var allowsCatch: Bool { isCatching && action != nil }

  mutating func touchLanded() -> Int {
    touch += 1
    pageKeepsTouch = true
    return touch
  }

  mutating func pageAnswered(keeps: Bool, touch answered: Int) {
    if answered == touch { pageKeepsTouch = keeps }
  }

  mutating func begin(_ next: SwipeNavigationAction) -> SwipeNavigationAction? {
    guard mode != .disabled else { return nil }
    action = next
    isTracking = true
    isCatching = false
    closesWhenSettled = false
    return next
  }

  mutating func beginCaught() -> SwipeNavigationAction? {
    guard allowsCatch else { return nil }
    isTracking = true
    return action
  }

  mutating func end(commits: Bool) -> SwipeNavigationAction? {
    guard isTracking else { return nil }
    isTracking = false
    closesWhenSettled = commits && action == .closeTab
    isCatching = !commits && action == .closeTab
    return commits && action != .closeTab ? action : nil
  }

  mutating func settled() -> SwipeNavigationAction? {
    guard !isTracking else { return nil }
    let closed: SwipeNavigationAction? = closesWhenSettled ? .closeTab : nil
    cancel()
    return closed
  }

  mutating func cancel() {
    action = nil
    isTracking = false
    isCatching = false
    closesWhenSettled = false
  }

  mutating func change(to next: SwipeNavigationMode) {
    mode = next
    cancel()
  }
}
