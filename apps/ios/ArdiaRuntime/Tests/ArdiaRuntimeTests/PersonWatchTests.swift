import Testing
import UIKit
@testable import ArdiaShell

@Suite("The window watch that tells whether the person moved on")
struct PersonWatchTests {
  @Test("A touch and a text edit each count once until the watch stops")
  func touchesAndEditsCount() throws {
    let model = AppModel(core: PreviewCoreServices())
    let window = try #require((UIWindow.self as NSObject.Type).init() as? UIWindow)
    let view = PersonWatchView(model: model)
    window.addSubview(view)
    view.removeFromSuperview()
    window.addSubview(view)
    let touches = (window.gestureRecognizers ?? []).compactMap { $0 as? PersonTouch }
    let touch = try #require(touches.first)
    #expect(touches.count == 1)
    touch.touchesBegan([], with: UIEvent())
    #expect(model.personMoves == 1)
    #expect(!touch.cancelsTouchesInView && !touch.delaysTouchesBegan && !touch.delaysTouchesEnded)
    #expect(!touch.canPrevent(UITapGestureRecognizer()))
    NotificationCenter.default.post(name: UITextField.textDidChangeNotification, object: UITextField())
    #expect(model.personMoves == 2)
    view.stop()
    #expect(touch.view == nil)
    NotificationCenter.default.post(name: UITextField.textDidChangeNotification, object: UITextField())
    #expect(model.personMoves == 2)
  }
}
