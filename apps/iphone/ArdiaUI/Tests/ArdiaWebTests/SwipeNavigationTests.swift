import ArdiaDesign
import ArdiaShell
import Foundation
import Testing
@testable import ArdiaWeb

@Suite struct SwipeNavigationRulesTests {
  @Test func `disabled refuses every gesture regardless of edge or history`() {
    #expect(PastHistorySwipeRules.action(mode: .disabled, dx: 20, dy: 0, startX: 4, canGoBack: false, canGoForward: false, canClosePastHistory: true) == nil)
    #expect(PastHistorySwipeRules.action(mode: .disabled, dx: 20, dy: 0, startX: 120, canGoBack: true, canGoForward: false, canClosePastHistory: true) == nil)
    #expect(PastHistorySwipeRules.action(mode: .disabled, dx: -20, dy: 0, startX: 200, canGoBack: false, canGoForward: true, canClosePastHistory: true) == nil)
  }

  @Test func `screenEdges closes past history only from the left edge when the page cannot go back`() {
    #expect(PastHistorySwipeRules.action(mode: .screenEdges, dx: 18, dy: 2, startX: 12, canGoBack: false, canGoForward: false, canClosePastHistory: true) == .closeTab)
    #expect(PastHistorySwipeRules.action(mode: .screenEdges, dx: 18, dy: 2, startX: 12, canGoBack: true, canGoForward: false, canClosePastHistory: true) == nil)
    #expect(PastHistorySwipeRules.action(mode: .screenEdges, dx: 18, dy: 2, startX: 60, canGoBack: false, canGoForward: false, canClosePastHistory: true) == nil)
    #expect(PastHistorySwipeRules.action(mode: .screenEdges, dx: -18, dy: 0, startX: 12, canGoBack: false, canGoForward: true, canClosePastHistory: true) == nil)
    #expect(PastHistorySwipeRules.action(mode: .screenEdges, dx: 6, dy: 16, startX: 12, canGoBack: false, canGoForward: false, canClosePastHistory: true) == nil)
  }

  @Test func `anywhere navigates back and forward across the screen, closes past history only from the leading edge, and rejects vertical flicks`() {
    #expect(PastHistorySwipeRules.action(mode: .anywhere, dx: 24, dy: 2, startX: 180, canGoBack: true, canGoForward: false, canClosePastHistory: true) == .goBack)
    #expect(PastHistorySwipeRules.action(mode: .anywhere, dx: 24, dy: 2, startX: 180, canGoBack: false, canGoForward: false, canClosePastHistory: true) == nil)
    #expect(PastHistorySwipeRules.action(mode: .anywhere, dx: 24, dy: 2, startX: 12, canGoBack: false, canGoForward: false, canClosePastHistory: true) == .closeTab)
    #expect(PastHistorySwipeRules.action(mode: .anywhere, dx: 24, dy: 2, startX: 12, canGoBack: false, canGoForward: false, canClosePastHistory: false) == nil)
    #expect(PastHistorySwipeRules.action(mode: .anywhere, dx: -24, dy: 2, startX: 200, canGoBack: false, canGoForward: true, canClosePastHistory: true) == .goForward)
    #expect(PastHistorySwipeRules.action(mode: .anywhere, dx: -24, dy: 2, startX: 200, canGoBack: true, canGoForward: false, canClosePastHistory: true) == nil)
    #expect(PastHistorySwipeRules.action(mode: .anywhere, dx: 15, dy: 10, startX: 180, canGoBack: true, canGoForward: true, canClosePastHistory: true) == nil)
    #expect(PastHistorySwipeRules.action(mode: .anywhere, dx: 0, dy: 20, startX: 180, canGoBack: true, canGoForward: true, canClosePastHistory: true) == nil)
    #expect(PastHistorySwipeRules.action(mode: .anywhere, dx: 0, dy: 0, velocityX: 300, velocityY: 100, startX: 180, canGoBack: true, canGoForward: false, canClosePastHistory: true) == .goBack)
    #expect(PastHistorySwipeRules.action(mode: .anywhere, dx: 0, dy: 0, velocityX: -300, velocityY: 100, startX: 180, canGoBack: false, canGoForward: true, canClosePastHistory: true) == .goForward)
    #expect(PastHistorySwipeRules.action(mode: .anywhere, dx: 0, dy: 0, velocityX: 100, velocityY: 400, startX: 180, canGoBack: true, canGoForward: false, canClosePastHistory: true) == nil)
    #expect(PastHistorySwipeRules.action(mode: .anywhere, dx: 0, dy: 0, velocityX: -150, velocityY: 100, startX: 180, canGoBack: false, canGoForward: true, canClosePastHistory: true) == nil)
  }

