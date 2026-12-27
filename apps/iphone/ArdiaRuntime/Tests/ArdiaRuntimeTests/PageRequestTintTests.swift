import SwiftUI
import Testing
import UIKit
@testable import ArdiaWeb
import ArdiaDesign

@Suite("Dialogs without the Space's colour")
struct PageRequestTintTests {
  static let textColor = "_titleTextColor"

  @Test("The Space's colour stays off the question, so the text on its blue button is readable")
  func leavesTheTintOut() async throws {
    let page = PageState(tabID: "asks", isPrivate: true)
    page.isLive = true
    let alert = try await question(over: Color.white.modifier(PageRequestPresenter(page: page))) {
      page.enqueue(PageRequest(kind: .download(fileName: "holiday-photos.zip", canView: false), host: "example.com") { _ in })
    }
    #expect(alert.preferredAction?.title == "Download")
    #expect(alert.actions.count == 2)
    try expectNoTint(in: alert)
  }

  @Test("The Space's colour stays off Ardia's own alerts and confirmation dialogs", arguments: [true, false])
  func leavesTheTintOutOfOwnDialogs(sheet: Bool) async throws {
    let alert = try await question(over: Color.white.asks { view in
      if sheet {
        view.confirmationDialog("Translate with Google?", isPresented: .constant(true), titleVisibility: .visible) { Button("Translate") {} }
      } else {
        view.alert("New Group", isPresented: .constant(true)) { Button("Create") {} }
      }
    }) {}
    #expect(alert.actions.contains { $0.title == (sheet ? "Translate" : "Create") })
    try expectNoTint(in: alert)
  }

  private func question(over content: some View, asking: () -> Void) async throws -> UIAlertController {
    let controller = UIHostingController(rootView: content.tint(.red))
    let window = try #require((UIWindow.self as NSObject.Type).init() as? UIWindow)
    window.frame = CGRect(x: 0, y: 0, width: 402, height: 874)
    window.rootViewController = controller
    window.makeKeyAndVisible()
    window.layoutIfNeeded()
    defer { window.isHidden = true }
    asking()
    for _ in 0..<200 {
      try await Task.sleep(for: .milliseconds(25))
      if let alert = controller.presentedViewController as? UIAlertController { return alert }
    }
    return try #require(nil as UIAlertController?, "no question came up")
  }

  private func expectNoTint(in alert: UIAlertController) throws {
    for action in alert.actions {
      try #require(action.responds(to: NSSelectorFromString(Self.textColor)))
      #expect(action.value(forKey: Self.textColor) == nil, "\(action.title ?? "") takes the Space's colour")
    }
  }
}
