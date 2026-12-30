#if canImport(UIKit) && canImport(WebKit)
import Foundation
import WebKit

extension WKWebView {
  var committedURL: URL? {
    guard responds(to: NSSelectorFromString("_committedURL")) else { return backForwardList.currentItem?.url ?? url }
    return value(forKey: "_committedURL") as? URL
  }
}
#endif
