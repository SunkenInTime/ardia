import Foundation
import Testing

func waitForPage(_ what: String, seen: () -> String = { "" }, _ isThere: () async -> Bool) async throws {
  while await !isThere() {
    do {
      try await Task.sleep(for: .milliseconds(20))
    } catch {
      Issue.record("the test ended while waiting for \(what)\(seen())")
      throw error
    }
  }
}
