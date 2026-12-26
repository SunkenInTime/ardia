import ArdiaCoreKit
import Foundation
import Testing
@testable import ArdiaRuntime

@Suite("Unfinished sync stops")
struct SyncStoppingTests {
  let scratch: Scratch
  let sync: URL

  init() throws {
    scratch = try Scratch()
    sync = scratch.paths.sync
  }

  func pairing(_ id: String, ghosts: [String] = []) -> SyncPairing {
    SyncPairing(deviceId: id, deviceName: "iPhone", folderBookmark: Data([1, 2, 3]), folderName: "Ardia Sync", folderIdentity: "abc", ghosts: ghosts)
  }

  @Test("A second stop keeps the first device as a ghost")
  func secondStopKeepsFirstAsGhost() throws {
    defer { scratch.remove() }
    try SyncStopping.record(pairing("first", ghosts: ["old"]), directory: sync)
    try SyncStopping.record(pairing("second", ghosts: ["older"]), directory: sync)
    let stopping = try #require(SyncStopping.load(directory: sync))
    #expect(stopping.pending?.deviceId == "second")
    #expect(stopping.ghosts == ["first", "older", "old"])
    #expect(stopping.deviceIds == ["second", "first", "older", "old"])
    let full = (0..<SyncStopping.mostGhosts).map { "ghost\($0)" }
    try SyncStopping.record(pairing("third", ghosts: full), directory: sync)
    try SyncStopping.record(pairing("fourth", ghosts: ["newer"]), directory: sync)
    #expect(SyncStopping.load(directory: sync)?.deviceIds == ["fourth", "third", "newer", "second"] + full.prefix(13))
  }

  @Test("Ghosts added later keep the pending stop")
  func ghostsKeepPending() throws {
    defer { scratch.remove() }
    try SyncStopping.ghost([], directory: sync)
    #expect(SyncStopping.load(directory: sync) == nil)
    try SyncStopping.record(pairing("pending"), directory: sync)
    try SyncStopping.ghost(["pending", "elsewhere", "elsewhere", "../bad"], directory: sync)
    let stopping = try #require(SyncStopping.load(directory: sync))
    #expect(stopping.pending?.deviceId == "pending")
    #expect(stopping.ghosts == ["elsewhere"])
    try SyncStopping.ghost(["newer"], directory: sync)
    #expect(SyncStopping.load(directory: sync)?.deviceIds == ["pending", "newer", "elsewhere"])
  }

  @Test("A landed stop forgets the device but keeps the ghosts for the next pairing")
  func landedKeepsGhosts() throws {
    defer { scratch.remove() }
    try SyncStopping.record(pairing("pending", ghosts: ["ghost"]), directory: sync)
    try SyncStopping.landed("someone-else", directory: sync)
    #expect(SyncStopping.load(directory: sync)?.pending?.deviceId == "pending")
    try SyncStopping.landed("pending", directory: sync)
    let stopping = try #require(SyncStopping.load(directory: sync))
    #expect(stopping.pending == nil)
    #expect(stopping.ghosts == ["ghost"])
  }

  @Test("A landed stop with no ghosts leaves no file behind")
  func landedAloneClears() throws {
    defer { scratch.remove() }
    try SyncStopping.record(pairing("pending"), directory: sync)
    try SyncStopping.landed("pending", directory: sync)
    #expect(!FileManager.default.fileExists(atPath: sync.appending(path: SyncStopping.file).path(percentEncoded: false)))
  }

  @Test("Ghost lists stay unique, valid and short, and drop the oldest")
  func ghostsAreBounded() {
    let ids = ["id0", "", "a/b", String(repeating: "x", count: 65), "id1"] + (0..<40).map { "id\($0)" }
    let kept = SyncStopping.unique(ids, excluding: "id0")
    #expect(kept == (1...SyncStopping.mostGhosts).map { "id\($0)" })
    #expect(pairing("id0", ghosts: ids).ghosts == kept)
  }