  @Test func `RTL mirrors back, forward, and leading-edge close rules`() {
    #expect(PastHistorySwipeRules.action(mode: .anywhere, dx: -24, dy: 2, startX: 180, width: 390, isRTL: true, canGoBack: true, canGoForward: false, canClosePastHistory: true) == .goBack)
    #expect(PastHistorySwipeRules.action(mode: .anywhere, dx: 24, dy: 2, startX: 180, width: 390, isRTL: true, canGoBack: false, canGoForward: true, canClosePastHistory: true) == .goForward)
    #expect(PastHistorySwipeRules.action(mode: .anywhere, dx: -24, dy: 2, startX: 380, width: 390, isRTL: true, canGoBack: false, canGoForward: false, canClosePastHistory: true) == .closeTab)
    #expect(PastHistorySwipeRules.action(mode: .anywhere, dx: -24, dy: 2, startX: 180, width: 390, isRTL: true, canGoBack: false, canGoForward: false, canClosePastHistory: true) == nil)
    #expect(PastHistorySwipeRules.action(mode: .anywhere, dx: -24, dy: 2, startX: 10, width: 390, isRTL: true, canGoBack: false, canGoForward: false, canClosePastHistory: true) == nil)
    #expect(PastHistorySwipeRules.action(mode: .screenEdges, dx: -18, dy: 2, startX: 380, width: 390, isRTL: true, canGoBack: false, canGoForward: false, canClosePastHistory: true) == .closeTab)
    #expect(PastHistorySwipeRules.action(mode: .screenEdges, dx: 18, dy: 2, startX: 10, width: 390, isRTL: true, canGoBack: false, canGoForward: false, canClosePastHistory: true) == nil)
  }

  @Test func `history swipes use bounded rubber-banded peek while closeTab tracks full distance`() {
    let backPeek = PastHistorySwipeRules.visualOffset(for: .goBack, distance: 300)
    #expect(backPeek > 0 && backPeek < PastHistorySwipeRules.historyPeekReach)
    let forwardPeek = PastHistorySwipeRules.visualOffset(for: .goForward, distance: 300)
    #expect(forwardPeek < 0 && forwardPeek > -PastHistorySwipeRules.historyPeekReach)
    #expect(PastHistorySwipeRules.visualOffset(for: .goBack, distance: 300, isRTL: true) == -backPeek)
    #expect(PastHistorySwipeRules.visualOffset(for: .goForward, distance: 300, isRTL: true) == -forwardPeek)
    #expect(PastHistorySwipeRules.visualOffset(for: .closeTab, distance: 120) == 120)
    #expect(PastHistorySwipeRules.visualOffset(for: .closeTab, distance: 120, isRTL: true) == -120)

    let armedPeek = PastHistorySwipeRules.visualOffset(for: .goBack, distance: 75)
    let recovered = PastHistorySwipeRules.distance(for: .goBack, visualOffset: armedPeek)
    #expect(abs(recovered - 75) < 0.001)
  }
}

#if canImport(UIKit) && canImport(WebKit)
import UIKit
import WebKit

@Suite struct SwipeNavigationSessionTests {
  private func makeSession() -> WebSession {
    WebSession(snapshots: TabSnapshotStore(directory: nil), downloads: DownloadCenter(directory: nil), sessions: SessionStateStore(directory: nil))
  }

  private func coreTab(id: String) -> CoreTab {
    CoreTab(id: id, url: "https://example.com", title: "Example", isPrivate: true, lastActiveMs: 0)
  }

  @Test func `default screenEdges enables WebKit edge gestures and left edge close swipe`() throws {
    let session = makeSession()
    #expect(session.swipeNavigation == .screenEdges)
    let tab = session.show(coreTab(id: "t1"))
    defer { session.closeAllPages() }
    let view = try #require(tab.webView)
    let swipe = try #require(tab.edgeSwipe)
    #expect(view.allowsBackForwardNavigationGestures == true)
    #expect(swipe.mode == .screenEdges)
    #expect(swipe.recognizer.isEnabled == true)
    #expect(swipe.anywhereRecognizer.isEnabled == false)
  }

