import ArdiaDesign
import Testing
@testable import ArdiaWeb

@Suite struct SwipeLifecycleTests {
  private enum Event: CaseIterable {
    case touchLands, pageKeeps, pageLetsGo, lateAnswerLetsGo
    case edgeBegins, backBegins, forwardBegins, caught
    case endsFar, endsShort, settles, cancels, picksOff, picksEdges, picksAnywhere
  }

  private struct Walk: Hashable {
    var swipe = SwipeLifecycle(mode: .anywhere)
    var finger: SwipeNavigationAction?
    var closing = false
    var letGo = false

    mutating func interrupt() {
      finger = nil
      closing = false
    }
  }

  private func step(_ event: Event, from old: Walk) -> Walk? {
    var walk = old
    switch event {
    case .touchLands:
      _ = walk.swipe.touchLanded()
      walk.letGo = false
    case .pageKeeps, .pageLetsGo:
      guard walk.swipe.touch > 0 else { return nil }
      walk.letGo = event == .pageLetsGo
      walk.swipe.pageAnswered(keeps: !walk.letGo, touch: walk.swipe.touch)
    case .lateAnswerLetsGo:
      walk.swipe.pageAnswered(keeps: false, touch: walk.swipe.touch - 1)
    case .edgeBegins, .backBegins, .forwardBegins:
      let next: SwipeNavigationAction = event == .edgeBegins ? .closeTab : event == .backBegins ? .goBack : .goForward
      if event != .edgeBegins, !walk.swipe.allowsAnywhere { return nil }
      guard !walk.swipe.isTracking else { return nil }
      let begun = walk.swipe.begin(next)
      #expect(begun == (old.swipe.mode == .disabled ? nil : next))
      if begun != nil {
        walk.finger = next
        walk.closing = false
      }
    case .caught:
      guard !walk.swipe.isTracking, walk.swipe.allowsCatch else { return nil }
      walk.finger = walk.swipe.beginCaught()
      #expect(walk.finger == .closeTab)
      #expect(walk.swipe.isCatching, "switching the catcher off cancels the swipe it just caught")
    case .endsFar, .endsShort:
      let navigates = walk.swipe.end(commits: event == .endsFar)
      #expect(navigates == (event == .endsFar && old.finger != .closeTab ? old.finger : nil))
      if old.finger != nil { walk.closing = event == .endsFar && old.finger == .closeTab }
      walk.finger = nil
    case .settles:
      guard !walk.swipe.isTracking else { return nil }
      #expect(walk.swipe.settled() == (old.closing ? .closeTab : nil))
      walk.closing = false
    case .cancels:
      walk.swipe.cancel()
      walk.interrupt()
    case .picksOff, .picksEdges, .picksAnywhere:
      walk.swipe.change(to: event == .picksOff ? .disabled : event == .picksEdges ? .screenEdges : .anywhere)
      walk.interrupt()
    }
    return walk
  }

  private func check(_ walk: Walk, after event: Event) {
    let swipe = walk.swipe
    #expect(swipe.isTracking == (walk.finger != nil))
    #expect(!swipe.isCatching || swipe.action == .closeTab)
    #expect(!swipe.allowsAnywhere || (swipe.mode == .anywhere && walk.letGo))
    if swipe.mode == .disabled {
      #expect(swipe.action == nil && !swipe.isTracking && !swipe.isCatching && !swipe.allowsAnywhere)
    }
    if [.cancels, .settles, .picksOff, .picksEdges, .picksAnywhere].contains(event) {
      #expect(swipe.action == nil && !swipe.isTracking && !swipe.isCatching)
    }
    if swipe.mode == .anywhere, walk.letGo, swipe.action != .closeTab {
      #expect(swipe.allowsAnywhere, "a retry right after a short swipe must be able to navigate")
    }
  }

  @Test func `no order of touches, page answers, swipes, cancels and mode changes navigates by mistake or leaves a swipe stuck`() {
    var seen: Set<Walk> = [Walk()]
    var frontier = Array(seen)
    for _ in 0..<10 {
      var next: [Walk] = []
      for walk in frontier {
        for event in Event.allCases {
          guard let reached = step(event, from: walk) else { continue }
          check(reached, after: event)
          if seen.insert(reached).inserted { next.append(reached) }
        }
      }
      frontier = next
    }
    #expect(seen.count > 200)
  }
}