  @Test("A damaged or foreign stopping file is ignored")
  func damagedFileIsIgnored() throws {
    defer { scratch.remove() }
    try FileManager.default.createDirectory(at: sync, withIntermediateDirectories: true)
    let file = sync.appending(path: SyncStopping.file)
    try Data("{\"version\":2,\"ghosts\":[]}".utf8).write(to: file)
    #expect(SyncStopping.load(directory: sync) == nil)
    try Data("{\"version\":1,\"ghosts\":[\"ok\",\"../no\"],\"pending\":{\"version\":1,\"deviceId\":\"../x\",\"deviceName\":\"i\",\"folderBookmark\":\"AAAA\",\"folderName\":\"f\",\"folderIdentity\":\"\",\"chainSeen\":false,\"ghosts\":[]}}".utf8).write(to: file)
    let stopping = try #require(SyncStopping.load(directory: sync))
    #expect(stopping.pending == nil)
    #expect(stopping.ghosts == ["ok"])
  }

  func setReadable(_ readable: Bool, file name: String = SyncStopping.file) throws {
    let file = sync.appending(path: name).path(percentEncoded: false)
    try FileManager.default.setAttributes([.posixPermissions: readable ? 0o600 : 0], ofItemAtPath: file)
  }

  @Test("A list that can't be read for a moment keeps every device")
  func unreadListKeepsDevices() throws {
    defer { scratch.remove() }
    try SyncStopping.record(pairing("first", ghosts: ["old"]), directory: sync)
    try setReadable(false)
    try SyncStopping.record(pairing("second"), directory: sync)
    try SyncStopping.ghost(["late"], directory: sync)
    #expect(SyncStopping.load(directory: sync)?.deviceIds == ["second", "late"])
    try setReadable(true)
    #expect(SyncStopping.load(directory: sync)?.pending?.deviceId == "second")
    #expect(SyncStopping.load(directory: sync)?.deviceIds == ["second", "first", "late", "old"])
    try SyncStopping.landed("second", directory: sync)
    #expect(SyncStopping.load(directory: sync)?.deviceIds == ["first", "late", "old"])
  }

  @Test("A stop that lands while an older list can't be read leaves that list alone")
  func landedKeepsUnreadList() throws {
    defer { scratch.remove() }
    try SyncStopping.record(pairing("first"), directory: sync)
    try setReadable(false)
    try SyncStopping.record(pairing("second"), directory: sync)
    try SyncStopping.landed("second", directory: sync)
    #expect(SyncStopping.load(directory: sync) == nil)
    try setReadable(true)
    #expect(SyncStopping.load(directory: sync)?.pending?.deviceId == "first")
  }

  @Test("The newest stop stays pending whichever file it was written to")
  func newestStopStaysPending() throws {
    defer { scratch.remove() }
    try SyncStopping.record(pairing("first"), directory: sync)
    try setReadable(false)
    try SyncStopping.record(pairing("second"), directory: sync)
    try setReadable(true)
    try setReadable(false, file: SyncStopping.files[1])
    try SyncStopping.record(pairing("third"), directory: sync)
    try setReadable(true, file: SyncStopping.files[1])
    #expect(SyncStopping.load(directory: sync)?.pending?.deviceId == "third")
    #expect(SyncStopping.load(directory: sync)?.deviceIds == ["third", "second", "first"])
    try SyncStopping.landed("third", directory: sync)
    #expect(SyncStopping.load(directory: sync)?.deviceIds == ["second", "first"])
  }

  @Test("A landed stop doesn't come back from a second file that wasn't removed", arguments: [[], ["old"]])
  func landedStopStaysLanded(ghosts: [String]) throws {
    defer { scratch.remove() }
    try SyncStopping.record(pairing("only", ghosts: ghosts), directory: sync)
    let second = sync.appending(path: SyncStopping.files[1])
    try FileManager.default.copyItem(at: sync.appending(path: SyncStopping.file), to: second)
    let left = try Data(contentsOf: second)
    try SyncStopping.landed("only", directory: sync)
    #expect(!FileManager.default.fileExists(atPath: second.path(percentEncoded: false)))
    var marker = SyncStopping(pending: nil, ghosts: ghosts)
    marker.landed = "only"
    marker.savedAt = .max - 1
    try JSONEncoder().encode(marker).write(to: sync.appending(path: SyncStopping.file))
    try left.write(to: second)
    #expect(SyncStopping.load(directory: sync)?.pending == nil)
    #expect((SyncStopping.load(directory: sync)?.deviceIds ?? []) == ghosts)
  }