  @Test func `disabling swipeNavigation updates live tabs, new tabs, and resets mid-gesture transforms`() throws {
    let session = makeSession()
    let live = session.show(coreTab(id: "live"))
    defer { session.closeAllPages() }
    let liveView = try #require(live.webView)
    let liveSwipe = try #require(live.edgeSwipe)
    liveView.transform = CGAffineTransform(translationX: 90, y: 0)
    liveView.alpha = 0.5
    liveView.layer.shadowOpacity = 0.18

    session.swipeNavigation = .disabled

    #expect(liveView.allowsBackForwardNavigationGestures == false)
    #expect(liveSwipe.mode == .disabled)
    #expect(liveSwipe.recognizer.isEnabled == false)
    #expect(liveSwipe.anywhereRecognizer.isEnabled == false)
    #expect(liveSwipe.catcher.isEnabled == false)
    #expect(liveSwipe.gestureRecognizerShouldBegin(liveSwipe.recognizer) == false)
    #expect(liveSwipe.gestureRecognizerShouldBegin(liveSwipe.anywhereRecognizer) == false)
    #expect(liveView.transform == .identity)
    #expect(liveView.alpha == 1)
    #expect(liveView.layer.shadowOpacity == 0)

    let created = session.show(coreTab(id: "created"))
    let createdView = try #require(created.webView)
    let createdSwipe = try #require(created.edgeSwipe)
    #expect(createdView.allowsBackForwardNavigationGestures == false)
    #expect(createdSwipe.mode == .disabled)
    #expect(createdSwipe.recognizer.isEnabled == false)
    #expect(createdSwipe.anywhereRecognizer.isEnabled == false)
  }

  @Test func `switching between anywhere and screenEdges updates live tabs and peek tabs immediately`() throws {
    let session = makeSession()
    let tab = session.show(coreTab(id: "main"))
    let peekTab = WebTab(id: "peek-1", isPrivate: true, url: URL(string: "https://example.com"), title: "", session: session, isPeek: true)
    peekTab.makeLive()
    session.peek = PagePeek(id: UUID(), tab: peekTab, sourceID: tab.id)
    defer { session.closeAllPages() }

    let view = try #require(tab.webView)
    let swipe = try #require(tab.edgeSwipe)
    let peekView = try #require(peekTab.webView)
    let peekSwipe = try #require(peekTab.edgeSwipe)

    session.swipeNavigation = .anywhere
    #expect(view.allowsBackForwardNavigationGestures == true)
    #expect(swipe.mode == .anywhere)
    #expect(swipe.recognizer.isEnabled == true)
    #expect(swipe.anywhereRecognizer.isEnabled == true)
    #expect(peekView.allowsBackForwardNavigationGestures == true)
    #expect(peekSwipe.mode == .anywhere)
    #expect(peekSwipe.anywhereRecognizer.isEnabled == true)

    session.swipeNavigation = .disabled
    #expect(view.allowsBackForwardNavigationGestures == false)
    #expect(swipe.anywhereRecognizer.isEnabled == false)
    #expect(peekView.allowsBackForwardNavigationGestures == false)
    #expect(peekSwipe.mode == .disabled)

    session.swipeNavigation = .screenEdges
    #expect(view.allowsBackForwardNavigationGestures == true)
    #expect(swipe.mode == .screenEdges)
    #expect(swipe.recognizer.isEnabled == true)
    #expect(swipe.anywhereRecognizer.isEnabled == false)
    #expect(peekView.allowsBackForwardNavigationGestures == true)
    #expect(peekSwipe.mode == .screenEdges)
    #expect(peekSwipe.recognizer.isEnabled == true)
  }

