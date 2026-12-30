import Foundation
import Testing
@testable import ArdiaRuntime

@Suite("Expo sync pairing migration")
struct LegacySyncPairingTests {
  static let deviceId = "q3vbn7ylhmd4c2xkp6tzw5rf4a"
  static let retiringId = "a4fr5wzt6pkx2c4dmhly7nbv3q"

  let scratch: Scratch
  let sync: URL
  let picked: URL

  init() throws {
    scratch = try Scratch()
    sync = scratch.paths.sync
    picked = scratch.root.appending(path: "iCloud", directoryHint: .isDirectory)
    try FileManager.default.createDirectory(at: picked.appending(path: "Ardia Sync", directoryHint: .isDirectory), withIntermediateDirectories: true)
    try FileManager.default.createDirectory(at: sync, withIntermediateDirectories: true)
  }

  func expoMeta(enabled: Bool = true, subfolder: String? = "Ardia Sync", retiring: String? = nil, outOfSync: Bool = false) throws -> String {
    let bookmark = try picked.bookmarkData(options: [], includingResourceValuesForKeys: nil, relativeTo: nil).base64EncodedString()
    let subfolderField = subfolder.map { "\"subfolder\":\"\($0)\"," } ?? ""
    let retiringField = retiring.map { ",\"retiringDeviceId\":\"\($0)\"" } ?? ""
    return """
      {"deviceId":"\(Self.deviceId)","deviceName":"Luke’s iPhone","folder":{"bookmark":"\(bookmark)",\(subfolderField)"name":"Ardia Sync"},\
      "enabled":\(enabled),"setupAt":786543210.123,"lastSyncedAt":786549999.5,"selectedProfileId":"p1","outOfSync":\(outOfSync),\
      "visitsSyncedThrough":786540000,"chainSeen":true,"loginsAwaitFolderRead":false\(retiringField)}
      """
  }

  func writeExpo(_ json: String) throws {
    try Data(json.utf8).write(to: sync.appending(path: LegacySyncPairing.expoFile))
  }

  func migrate(_ entropy: @escaping (String) throws(KeychainProblem) -> Data) throws -> LegacySyncPairing.Outcome {
    try LegacySyncPairing.migrate(directory: sync, defaultDeviceName: "iPhone", readEntropy: entropy)
  }

  @Test(
    "A changed Expo file preserves cleanup ids at the migration boundary",
    arguments: ["replace", "update", "stop", "loss"], [false, true])
  func cleanupAtMigration(change: String, blocked: Bool) throws {
    defer { scratch.remove() }
    let store = SyncPairingStore(directory: sync)
    let id = change == "replace" ? "previous" : Self.deviceId
    let current = SyncPairing(
      deviceId: id, deviceName: "Phone", folderBookmark: Data([1]), folderName: "Sync", folderIdentity: "old",
      ghosts: ["older"], expoSeen: "")
    try store.save(current)
    let stopping = change == "stop"
    try writeExpo(try expoMeta(enabled: !stopping, retiring: stopping ? id : Self.retiringId, outOfSync: change == "loss"))
    let slots = SyncStopping.files.map { sync.appending(path: $0) }
    if blocked {
      for slot in slots { try FileManager.default.createDirectory(at: slot, withIntermediateDirectories: false) }
    }
    func adopt() throws -> LegacySyncPairing.Outcome {
      try LegacySyncPairing.migrate(directory: sync, defaultDeviceName: "Phone", replacing: current) { _ throws(KeychainProblem) in
        Data(count: 32)
      }
    }
    if blocked && change != "update" {
      #expect(try adopt() == .later)
      #expect(try store.load() == current)
      #expect(try !LegacySyncPairing.unhandledExpo(directory: sync).isHandled)
      for slot in slots { try FileManager.default.removeItem(at: slot) }
    }
    let outcome = try adopt()
    #expect(try LegacySyncPairing.unhandledExpo(directory: sync).isHandled)
    let saved = try store.load()
    let queued = SyncStopping.load(directory: sync)
    switch (change, outcome) {
    case ("replace", .migrated(let next)):
      #expect(saved == next)
      #expect(queued?.ghosts == [id, "older"])
    case ("update", .migrated(let next)):
      #expect(saved == next)
      #expect(next.ghosts == [Self.retiringId, "older"])
      #expect(queued == nil)
    case ("stop", .stopping(let pending)):
      #expect(queued?.pending == pending)
      #expect(queued?.ghosts == ["older"])
    case ("loss", .lost):
      #expect(saved == nil)
      #expect(try LegacySyncPairing.retiring(directory: sync) == [id, Self.retiringId])
      #expect(queued?.ghosts == ["older"])
    default:
      Issue.record("Unexpected outcome for \(change): \(outcome)")
    }
  }

