#if canImport(UIKit)
import SwiftUI
import UIKit
import UIKit.UIGestureRecognizerSubclass

struct PersonWatch: UIViewRepresentable {
  let model: AppModel

  func makeUIView(context: Context) -> PersonWatchView { PersonWatchView(model: model) }
  func updateUIView(_ view: PersonWatchView, context: Context) {}
  static func dismantleUIView(_ view: PersonWatchView, coordinator: ()) { view.stop() }
}

final class PersonWatchView: UIView {
  private weak var model: AppModel?
  private let touch: PersonTouch

  init(model: AppModel) {
    self.model = model
    touch = PersonTouch(model: model)
    super.init(frame: .zero)
    isUserInteractionEnabled = false
    for edit in [UITextField.textDidChangeNotification, UITextView.textDidChangeNotification] {
      NotificationCenter.default.addObserver(self, selector: #selector(edited), name: edit, object: nil)
    }
  }

  required init?(coder: NSCoder) { nil }

  override func didMoveToWindow() {
    super.didMoveToWindow()
    guard let window, window !== touch.view else { return }
    touch.view?.removeGestureRecognizer(touch)
    window.addGestureRecognizer(touch)
  }

  func stop() {
    touch.view?.removeGestureRecognizer(touch)
    NotificationCenter.default.removeObserver(self)
  }

  @objc private func edited() { model?.personActed() }
}

final class PersonTouch: UIGestureRecognizer, UIGestureRecognizerDelegate {
  private weak var model: AppModel?

  init(model: AppModel) {
    self.model = model
    super.init(target: nil, action: nil)
    cancelsTouchesInView = false
    delaysTouchesEnded = false
    delegate = self
  }

  override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent) {
    model?.personActed()
    state = .failed
  }

  override func canPrevent(_ other: UIGestureRecognizer) -> Bool { false }
  override func canBePrevented(by other: UIGestureRecognizer) -> Bool { false }

  func gestureRecognizer(_ gestureRecognizer: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool {
    true
  }
}
#endif