  @Test func `anywhere mode yields to horizontally scrollable subviews, honors RTL scroll polarity, and ignores disabled scroll views`() throws {
    let scroller = UIScrollView(frame: CGRect(x: 0, y: 0, width: 320, height: 200))
    scroller.contentSize = CGSize(width: 800, height: 200)
    scroller.contentOffset = CGPoint(x: 0, y: 0)
    #expect(PastHistorySwipe.canScrollHorizontally(scroller, back: true) == false)
    #expect(PastHistorySwipe.canScrollHorizontally(scroller, back: false) == true)
    #expect(PastHistorySwipe.canScrollHorizontally(scroller, back: true, isRTL: true) == true)
    #expect(PastHistorySwipe.canScrollHorizontally(scroller, back: false, isRTL: true) == false)

    scroller.contentOffset = CGPoint(x: 100, y: 0)
    #expect(PastHistorySwipe.canScrollHorizontally(scroller, back: true) == true)
    #expect(PastHistorySwipe.canScrollHorizontally(scroller, back: false) == true)
    #expect(PastHistorySwipe.canScrollHorizontally(scroller, back: true, isRTL: true) == true)
    #expect(PastHistorySwipe.canScrollHorizontally(scroller, back: false, isRTL: true) == true)

    scroller.contentOffset = CGPoint(x: 480, y: 0)
    #expect(PastHistorySwipe.canScrollHorizontally(scroller, back: true) == true)
    #expect(PastHistorySwipe.canScrollHorizontally(scroller, back: false) == false)
    #expect(PastHistorySwipe.canScrollHorizontally(scroller, back: true, isRTL: true) == false)
    #expect(PastHistorySwipe.canScrollHorizontally(scroller, back: false, isRTL: true) == true)

    scroller.contentSize = CGSize(width: 320, height: 1000)
    scroller.contentOffset = .zero
    #expect(PastHistorySwipe.canScrollHorizontally(scroller, back: true) == false)
    #expect(PastHistorySwipe.canScrollHorizontally(scroller, back: false) == false)

    let session = makeSession()
    let tab = session.show(coreTab(id: "scroll-guard"))
    defer { session.closeAllPages() }
    let view = try #require(tab.webView)
    view.frame = CGRect(x: 0, y: 0, width: 320, height: 500)
    view.layoutIfNeeded()
    view.scrollView.contentSize = CGSize(width: 800, height: 500)
    view.scrollView.contentOffset = CGPoint(x: 100, y: 0)
    view.scrollView.isScrollEnabled = true
    #expect(PastHistorySwipe.scrollerUnder(CGPoint(x: 160, y: 200), in: view, canScrollBack: true) == true)
    view.scrollView.isScrollEnabled = false
    #expect(PastHistorySwipe.scrollerUnder(CGPoint(x: 160, y: 200), in: view, canScrollBack: true) == false)
  }

  @Test func `anywhere recognizer arbitrates simultaneously only with the web view scroll pan gesture`() throws {
    let session = makeSession()
    session.swipeNavigation = .anywhere
    let tab = session.show(coreTab(id: "simultaneous"))
    defer { session.closeAllPages() }
    let view = try #require(tab.webView)
    let swipe = try #require(tab.edgeSwipe)
    let scrollPan = view.scrollView.panGestureRecognizer
    let unrelated = UIPanGestureRecognizer()

    #expect(swipe.gestureRecognizer(swipe.anywhereRecognizer, shouldRecognizeSimultaneouslyWith: scrollPan) == true)
    #expect(swipe.gestureRecognizer(swipe.anywhereRecognizer, shouldRecognizeSimultaneouslyWith: unrelated) == false)
    #expect(swipe.gestureRecognizer(swipe.anywhereRecognizer, shouldRequireFailureOf: swipe.recognizer) == true)
    #expect(swipe.gestureRecognizer(swipe.anywhereRecognizer, shouldRequireFailureOf: unrelated) == false)
    #expect(swipe.gestureRecognizer(swipe.recognizer, shouldRecognizeSimultaneouslyWith: scrollPan) == false)
    #expect(swipe.gestureRecognizer(swipe.catcher, shouldRecognizeSimultaneouslyWith: scrollPan) == false)
  }

  @Test func `expandBars resets folded scroll direction across tabs`() {
    let session = makeSession()
    let first = session.show(coreTab(id: "first"))
    let second = session.show(coreTab(id: "second"))
    defer { session.closeAllPages() }
    first.state.scrollDirection = .down
    second.state.scrollDirection = .down

    session.expandBars()

    #expect(first.state.scrollDirection == .up)
    #expect(second.state.scrollDirection == .up)
  }
}
#endif