  @Test("An Expo stop uses the pending slot and keeps the newest ghosts first", arguments: [false, true])
  func stopWithFullQueue(previousStop: Bool) throws {
    defer { scratch.remove() }
    let full = (0..<SyncStopping.mostGhosts).map { "old\($0)" }
    var current = SyncPairing(
      deviceId: Self.deviceId, deviceName: "Phone", folderBookmark: Data([1]), folderName: "Sync", folderIdentity: "old")
    if previousStop {
      var pending = current
      pending.deviceId = "pending"
      try SyncStopping.record(pending, directory: sync)
      current.ghosts = full
    } else {
      try SyncStopping.ghost(full, directory: sync)
    }
    try SyncPairingStore(directory: sync).save(current)
    try writeExpo(try expoMeta(enabled: false, retiring: current.deviceId))
    _ = try LegacySyncPairing.migrate(directory: sync, defaultDeviceName: "Phone", replacing: current) { _ throws(KeychainProblem) in
      throw .missing
    }
    #expect(SyncStopping.load(directory: sync)?.deviceIds == [current.deviceId] + full)
    try SyncStopping.landed(current.deviceId, directory: sync)
    #expect(SyncStopping.load(directory: sync)?.ghosts == full)
  }

  @Test("A paired Expo install keeps its device id, folder and chain state")
  func migratesPairing() throws {
    defer { scratch.remove() }
    try writeExpo(try expoMeta(retiring: Self.retiringId))
    var asked: [String] = []
    let outcome = try migrate { id throws(KeychainProblem) in
      asked.append(id)
      return Data(repeating: 7, count: 32)
    }
    guard case .migrated(let pairing) = outcome else {
      Issue.record("expected a migrated pairing, got \(outcome)")
      return
    }
    #expect(asked == [Self.deviceId])
    #expect(pairing.deviceId == Self.deviceId)
    #expect(pairing.deviceName == "Luke’s iPhone")
    #expect(pairing.chainSeen)
    #expect(pairing.folderSubfolder == "Ardia Sync")
    #expect(pairing.folderName == "Ardia Sync")
    #expect(pairing.ghosts == [Self.retiringId])
    #expect(pairing.folderIdentity == LegacySyncPairing.expoIdentity(scope: picked, subfolder: "Ardia Sync"))
    #expect(pairing.folderIdentity.hasSuffix("/Ardia%20Sync/"))
    #expect(try SyncPairingStore(directory: sync).load() == pairing)
    #expect(try migrate { _ throws(KeychainProblem) in Data(count: 32) } == .nothing)
  }

  @Test("sync.json stays where the Expo app left it, byte for byte, whatever the outcome", arguments: ["migrated", "lost", "later", "off"])
  func expoFileIsNeverTouched(outcome: String) throws {
    defer { scratch.remove() }
    try writeExpo(try expoMeta(enabled: outcome != "off", retiring: Self.retiringId))
    let file = sync.appending(path: LegacySyncPairing.expoFile)
    let before = try ExpoFileState(file)
    for _ in 0..<2 {
      _ = try migrate { _ throws(KeychainProblem) in
        switch outcome {
        case "lost": throw .missing
        case "later": throw .unavailable
        default: return Data(repeating: 1, count: 32)
        }
      }
      #expect(try ExpoFileState(file) == before)
    }
  }

  @Test("A sync.json the Expo app wrote again after a reinstall is carried over again")
  func rewrittenExpoFileMigratesAgain() throws {
    defer { scratch.remove() }
    try writeExpo(try expoMeta())
    #expect(try migrate { _ throws(KeychainProblem) in throw .missing } == .lost(retiring: [Self.deviceId]))
    #expect(try migrate { _ throws(KeychainProblem) in Data(count: 32) } == .nothing)
    try writeExpo(try expoMeta(retiring: Self.retiringId))
    guard case .migrated = try migrate({ _ throws(KeychainProblem) in Data(count: 32) }) else {
      Issue.record("expected the new Expo pairing to migrate")
      return
    }
  }

