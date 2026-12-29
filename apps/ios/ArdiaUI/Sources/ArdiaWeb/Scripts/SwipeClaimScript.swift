import Foundation

nonisolated enum SwipeClaimScript {
  static func arguments(x: Double, y: Double) -> [String: Any] { ["x": x, "y": y] }

  static let source = #"""
    const viewport = window.visualViewport;
    const clientX = x - (viewport ? viewport.pageLeft - viewport.offsetLeft : window.scrollX);
    const clientY = y - (viewport ? viewport.pageTop - viewport.offsetTop : window.scrollY);
    let element = document.elementFromPoint(clientX, clientY);
    while (element?.shadowRoot) {
      const inner = element.shadowRoot.elementFromPoint(clientX, clientY);
      if (!inner || inner === element) { break; }
      element = inner;
    }
    while (element) {
      if (element.matches('iframe, input[type="range"], video[controls], audio[controls]')) { return true; }
      const action = getComputedStyle(element).touchAction || 'auto';
      if (!/auto|manipulation|pan-x/.test(action)) { return true; }
      element = element.assignedSlot || element.parentElement || element.getRootNode().host;
    }
    return false;
    """#
}
