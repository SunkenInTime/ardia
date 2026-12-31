#if os(iOS)
import ArdiaShell
import Observation
import PassKit
import UIKit

final class WalletPresenter: NSObject, PKAddPassesViewControllerDelegate, UIAdaptivePresentationControllerDelegate {
  var onIdle: () -> Void = {}
  var onFailure: () -> Void = {}
  var showsPrivate: () -> Bool = { false }
  var isActive = UIApplication.shared.applicationState == .active {
    didSet { update() }
  }
  private var queue = WalletQueue()
  private var loading: Task<Void, Never>?
  private var sheet: PKAddPassesViewController?
  private var isOnScreen = false
  private var isDismissing = false
  private var isWatching = false

  func offer(_ offer: WalletQueue.Offer, canAddPasses: Bool = PKAddPassesViewController.canAddPasses()) -> Bool {
    defer { update() }
    guard offer.kind.isSupported, canAddPasses else { return false }
    queue.add(offer)
    return true
  }

  func update() {
    guard !isDismissing else { return }
    if isOnScreen, sheet?.presentingViewController == nil {
      giveBack()
    }
    switch queue.next(isActive: isActive, showsPrivate: showsPrivate()) {
    case .keep:
      if isActive, queue.current == nil { onIdle() }
    case .hide:
      dismiss()
      Task { [weak self] in self?.update() }
    case .show(let offer):
      loading = Task { [weak self] in
        let pass = await WalletPass.load(offer.file, kind: offer.kind)
        guard let self, !Task.isCancelled else { return }
        loading = nil
        guard let made = pass?.controller() else {
          queue.closed()
          onFailure()
          update()
          return
        }
        made.delegate = self
        let departure = WalletDeparture()
        departure.onLeave = { [weak self, weak made] in
          Task {
            guard let self, let made, made === self.sheet else { return }
            self.update()
          }
        }
        made.view.addSubview(departure)
        sheet = made
        present(made)
      }
    }
    watch()
  }

  func forgetPrivate() {
    guard queue.forgetPrivate() else { return }
    dismiss()
    update()
  }

  func addPassesViewControllerDidFinish(_ controller: PKAddPassesViewController) {
    guard controller === sheet else { return }
    dismissSheet { controller.dismiss(animated: true, completion: $0) }
  }

  func dismissSheet(_ dismiss: (@escaping @MainActor @Sendable () -> Void) -> Void) {
    isDismissing = true
    forgetSheet()
    dismiss { [weak self] in
      self?.isDismissing = false
      self?.update()
    }
  }

  func presentationControllerDidDismiss(_ presentationController: UIPresentationController) {
    guard presentationController.presentedViewController === sheet else { return }
    forgetSheet()
    update()
  }

  private func forgetSheet() {
    sheet = nil
    isOnScreen = false
    queue.closed()
  }

  private func dismiss() {
    loading?.cancel()
    loading = nil
    let previous = sheet
    sheet = nil
    isOnScreen = false
    previous?.presentingViewController?.dismiss(animated: false)
  }

  private func giveBack() {
    sheet = nil
    isOnScreen = false
    queue.putBack()
    watch()
  }

  private func present(_ made: PKAddPassesViewController) {
    guard made === sheet, let offer = queue.current else { return }
    let scene = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first { $0.activationState == .foregroundActive }
    guard isActive, !offer.isPrivate || showsPrivate(), var top = scene?.keyWindow?.rootViewController else { return giveBack() }
    while let next = top.presentedViewController {
      if next.isBeingDismissed || next.isBeingPresented, let transition = next.transitionCoordinator {
        let queued = transition.animate(alongsideTransition: nil) { [weak self, weak made] _ in
          if let made { self?.present(made) }
        }
        if !queued { giveBack() }
        return
      }
      top = next
    }
    top.present(made, animated: true)
    made.presentationController?.delegate = self
    isOnScreen = true
  }

  private func watch() {
    guard queue.holdsPrivate, !isWatching else { return }
    isWatching = true
    withObservationTracking {
      _ = showsPrivate()
    } onChange: { [weak self] in
      Task { @MainActor in
        self?.isWatching = false
        self?.update()
      }
    }
  }
}

private final class WalletDeparture: UIView {
  var onLeave: () -> Void = {}

  override func didMoveToWindow() {
    super.didMoveToWindow()
    if window == nil { onLeave() }
  }
}
#endif
