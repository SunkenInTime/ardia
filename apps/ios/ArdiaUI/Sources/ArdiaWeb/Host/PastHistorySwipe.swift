#if canImport(UIKit) && canImport(WebKit)
import ArdiaDesign
import UIKit
import WebKit

final class PastHistorySwipe: NSObject, UIGestureRecognizerDelegate {
  private weak var tab: WebTab?
  private weak var view: WKWebView?
  private var lifecycle: SwipeLifecycle
  var mode: SwipeNavigationMode { lifecycle.mode }
  let recognizer = UIScreenEdgePanGestureRecognizer()
  let anywhereRecognizer = UIPanGestureRecognizer()
  let catcher = UIPanGestureRecognizer()
  private let shade = UIView()
  private var threshold = HapticThreshold()
  private var settle: UIViewPropertyAnimator?
  private var start: CGFloat = 0
  private var slop: CGFloat = 0
  private var plannedAction: SwipeNavigationAction?
  private var touchDown = CGPoint.zero

  init(tab: WebTab, view: WKWebView, mode: SwipeNavigationMode = .screenEdges) {
    self.tab = tab
    self.view = view
    lifecycle = SwipeLifecycle(mode: mode)
    super.init()
    recognizer.edges = view.effectiveUserInterfaceLayoutDirection == .rightToLeft ? .right : .left
    recognizer.isEnabled = mode != .disabled
    recognizer.delegate = self
    recognizer.addTarget(self, action: #selector(moved(_:)))
    view.addGestureRecognizer(recognizer)
    anywhereRecognizer.maximumNumberOfTouches = 1
    anywhereRecognizer.isEnabled = mode == .anywhere
    anywhereRecognizer.delegate = self
    anywhereRecognizer.addTarget(self, action: #selector(moved(_:)))
    view.addGestureRecognizer(anywhereRecognizer)
    catcher.maximumNumberOfTouches = 1
    catcher.isEnabled = false
    catcher.delegate = self
    catcher.addTarget(self, action: #selector(moved(_:)))
    view.addGestureRecognizer(catcher)
    shade.backgroundColor = .black
    shade.isUserInteractionEnabled = false
    followWebKitSwipes()
  }

  func apply(_ mode: SwipeNavigationMode) {
    guard self.mode != mode else { return }
    lifecycle.change(to: mode)
    cancel()
    recognizer.isEnabled = mode != .disabled
    anywhereRecognizer.isEnabled = mode == .anywhere
    followWebKitSwipes()
  }

  private func followWebKitSwipes() {
    for case let swipe as UIScreenEdgePanGestureRecognizer in view?.gestureRecognizers ?? [] where swipe !== recognizer {
      swipe.addTarget(self, action: #selector(webKitSwiped(_:)))
    }
  }

  @objc private func webKitSwiped(_ swipe: UIScreenEdgePanGestureRecognizer) {
    if swipe.state == .ended { tab?.lastSwipe = .now }
  }

  func cancel() {
    settle?.stopAnimation(true)
    settle = nil
    plannedAction = nil
    lifecycle.cancel()
    catcher.isEnabled = lifecycle.isCatching
    if recognizer.state == .began || recognizer.state == .changed {
      recognizer.isEnabled = false
      recognizer.isEnabled = mode != .disabled
    }
    if anywhereRecognizer.state == .began || anywhereRecognizer.state == .changed {
      anywhereRecognizer.isEnabled = false
      anywhereRecognizer.isEnabled = mode == .anywhere
    }
    shade.removeFromSuperview()
    tab?.session?.haptics?.end(&threshold, committed: false)
    if let view {
      view.transform = .identity
      view.alpha = 1
      view.layer.shadowOpacity = 0
      view.layer.shadowPath = nil
    }
  }

  func detach() {
    cancel()
    view?.removeGestureRecognizer(recognizer)
    view?.removeGestureRecognizer(anywhereRecognizer)
    view?.removeGestureRecognizer(catcher)
  }

  static func scrollerUnder(_ point: CGPoint, in webView: WKWebView, canScrollBack back: Bool, isRTL: Bool = false) -> Bool {
    var current = webView.hitTest(point, with: nil)
    while let view = current, view !== webView {
      if let scroller = view as? UIScrollView, scroller.isScrollEnabled, canScrollHorizontally(scroller, back: back, isRTL: isRTL) {
        return true
      }
      current = view.superview
    }
    guard webView.scrollView.isScrollEnabled else { return false }
    return canScrollHorizontally(webView.scrollView, back: back, isRTL: isRTL)
  }

  static func canScrollHorizontally(_ scroller: UIScrollView, back: Bool, isRTL: Bool = false) -> Bool {
    let inset = scroller.adjustedContentInset
    guard scroller.contentSize.width > scroller.bounds.width - inset.left - inset.right + 1 else { return false }
    let towardsLeftEdge = isRTL ? !back : back
    if towardsLeftEdge { return scroller.contentOffset.x > -inset.left + 1 }
    return scroller.contentOffset.x + scroller.bounds.width < scroller.contentSize.width + inset.right - 1
  }

  func gestureRecognizerShouldBegin(_ gestureRecognizer: UIGestureRecognizer) -> Bool {
    guard mode != .disabled, let view, let tab, let pan = gestureRecognizer as? UIPanGestureRecognizer else { return false }
    let travel = pan.translation(in: view)
    if pan === catcher { return lifecycle.allowsCatch && abs(travel.x) > abs(travel.y) }
    let canClosePastHistory = tab.state.failure == nil || !tab.state.canGoBack
    let point = pan.location(in: view)
    let startPoint = CGPoint(x: point.x - travel.x, y: point.y - travel.y)
    let isRTL = view.effectiveUserInterfaceLayoutDirection == .rightToLeft
    let width = Double(view.bounds.width)
    if pan === recognizer {
      return PastHistorySwipeRules.action(
        mode: .screenEdges,
        dx: Double(travel.x),
        dy: Double(travel.y),
        startX: Double(startPoint.x),
        width: width,
        isRTL: isRTL,
        canGoBack: view.canGoBack,
        canGoForward: view.canGoForward,
        canClosePastHistory: canClosePastHistory
      ) != nil
    }
    if pan === anywhereRecognizer {
      guard lifecycle.allowsAnywhere else { return false }
      let velocity = pan.velocity(in: view)
      guard let action = PastHistorySwipeRules.action(
        mode: .anywhere,
        dx: Double(travel.x),
        dy: Double(travel.y),
        velocityX: Double(velocity.x),
        velocityY: Double(velocity.y),
        startX: Double(touchDown.x),
        width: width,
        isRTL: isRTL,
        canGoBack: view.canGoBack,
        canGoForward: view.canGoForward,
        canClosePastHistory: canClosePastHistory
      ) else { return false }
      guard !Self.scrollerUnder(touchDown, in: view, canScrollBack: !action.isForward, isRTL: isRTL) else { return false }
      plannedAction = action
      return true
    }
    return false
  }

  func gestureRecognizer(_ gestureRecognizer: UIGestureRecognizer, shouldReceive touch: UITouch) -> Bool {
    if gestureRecognizer === anywhereRecognizer { askPage(about: touch) }
    return true
  }

  private func askPage(about touch: UITouch) {
    guard let view else { return }
    touchDown = touch.location(in: view)
    let landed = lifecycle.touchLanded()
    let point = touch.location(in: view.scrollView)
    let scale = max(view.scrollView.zoomScale, 0.01)
    let arguments = SwipeClaimScript.arguments(x: Double(point.x / scale), y: Double(point.y / scale))
    view.callAsyncJavaScript(SwipeClaimScript.source, arguments: arguments, in: nil, in: .defaultClient) { [weak self] result in
      self?.lifecycle.pageAnswered(keeps: (try? result.get()) as? Bool ?? false, touch: landed)
    }
  }

  func gestureRecognizer(_ gestureRecognizer: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool {
    gestureRecognizer === anywhereRecognizer && other === view?.scrollView.panGestureRecognizer
  }

  func gestureRecognizer(_ gestureRecognizer: UIGestureRecognizer, shouldRequireFailureOf other: UIGestureRecognizer) -> Bool {
    gestureRecognizer === anywhereRecognizer && other is UIScreenEdgePanGestureRecognizer
  }

  @objc private func moved(_ pan: UIPanGestureRecognizer) {
    guard mode != .disabled, let view else { return }
    guard let container = view.superview else {
      cancel()
      return
    }
    let width = Double(container.bounds.width)
    let raw = Double(pan.translation(in: container).x)
    let isRTL = view.effectiveUserInterfaceLayoutDirection == .rightToLeft
    switch pan.state {
    case .began:
      let begun: SwipeNavigationAction?
      if pan === catcher {
        begun = lifecycle.beginCaught()
      } else if pan === recognizer {
        begun = lifecycle.begin(.closeTab)
      } else if pan === anywhereRecognizer {
        let resolved = plannedAction ?? resolveAnywhereAction(for: pan, in: view, isRTL: isRTL)
        plannedAction = nil
        guard let resolved else { return }
        let scrollPan = view.scrollView.panGestureRecognizer
        scrollPan.isEnabled = false
        scrollPan.isEnabled = true
        begun = lifecycle.begin(resolved)
      } else {
        return
      }
      catcher.isEnabled = lifecycle.isCatching
      guard let action = begun else { return }
      begin(view: view, container: container, action: action, isRTL: isRTL)
      let signed = raw * action.sign(isRTL: isRTL)
      slop = CGFloat(signed)
      track(view: view, distance: Double(start), width: width, action: action, isRTL: isRTL)
    case .changed:
      guard lifecycle.isTracking, let action = lifecycle.action else { return }
      let signed = raw * action.sign(isRTL: isRTL)
      track(view: view, distance: max(Double(start) + signed - Double(slop), 0), width: width, action: action, isRTL: isRTL)
    case .ended, .cancelled, .failed:
      plannedAction = nil
      guard lifecycle.isTracking, let action = lifecycle.action else { return }
      let sign = action.sign(isRTL: isRTL)
      let signed = raw * sign
      let distance = max(Double(start) + signed - Double(slop), 0)
      let velocity = Double(pan.velocity(in: container).x) * sign
      let commits = pan.state == .ended && PastHistorySwipeRules.commits(distance: distance, velocity: velocity, wasArmed: threshold.isArmed)
      tab?.session?.haptics?.end(&threshold, committed: commits)
      let navigation = lifecycle.end(commits: commits)
      catcher.isEnabled = lifecycle.isCatching
      switch navigation {
      case .goBack: tab?.goBack()
      case .goForward: tab?.goForward()
      case .closeTab, nil: break
      }
      finish(commits: commits, action: action, width: CGFloat(width), velocity: velocity, distance: distance, isRTL: isRTL)
    default:
      break
    }
  }

  private func resolveAnywhereAction(for pan: UIPanGestureRecognizer, in view: WKWebView, isRTL: Bool) -> SwipeNavigationAction? {
    guard let tab else { return nil }
    let travel = pan.translation(in: view)
    let point = pan.location(in: view)
    let velocity = pan.velocity(in: view)
    return PastHistorySwipeRules.action(
      mode: .anywhere,
      dx: Double(travel.x),
      dy: Double(travel.y),
      velocityX: Double(velocity.x),
      velocityY: Double(velocity.y),
      startX: Double(point.x - travel.x),
      width: Double(view.bounds.width),
      isRTL: isRTL,
      canGoBack: view.canGoBack,
      canGoForward: view.canGoForward,
      canClosePastHistory: tab.state.failure == nil || !tab.state.canGoBack
    )
  }

  private func begin(view: WKWebView, container: UIView, action: SwipeNavigationAction, isRTL: Bool) {
    if let settle, settle.state == .active {
      settle.stopAnimation(true)
      self.settle = nil
      start = CGFloat(PastHistorySwipeRules.distance(for: action, visualOffset: Double(view.transform.tx), isRTL: isRTL))
    } else {
      start = 0
      shade.frame = container.bounds
      shade.alpha = 0
      container.insertSubview(shade, belowSubview: view)
    }
    view.alpha = 1
    view.layer.shadowColor = UIColor.black.cgColor
    view.layer.shadowOpacity = 0.18
    view.layer.shadowRadius = 12
    view.layer.shadowPath = UIBezierPath(rect: view.bounds).cgPath
    if let haptics = tab?.session?.haptics {
      haptics.begin(&threshold)
      haptics.track(&threshold, armed: PastHistorySwipeRules.isArmed(distance: Double(start), wasArmed: false))
    }
  }

  private func track(view: WKWebView, distance: Double, width: Double, action: SwipeNavigationAction, isRTL: Bool) {
    tab?.session?.haptics?.track(&threshold, armed: PastHistorySwipeRules.isArmed(distance: distance, wasArmed: threshold.isArmed))
    let offset = PastHistorySwipeRules.visualOffset(for: action, distance: distance, isRTL: isRTL)
    view.transform = CGAffineTransform(translationX: offset, y: 0)
    switch action {
    case .closeTab:
      shade.alpha = CGFloat(PastHistorySwipeRules.shade * (1 - PastHistorySwipeRules.progress(distance: distance, width: width)))
    case .goBack, .goForward:
      shade.alpha = CGFloat(PastHistorySwipeRules.shade * 0.5 * PastHistorySwipeRules.progress(distance: abs(offset), width: PastHistorySwipeRules.historyPeekReach))
    }
  }

  private func finish(commits: Bool, action: SwipeNavigationAction, width: CGFloat, velocity: Double, distance: Double, isRTL: Bool) {
    guard let view else { return }
    let reduced = UIAccessibility.isReduceMotionEnabled
    if action == .closeTab {
      let target = Double(commits ? width : 0)
      let carried = Motion.handoff.landingVelocity(velocity, from: distance, to: target)
      let relative = Motion.relativeVelocity(carried, over: target - distance)
      let timing = UISpringTimingParameters(duration: Motion.handoff.response, bounce: 0, initialVelocity: CGVector(dx: relative, dy: 0))
      let animator = reduced && commits
        ? UIViewPropertyAnimator(duration: Motion.fadeDuration, curve: .easeOut)
        : UIViewPropertyAnimator(duration: Motion.handoff.response, timingParameters: timing)
      let endOffset = width * CGFloat(action.sign(isRTL: isRTL))
      animator.addAnimations { [weak self] in
        if reduced && commits {
          view.alpha = 0
        } else {
          view.transform = commits ? CGAffineTransform(translationX: endOffset, y: 0) : .identity
        }
        self?.shade.alpha = 0
      }
      animator.addCompletion { [weak self, weak view] position in
        guard position == .end else { return }
        let outcome = self?.lifecycle.settled()
        self?.catcher.isEnabled = false
        self?.settle = nil
        self?.shade.removeFromSuperview()
        view?.layer.shadowOpacity = 0
        view?.layer.shadowPath = nil
        if outcome == .closeTab { self?.tab?.closeFromSwipe() }
        view?.transform = .identity
        view?.alpha = 1
      }
      settle = animator
      animator.startAnimation()
      return
    }
    let currentOffset = abs(Double(view.transform.tx))
    let springVelocity: Double = commits
      ? 0
      : Motion.relativeVelocity(Motion.handoff.landingVelocity(velocity, from: currentOffset, to: 0), over: -currentOffset)
    let timing = UISpringTimingParameters(duration: Motion.handoff.response, bounce: 0, initialVelocity: CGVector(dx: springVelocity, dy: 0))
    let animator = reduced
      ? UIViewPropertyAnimator(duration: Motion.fadeDuration, curve: .easeOut)
      : UIViewPropertyAnimator(duration: Motion.handoff.response, timingParameters: timing)
    animator.addAnimations { [weak self] in
      view.transform = .identity
      self?.shade.alpha = 0
    }
    animator.addCompletion { [weak self, weak view] position in
      guard position == .end else { return }
      _ = self?.lifecycle.settled()
      self?.catcher.isEnabled = false
      self?.settle = nil
      self?.shade.removeFromSuperview()
      view?.layer.shadowOpacity = 0
      view?.layer.shadowPath = nil
      view?.transform = .identity
      view?.alpha = 1
    }
    settle = animator
    animator.startAnimation()
  }
}
#endif
