import Foundation

@MainActor
final class WorkProblem {
  private(set) var error: Error?

  func note(_ error: Error?) {
    if let error, !(error is CancellationError) { self.error = error }
  }
}

enum CurrentWork {
  @TaskLocal static var problem: WorkProblem?
}