  @Test("A picked folder that already holds the chains has no subfolder")
  func pickedFolderIsTheSyncFolder() throws {
    defer { scratch.remove() }
    try writeExpo(try expoMeta(subfolder: nil))
    guard case .migrated(let pairing) = try migrate({ _ throws(KeychainProblem) in Data(count: 32) }) else {
      Issue.record("expected a migrated pairing")
      return
    }
    #expect(pairing.folderSubfolder == nil)
    #expect(pairing.folderIdentity == picked.resolvingSymlinksInPath().standardizedFileURL.absoluteString)
  }

  @Test("A locked Keychain leaves everything for the next launch")
  func lockedKeychainWaits() throws {
    defer { scratch.remove() }
    try writeExpo(try expoMeta())
    #expect(try migrate { _ throws(KeychainProblem) in throw .unavailable } == .later)
    #expect(FileManager.default.fileExists(atPath: sync.appending(path: LegacySyncPairing.expoFile).path(percentEncoded: false)))
    #expect(try SyncPairingStore(directory: sync).load() == nil)
    #expect(try LegacySyncPairing.retiring(directory: sync).isEmpty)
  }

  @Test("A missing sync key never re-pairs and queues the old device to be retired")
  func missingKeyIsLost() throws {
    defer { scratch.remove() }
    try writeExpo(try expoMeta(retiring: Self.retiringId))
    #expect(try migrate { _ throws(KeychainProblem) in throw .missing } == .lost(retiring: [Self.deviceId, Self.retiringId]))
    #expect(try SyncPairingStore(directory: sync).load() == nil)
    #expect(try LegacySyncPairing.retiring(directory: sync) == [Self.deviceId, Self.retiringId])
    #expect(try migrate { _ throws(KeychainProblem) in Data(count: 32) } == .nothing)
    LegacySyncPairing.clearRetiring(directory: sync)
    #expect(try LegacySyncPairing.retiring(directory: sync).isEmpty)
    let full = (0..<SyncStopping.mostGhosts).map { "old\($0)" }
    try JSONEncoder().encode(LegacySyncPairing.RetireList(deviceIds: full)).write(to: sync.appending(path: LegacySyncPairing.retireFile))
    try writeExpo(try expoMeta(retiring: Self.retiringId, outOfSync: true))
    #expect(try migrate { _ throws(KeychainProblem) in throw .missing } == .lost(retiring: [Self.deviceId, Self.retiringId] + full.suffix(14).reversed()))
  }

  @Test("A key of the wrong size or an unknown subfolder cannot be trusted")
  func badPiecesAreLost() throws {
    defer { scratch.remove() }
    try writeExpo(try expoMeta())
    #expect(try migrate { _ throws(KeychainProblem) in Data(count: 16) } == .lost(retiring: [Self.deviceId]))
    try writeExpo(try expoMeta(subfolder: "../Elsewhere"))
    #expect(try migrate { _ throws(KeychainProblem) in Data(count: 32) } == .lost(retiring: [Self.deviceId]))
  }

  @Test("Sync that was off in the Expo app, or a damaged file, migrates nothing", arguments: ["off", "garbage", "badId"])
  func nothingToMigrate(kind: String) throws {
    defer { scratch.remove() }
    switch kind {
    case "off": try writeExpo(try expoMeta(enabled: false))
    case "badId": try writeExpo(try expoMeta().replacingOccurrences(of: Self.deviceId, with: "../../etc"))
    default: try writeExpo("{\"deviceId\":")
    }
    #expect(try migrate { _ throws(KeychainProblem) in Data(count: 32) } == .nothing)
    #expect(try SyncPairingStore(directory: sync).load() == nil)
  }

