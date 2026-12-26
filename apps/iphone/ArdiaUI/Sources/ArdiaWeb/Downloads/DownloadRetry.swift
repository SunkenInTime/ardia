#if canImport(UIKit)
import ArdiaShell

nonisolated struct DownloadRetry: Hashable, Sendable {
  let download: String
  let cameFrom: String?
}

extension WebSession {
  public func retries(download: String, in tab: CoreTab, cameFrom: String?) {
    self.tab(for: tab).retry = DownloadRetry(download: download, cameFrom: cameFrom)
  }

  func retryAnswered(_ tab: WebTab, starts: Bool) {
    guard let retry = tab.retry else { return }
    tab.retry = nil
    guard tab.lastCommittedURL == nil else { return }
    if starts, let started = downloads.items.last?.id {
      if tab.isPrivate { downloads.removePrivate(ids: [retry.download]) } else { retryStarted?(retry.download, started) }
    }
    guard let model, !tab.isPrivate || model.tabs.tabs.contains(where: { $0.isPrivate && $0.id != tab.id }) else { return }
    model.closeTab(id: tab.id, goingBackTo: retry.cameFrom)
    if !tab.isPrivate { emptyTabClosed?(tab.id) }
  }
}
#endif
