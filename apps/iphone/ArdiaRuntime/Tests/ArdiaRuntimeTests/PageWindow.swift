import Testing
import UIKit
@testable import ArdiaWeb

final class PageWindow {
  private let window: UIWindow

  init() throws {
    window = try #require((UIWindow.self as NSObject.Type).init() as? UIWindow)
    window.frame = CGRect(x: 0, y: 0, width: 390, height: 844)
    window.isHidden = false
  }

  @discardableResult
  func show(_ tab: WebTab) throws -> WebTab {
    try show(try #require(tab.webView))
    return tab
  }

  @discardableResult
  func show<Page: UIView>(_ page: Page) throws -> Page {
    page.frame = window.bounds
    window.addSubview(page)
    try #require(page.window != nil)
    return page
  }

  func close() {
    window.isHidden = true
  }
}
