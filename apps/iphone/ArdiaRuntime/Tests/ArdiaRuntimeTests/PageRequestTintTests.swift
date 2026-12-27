import SwiftUI
import Testing
import UIKit
@testable import ArdiaWeb

@Suite("A page's question")
struct PageRequestTintTests {
  static let textColor = "_titleTextColor"

  @Test("The Space's colour stays off the question, so the text on its blue button is readable")
  func leavesTheTintOut() async throws {
    let page = PageState(tabID: "asks", isPrivate: true)
    page.isLive = true
    let controller = UIHostingController(rootView: Color.white.modifier(PageRequestPresenter(page: page)).tint(.red))
    let window = try #require((UIWindow.self as NSObject.Type).init() as? UIWindow)
    window.frame = CGRect(x: 0, y: 0, width: 402, height: 874)
    window.rootViewController = controller
    window.makeKeyAndVisible()
    window.layoutIfNeeded()
    page.enqueue(PageRequest(kind: .download(fileName: "holiday-photos.zip", canView: false), host: "example.com") { _ in })
    var question: UIAlertController?
    for _ in 0..<200 where question == nil {
      try await Task.sleep(for: .milliseconds(25))
      question = controller.presentedViewController as? UIAlertController
    }
    let alert = try #require(question)
    #expect(alert.preferredAction?.title == "Download")
    #expect(alert.actions.count == 2)
    for action in alert.actions {
      try #require(action.responds(to: NSSelectorFromString(Self.textColor)))
      #expect(action.value(forKey: Self.textColor) == nil, "\(action.title ?? "") takes the Space's colour")
    }
    window.isHidden = true
  }
}
