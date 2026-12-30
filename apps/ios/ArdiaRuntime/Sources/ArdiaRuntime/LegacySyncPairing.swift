import CryptoKit
import Foundation

nonisolated public enum LegacySyncPairing {
  public static let expoFile = "sync.json"
  public static let handledFile = "sync.expo-handled"
  public static let retireFile = "retire.json"
  public static let subfolderNames = ["Ardia Sync", "Netnyahoo Sync"]

  public enum Outcome: Hashable, Sendable {
    case nothing
    case migrated(SyncPairing)
    case later
    case lost(retiring: [String])
    case stopping(SyncPairing)
  }

  struct ExpoMeta: Decodable {
    struct Folder: Decodable {
      var bookmark: Data
      var subfolder: String?
      var name: String
    }

    var deviceId: String?
    var deviceName: String?
    var folder: Folder?
    var enabled: Bool?
    var outOfSync: Bool?
    var chainSeen: Bool?
    var retiringDeviceId: String?
  }

  struct RetireList: Codable {
    var deviceIds: [String]
    var recovered: Bool?

    var needsReconnect: Bool { recovered != true && deviceIds.contains(where: isDeviceId) }

    func save(directory: URL) throws {
      try JSONEncoder().encode(self)
        .write(to: directory.appending(path: retireFile), options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])
    }
  }

  public static func migrate(
    directory: URL,
    defaultDeviceName: String,
    replacing current: SyncPairing? = nil,
    readEntropy: (String) throws(KeychainProblem) -> Data,
    resolveFolder: (Data) -> URL? = SyncPairing.resolveBookmark
  ) throws -> Outcome {
    let source = directory.appending(path: expoFile)
    guard let data = try readCapped(source), try !wasHandled(data, directory: directory),
      let meta = try? JSONDecoder().decode(ExpoMeta.self, from: data)
    else { return .nothing }
    guard meta.enabled == true else {
      return stopping(meta, expo: data, directory: directory, current: current, defaultDeviceName: defaultDeviceName, resolveFolder: resolveFolder)
    }
    guard let deviceId = meta.deviceId, isDeviceId(deviceId) else { return .nothing }
    let ghosts = [meta.retiringDeviceId].compactMap(\.self).filter { isDeviceId($0) && $0 != deviceId }
    guard meta.outOfSync != true else { return lose([deviceId] + ghosts, expo: data, directory: directory, current: current) }
    let entropy: Data
    do {
      entropy = try readEntropy(deviceId)
    } catch .missing {
      return lose([deviceId] + ghosts, expo: data, directory: directory, current: current)
    } catch {
      return .later
    }
    guard entropy.count == 32,
      var pairing = makePairing(deviceId, meta: meta, ghosts: ghosts, expo: data, defaultDeviceName: defaultDeviceName, resolveFolder: resolveFolder)
    else { return lose([deviceId] + ghosts, expo: data, directory: directory, current: current) }
    do {
      if let current {
        if current.deviceId == deviceId {
          pairing.ghosts = SyncStopping.unique(pairing.ghosts + current.ghosts, excluding: deviceId)
        } else {
          try SyncStopping.ghost([current.deviceId] + current.ghosts, directory: directory)
        }
      }
      try SyncPairingStore(directory: directory).save(pairing)
    } catch {
      return .later
    }
    markHandled(data, directory: directory)
    return .migrated(pairing)
  }

  private static func makePairing(
    _ deviceId: String, meta: ExpoMeta, ghosts: [String], expo: Data, defaultDeviceName: String, resolveFolder: (Data) -> URL?
  ) -> SyncPairing? {
    guard let folder = meta.folder, !folder.bookmark.isEmpty, folder.bookmark.count <= SyncPairing.largest / 2,
      folder.subfolder.map(subfolderNames.contains) ?? true
    else { return nil }
    let name = SyncPairing.cleanDeviceName(meta.deviceName ?? "")
    let identity = resolveFolder(folder.bookmark).map { expoIdentity(scope: $0, subfolder: folder.subfolder) } ?? ""
    return SyncPairing(
      deviceId: deviceId,
      deviceName: name.isEmpty ? defaultDeviceName : name,
      folderBookmark: folder.bookmark,
      folderName: SyncPairing.cleanDeviceName(folder.subfolder ?? folder.name),
      folderIdentity: identity,
      folderSubfolder: folder.subfolder,
      chainSeen: meta.chainSeen ?? false,
      ghosts: ghosts,
      expoSeen: fingerprint(expo)
    )
  }

  private static func stopping(
    _ meta: ExpoMeta, expo: Data, directory: URL, current: SyncPairing?, defaultDeviceName: String, resolveFolder: (Data) -> URL?
  ) -> Outcome {
    guard let deviceId = meta.retiringDeviceId, isDeviceId(deviceId),
      let pairing = makePairing(deviceId, meta: meta, ghosts: [], expo: expo, defaultDeviceName: defaultDeviceName, resolveFolder: resolveFolder)
    else { return .nothing }
    do {
      let ghosts = current.flatMap { $0.deviceId == deviceId ? $0.ghosts : nil } ?? []
      try SyncStopping.record(pairing, directory: directory, prioritizing: ghosts)
    } catch {
      return .later
    }
    markHandled(expo, directory: directory)
    return .stopping(pairing)
  }

  public static func expoStamp(directory: URL) throws -> String {
    try readCapped(directory.appending(path: expoFile)).map(fingerprint) ?? ""
  }

  static func unhandledExpo(directory: URL, connecting: Bool = false) throws -> (stamp: String, deviceIds: [String], isHandled: Bool) {
    guard let data = try readCapped(directory.appending(path: expoFile)) else { return ("", [], true) }
    let stamp = fingerprint(data)
    let handled = try connecting ? (try? wasHandled(data, directory: directory)) ?? false : wasHandled(data, directory: directory)
    guard !handled else { return (stamp, [], true) }
    let meta = try? JSONDecoder().decode(ExpoMeta.self, from: data)
    return (stamp, [meta?.deviceId, meta?.retiringDeviceId].compactMap(\.self).filter(isDeviceId), false)
  }

  public static func expoChanged(since seen: String?, directory: URL) -> Bool {
    guard let seen, let expo = try? readCapped(directory.appending(path: expoFile)) else { return false }
    return fingerprint(expo) != seen
  }

  static func expoSettled(for pairing: SyncPairing, directory: URL) -> Bool {
    guard let seen = pairing.expoSeen, let stamp = try? expoStamp(directory: directory) else { return false }
    return stamp.isEmpty || stamp == seen
  }

  public static func expoIdentity(scope: URL, subfolder: String?) -> String {
    let folder = subfolder.map { scope.appending(path: $0, directoryHint: .isDirectory) } ?? scope
    return folder.resolvingSymlinksInPath().standardizedFileURL.absoluteString
  }

  static func retireList(directory: URL) throws -> RetireList {
    guard let data = try readCapped(directory.appending(path: retireFile)),
      let list = try? JSONDecoder().decode(RetireList.self, from: data)
    else { return RetireList(deviceIds: []) }
    return list
  }

  static func markRecovered(directory: URL) throws {
    var list = try retireList(directory: directory)
    guard list.needsReconnect else { return }
    list.recovered = true
    try list.save(directory: directory)
  }

  public static func retiring(directory: URL) throws -> [String] {
    try retireList(directory: directory).deviceIds.filter(isDeviceId).reversed()
  }

  public static func clearRetiring(directory: URL) {
    try? FileManager.default.removeItem(at: directory.appending(path: retireFile))
  }

  static func isDeviceId(_ id: String) -> Bool {
    !id.isEmpty && id.utf8.count <= 64
      && id.unicodeScalars.allSatisfy { ("a"..."z").contains($0) || ("A"..."Z").contains($0) || ("0"..."9").contains($0) || $0 == "-" || $0 == "_" }
  }

  private static func lose(_ deviceIds: [String], expo: Data, directory: URL, current: SyncPairing?) -> Outcome {
    let known = try? retiring(directory: directory)
    let all = SyncStopping.unique(deviceIds + (known ?? []), excluding: nil)
    let lost = current.flatMap { all.contains($0.deviceId) ? $0 : nil }
    do {
      if let lost { try SyncStopping.ghost(lost.ghosts, directory: directory) }
      if known != nil {
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        try RetireList(deviceIds: all.reversed()).save(directory: directory)
      }
      if lost != nil { try FileManager.default.removeItem(at: SyncPairingStore(directory: directory).file) }
    } catch {
      return .later
    }
    if known != nil { markHandled(expo, directory: directory) }
    return .lost(retiring: all)
  }

  static func fingerprint(_ data: Data) -> String {
    SHA256.hash(data: data).map { String(format: "%02x", $0) }.joined()
  }

  private static func wasHandled(_ expo: Data, directory: URL) throws -> Bool {
    guard let marker = try readCapped(directory.appending(path: handledFile)) else { return false }
    return String(decoding: marker, as: UTF8.self) == fingerprint(expo)
  }

  private static func markHandled(_ expo: Data, directory: URL) {
    markHandled(stamp: fingerprint(expo), directory: directory)
  }

  static func markHandled(stamp: String, directory: URL) {
    try? saveHandled(stamp: stamp, directory: directory)
  }

  static func saveHandled(stamp: String, directory: URL) throws {
    guard !stamp.isEmpty else { return }
    try Data(stamp.utf8)
      .write(to: directory.appending(path: handledFile), options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])
  }

  private static func readCapped(_ file: URL) throws -> Data? {
    let handle: FileHandle
    do {
      handle = try FileHandle(forReadingFrom: file)
    } catch CocoaError.fileNoSuchFile, CocoaError.fileReadNoSuchFile {
      return nil
    }
    defer { try? handle.close() }
    guard let data = try handle.read(upToCount: SyncPairing.largest + 1), data.count <= SyncPairing.largest else { return nil }
    return data
  }
}
