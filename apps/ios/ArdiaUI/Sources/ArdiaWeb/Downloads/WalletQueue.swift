import ArdiaShell
import Foundation

struct WalletQueue: Hashable {
  struct Offer: Hashable {
    var file: URL
    var isPrivate: Bool
    var kind: WalletPassKind = .single
  }

  enum Step: Equatable {
    case keep
    case hide
    case show(Offer)
  }

  private(set) var waiting: [Offer] = []
  private(set) var current: Offer?

  var holdsPrivate: Bool {
    current?.isPrivate == true || waiting.contains { $0.isPrivate }
  }

  mutating func add(_ offer: Offer) {
    guard current != offer, !waiting.contains(offer) else { return }
    waiting.append(offer)
  }

  mutating func next(isActive: Bool, showsPrivate: Bool) -> Step {
    func canShow(_ offer: Offer) -> Bool {
      isActive && (!offer.isPrivate || showsPrivate)
    }
    if let current {
      guard current.isPrivate, !canShow(current) else { return .keep }
      putBack()
      return .hide
    }
    guard let index = waiting.firstIndex(where: canShow) else { return .keep }
    let offer = waiting.remove(at: index)
    current = offer
    return .show(offer)
  }

  mutating func closed() {
    current = nil
  }

  mutating func putBack() {
    if let current { waiting.insert(current, at: 0) }
    current = nil
  }

  mutating func forgetPrivate() -> Bool {
    waiting.removeAll { $0.isPrivate }
    guard current?.isPrivate == true else { return false }
    current = nil
    return true
  }
}
