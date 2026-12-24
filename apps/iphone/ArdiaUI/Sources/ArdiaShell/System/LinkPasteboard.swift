#if canImport(UIKit)
import UIKit
import UniformTypeIdentifiers

public enum LinkPasteboard {
  public static let privateLifetime: TimeInterval = 120

  public static func items(for link: CleanLink) -> [[String: Any]] {
    if let markdown = link.markdown { return [[UTType.utf8PlainText.identifier: markdown]] }
    return [[UTType.url.identifier: link.url, UTType.utf8PlainText.identifier: link.url.absoluteString]]
  }

  public static func options(isPrivate: Bool, now: Date = .now) -> [UIPasteboard.OptionsKey: Any] {
    isPrivate ? [.localOnly: true, .expirationDate: now.addingTimeInterval(privateLifetime)] : [:]
  }

  public static func copy(_ link: CleanLink, isPrivate: Bool, to pasteboard: UIPasteboard = .general) {
    if isPrivate || link.markdown != nil {
      pasteboard.setItems(items(for: link), options: options(isPrivate: isPrivate))
    } else {
      pasteboard.url = link.url
    }
  }
}
#endif