  @Test("A stop that lands while the other file can't be read doesn't come back with it")
  func landedStopStaysLandedPastAnUnreadFile() throws {
    defer { scratch.remove() }
    try SyncStopping.record(pairing("only"), directory: sync)
    try setReadable(false)
    try SyncStopping.record(pairing("only"), directory: sync)
    try SyncStopping.landed("only", directory: sync)
    #expect(SyncStopping.load(directory: sync) == nil)
    try setReadable(true)
    #expect(SyncStopping.load(directory: sync) == nil)
    try SyncStopping.record(pairing("next"), directory: sync)
    #expect(SyncStopping.load(directory: sync)?.deviceIds == ["next"])
  }

  @Test("Connecting while the list can't be read works, and the next connect passes its devices on")
  func connectKeepsUnreadList() async throws {
    defer { scratch.remove() }
    let (runtime, _) = await scratch.openRuntime()
    try SyncStopping.record(pairing("first", ghosts: ["old"]), directory: sync)
    try setReadable(false)
    let folder = scratch.root.appending(path: "Ardia Sync", directoryHint: .isDirectory)
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    let phrase = try syncPhraseOf(entropy: Data((0..<32).map { UInt8($0) }))
    let secrets = SyncSecrets(
      items: SyncSecretsTests.Items(), keys: SyncSecretsTests.Keys(), materialOf: { try syncMaterialOf(entropy: $0) })
    let coordinator = SyncCoordinator(runtime: runtime, paths: scratch.paths, deviceName: "iPhone", secrets: secrets)

    #expect(coordinator.usePhrase(phrase))
    #expect(await coordinator.useFolder(folder))
    let connected = try #require(coordinator.pairing)
    #expect(connected.ghosts == [])
    #expect(FileManager.default.fileExists(atPath: sync.appending(path: SyncStopping.file).path(percentEncoded: false)))
    #expect(await coordinator.stop())
    try setReadable(true)

    #expect(coordinator.usePhrase(phrase))
    #expect(await coordinator.useFolder(folder))
    let ghosts = try #require(coordinator.pairing).ghosts
    #expect(Set(ghosts).isSuperset(of: ["first", "old"]))
    #expect(SyncStopping.load(directory: sync) == nil)
    await runtime.close()
  }

  @Test("Connecting with a full list drops the oldest devices, never the replaced pairing or an unfinished stop")
  func connectDropsOldest() async throws {
    defer { scratch.remove() }
    let (runtime, _) = await scratch.openRuntime()
    let full = (0..<SyncStopping.mostGhosts).map { "ghost\($0)" }
    try SyncPairingStore(directory: sync).save(pairing("replaced", ghosts: full))
    try SyncStopping.record(pairing("stopped"), directory: sync)
    try JSONEncoder().encode(LegacySyncPairing.RetireList(deviceIds: ["expo"])).write(to: sync.appending(path: LegacySyncPairing.retireFile))
    let folder = scratch.root.appending(path: "Ardia Sync", directoryHint: .isDirectory)
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    let phrase = try syncPhraseOf(entropy: Data((0..<32).map { UInt8($0) }))
    let secrets = SyncSecrets(
      items: SyncSecretsTests.Items(), keys: SyncSecretsTests.Keys(), materialOf: { try syncMaterialOf(entropy: $0) })
    let coordinator = SyncCoordinator(runtime: runtime, paths: scratch.paths, deviceName: "iPhone", secrets: secrets)

    await coordinator.start()
    #expect(coordinator.health == .needsReset)
    #expect(coordinator.usePhrase(phrase))
    #expect(await coordinator.useFolder(folder))
    #expect(coordinator.pairing?.ghosts == ["replaced", "stopped", "expo"] + full.prefix(13))
    await runtime.close()
  }
}