  @Test("A pairing.json written before subfolders existed still loads")
  func oldPairingLoads() throws {
    defer { scratch.remove() }
    let json = """
      {"version":1,"deviceId":"\(Self.deviceId)","deviceName":"iPhone","folderBookmark":"AAAA","folderName":"Ardia Sync",\
      "folderIdentity":"abc","chainSeen":false,"ghosts":[]}
      """
    try Data(json.utf8).write(to: sync.appending(path: "pairing.json"))
    let pairing = try #require(try SyncPairingStore(directory: sync).load())
    #expect(pairing.folderSubfolder == nil)
    #expect(pairing.expoSeen == nil)
    #expect(!LegacySyncPairing.expoChanged(since: pairing.expoSeen, directory: sync))
  }

  @Test("An Expo install that a Mac reset left out of sync never resumes its old device")
  func outOfSyncIsLost() throws {
    defer { scratch.remove() }
    try writeExpo(try expoMeta(retiring: Self.retiringId, outOfSync: true))
    var asked: [String] = []
    let outcome = try migrate { id throws(KeychainProblem) in
      asked.append(id)
      return Data(repeating: 7, count: 32)
    }
    #expect(outcome == .lost(retiring: [Self.deviceId, Self.retiringId]))
    #expect(asked.isEmpty)
    #expect(try SyncPairingStore(directory: sync).load() == nil)
  }

  @Test("A stop the Expo app never finished is carried over so the device still retires")
  func unfinishedExpoStopCarriesOver() throws {
    defer { scratch.remove() }
    try writeExpo(try expoMeta(enabled: false, retiring: Self.retiringId))
    var asked: [String] = []
    let outcome = try migrate { id throws(KeychainProblem) in
      asked.append(id)
      return Data(repeating: 7, count: 32)
    }
    guard case .stopping(let stopped) = outcome else {
      Issue.record("expected a pending stop, got \(outcome)")
      return
    }
    #expect(asked.isEmpty)
    #expect(stopped.deviceId == Self.retiringId)
    #expect(stopped.folderSubfolder == "Ardia Sync")
    #expect(SyncStopping.load(directory: sync)?.pending == stopped)
    #expect(try SyncPairingStore(directory: sync).load() == nil)
    #expect(try migrate { _ throws(KeychainProblem) in Data(count: 32) } == .nothing)
  }

  @Test("Sync the Expo app turned off cleanly leaves nothing to retire")
  func cleanExpoStopLeavesNothing() throws {
    defer { scratch.remove() }
    try writeExpo(try expoMeta(enabled: false))
    #expect(try migrate { _ throws(KeychainProblem) in Data(count: 32) } == .nothing)
    #expect(SyncStopping.load(directory: sync) == nil)
  }

  @Test("A pairing notices when the Expo app rewrote sync.json after a rollback")
  func expoRewriteIsNoticed() throws {
    defer { scratch.remove() }
    #expect(try LegacySyncPairing.expoStamp(directory: sync) == "")
    #expect(!LegacySyncPairing.expoChanged(since: "", directory: sync))
    try writeExpo(try expoMeta())
    #expect(LegacySyncPairing.expoChanged(since: "", directory: sync))
    guard case .migrated(let pairing) = try migrate({ _ throws(KeychainProblem) in Data(count: 32) }) else {
      Issue.record("expected a migrated pairing")
      return
    }
    #expect(pairing.expoSeen == (try LegacySyncPairing.expoStamp(directory: sync)))
    #expect(!LegacySyncPairing.expoChanged(since: pairing.expoSeen, directory: sync))
    try writeExpo(try expoMeta(enabled: false))
    #expect(LegacySyncPairing.expoChanged(since: pairing.expoSeen, directory: sync))
    #expect(!LegacySyncPairing.expoChanged(since: nil, directory: sync))
    try FileManager.default.removeItem(at: sync.appending(path: LegacySyncPairing.expoFile))
    #expect(!LegacySyncPairing.expoChanged(since: pairing.expoSeen, directory: sync))
  }
}

struct ExpoFileState: Equatable {
  let bytes: Data
  let inode: UInt64
  let modified: Date

  init(_ file: URL) throws {
    let attributes = try FileManager.default.attributesOfItem(atPath: file.path(percentEncoded: false))
    bytes = try Data(contentsOf: file)
    inode = (attributes[.systemFileNumber] as? NSNumber)?.uint64Value ?? 0
    modified = (attributes[.modificationDate] as? Date) ?? .distantPast
  }
}
