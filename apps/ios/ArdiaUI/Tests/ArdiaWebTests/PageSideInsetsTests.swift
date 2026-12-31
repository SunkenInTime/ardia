import CoreGraphics
import Testing
#if canImport(UIKit) && canImport(WebKit)
import UIKit
import WebKit
#endif
@testable import ArdiaWeb

struct PageSideInsetsTests {
  @Test func `an upright iPhone clears the status bar via automatic safe-area insets without negative bottom inset`() {
    let upright = PageSideInsets(top: 62, left: 0, bottom: 34, right: 0)
    #expect(!upright.laysOutInsideSides)
    #expect(upright.contentTop(wanted: 62) == 0)
    #expect(upright.contentTop(wanted: 62) + upright.top == 62)
    #expect(upright.contentBottom(endRoom: 0) == 0)
    #expect(upright.indicatorTop(wanted: 62) == 0)
  }

  @Test func `the closed Duo lays the page out inside its strip and preserves bottom keyboard room`() {
    let closed = PageSideInsets(top: 0, left: 0, bottom: 34, right: 84)
    #expect(closed.laysOutInsideSides)
    #expect(closed.contentTop(wanted: 0) == 0)
    #expect(closed.contentBottom(endRoom: 0) == 0)
    #expect(closed.indicatorTop(wanted: 0) == 0)
  }

  @Test func `a landscape iPhone with a status bar still clears it exactly once`() {
    let landscape = PageSideInsets(top: 20, left: 62, bottom: 21, right: 62)
    #expect(landscape.laysOutInsideSides)
    #expect(landscape.contentTop(wanted: 20) == 0)
    #expect(landscape.contentTop(wanted: 20) + landscape.top == 20)
    #expect(landscape.contentBottom(endRoom: 0) == 0)
    #expect(landscape.indicatorTop(wanted: 20) == 0)
  }

  @Test func `top clearance beyond the safe area applies to both content and scroll indicators`() {
    let duoCard = PageSideInsets(top: 0, left: 0, bottom: 0, right: 0)
    #expect(duoCard.contentTop(wanted: 63) == 63)
    #expect(duoCard.indicatorTop(wanted: 63) == 63)
    #expect(duoCard.contentBottom(endRoom: 0) == 0)

    let deckPull = PageSideInsets(top: 20, left: 0, bottom: 0, right: 0)
    #expect(deckPull.contentTop(wanted: 62) == 42)
    #expect(deckPull.contentTop(wanted: 62) + deckPull.top == 62)
    #expect(deckPull.indicatorTop(wanted: 62) == 42)

    let peek = PageSideInsets(top: 20, left: 0, bottom: 0, right: 0)
    #expect(peek.contentTop(wanted: 0) == -20)
    #expect(peek.contentTop(wanted: 0) + peek.top == 0)
    #expect(peek.indicatorTop(wanted: 0) == 0)
  }

  @Test func `the end of a page scrolls clear of the bar, counting the home indicator once`() {
    let upright = PageSideInsets(top: 62, left: 0, bottom: 34, right: 0)
    #expect(upright.contentBottom(endRoom: 88) == 54)
    #expect(upright.contentBottom(endRoom: 88, systemBottom: 34) + 34 == 88)
    #expect(PageSideInsets().contentBottom(endRoom: 88) == 88)
    #expect(upright.contentBottom(endRoom: 20) == 0)
  }

  @Test func `an open keyboard already clears the bar, so the page gets no extra room above it`() {
    let upright = PageSideInsets(top: 62, left: 0, bottom: 34, right: 0)
    #expect(upright.contentBottom(endRoom: 88, systemBottom: 336) == 0)
    #expect(upright.contentBottom(endRoom: 88, systemBottom: 60) == 28)
  }

  @Test func `a page at its end stays there when the bar's room comes back after the keyboard`() {
    func end(_ current: CGFloat, to newEnd: CGFloat = 2470, interacting: Bool = false) -> CGFloat? {
      PageSideInsets.followedEndY(current: current, top: 62, previousEnd: 2416, newEnd: newEnd, interacting: interacting)
    }
    #expect(end(2416) == 2470)
    #expect(end(2700) == 2470)
    #expect(end(1200) == nil)
    #expect(end(2416, interacting: true) == nil)
    #expect(end(2416, to: 2416) == nil)
    #expect(PageSideInsets.followedEndY(current: -62, top: 62, previousEnd: -100, newEnd: -46, interacting: false) == nil)
  }

