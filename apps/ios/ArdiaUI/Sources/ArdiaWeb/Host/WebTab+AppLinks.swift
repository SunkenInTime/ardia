#if canImport(UIKit) && canImport(WebKit)
import ArdiaShell
import Foundation
import UIKit
import WebKit

extension WebSession {
  private static var pathsWithoutApps = AppLinkMisses()

  func openInApp(_ url: URL) async -> Bool {
    guard opensAppLinks() else { return false }
    let key = AppLinkMisses.key(for: url)
    if let key, Self.pathsWithoutApps.contains(key, at: .now) { return false }
    let opened = await openUniversalLink(url)
    if !opened, let key { Self.pathsWithoutApps.insert(key, at: .now) }
    return opened
  }
}

extension WebTab {
  var pageApp: PageApp? {
    guard let app = state.app, let url = state.url, app.isFor(url) else { return nil }
    return app
  }

  func findPageApp() {
    guard let webView, let url = pageURL, NavigationPolicy.isWebPage(url) else { return }
    Task { [weak self, weak webView] in
      guard let webView else { return }
      let content = try? await webView.callAsyncJavaScript(PageApp.script, arguments: [:], in: nil, contentWorld: .defaultClient) as? String
      guard let self, webView === self.webView, self.pageURL == url else { return }
      self.state.app = content.flatMap { PageApp(meta: $0, page: url) }
    }
  }

  public func openInApp() {
    Task { [weak self] in
      await self?.openInAppNow()
    }
  }

  func openInAppNow() async {
    guard let url = state.failure?.failingURL ?? state.url, NavigationPolicy.isWebPage(url) else { return }
    let store = pageApp?.storeURL
    let opened: Bool
    if let session {
      opened = await session.openUniversalLink(url)
    } else {
      opened = await UIApplication.shared.open(url, options: [.universalLinksOnly: true])
    }
    switch PageApp.fallback(opened: opened, storeURL: store) {
    case .opened: break
    case .askAppStore(let storeURL): askToOpenExternal(storeURL, app: .appStore)
    case .unavailable: session?.model?.toasts.show(.noAppCanOpen())
    }
  }
}
#endif
