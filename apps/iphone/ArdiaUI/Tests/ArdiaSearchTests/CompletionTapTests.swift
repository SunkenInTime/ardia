import Foundation
import Testing
@testable import ArdiaSearch
#if canImport(UIKit)
import UIKit
#endif

@MainActor
struct CompletionTapTests {
  @Test func theCompletionTargetStaysWiredToAccept() throws {
    let source = URL(fileURLWithPath: #filePath)
      .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
      .appending(path: "Sources/ArdiaSearch/Field/SearchTextField.swift")
    let field = try String(contentsOf: source, encoding: .utf8)
    #expect(field.contains("completionTarget.addTarget(self, action: #selector(acceptPressed), for: .touchUpInside)"))
  }

#if canImport(UIKit)
  @Test func tappingTheCompletionAcceptsIt() throws {
    let windowType: UIView.Type = UIWindow.self
    let window = try #require(windowType.init(frame: CGRect(x: 0, y: 0, width: 390, height: 200)) as? UIWindow)
    let field = CompletingTextField(frame: CGRect(x: 0, y: 0, width: 390, height: 44))
    window.addSubview(field)
    window.isHidden = false
    field.text = "git"
    try #require(field.becomeFirstResponder())
    field.selectedTextRange = field.textRange(from: field.endOfDocument, to: field.endOfDocument)
    var accepted = 0
    field.onAccept = {
      accepted += 1
      return true
    }
    field.completion = "hub.com"
    field.layoutIfNeeded()
    let caret = field.textInputView.convert(field.caretRect(for: field.endOfDocument), to: field)
    let target = try #require(field.hitTest(CGPoint(x: caret.maxX + 10, y: field.bounds.midY), with: nil) as? UIButton)
    for action in target.actions(forTarget: field, forControlEvent: .touchUpInside) ?? [] {
      field.perform(Selector(action))
    }
    #expect(accepted == 1)
  }
#endif
}
