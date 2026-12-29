import Foundation

@MainActor
final class SharedWork<Key: Hashable, Value: Sendable> {
  private struct Running {
    let task: Task<(value: Value?, problem: Error?), Never>
    var owners: Set<String>
  }

  private var running: [Key: Running] = [:]
  private var open: Set<String> = []

  var count: Int { running.count }
  var openOwners: Int { open.count }

  func open(owner: String) {
    open.insert(owner)
  }

  func value(for key: Key, owner: String, start: @escaping @MainActor () async -> Value?) async -> Value? {
    guard open.contains(owner) else { return nil }
    if var shared = running[key] {
      shared.owners.insert(owner)
      running[key] = shared
      return tell(await shared.task.value)
    }
    let task = Task { @MainActor in
      let problem = WorkProblem()
      let value = await CurrentWork.$problem.withValue(problem) { await start() }
      return (value: value, problem: problem.error)
    }
    running[key] = Running(task: task, owners: [owner])
    let done = await task.value
    if running[key]?.task == task { running[key] = nil }
    return tell(done)
  }

  private func tell(_ done: (value: Value?, problem: Error?)) -> Value? {
    CurrentWork.problem?.note(done.problem)
    return done.value
  }

  func cancel(owner: String) {
    open.remove(owner)
    for (key, var shared) in running where shared.owners.contains(owner) {
      shared.owners.remove(owner)
      if shared.owners.isEmpty {
        shared.task.cancel()
        running[key] = nil
      } else {
        running[key] = shared
      }
    }
  }
}
