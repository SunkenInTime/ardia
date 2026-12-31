import ArdiaCoreKit
import ArdiaShell
import ArdiaWeb
import Foundation

public final class DownloadRecorder: DownloadObserving {
  public static let progressInterval: TimeInterval = 2

  private let runtime: CoreRuntime
  private let forward: (any DownloadObserving)?
  private let uptime: () -> TimeInterval
  private let wallClock: () -> Date
  private var lastWrite: [UUID: TimeInterval] = [:]
  private var startTimes: [UUID: Date] = [:]
  private var settled: Set<UUID> = []
  private var replacing: [UUID: String] = [:]
  private let writes: AsyncStream<(record: DownloadRecord, replaced: String?)>.Continuation

  public convenience init(
    runtime: CoreRuntime, forwardingTo forward: (any DownloadObserving)?, uptime: @escaping () -> TimeInterval = { ProcessInfo.processInfo.systemUptime },
    wallClock: @escaping () -> Date = { .now }
  ) {
    self.init(
      runtime: runtime, forwardingTo: forward, uptime: uptime, wallClock: wallClock,
      write: { record in
        guard let client = await runtime.openedClient() else { return false }
        return (try? await client.downloads.put(record: record)) != nil
      },
      remove: { id in (try? await runtime.openedClient()?.downloads.remove(ids: [id])) != nil })
  }

  init(
    runtime: CoreRuntime, forwardingTo forward: (any DownloadObserving)?, uptime: @escaping () -> TimeInterval, wallClock: @escaping () -> Date,
    write: @escaping @Sendable (DownloadRecord) async -> Bool, remove: @escaping @Sendable (String) async -> Bool = { _ in true }
  ) {
    self.runtime = runtime
    self.forward = forward
    self.uptime = uptime
    self.wallClock = wallClock
    let (stream, continuation) = AsyncStream.makeStream(of: (record: DownloadRecord, replaced: String?).self, bufferingPolicy: .unbounded)
    writes = continuation
    Task {
      var removed: Set<String> = []
      for await (record, replaced) in stream {
        guard await write(record), let replaced, !removed.contains(replaced) else { continue }
        if await remove(replaced) { removed.insert(replaced) }
      }
    }
  }

  deinit {
    writes.finish()
  }

  public func downloadChanged(_ item: DownloadCenter.Item) {
    forward?.downloadChanged(item)
    guard let record = record(for: item) else { return }
    writes.yield((record, replacing[item.id]))
    if settled.contains(item.id) { replacing[item.id] = nil }
  }

  func replace(_ failed: String, with started: UUID) {
    replacing[started] = failed
  }

  func record(for item: DownloadCenter.Item) -> DownloadRecord? {
    record(
      id: item.id, name: item.name, isPrivate: item.isPrivate, startedAt: item.startedAt, received: item.received, expected: item.expected,
      phase: item.phase, source: item.sourceURL, walletPass: item.walletPass)
  }

  func record(
    id: UUID, name: String, isPrivate: Bool, startedAt: TimeInterval, received: Int64, expected: Int64?, phase: DownloadCenter.Item.Phase,
    source: URL?, walletPass: WalletPassKind? = nil
  ) -> DownloadRecord? {
    guard !isPrivate, !settled.contains(id) else { return nil }
    let now = uptime()
    let started = startTimes[id] ?? wallClock().addingTimeInterval(startedAt - now)
    if phase == .running {
      if let last = lastWrite[id], now - last < Self.progressInterval { return nil }
      lastWrite[id] = now
      startTimes[id] = started
    } else {
      lastWrite[id] = nil
      startTimes[id] = nil
      settled.insert(id)
    }
    let state: DownloadState
    var failure: String?
    var finished: Int64?
    switch phase {
    case .running:
      state = .running
    case .finished:
      state = .finished
      finished = wallClock().unixMilliseconds
    case .failed(let reason):
      state = reason == .cancelled ? .cancelled : .failed
      failure = reason == .cancelled ? nil : reason.rawValue
      finished = wallClock().unixMilliseconds
    }
    return DownloadRecord(
      id: id.uuidString.lowercased(),
      sourceUrl: DownloadCenter.retryableURL(source)?.absoluteString ?? "",
      fileName: cleanFileName(name: name),
      mimeType: walletPass?.rawValue,
      expectedBytes: expected,
      receivedBytes: received,
      state: state,
      failure: failure,
      startedMs: started.unixMilliseconds,
      finishedMs: finished
    )
  }
}
