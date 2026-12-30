import Foundation

nonisolated struct HistoryStep: Sendable {
  private var asked: URLRequest?
  private var asksHistory = false
  private var item: URL?
  private var isWaiting = false
  private var reopening: URL?
  private var isReplaced = false
  private(set) var isStopped = false

  var redirect: URLRequest? { isWaiting ? asked : nil }
  var isReopenStopped: Bool { isStopped && reopening != nil }

  mutating func pageAsked() {
    isWaiting = false
  }

  mutating func allowed(_ request: URLRequest, isHistory: Bool) {
    asked = request
    asksHistory = isHistory
  }

  mutating func started(from page: URL?) {
    left()
    if asksHistory, let page, Self.site(of: page) == asked?.url.flatMap(Self.site) { item = asked?.url }
    asked = nil
  }

  mutating func left() {
    item = nil
    isWaiting = false
    if reopening == nil { isStopped = false }
  }

  mutating func ended() {
    reopening = nil
    isReplaced = false
    left()
  }

  mutating func returned(to url: URL) -> Bool {
    guard url == item, let asked = asked?.url, Self.site(of: asked) != Self.site(of: url) else { return false }
    isWaiting = true
    return true
  }

  mutating func reopened(_ url: URL, isStopped: Bool) {
    ended()
    reopening = url
    self.isStopped = isStopped
  }

  mutating func stop() {
    isStopped = item != nil || reopening != nil
  }

  mutating func refuses(_ url: URL?, isLink: Bool) -> Bool {
    guard isReopenStopped else { return false }
    guard !isLink, url == reopening else {
      isReplaced = true
      return false
    }
    defer { if isReplaced { ended() } }
    return isReplaced
  }

  mutating func reopenStarted() -> Bool {
    defer { ended() }
    return isReopenStopped
  }

  private static func site(of url: URL) -> String? {
    url.host().map { PageHost.registrable($0.lowercased()) }
  }
}
