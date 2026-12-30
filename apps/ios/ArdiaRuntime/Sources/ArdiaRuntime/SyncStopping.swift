import Foundation

nonisolated public struct SyncStopping: Codable, Hashable, Sendable {
  public static let currentVersion = 1
  public static let file = "stopping.json"
  static let files = [file, "stopping-2.json"]
  public static let mostGhosts = 16

  public var version: Int
  public var pending: SyncPairing?
  public var ghosts: [String]
  var savedAt: Int64?
  var landed: String?

  public init(pending: SyncPairing?, ghosts: [String]) {
    version = Self.currentVersion
    self.pending = pending
    self.ghosts = Self.unique(ghosts, excluding: pending?.deviceId)
  }

  public var deviceIds: [String] { (pending.map { [$0.deviceId] } ?? []) + ghosts }

  public static func unique(_ ids: [String], excluding: String?) -> [String] {
    var seen = Set<String>()
    let kept = ids.filter { $0 != excluding && LegacySyncPairing.isDeviceId($0) && seen.insert($0).inserted }
    return Array(kept.prefix(mostGhosts))
  }

  struct Slots {
    var list: SyncStopping?
    var writable: [URL] = []
    var problem: (any Error)?
    var stored = 0

    func finishExpoCleanup(using secrets: SyncSecrets) throws {
      guard var list, let stopped = list.pending, stopped.needsExpoCleanup == true else { return }
      try secrets.removeMatchingExpo(deviceId: stopped.deviceId)
      list.pending?.needsExpoCleanup = nil
      try save(list)
    }

    func save(_ list: SyncStopping) throws {
      var next = list
      next.savedAt = max(Int64(Date.now.timeIntervalSince1970 * 1_000_000), (self.list?.savedAt ?? 0) + 1)
      next.landed = next.landed ?? self.list?.landed
      let finished = next.pending == nil && next.ghosts.isEmpty
      if finished, stored < 2, problem == nil { return clear() }
      if let problem, writable.isEmpty { throw problem }
      try FileManager.default.createDirectory(at: writable[0].deletingLastPathComponent(), withIntermediateDirectories: true)
      try JSONEncoder().encode(next).write(to: writable[0], options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])
      let removed = writable.dropFirst().map(Self.remove)
      if finished, problem == nil, removed.allSatisfy({ $0 }) { _ = Self.remove(writable[0]) }
    }

    func clear() {
      for file in writable { _ = Self.remove(file) }
    }

    private static func remove(_ file: URL) -> Bool {
      try? FileManager.default.removeItem(at: file)
      return !FileManager.default.fileExists(atPath: file.path(percentEncoded: false))
    }
  }

  static func read(directory: URL) -> Slots {
    var slots = Slots()
    var found: [SyncStopping] = []
    for file in files.map({ directory.appending(path: $0) }) {
      do {
        let handle = try FileHandle(forReadingFrom: file)
        defer { try? handle.close() }
        if let stored = decode(try handle.read(upToCount: SyncPairing.largest + 1)) { found.append(stored) }
        slots.writable.append(file)
      } catch let error as CocoaError where error.code == .fileNoSuchFile || error.code == .fileReadNoSuchFile {
        slots.writable.append(file)
      } catch {
        slots.problem = error
      }
    }
    if found.count == 2, found[0].savedAt ?? 0 > found[1].savedAt ?? 0 { found.swapAt(0, 1) }
    slots.stored = found.count
    slots.list = found.reduce(nil) { older, newer in newer.merged(over: older) }
    return slots
  }

  private static func decode(_ data: Data?) -> SyncStopping? {
    guard let data, data.count <= SyncPairing.largest,
      let stored = try? JSONDecoder().decode(SyncStopping.self, from: data), stored.version == currentVersion
    else { return nil }
    let pending = stored.pending.flatMap { LegacySyncPairing.isDeviceId($0.deviceId) ? $0 : nil }
    var list = SyncStopping(pending: pending, ghosts: stored.ghosts)
    list.savedAt = stored.savedAt
    list.landed = stored.landed
    return list
  }

  private func merged(over older: SyncStopping?) -> SyncStopping {
    guard let older else { return self }
    let waiting = older.pending?.deviceId == landed ? nil : older.pending
    let unfinished = waiting.map { [$0.deviceId] } ?? []
    var list = SyncStopping(pending: pending ?? waiting, ghosts: unfinished + ghosts + older.ghosts.filter { $0 != landed })
    list.savedAt = savedAt
    list.landed = landed
    return list
  }

  public static func load(directory: URL) -> SyncStopping? {
    read(directory: directory).list.flatMap { $0.deviceIds.isEmpty ? nil : $0 }
  }

  public static func record(_ pairing: SyncPairing, directory: URL, prioritizing ghosts: [String] = []) throws {
    let slots = read(directory: directory)
    let unfinished = slots.list?.pending.map { [$0.deviceId] } ?? []
    try slots.save(SyncStopping(pending: pairing, ghosts: ghosts + unfinished + pairing.ghosts + (slots.list?.ghosts ?? [])))
  }

  public static func ghost(_ ids: [String], directory: URL) throws {
    guard !ids.isEmpty else { return }
    let slots = read(directory: directory)
    try slots.save(SyncStopping(pending: slots.list?.pending, ghosts: ids + (slots.list?.ghosts ?? [])))
  }

  public static func landed(_ deviceId: String, directory: URL) throws {
    let slots = read(directory: directory)
    guard let list = slots.list, list.pending?.deviceId == deviceId else { return }
    var next = SyncStopping(pending: nil, ghosts: list.ghosts)
    next.landed = deviceId
    try slots.save(next)
  }
}