  @Test func `restoring scroll offset recovers a top inset clamp when safe area drops during a deck pull`() {
    let atTop = PageSideInsets.restoredOffsetY(
      current: 0,
      previousSteady: -62,
      wantedTop: 62,
      previousContentInsetTop: 0,
      newContentInsetTop: 62,
      interacting: false
    )
    #expect(atTop == -62)

    let partial = PageSideInsets.restoredOffsetY(
      current: 0,
      previousSteady: -30,
      wantedTop: 62,
      previousContentInsetTop: 0,
      newContentInsetTop: 62,
      interacting: false
    )
    #expect(partial == -30)

    let scrolledDown = PageSideInsets.restoredOffsetY(
      current: 240,
      previousSteady: 240,
      wantedTop: 62,
      previousContentInsetTop: 0,
      newContentInsetTop: 62,
      interacting: false
    )
    #expect(scrolledDown == nil)

    let dragging = PageSideInsets.restoredOffsetY(
      current: 0,
      previousSteady: -62,
      wantedTop: 62,
      previousContentInsetTop: 0,
      newContentInsetTop: 62,
      interacting: true
    )
    #expect(dragging == nil)

    let unchangedInset = PageSideInsets.restoredOffsetY(
      current: 0,
      previousSteady: -62,
      wantedTop: 62,
      previousContentInsetTop: 62,
      newContentInsetTop: 62,
      interacting: false
    )
    #expect(unchangedInset == nil)
  }

  #if canImport(UIKit) && canImport(WebKit)
  @Test func `every screen layout keeps automatic scroll view inset adjustment for keyboard handling`() {
    let layouts = [
      PageSideInsets(safeArea: UIEdgeInsets(top: 62, left: 0, bottom: 34, right: 0)),
      PageSideInsets(safeArea: UIEdgeInsets(top: 0, left: 0, bottom: 34, right: 84)),
      PageSideInsets(safeArea: UIEdgeInsets(top: 20, left: 62, bottom: 21, right: 62)),
      PageSideInsets(safeArea: .zero),
    ]
    for layout in layouts {
      #expect(layout.adjustment == .always)
      #expect(layout.contentInset(top: layout.top) == .zero)
    }
  }

  @Test func `a live web tab keeps automatic inset adjustment with obscured content insets`() throws {
    let session = WebSession(
      snapshots: TabSnapshotStore(directory: nil), downloads: DownloadCenter(directory: nil), sessions: SessionStateStore(directory: nil)
    )
    let tab = WebTab(id: "keyboard-insets", isPrivate: true, url: nil, title: "", session: session)
    tab.makeLive()
    defer { withExtendedLifetime(session) { tab.discard() } }
    let view = try #require(tab.webView)
    #expect(view.scrollView.contentInsetAdjustmentBehavior == .always)
    tab.setInsets(top: 62, bottom: 88)
    #expect(view.obscuredContentInsets == UIEdgeInsets(top: 62, left: 0, bottom: 88, right: 0))
    #expect(view.scrollView.contentInsetAdjustmentBehavior == .always)
    #expect(view.scrollView.contentInset == UIEdgeInsets(top: 62, left: 0, bottom: 88, right: 0))
    #expect(view.scrollView.verticalScrollIndicatorInsets.top == 62)
    #expect(view.scrollView.contentOffset.y == -62)
    tab.setInsets(top: 62, bottom: 64, endRoom: 88)
    #expect(view.obscuredContentInsets.bottom == 64)
    #expect(view.scrollView.adjustedContentInset.bottom == 88)
    tab.setInsets(top: 62, bottom: 64, endRoom: 88, held: UIEdgeInsets(top: 62, left: 0, bottom: 34, right: 0))
    #expect(view.scrollView.adjustedContentInset.bottom == 88)
    tab.setInsets(top: 62, bottom: 0)
    #expect(view.scrollView.adjustedContentInset.bottom == 0)
  }
  #endif
}
