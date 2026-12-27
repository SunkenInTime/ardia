import Foundation

nonisolated let progressBeforeLoadStarts = 0.1

struct LoadStart<Load: AnyObject> {
  private enum PageLoad { case none, expected, asked }

  private struct Request {
    let load: Load
    let traversalTarget: URL?
    var isAsked = false
    var isStopped = false
    var isBeforePageLoad = false
  }

  private var requests: [Request] = []
  private var pageLoad = PageLoad.none
  private var stopsPageLoad = false

  var isWaiting: Bool { !requests.isEmpty || pageLoad != .none }
  var holdsStop: Bool { stopsPageLoad || requests.contains(where: \.isStopped) }

  var stopsNewestLoad: Bool {
    guard let newest = requests.last, !newest.isBeforePageLoad else { return stopsPageLoad }
    return newest.isStopped
  }

  static func restoring() -> LoadStart {
    LoadStart(pageLoad: .expected)
  }

  mutating func requested(_ load: Load, traversalTarget: URL? = nil) {
    if traversalTarget == nil { dropStop() }
    requests.append(Request(load: load, traversalTarget: traversalTarget))
  }

  mutating func asked(traversalTarget: URL? = nil) {
    if let index = requests.firstIndex(where: { !$0.isAsked && $0.traversalTarget == traversalTarget }) {
      if !requests[index].isStopped { dropStop() }
      requests[index].isAsked = true
      return
    }
    if pageLoad != .expected {
      dropStop()
      for index in requests.indices where requests[index].isAsked { requests[index].isBeforePageLoad = true }
    }
    pageLoad = .asked
  }

  mutating func holdStop(isLoading: Bool, progress: Double) -> Bool {
    guard isWaiting, isLoading, progress <= progressBeforeLoadStarts else {
      dropStop()
      return false
    }
    for index in requests.indices { requests[index].isStopped = true }
    stopsPageLoad = pageLoad != .none
    return true
  }

  mutating func startsStopped(_ started: Load?) -> Bool {
    guard let own = requests.firstIndex(where: { $0.load === started }) else {
      defer {
        requests.removeAll(where: \.isBeforePageLoad)
        settlePageLoad()
      }
      return stopsPageLoad
    }
    let request = requests[own]
    requests.removeFirst(own + 1)
    if !request.isBeforePageLoad { settlePageLoad() }
    return request.isStopped
  }

  private mutating func settlePageLoad() {
    pageLoad = .none
    stopsPageLoad = false
  }

  private mutating func dropStop() {
    for index in requests.indices { requests[index].isStopped = false }
    stopsPageLoad = false
  }
}
