import Foundation
import Synchronization

nonisolated struct FilterListTurn: Sendable, Equatable {
  let id: String
  let number: Int
}

nonisolated final class FilterListFiles: Sendable {
  nonisolated enum Change: Sendable, Equatable {
    case write(String)
    case delete
  }

  let directory: URL?
  private let taken = Mutex<[String: Int]>([:])
  private let newest = Mutex<[String: Int]>([:])
  private let beforeChange: @Sendable (Change) async -> Void

  init(directory: URL?, beforeChange: @escaping @Sendable (Change) async -> Void = { _ in }) {
    self.directory = directory
    self.beforeChange = beforeChange
  }

  func take(_ id: String) -> FilterListTurn {
    taken.withLock { taken in
      let number = taken[id, default: 0] + 1
      taken[id] = number
      return FilterListTurn(id: id, number: number)
    }
  }

  func isLatest(_ turn: FilterListTurn) -> Bool {
    taken.withLock { $0[turn.id] == turn.number }
  }

  @concurrent
  @discardableResult
  func change(_ change: Change, at turn: FilterListTurn) async -> Bool {
    await beforeChange(change)
    return apply(change, at: turn)
  }

  @discardableResult
  func apply(_ change: Change, at turn: FilterListTurn) -> Bool {
    guard let directory else { return false }
    let file = directory.appending(path: turn.id + ".txt")
    return newest.withLock { newest in
      guard turn.number > newest[turn.id, default: 0] else { return false }
      switch change {
      case .write(let text):
        do {
          try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
          try Data(text.utf8).write(to: file, options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])
        } catch {
          return false
        }
      case .delete:
        try? FileManager.default.removeItem(at: file)
      }
      newest[turn.id] = turn.number
      return true
    }
  }
}
