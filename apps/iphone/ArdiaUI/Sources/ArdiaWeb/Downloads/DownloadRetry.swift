#if canImport(UIKit)
import ArdiaShell
import WebKit

nonisolated struct DownloadRetry: Hashable, Sendable {
  let download: String
  let cameFrom: String?
}

extension WebSession {
  public func retries(download: String, in tab: CoreTab, cameFrom: String?) {
    self.tab(for: tab).retry = DownloadRetry(download: download, cameFrom: cameFrom)
  }

  func downloadAnswered(_ tab: WebTab, starts: Bool) {
    let retry = tab.retry
    tab.retry = nil
    guard tab.webView?.backForwardList.currentItem == nil else { return }
    if let retry, starts, let started = downloads.items.last?.id {
      if tab.isPrivate { downloads.removePrivate(ids: [retry.download]) } else { retryStarted?(retry.download, started) }
    }
    guard let model, !tab.isPeek, !tab.isPrivate || model.tabs.tabs.contains(where: { $0.isPrivate && $0.id != tab.id }) else { return }
    if let retry {
      model.closeTab(id: tab.id, goingBackTo: retry.cameFrom)
    } else if let opener = tab.openedFrom {
      model.closeTab(id: tab.id, goingBackTo: opener)
    } else {
      model.closeTab(id: tab.id, by: .app)
    }
    if !tab.isPrivate { emptyTabClosed?(tab.id) }
  }
}
#endif
