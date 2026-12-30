import ArdiaCoreKit
import ArdiaSettings
import CryptoKit
import CryptoTokenKit
import Foundation
import LocalAuthentication
import Synchronization
import Testing
@testable import ArdiaRuntime

@Suite("Sync phrase behind Face ID")
struct SyncSecretsTests {
  final class Items: SecretItems, Sendable {
    struct Stored: Sendable {
      var items: [KeychainItem: Data] = [:]
      var failing: Set<KeychainItem> = []
      var readProblem: KeychainProblem?
      var locked = false
      var failAccounts = false
      var failDelete: KeychainItem?
      var failRead: KeychainItem?
      var reads: Set<KeychainItem> = []
    }

    let state = Mutex(Stored())

    func read(_ item: KeychainItem) throws(KeychainProblem) -> Data {
      let result: Result<Data, KeychainProblem> = state.withLock { stored in
        stored.reads.insert(item)
        if stored.locked { return .failure(.unavailable) }
        if stored.failRead == item { return .failure(.failed(errSecIO)) }
        if let problem = stored.readProblem { return .failure(problem) }
        guard let data = stored.items[item] else { return .failure(.missing) }
        return .success(data)
      }
      return try result.get()
    }

    func write(_ data: Data, to item: KeychainItem) throws(KeychainProblem) {
      let problem: KeychainProblem? = state.withLock { stored in
        if stored.locked { return .unavailable }
        if stored.failing.contains(item) { return .failed(errSecIO) }
        stored.items[item] = data
        return nil
      }
      if let problem { throw problem }
    }

    @discardableResult
    func delete(_ item: KeychainItem) -> Bool {
      state.withLock { stored in
        guard stored.failDelete != item else { return false }
        stored.items.removeValue(forKey: item)
        return true
      }
    }

    func accounts(in service: String) throws(KeychainProblem) -> [String] {
      let result: Result<[String], KeychainProblem> = state.withLock { stored in
        if stored.locked || stored.failAccounts { return .failure(.unavailable) }
        return .success(Array(Set(stored.items.keys.filter { $0.service == service }.map(\.account))).sorted())
      }
      return try result.get()
    }

    subscript(item: KeychainItem) -> Data? {
      state.withLock { $0.items[item] }
    }
  }

  actor Keys: PresenceKeys {
    var key = SymmetricKey(size: .bits256)
    var passcodeSet = true
    var answer: VaultKeyProblem?
    var sealProblem: VaultKeyProblem?
    var beforeSeal: (@Sendable () async -> Void)?

    func onNextSeal(_ action: @escaping @Sendable () async -> Void) { beforeSeal = action }
    func set(passcodeSet: Bool) { self.passcodeSet = passcodeSet }
    func set(answer: VaultKeyProblem?) { self.answer = answer }
    func set(sealProblem: VaultKeyProblem?) { self.sealProblem = sealProblem }
    func replaceKey() { key = SymmetricKey(size: .bits256) }

    func prepare() throws(VaultKeyProblem) {
      guard passcodeSet else { throw .passcodeRequired }
    }

    func seal(_ secret: Data) async throws(VaultKeyProblem) -> Data {
      let action = beforeSeal
      beforeSeal = nil
      await action?()
      try prepare()
      if let sealProblem { throw sealProblem }
      guard let sealed = try? ChaChaPoly.seal(secret, using: key).combined else { throw .failed }
      return sealed
    }

    func authenticate(reason: String) throws(VaultKeyProblem) {
      if let answer { throw answer }
    }

    func open(_ sealed: Data, reason: String) throws(VaultKeyProblem) -> Data {
      try authenticate(reason: reason)
      guard let box = try? ChaChaPoly.SealedBox(combined: sealed), let opened = try? ChaChaPoly.open(box, using: key) else {
        throw .keyLost
      }
      return opened
    }

    func lock() {}
  }

  let device = "phone-" + UUID().uuidString.lowercased()
  let entropy = Data((1...32).map { UInt8($0) })
  let items = Items()
  let keys = Keys()

  var secrets: SyncSecrets {
    SyncSecrets(items: items, keys: keys, materialOf: { try syncMaterialOf(entropy: $0) })
  }

  var legacy: KeychainItem { .syncEntropy(deviceId: device) }
  var sealed: KeychainItem { .sealedSyncEntropy(deviceId: device) }
  var material: KeychainItem { .syncMaterial(deviceId: device) }

  func derived(_ entropy: Data) throws -> Data { try syncMaterialOf(entropy: entropy) }

  @Test("An existing phone's phrase moves behind Face ID, and sync starts from material that can't open passwords")
  func migrates() async throws {
    try items.write(entropy, to: legacy)
    #expect(await secrets.migrate(deviceId: device) == .moved)
    #expect(items[legacy] == nil)
    #expect(try items[material] == derived(entropy))
    #expect(try secrets.startSecret(deviceId: device) == (try derived(entropy)))
    #expect(try await secrets.entropy(deviceId: device, reason: "Fill") == entropy)
    #expect(await secrets.migrate(deviceId: device) == .nothing)
  }

  @Test("A migration cut short keeps the readable phrase and finishes on the next launch", arguments: [true, false])
  func interrupted(failSealed: Bool) async throws {
    try items.write(entropy, to: legacy)
    items.state.withLock { $0.failing = [failSealed ? sealed : material] }
    #expect(await secrets.migrate(deviceId: device) == .unsaved(.failed(errSecIO)))
    #expect(items[legacy] == entropy)
    #expect(try secrets.startSecret(deviceId: device) == entropy)
    items.state.withLock { $0.failing = [] }
    #expect(await secrets.migrate(deviceId: device) == .moved)
    #expect(items[legacy] == nil)
    #expect(try await secrets.entropy(deviceId: device, reason: "Fill") == entropy)
  }

  @Test("A locked phone leaves the phrase where it is")
  func lockedLaunch() async throws {
    try items.write(entropy, to: legacy)
    items.state.withLock { $0.locked = true }
    #expect(await secrets.migrate(deviceId: device) == .unsaved(.unavailable))
    items.state.withLock { $0.locked = false }
    #expect(items[legacy] == entropy)
  }

  @Test("Without a passcode the phrase stays readable so sync keeps working")
  func noPasscode() async throws {
    await keys.set(passcodeSet: false)
    try items.write(entropy, to: legacy)
    #expect(await secrets.migrate(deviceId: device) == .kept(.passcodeRequired))
    #expect(items[legacy] == entropy)
    #expect(try secrets.startSecret(deviceId: device) == entropy)
    try await secrets.save(entropy: entropy, deviceId: "otheraaaaaaaaaaaaaaaaaaaaa")
    #expect(items[.syncEntropy(deviceId: "otheraaaaaaaaaaaaaaaaaaaaa")] == entropy)
    await keys.set(passcodeSet: true)
    #expect(await secrets.migrate(deviceId: device) == .moved)
  }

  @Test("A new pairing never writes the readable phrase")
  func newPairing() async throws {
    try await secrets.save(entropy: entropy, deviceId: device)
    #expect(items[legacy] == nil)
    #expect(items[sealed] != nil)
    #expect(try secrets.startSecret(deviceId: device) == (try derived(entropy)))
  }

  @Test("A new pairing that can't reach the Face ID key fails instead of writing the readable phrase", arguments: [VaultKeyProblem.failed, .unavailable])
  func pairingSealFails(problem: VaultKeyProblem) async throws {
    await keys.set(sealProblem: problem)
    await #expect(throws: KeychainProblem.self) { try await secrets.save(entropy: entropy, deviceId: device) }
    #expect(items[legacy] == nil)
    #expect(items[sealed] == nil)
    #expect(items[material] == nil)
  }

  @Test("Face ID that can't be checked right now refuses the fill and keeps every copy")
  func faceIDUnavailable() async throws {
    try await secrets.save(entropy: entropy, deviceId: device)
    await keys.set(answer: .unavailable)
    await #expect(throws: VaultKeyProblem.unavailable) { try await secrets.entropy(deviceId: device, reason: "Fill") }
    #expect(items[sealed] != nil)
    #expect(items[material] != nil)
    await keys.set(answer: nil)
    #expect(try await secrets.entropy(deviceId: device, reason: "Fill") == entropy)
  }

  @Test("Removing the passcode loses the Face ID copy but sync keeps running from the material")
  func passcodeRemoved() async throws {
    try await secrets.save(entropy: entropy, deviceId: device)
    items.delete(sealed)
    await keys.replaceKey()
    await keys.set(passcodeSet: false)
    await #expect(throws: VaultKeyProblem.keyLost) { try await secrets.entropy(deviceId: device, reason: "Fill") }
    #expect(try secrets.startSecret(deviceId: device) == (try derived(entropy)))
    #expect(await secrets.migrate(deviceId: device) == .nothing)
    #expect(items[legacy] == nil)
  }

  @Test("A phone restored from a backup has no copy of the phrase and asks to connect again")
  func restoredFromBackup() async throws {
    try await secrets.save(entropy: entropy, deviceId: device)
    for item in [sealed, material, legacy] { items.delete(item) }
    await keys.replaceKey()
    #expect(throws: KeychainProblem.missing) { try secrets.startSecret(deviceId: device) }
    await #expect(throws: VaultKeyProblem.keyLost) { try await secrets.entropy(deviceId: device, reason: "Fill") }
    #expect(await secrets.migrate(deviceId: device) == .nothing)
  }

  @Test("A phrase sealed to an invalidated or replaced key reads as lost, and nothing is deleted")
  func wrongKey() async throws {
    try await secrets.save(entropy: entropy, deviceId: device)
    await keys.replaceKey()
    await #expect(throws: VaultKeyProblem.keyLost) { try await secrets.entropy(deviceId: device, reason: "Fill") }
    #expect(items[sealed] != nil)
    #expect(try secrets.startSecret(deviceId: device) == (try derived(entropy)))
  }

  @Test(
    "Only a key or phrase that can never be used again reads as lost",
    arguments: [
      (CryptoKitError.authenticationFailure, .keyLost), (CryptoKitError.incorrectParameterSize, .keyLost),
      (TKError(.corruptedData), .keyLost), (TKError(.objectNotFound), .keyLost), (KeychainProblem.missing, .keyLost),
      (CryptoKitError.underlyingCoreCryptoError(error: -1), .failed), (TKError(.communicationError), .failed),
      (TKError(.tokenNotFound), .failed), (KeychainProblem.failed(errSecNotAvailable), .failed), (CancellationError(), .failed),
      (KeychainProblem.unavailable, .unavailable), (LAError(.notInteractive), .unavailable), (KeychainProblem.denied, .cancelled),
      (TKError(.canceledByUser), .cancelled), (HPKE.Errors.ciphertextTooShort, .keyLost),
    ] as [(any Error, VaultKeyProblem)])
  func lostOnlyWhenPermanent(error: any Error, problem: VaultKeyProblem) {
    #expect(EnclavePresenceKeys.problem(error) == problem)
  }

  @Test("The software key is tried only when the enclave key is missing")
  func softwareKeyIsAFallback() throws {
    #expect(try EnclavePresenceKeys.unlessMissing { () throws(KeychainProblem) -> Data in throw .missing } == nil)
    #expect(throws: KeychainProblem.unavailable) {
      try EnclavePresenceKeys.unlessMissing { () throws(KeychainProblem) -> Data in throw .unavailable }
    }
  }

  @Test("Cancelling Face ID changes nothing, even before the phrase has moved")
  func cancelled() async throws {
    try items.write(entropy, to: legacy)
    await keys.set(answer: .cancelled)
    await #expect(throws: VaultKeyProblem.cancelled) { try await secrets.entropy(deviceId: device, reason: "Fill") }
    #expect(items[legacy] == entropy)
    #expect(items[sealed] == nil)
  }

  @Test("The first fill on an unmigrated phone asks, then fills from the readable phrase")
  func firstFillBeforeMigration() async throws {
    try items.write(entropy, to: legacy)
    #expect(try await secrets.entropy(deviceId: device, reason: "Fill") == entropy)
    await keys.set(answer: .cancelled)
    await #expect(throws: VaultKeyProblem.cancelled) { try await secrets.entropy(deviceId: device, reason: "Fill") }
  }

  @Test("An Expo-migrated phone ends with no readable phrase anywhere")
  func expoPhraseMoves() async throws {
    let expo = KeychainItem.expoSyncEntropy(deviceId: device)
    try items.write(entropy, to: expo)
    #expect(try secrets.startSecret(deviceId: device) == entropy)
    #expect(await secrets.migrate(deviceId: device) == .moved)
    #expect(items[expo] == nil)
    #expect(items[legacy] == nil)
    #expect(try secrets.startSecret(deviceId: device) == (try derived(entropy)))
    #expect(try await secrets.entropy(deviceId: device, reason: "Fill") == entropy)
  }

  @Test("An interrupted move of the Expo phrase keeps it for the next launch")
  func expoPhraseInterrupted() async throws {
    let expo = KeychainItem.expoSyncEntropy(deviceId: device)
    try items.write(entropy, to: expo)
    items.state.withLock { $0.failing = [material] }
    #expect(await secrets.migrate(deviceId: device) == .unsaved(.failed(errSecIO)))
    #expect(items[expo] == entropy)
    items.state.withLock { $0.failing = [] }
    #expect(await secrets.migrate(deviceId: device) == .moved)
    #expect(items[expo] == nil)
  }

  @Test("Migration deletes a matching legacy Expo phrase kept under an older device ID without touching unrelated accounts")
  func legacyExpoUnderPreviousDeviceIdRemovedOnMigrate() async throws {
    let previousExpo = KeychainItem.expoSyncEntropy(deviceId: "phoneoldexpo00000000000000")
    let unrelatedExpo = KeychainItem.expoSyncEntropy(deviceId: "phoneother0000000000000000")
    let otherEntropy = Data((32..<64).map { UInt8($0) })
    try items.write(entropy, to: legacy)
    try items.write(entropy, to: previousExpo)
    try items.write(otherEntropy, to: unrelatedExpo)

    #expect(await secrets.migrate(deviceId: device) == .moved)
    #expect(items[legacy] == nil)
    #expect(items[previousExpo] == nil)
    #expect(items[unrelatedExpo] == otherEntropy)
    #expect(try secrets.startSecret(deviceId: device) == (try derived(entropy)))
    #expect(try await secrets.entropy(deviceId: device, reason: "Fill") == entropy)
  }

  @Test("Saving a new phrase keeps a matching Expo phrase, and migration after sealing deletes it")
  func lingeringExpoKeptOnSaveAndCleanedOnAlreadyMigratedLaunch() async throws {
    let previousExpo = KeychainItem.expoSyncEntropy(deviceId: "phoneoldexpo00000000000000")
    let unrelatedExpo = KeychainItem.expoSyncEntropy(deviceId: "phoneother0000000000000000")
    let otherEntropy = Data((32..<64).map { UInt8($0) })
    try items.write(entropy, to: previousExpo)
    try items.write(otherEntropy, to: unrelatedExpo)

    try await secrets.save(entropy: entropy, deviceId: device)
    #expect(items[previousExpo] == entropy)
    #expect(items[unrelatedExpo] == otherEntropy)

    #expect(await secrets.migrate(deviceId: device) == .nothing)
    #expect(items[previousExpo] == nil)
    #expect(items[unrelatedExpo] == otherEntropy)
  }

  @Test("When the Face ID key is gone, sync still starts and turning sync off removes every copy")
  func keyGone() async throws {
    try await secrets.save(entropy: entropy, deviceId: device)
    items.delete(sealed)
    await #expect(throws: VaultKeyProblem.keyLost) { try await secrets.entropy(deviceId: device, reason: "Fill") }
    #expect(try secrets.startSecret(deviceId: device) == (try derived(entropy)))
    secrets.remove(deviceId: device)
    #expect(throws: KeychainProblem.missing) { try secrets.startSecret(deviceId: device) }
  }

  func pair(_ scratch: Scratch) throws -> SyncPairing {
    let folder = scratch.root.appending(path: "Ardia Sync", directoryHint: .isDirectory)
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    let bookmark = try folder.bookmarkData(options: [], includingResourceValuesForKeys: nil, relativeTo: nil)
    let pairing = SyncPairing(
      deviceId: device, deviceName: "iPhone", folderBookmark: bookmark, folderName: "Ardia Sync",
      folderIdentity: SyncPairing.identity(of: folder), expoSeen: "")
    try SyncPairingStore(directory: scratch.paths.sync).save(pairing)
    return pairing
  }

  @Test(
    "A Keychain error at launch keeps the pairing, and sync starts once the error has passed",
    arguments: [KeychainProblem.denied, .unavailable, .failed(errSecNotAvailable), .failed(errSecMissingEntitlement)])
  func passingKeychainError(problem: KeychainProblem) async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let (runtime, _) = await scratch.openRuntime()
    let pairing = try pair(scratch)
    try items.write(try derived(entropy), to: material)
    items.state.withLock { $0.readProblem = problem }
    let sync = SyncCoordinator(runtime: runtime, paths: scratch.paths, deviceName: "iPhone", secrets: secrets)
    await sync.start()
    #expect(sync.health == .offline)
    #expect(sync.pairing == pairing)
    items.state.withLock { $0.readProblem = nil }
    await sync.cycleNow()
    #expect(sync.session != nil)
    await runtime.close()
  }

  @Test("Only a sync key that is gone asks to connect again")
  func missingKey() async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let (runtime, _) = await scratch.openRuntime()
    _ = try pair(scratch)
    let sync = SyncCoordinator(runtime: runtime, paths: scratch.paths, deviceName: "iPhone", secrets: secrets)
    await sync.start()
    #expect(sync.health == .needsReset)
    await runtime.close()
  }

  @Test("Connecting again over damaged sync data pairs this phone afresh and puts the damaged data aside")
  func connectsAgainOverDamagedData() async throws {
    let phrase = "awful supreme heart leopard seminar age lizard hand aware health coral muscle glance save uphold orient carbon people leopard outside describe neither health symbol"
    let chainTag = "h2zf35mqk7uz4achercqnm7zbm"
    let scratch = try Scratch()
    defer { scratch.remove() }
    let (runtime, _) = await scratch.openRuntime()
    let old = try pair(scratch)
    let folder = scratch.root.appending(path: "Ardia Sync", directoryHint: .isDirectory)
    try FileManager.default.createDirectory(at: folder.appending(path: chainTag), withIntermediateDirectories: true)
    try items.write(try derived(syncEntropyOf(phrase: phrase)), to: material)
    let damaged = Data("damaged".utf8)
    try ProtectedLocalStore(directory: scratch.paths.sync).write(file: .state, bytes: damaged)
    let sync = SyncCoordinator(runtime: runtime, paths: scratch.paths, deviceName: "iPhone", secrets: secrets)
    await sync.start()
    #expect(sync.health == .needsReset)
    #expect(sync.session != nil)
    #expect(sync.usePhrase(phrase))
    #expect(await sync.useFolder(folder))
    let pairing = try #require(sync.pairing)
    #expect(pairing.deviceId != old.deviceId)
    #expect(pairing.ghosts == [old.deviceId])
    #expect(sync.folderProblem == nil)
    #expect(sync.health != .needsReset && sync.health != .folderProblem)
    #expect(sync.session?.deviceId == pairing.deviceId)
    #expect(items[material] == nil)
    let aside = try FileManager.default.contentsOfDirectory(at: scratch.paths.sync, includingPropertiesForKeys: nil)
      .filter { $0.lastPathComponent.hasPrefix("sync-state.nns.aside-") }
    #expect(try aside.map { try Data(contentsOf: $0) } == [damaged])
    await runtime.close()
  }

  @Test("A pairing file that couldn't be read at launch is read again, and sync starts")
  func unreadablePairing() async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let (runtime, _) = await scratch.openRuntime()
    let pairing = try pair(scratch)
    try items.write(try derived(entropy), to: material)
    let file = SyncPairingStore(directory: scratch.paths.sync).file.path(percentEncoded: false)
    try FileManager.default.setAttributes([.posixPermissions: 0], ofItemAtPath: file)
    let sync = SyncCoordinator(runtime: runtime, paths: scratch.paths, deviceName: "iPhone", secrets: secrets)
    await sync.start()
    #expect(sync.pairing == nil)
    #expect(sync.health == .off)
    try FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: file)
    await sync.cycleNow()
    #expect(sync.pairing?.deviceId == pairing.deviceId)
    #expect(sync.session != nil)
    await runtime.close()
  }

  func writeExpo(_ scratch: Scratch, deviceId: String? = nil) throws -> Data {
    let deviceId = deviceId ?? device
    let bookmark = try pair(scratch).folderBookmark
    SyncPairingStore(directory: scratch.paths.sync).remove()
    let expo: [String: Any] = [
      "deviceId": deviceId, "enabled": true, "folder": ["bookmark": bookmark.base64EncodedString(), "name": "Ardia Sync"],
    ]
    let data = try JSONSerialization.data(withJSONObject: expo)
    try data.write(to: scratch.paths.sync.appending(path: LegacySyncPairing.expoFile))
    try items.write(entropy, to: .expoSyncEntropy(deviceId: deviceId))
    return data
  }

  func setReadable(_ readable: Bool, _ name: String, _ scratch: Scratch) throws {
    try FileManager.default.setAttributes(
      [.posixPermissions: readable ? 0o600 : 0], ofItemAtPath: scratch.paths.sync.appending(path: name).path(percentEncoded: false))
  }

  @Test("Every combination of native and Expo keys identifies a device at most once")
  func storedDeviceIds() throws {
    let keys = [legacy, sealed, material, KeychainItem.expoSyncEntropy(deviceId: device)]
    try items.write(entropy, to: .syncEntropy(deviceId: "invalid.id"))
    for mask in 0..<(1 << keys.count) {
      for (index, key) in keys.enumerated() {
        if mask & (1 << index) == 0 { items.delete(key) } else { try items.write(entropy, to: key) }
      }
      #expect(secrets.deviceIds() == (mask == 0 ? [] : [device]))
    }
  }

  @Test("Connecting again while the pairing file can't be read retires the device it held", arguments: [true, false])
  func connectsAgainOverUnreadPairing(expoKey: Bool) async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let (runtime, _) = await scratch.openRuntime()
    _ = try pair(scratch)
    let key = expoKey ? KeychainItem.expoSyncEntropy(deviceId: device) : material
    try items.write(expoKey ? entropy : derived(entropy), to: key)
    try setReadable(false, "pairing.json", scratch)
    let sync = SyncCoordinator(runtime: runtime, paths: scratch.paths, deviceName: "iPhone", secrets: secrets)
    await sync.start()
    #expect(sync.pairing == nil)
    let phrase = try syncPhraseOf(entropy: entropy)
    #expect(sync.usePhrase(phrase))
    #expect(await sync.useFolder(scratch.root.appending(path: "Ardia Sync", directoryHint: .isDirectory)))
    let pairing = try #require(sync.pairing)
    #expect(pairing.deviceId != device)
    #expect(pairing.ghosts == [device])
    #expect(items[key] == nil)
    await runtime.close()
  }

  @Test("Stopped devices take priority over Keychain ids, which are only used if the pairing remains unreadable", arguments: [true, false])
  func stoppedBeforeKeychain(readableAgain: Bool) async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let (runtime, _) = await scratch.openRuntime()
    _ = try pair(scratch)
    try setReadable(false, "pairing.json", scratch)
    try SyncStopping.ghost(["recent"], directory: scratch.paths.sync)
    let keys = (0..<SyncStopping.mostGhosts).map { KeychainItem.syncEntropy(deviceId: "older-\($0)") }
    for key in keys { try items.write(entropy, to: key) }
    let sync = SyncCoordinator(runtime: runtime, paths: scratch.paths, deviceName: "iPhone", secrets: secrets)
    await sync.start()
    #expect(sync.pairing == nil)
    if readableAgain { try setReadable(true, "pairing.json", scratch) }
    let phrase = try syncPhraseOf(entropy: entropy)
    #expect(sync.usePhrase(phrase))
    #expect(await sync.useFolder(scratch.root.appending(path: "Ardia Sync", directoryHint: .isDirectory)))
    let ghosts = try #require(sync.pairing).ghosts
    if readableAgain {
      #expect(ghosts == [device, "recent"])
    } else {
      #expect(ghosts.first == "recent")
      #expect(ghosts.count == SyncStopping.mostGhosts)
    }
    for key in keys { #expect((items[key] != nil) == readableAgain) }
    #expect(SyncStopping.load(directory: scratch.paths.sync) == nil)
    await runtime.close()
  }

  @Test("An Expo sync file that couldn't be read at launch is read again, and the pairing carries over")
  func unreadExpoFile() async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let (runtime, _) = await scratch.openRuntime()
    _ = try writeExpo(scratch)
    try setReadable(false, LegacySyncPairing.expoFile, scratch)
    let sync = SyncCoordinator(runtime: runtime, paths: scratch.paths, deviceName: "iPhone", secrets: secrets)
    await sync.start()
    #expect(sync.pairing == nil)
    #expect(sync.health == .off)
    try setReadable(true, LegacySyncPairing.expoFile, scratch)
    await sync.cycleNow()
    #expect(sync.pairing?.deviceId == device)
    #expect(sync.session != nil)
    await runtime.close()
  }

  @Test("An Expo pairing that was already handled isn't carried over again when its marker can't be read")
  func unreadHandledMarker() async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let (runtime, _) = await scratch.openRuntime()
    let expo = try writeExpo(scratch)
    try Data(LegacySyncPairing.fingerprint(expo).utf8).write(to: scratch.paths.sync.appending(path: LegacySyncPairing.handledFile))
    try setReadable(false, LegacySyncPairing.handledFile, scratch)
    let sync = SyncCoordinator(runtime: runtime, paths: scratch.paths, deviceName: "iPhone", secrets: secrets)
    await sync.start()
    #expect(sync.pairing == nil)
    #expect(sync.health == .off)
    await runtime.close()
  }

  @Test(
    "A pairing isn't stamped while the Expo sync file or its handled marker can't be read",
    arguments: [LegacySyncPairing.expoFile, LegacySyncPairing.handledFile])
  func unreadExpoStamp(file: String) async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let (runtime, _) = await scratch.openRuntime()
    let expo = try writeExpo(scratch)
    try Data(LegacySyncPairing.fingerprint(expo).utf8).write(to: scratch.paths.sync.appending(path: LegacySyncPairing.handledFile))
    var pairing = try pair(scratch)
    pairing.expoSeen = nil
    try SyncPairingStore(directory: scratch.paths.sync).save(pairing)
    try items.write(try derived(entropy), to: material)
    try setReadable(false, file, scratch)
    let sync = SyncCoordinator(runtime: runtime, paths: scratch.paths, deviceName: "iPhone", secrets: secrets)
    await sync.start()
    #expect(sync.pairing?.deviceId == device)
    #expect(sync.pairing?.expoSeen == nil)
    await runtime.close()
  }

  @Test(
    "Connecting again retires an old device that couldn't be read at launch, and turning sync off later leaves it off",
    arguments: ["expo file", "expo file until relaunch", "expo marker", "expo key", "pairing"])
  func connectingOverAnUnreadDevice(unread: String) async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let (runtime, _) = await scratch.openRuntime()
    let file = ["pairing": "pairing.json", "expo marker": LegacySyncPairing.handledFile][unread] ?? LegacySyncPairing.expoFile
    if unread == "pairing" { _ = try pair(scratch) } else { _ = try writeExpo(scratch) }
    if unread == "expo marker" { try Data("earlier".utf8).write(to: scratch.paths.sync.appending(path: file)) }
    if unread == "expo key" {
      items.state.withLock { $0.readProblem = .unavailable }
    } else {
      try setReadable(false, file, scratch)
    }
    let sync = SyncCoordinator(runtime: runtime, paths: scratch.paths, deviceName: "iPhone", secrets: secrets)
    await sync.start()
    #expect(sync.pairing == nil)
    items.state.withLock { $0.readProblem = nil }
    if unread != "expo file until relaunch", unread != "expo marker" { try setReadable(true, file, scratch) }
    let phrase = try syncPhraseOf(entropy: entropy)
    #expect(sync.usePhrase(phrase))
    let folder = scratch.root.appending(path: "New Sync", directoryHint: .isDirectory)
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    #expect(await sync.useFolder(folder))
    let connected = try #require(sync.pairing)
    #expect(connected.deviceId != device)
    #expect(connected.ghosts == [device])
    try await sync.session?.retire()
    await runtime.close()
    try setReadable(true, file, scratch)
    let (reopened, _) = await scratch.openRuntime()
    let relaunched = SyncCoordinator(runtime: reopened, paths: scratch.paths, deviceName: "iPhone", secrets: secrets)
    await relaunched.start()
    let kept = try #require(relaunched.pairing)
    #expect(kept.deviceId == connected.deviceId)
    #expect(kept.ghosts == [device])
    #expect(await relaunched.stop())
    let stopped = SyncCoordinator(runtime: reopened, paths: scratch.paths, deviceName: "iPhone", secrets: secrets)
    await stopped.start()
    #expect(stopped.pairing == nil)
    #expect(stopped.health == .off)
    await reopened.close()
  }

  @Test(
    "Turning sync off leaves it off when connecting couldn't finish with the old Expo device",
    arguments: ["key gone", "key kept", "device not kept", "file unread, no relaunch"])
  func stoppingAfterUnfinishedConnect(left: String) async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let (runtime, _) = await scratch.openRuntime()
    _ = try writeExpo(scratch)
    if left == "key gone" { items.delete(.expoSyncEntropy(deviceId: device)) }
    let relaunches = left != "file unread, no relaunch"
    try setReadable(relaunches, LegacySyncPairing.expoFile, scratch)
    var sync = SyncCoordinator(runtime: runtime, paths: scratch.paths, deviceName: "iPhone", secrets: secrets)
    let phrase = try syncPhraseOf(entropy: Data((32..<64).map { UInt8($0) }))
    #expect(sync.usePhrase(phrase))
    let folder = scratch.root.appending(path: "New Sync", directoryHint: .isDirectory)
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    #expect(await sync.useFolder(folder))
    var connected = try #require(sync.pairing)
    try setReadable(true, LegacySyncPairing.expoFile, scratch)
    if relaunches {
      try FileManager.default.removeItem(at: scratch.paths.sync.appending(path: LegacySyncPairing.handledFile))
      if left == "device not kept" {
        connected.ghosts = []
        try SyncPairingStore(directory: scratch.paths.sync).save(connected)
      }
      try await sync.session?.retire()
      sync = SyncCoordinator(runtime: runtime, paths: scratch.paths, deviceName: "iPhone", secrets: secrets)
      await sync.start()
      #expect(sync.pairing?.deviceId == connected.deviceId)
      #expect(sync.pairing?.ghosts == [device])
    }
    #expect(await sync.stop())
    #expect(SyncStopping.load(directory: scratch.paths.sync)?.deviceIds.contains(device) == true)
    let stopped = SyncCoordinator(runtime: runtime, paths: scratch.paths, deviceName: "iPhone", secrets: secrets)
    await stopped.start()
    #expect(stopped.pairing == nil)
    #expect(stopped.health == .off)
    await runtime.close()
  }

  @Test("An Expo pairing whose key couldn't be read at launch carries over once it can be")
  func unreadExpoKey() async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let (runtime, _) = await scratch.openRuntime()
    _ = try writeExpo(scratch)
    items.state.withLock { $0.readProblem = .unavailable }
    let sync = SyncCoordinator(runtime: runtime, paths: scratch.paths, deviceName: "iPhone", secrets: secrets)
    await sync.start()
    #expect(sync.pairing == nil)
    #expect(sync.health == .offline)
    #expect(!LiveSettings.syncSummary(sync).canStop)
    items.state.withLock { $0.readProblem = nil }
    await sync.cycleNow()
    #expect(sync.pairing?.deviceId == device)
    #expect(sync.session != nil)
    await runtime.close()
  }

  @Test("Connecting again keeps the old Expo device ids when their list couldn't be read at launch", arguments: [true, false])
  func unreadRetireList(readableAgain: Bool) async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let (runtime, _) = await scratch.openRuntime()
    _ = try writeExpo(scratch)
    items.delete(.expoSyncEntropy(deviceId: device))
    let earlier = "phoneoldexpo00000000000000"
    let list = scratch.paths.sync.appending(path: LegacySyncPairing.retireFile)
    try JSONEncoder().encode(LegacySyncPairing.RetireList(deviceIds: [earlier])).write(to: list)
    try setReadable(false, LegacySyncPairing.retireFile, scratch)
    let sync = SyncCoordinator(runtime: runtime, paths: scratch.paths, deviceName: "iPhone", secrets: secrets)
    await sync.start()
    #expect(sync.health == .pairingLost)
    if readableAgain { try setReadable(true, LegacySyncPairing.retireFile, scratch) }
    let phrase = try syncPhraseOf(entropy: entropy)
    #expect(sync.usePhrase(phrase))
    let folder = scratch.root.appending(path: "New Sync", directoryHint: .isDirectory)
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    #expect(await sync.useFolder(folder))
    let pairing = try #require(sync.pairing)
    #expect(pairing.ghosts == (readableAgain ? [device, earlier] : [device]))
    #expect(FileManager.default.fileExists(atPath: list.path(percentEncoded: false)) == !readableAgain)
    if !readableAgain {
      try setReadable(true, LegacySyncPairing.retireFile, scratch)
      #expect(try LegacySyncPairing.retiring(directory: scratch.paths.sync) == [earlier])
    }
    await runtime.close()
  }

  @Test("Sync that is turned off stays off at the next launch when an old Expo pairing was lost", arguments: ["kept", "kept earlier", "paired again"])
  func stopAfterLostExpoDevice(route: String) async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let (runtime, _) = await scratch.openRuntime()
    let old = "phoneoldexpo00000000000000"
    let ghosts = route == "paired again" ? [] : ["phoneearlier00000000000000"]
    let directory = scratch.paths.sync
    let expoFile = directory.appending(path: LegacySyncPairing.expoFile)
    let working = try writeExpo(scratch)
    try Data(String(decoding: working, as: UTF8.self).replacingOccurrences(of: device, with: old).utf8).write(to: expoFile)
    if route != "kept" {
      let outcome = try LegacySyncPairing.migrate(directory: directory, defaultDeviceName: "iPhone") { _ throws(KeychainProblem) in throw .missing }
      #expect(outcome == .lost(retiring: [old]))
    }
    if route == "paired again" {
      try working.write(to: expoFile)
    } else {
      var pairing = try pair(scratch)
      pairing.ghosts = ghosts
      if route == "kept earlier" { pairing.expoSeen = try LegacySyncPairing.expoStamp(directory: directory) }
      try SyncPairingStore(directory: directory).save(pairing)
    }
    let sync = SyncCoordinator(runtime: runtime, paths: scratch.paths, deviceName: "iPhone", secrets: secrets)
    await sync.start()
    #expect(sync.pairing?.deviceId == device)
    #expect(try SyncPairingStore(directory: directory).load()?.ghosts == ghosts)
    #expect(try LegacySyncPairing.retiring(directory: directory) == [old])
    #expect(await sync.stop())
    #expect((SyncStopping.load(directory: directory)?.ghosts ?? []) == ghosts)
    let relaunched = SyncCoordinator(runtime: runtime, paths: scratch.paths, deviceName: "iPhone", secrets: secrets)
    await relaunched.start()
    #expect(relaunched.pairing == nil)
    #expect(relaunched.health == .off)
    #expect(try LegacySyncPairing.retiring(directory: directory) == [old])
    await runtime.close()
  }

  @Test("Losing the pairing keeps retired Expo ids when both stopping files are unavailable")
  func lostPairingKeepsRetiredIds() async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let (runtime, _) = await scratch.openRuntime()
    let directory = scratch.paths.sync
    let expo = directory.appending(path: LegacySyncPairing.expoFile)
    _ = try pair(scratch)
    try Data(#"{"enabled":true,"deviceId":"oldexpo","outOfSync":true}"#.utf8).write(to: expo)
    try items.write(entropy, to: .expoSyncEntropy(deviceId: device))
    let working = SyncCoordinator(runtime: runtime, paths: scratch.paths, deviceName: "iPhone", secrets: secrets)
    await working.start()
    #expect(working.pairing?.deviceId == device)
    try await working.session?.retire()
    try Data(#"{"enabled":true,"deviceId":"\#(device)","outOfSync":true}"#.utf8).write(to: expo)
    for name in SyncStopping.files {
      try FileManager.default.createDirectory(at: directory.appending(path: name), withIntermediateDirectories: false)
    }
    try setReadable(false, LegacySyncPairing.retireFile, scratch)
    let blocked = SyncCoordinator(runtime: runtime, paths: scratch.paths, deviceName: "iPhone", secrets: secrets)
    await blocked.start()
    #expect(blocked.pairing == nil)
    try setReadable(true, LegacySyncPairing.retireFile, scratch)
    #expect(try LegacySyncPairing.retiring(directory: directory) == ["oldexpo"])
    for _ in 0..<2 {
      let relaunched = SyncCoordinator(runtime: runtime, paths: scratch.paths, deviceName: "iPhone", secrets: secrets)
      await relaunched.start()
      #expect(relaunched.pairing == nil)
      #expect(relaunched.health == .pairingLost)
      #expect(try SyncPairingStore(directory: directory).load() == nil)
      #expect(try LegacySyncPairing.retiring(directory: directory) == [device, "oldexpo"])
    }
    await runtime.close()
  }

  @Test(
    "A newer Expo pairing that couldn't be read at launch keeps its key, and carries over at the next launch",
    arguments: [true, false], [LegacySyncPairing.expoFile, LegacySyncPairing.handledFile])
  func unreadExpoKeepsItsKey(sameDevice: Bool, unread: String) async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let expoDevice = sameDevice ? device : "old-" + device
    let expoKey = KeychainItem.expoSyncEntropy(deviceId: expoDevice)
    try await secrets.save(entropy: entropy, deviceId: device)
    let expo = try writeExpo(scratch, deviceId: expoDevice)
    try Data("earlier".utf8).write(to: scratch.paths.sync.appending(path: LegacySyncPairing.handledFile))
    _ = try pair(scratch)
    try setReadable(false, unread, scratch)

    let (runtime, _) = await scratch.openRuntime()
    let first = SyncCoordinator(runtime: runtime, paths: scratch.paths, deviceName: "iPhone", secrets: secrets)
    await first.start()
    #expect(first.pairing?.deviceId == device)
    #expect(first.session?.deviceId == device)
    #expect(items[expoKey] == entropy)
    await runtime.close()

    try setReadable(true, unread, scratch)
    let (reopened, _) = await scratch.openRuntime()
    let second = SyncCoordinator(runtime: reopened, paths: scratch.paths, deviceName: "iPhone", secrets: secrets)
    await second.start()
    #expect(second.health != .pairingLost)
    #expect(second.pairing?.deviceId == expoDevice)
    #expect(second.pairing?.expoSeen == LegacySyncPairing.fingerprint(expo))
    #expect(items[expoKey] == nil)
    #expect(try await secrets.entropy(deviceId: expoDevice, reason: "Fill") == entropy)
    await reopened.close()
  }

  @Test(
    "Turning sync off while a newer Expo pairing couldn't be read doesn't bring sync back at the next launch",
    arguments: [true, false])
  func unreadExpoStaysOffAfterStop(isSealed: Bool) async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let expoDevice = "old-" + device
    if isSealed { try await secrets.save(entropy: entropy, deviceId: device) } else { try items.write(entropy, to: legacy) }
    _ = try writeExpo(scratch, deviceId: expoDevice)
    _ = try pair(scratch)
    try setReadable(false, LegacySyncPairing.expoFile, scratch)
    let (runtime, _) = await scratch.openRuntime()
    let first = SyncCoordinator(runtime: runtime, paths: scratch.paths, deviceName: "iPhone", secrets: secrets)
    await first.start()
    #expect(first.session?.deviceId == device)
    #expect(items[.expoSyncEntropy(deviceId: expoDevice)] == entropy)
    #expect(await first.stop())
    await runtime.close()

    try setReadable(true, LegacySyncPairing.expoFile, scratch)
    let (reopened, _) = await scratch.openRuntime()
    let second = SyncCoordinator(runtime: reopened, paths: scratch.paths, deviceName: "iPhone", secrets: secrets)
    await second.start()
    #expect(second.pairing == nil)
    #expect(second.session == nil)
    await reopened.close()
  }

  @Test(
    "A stopped device keeps its retirement key and retries Expo cleanup before importing again",
    arguments: ["sealed", "readable", "expo"], ["none", "read", "accounts", "candidate", "delete", "interrupted", "record"])
  func stoppedExpoCleanup(source: String, failure: String) async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let directory = scratch.paths.sync
    let other = KeychainItem.expoSyncEntropy(deviceId: "other")
    let matching = KeychainItem.expoSyncEntropy(deviceId: "old-" + device)
    let unrelated = Data(repeating: 7, count: 32)
    try items.write(unrelated, to: other)
    _ = try writeExpo(scratch, deviceId: matching.account)
    if source == "sealed" {
      try await secrets.save(entropy: entropy, deviceId: device)
    } else {
      try items.write(entropy, to: source == "expo" ? .expoSyncEntropy(deviceId: device) : legacy)
    }
    var pairing = try pair(scratch)
    pairing.folderBookmark = Data()
    try SyncPairingStore(directory: directory).save(pairing)
    try setReadable(false, LegacySyncPairing.expoFile, scratch)
    let (runtime, _) = await scratch.openRuntime()
    let first = SyncCoordinator(runtime: runtime, paths: scratch.paths, deviceName: "iPhone", secrets: secrets)
    await first.start()
    #expect(first.pairing?.deviceId == device)
    #expect(first.session == nil)
    items.state.withLock {
      if failure == "read" { $0.failRead = material }
      if failure == "accounts" || failure == "record" { $0.failAccounts = true }
      if failure == "candidate" { $0.failRead = matching }
      if failure == "delete" { $0.failDelete = matching }
    }
    if failure == "interrupted" {
      pairing.needsExpoCleanup = true
      try SyncStopping.record(pairing, directory: directory)
    } else {
      #expect(await first.stop())
    }
    try setReadable(true, LegacySyncPairing.expoFile, scratch)
    if failure != "none" {
      #expect(items[matching] == entropy)
      #expect(SyncStopping.load(directory: directory)?.pending?.needsExpoCleanup == true)
      if failure == "record" {
        try setReadable(false, SyncStopping.file, scratch)
        items.state.withLock { $0.failAccounts = false }
      }
      let blocked = SyncCoordinator(runtime: runtime, paths: scratch.paths, deviceName: "iPhone", secrets: secrets)
      await blocked.start()
      #expect(blocked.pairing == nil)
      if failure == "record" { try setReadable(true, SyncStopping.file, scratch) }
      items.state.withLock {
        $0.failRead = nil
        $0.failAccounts = false
        $0.failDelete = nil
      }
    }
    let retry = SyncCoordinator(runtime: runtime, paths: scratch.paths, deviceName: "iPhone", secrets: secrets)
    await retry.start()
    #expect(retry.pairing == nil)
    #expect(retry.session == nil)
    #expect(items[matching] == nil)
    #expect(items[.expoSyncEntropy(deviceId: device)] == nil)
    #expect(items[other] == unrelated)
    let stopped = try #require(SyncStopping.load(directory: directory)?.pending)
    #expect(stopped.needsExpoCleanup == nil)
    let expected = source == "readable" ? entropy : (try derived(entropy))
    #expect(try secrets.startSecret(deviceId: stopped.deviceId) == expected)
    await runtime.close()
  }

  @Test("A failed write of retirement material leaves the only Expo key intact")
  func failedRetirementCopy() throws {
    let expo = KeychainItem.expoSyncEntropy(deviceId: device)
    try items.write(entropy, to: expo)
    items.state.withLock { $0.failing = [material] }
    #expect(throws: KeychainProblem.failed(errSecIO)) { try secrets.removeMatchingExpo(deviceId: device) }
    #expect(items[expo] == entropy)
    items.state.withLock { $0.failing = [] }
    try secrets.removeMatchingExpo(deviceId: device)
    #expect(items[expo] == nil)
    #expect(try items[material] == derived(entropy))
  }

  @Test("Connecting with a code deletes the matching Expo phrase only once the new pairing is saved")
  func unsavedConnectionKeepsExpoKey() async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let (runtime, _) = await scratch.openRuntime()
    _ = try writeExpo(scratch)
    let expoKey = KeychainItem.expoSyncEntropy(deviceId: device)
    let folder = scratch.root.appending(path: "New Sync", directoryHint: .isDirectory)
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    let sync = SyncCoordinator(runtime: runtime, paths: scratch.paths, deviceName: "iPhone", secrets: secrets)
    let obstacle = sync.pairingStore.file
    try FileManager.default.createDirectory(at: obstacle.appending(path: "held"), withIntermediateDirectories: true)
    let phrase = try syncPhraseOf(entropy: entropy)
    #expect(sync.usePhrase(phrase))
    #expect(await sync.useFolder(folder) == false)
    #expect(sync.pairing == nil)
    #expect(sync.folderProblem != nil)
    #expect(items[expoKey] == entropy)
    try FileManager.default.removeItem(at: obstacle)
    #expect(await sync.useFolder(folder))
    #expect(sync.pairing != nil)
    #expect(items[expoKey] == nil)
    await runtime.close()
  }

  @Test(
    "An Expo replacement waits for the old device ids without starting the old pairing",
    arguments: ["retry", "stop", "locked stop", "interrupted stop"])
  func replacementWaitsForCleanup(action: String) async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let (runtime, _) = await scratch.openRuntime()
    let directory = scratch.paths.sync
    _ = try writeExpo(scratch)
    var current = try pair(scratch)
    current.deviceId = "phoneold"
    current.ghosts = ["phoneolder"]
    let store = SyncPairingStore(directory: directory)
    try store.save(current)
    try items.write(entropy, to: .expoSyncEntropy(deviceId: current.deviceId))
    let slots = SyncStopping.files.map { directory.appending(path: $0) }
    for slot in slots { try FileManager.default.createDirectory(at: slot, withIntermediateDirectories: false) }
    let sync = SyncCoordinator(runtime: runtime, paths: scratch.paths, deviceName: "iPhone", secrets: secrets)
    await sync.start()
    #expect(sync.health == .offline)
    #expect(sync.pairing == nil)
    #expect(sync.session == nil)
    let summary = LiveSettings.syncSummary(sync)
    #expect(!summary.isEnabled)
    #expect(summary.canStop)
    #expect(await sync.stop() == false)
    #expect(LiveSettings.syncSummary(sync).canStop)
    #expect(try store.load() == current)
    #expect(try !LegacySyncPairing.unhandledExpo(directory: directory).isHandled)
    #expect(items[.expoSyncEntropy(deviceId: device)] == entropy)
    #expect(items[.expoSyncEntropy(deviceId: current.deviceId)] == entropy)
    for slot in slots { try FileManager.default.removeItem(at: slot) }
    if action == "retry" {
      await sync.start()
      #expect(sync.pairing?.deviceId == device)
      #expect(!LiveSettings.syncSummary(sync).hasDeferredPairing)
      #expect(SyncStopping.load(directory: directory)?.ghosts == ["phoneold", "phoneolder"])
    } else {
      if action != "interrupted stop" {
        if action == "locked stop" { items.state.withLock { $0.locked = true } }
        #expect(await sync.stop())
        #expect(!LiveSettings.syncSummary(sync).canStop)
        if action == "locked stop" {
          #expect(SyncStopping.load(directory: directory)?.pending?.needsExpoCleanup == true)
          items.state.withLock { $0.locked = false }
        }
      } else {
        var pending = current
        pending.expoSeen = try LegacySyncPairing.expoStamp(directory: directory)
        pending.ghosts = [device] + current.ghosts
        pending.needsExpoCleanup = true
        try SyncStopping.record(pending, directory: directory)
      }
      let relaunched = SyncCoordinator(runtime: runtime, paths: scratch.paths, deviceName: "iPhone", secrets: secrets)
      await relaunched.start()
      #expect(relaunched.pairing == nil)
      #expect(relaunched.health == .off)
      #expect(!LiveSettings.syncSummary(relaunched).canStop)
      #expect(items[.expoSyncEntropy(deviceId: device)] == nil)
      #expect(try store.load() == nil)
      #expect(SyncStopping.load(directory: directory)?.ghosts == [device, "phoneolder"])
    }
    #expect(try LegacySyncPairing.unhandledExpo(directory: directory).isHandled)
    await runtime.close()
  }

  func startHeldBeforeItsSession(_ scratch: Scratch) async throws -> (CoreRuntime, SyncCoordinator, Task<Void, Never>) {
    _ = try pair(scratch)
    try syncPrepareFresh(store: ProtectedLocalStore(directory: scratch.paths.sync), deviceId: device, ghosts: [])
    try items.write(try derived(entropy), to: material)
    let runtime = CoreRuntime(flushDelay: .milliseconds(5), rulesCacheFile: scratch.rulesCache)
    let sync = SyncCoordinator(runtime: runtime, paths: scratch.paths, deviceName: "iPhone", secrets: secrets)
    let starting = Task { await sync.start() }
    while !items.state.withLock({ $0.reads.contains(material) }) { await Task.yield() }
    return (runtime, sync, starting)
  }

  @Test("Choosing a new folder while sync is still starting syncs with the new folder", .timeLimit(.minutes(1)))
  func newFolderDuringStart() async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let (runtime, sync, starting) = try await startHeldBeforeItsSession(scratch)
    let chain = "zseyjilvl6xq2alynk5nzp5suy"
    let old = scratch.root.appending(path: "Ardia Sync/\(chain)", directoryHint: .isDirectory)
    let new = scratch.root.appending(path: "Moved Sync/\(chain)", directoryHint: .isDirectory)
    for folder in [old, new] { try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true) }
    let opening = Task { await runtime.open(paths: scratch.paths) }
    #expect(sync.session == nil)
    #expect(await sync.useFolder(new.deletingLastPathComponent()))
    _ = await opening.value
    await starting.value
    await sync.cycleNow()
    #expect(sync.pairing?.folderName == "Moved Sync")
    #expect(sync.health != .offline)
    #expect(try !FileManager.default.contentsOfDirectory(atPath: new.path(percentEncoded: false)).isEmpty)
    #expect(try FileManager.default.contentsOfDirectory(atPath: old.path(percentEncoded: false)).isEmpty)
    await runtime.close()
  }

  @Test("Choosing the folder that holds Ardia Sync finds the sync folder inside it", .timeLimit(.minutes(1)))
  func parentOfSyncFolder() async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let (runtime, _) = await scratch.openRuntime()
    let drive = scratch.root.appending(path: "Drive", directoryHint: .isDirectory)
    let chain = drive.appending(path: "Ardia Sync/zseyjilvl6xq2alynk5nzp5suy", directoryHint: .isDirectory)
    try FileManager.default.createDirectory(at: chain, withIntermediateDirectories: true)
    let sync = SyncCoordinator(runtime: runtime, paths: scratch.paths, deviceName: "iPhone", secrets: secrets)
    #expect(sync.usePhrase(try syncPhraseOf(entropy: entropy)))
    #expect(await sync.useFolder(drive))
    #expect(sync.pairing?.folderSubfolder == "Ardia Sync")
    #expect(sync.pairing?.folderName == "Ardia Sync")
    guard case .ok = sync.health else {
      Issue.record("sync stayed at \(sync.health)")
      return
    }
    #expect(await sync.useFolder(drive.appending(path: "Ardia Sync", directoryHint: .isDirectory)))
    #expect(sync.pairing?.folderSubfolder == nil)
    #expect(sync.usePhrase(try syncPhraseOf(entropy: entropy)))
    #expect(await sync.useFolder(drive))
    #expect(sync.pairing?.folderSubfolder == "Ardia Sync")
    #expect(try !FileManager.default.contentsOfDirectory(atPath: chain.path(percentEncoded: false)).isEmpty)
    await runtime.close()
  }

  @Test("The sync folder that matches the code wins, and a chosen sync folder is never replaced by one inside it")
  func findsMatchingFolder() async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let drive = scratch.root.appending(path: "Drive", directoryHint: .isDirectory)
    let chain = "zseyjilvl6xq2alynk5nzp5suy"
    func add(_ path: String) throws {
      try FileManager.default.createDirectory(at: drive.appending(path: path), withIntermediateDirectories: true)
    }
    try add("Photos")
    #expect(await SyncCoordinator.find(secret: entropy, in: drive) == .init(subfolder: nil, check: .noSyncData))
    try add("Ardia Sync")
    #expect(await SyncCoordinator.find(secret: entropy, in: drive) == .init(subfolder: "Ardia Sync", check: .noSyncData))
    try add("Netnyahoo Sync/\(chain)")
    #expect(await SyncCoordinator.find(secret: entropy, in: drive) == .init(subfolder: "Netnyahoo Sync", check: .matches))
    try add("Ardia Sync/\(chain)")
    #expect(await SyncCoordinator.find(secret: entropy, in: drive) == .init(subfolder: "Ardia Sync", check: .matches))
    try add(chain)
    #expect(await SyncCoordinator.find(secret: entropy, in: drive) == .init(subfolder: nil, check: .matches))
  }

  @Test("An unreadable Ardia Sync folder blocks a matching older folder until access returns")
  func unreadableCurrentFolder() async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let drive = scratch.root.appending(path: "Drive", directoryHint: .isDirectory)
    let current = drive.appending(path: "Ardia Sync", directoryHint: .isDirectory)
    let chain = "zseyjilvl6xq2alynk5nzp5suy"
    for folder in [current, drive.appending(path: "Netnyahoo Sync")] {
      try FileManager.default.createDirectory(at: folder.appending(path: chain), withIntermediateDirectories: true)
    }
    let path = current.path(percentEncoded: false)
    try FileManager.default.setAttributes([.posixPermissions: 0], ofItemAtPath: path)
    let found = await SyncCoordinator.find(secret: entropy, in: drive)
    try FileManager.default.setAttributes([.posixPermissions: 0o700], ofItemAtPath: path)
    #expect(found == .init(subfolder: "Ardia Sync", check: .unavailable))
    #expect(await SyncCoordinator.find(secret: entropy, in: drive) == .init(subfolder: "Ardia Sync", check: .matches))
  }

  @Test("A sync folder from another recovery phrase is reported, not skipped for an empty one", arguments: [("Ardia Sync", "Netnyahoo Sync"), ("Netnyahoo Sync", "Ardia Sync")])
  func reportsMismatchedFolder(other: String, empty: String) async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let drive = scratch.root.appending(path: "Drive", directoryHint: .isDirectory)
    for path in ["\(other)/gbcx4r55mk3rlaegbggknyx4ta", empty] {
      try FileManager.default.createDirectory(at: drive.appending(path: path), withIntermediateDirectories: true)
    }
    #expect(await SyncCoordinator.find(secret: entropy, in: drive) == .init(subfolder: other, check: .mismatch))
  }

  func paired(_ scratch: Scratch) async throws -> (CoreRuntime, SyncCoordinator) {
    let (runtime, _) = await scratch.openRuntime()
    _ = try pair(scratch)
    let chain = scratch.root.appending(path: "Ardia Sync/zseyjilvl6xq2alynk5nzp5suy", directoryHint: .isDirectory)
    try FileManager.default.createDirectory(at: chain, withIntermediateDirectories: true)
    try syncPrepareFresh(store: ProtectedLocalStore(directory: scratch.paths.sync), deviceId: device, ghosts: [])
    try items.write(try derived(entropy), to: material)
    return (runtime, SyncCoordinator(runtime: runtime, paths: scratch.paths, deviceName: "iPhone", secrets: secrets))
  }

  func syncing(_ scratch: Scratch) async throws -> (CoreRuntime, SyncCoordinator) {
    let (runtime, sync) = try await paired(scratch)
    await sync.start()
    guard case .ok = sync.health else {
      Issue.record("sync didn't start: \(sync.health)")
      return (runtime, sync)
    }
    return (runtime, sync)
  }

  @Test("Sync follows its folder when it moves while Ardia is open", .timeLimit(.minutes(1)))
  func folderMovesWhileSyncing() async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let (runtime, sync) = try await syncing(scratch)
    let moved = scratch.root.appending(path: "Moved Sync", directoryHint: .isDirectory)
    try FileManager.default.moveItem(at: scratch.root.appending(path: "Ardia Sync"), to: moved)
    #expect(await sync.cycleNow())
    #expect(sync.pairing?.deviceId == device)
    #expect(sync.session?.deviceId == device)
    guard case .ok = sync.health else {
      Issue.record("sync stayed at \(sync.health)")
      return
    }
    #expect(await sync.stop())
    #expect(items[material] == nil)
    await runtime.close()
  }

  func holdWriting(_ folder: URL) async throws -> DispatchSemaphore {
    let release = DispatchSemaphore(value: 0)
    try await withCheckedThrowingContinuation { (held: CheckedContinuation<Void, any Error>) in
      Thread.detachNewThread { @Sendable in
        var failure: NSError?
        NSFileCoordinator(filePresenter: nil).coordinate(writingItemAt: folder, options: [], error: &failure) { _ in
          held.resume()
          release.wait()
        }
        if let failure { held.resume(throwing: failure) }
      }
    }
    return release
  }

  @Test("Renaming this phone while a new folder is being checked keeps the new name", .timeLimit(.minutes(1)), arguments: [true, false])
  func renameDuringFolderCheck(hasSession: Bool) async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let (runtime, sync) = try await paired(scratch)
    let old = scratch.root.appending(path: "Ardia Sync", directoryHint: .isDirectory)
    let new = scratch.root.appending(path: "Moved Sync", directoryHint: .isDirectory)
    try FileManager.default.copyItem(at: old, to: new)
    if !hasSession { try FileManager.default.removeItem(at: old) }
    await sync.start()
    #expect((sync.session != nil) == hasSession)
    let release = try await holdWriting(new)
    items.state.withLock { $0.reads = [] }
    let choosing = Task { await sync.useFolder(new) }
    while !items.state.withLock({ $0.reads.contains(material) }), !Task.isCancelled { await Task.yield() }
    #expect(sync.pairing?.folderName == "Ardia Sync")
    sync.setDeviceName("Renamed")
    release.signal()
    #expect(await choosing.value)
    #expect(sync.pairing?.deviceName == "Renamed")
    #expect(sync.pairing?.folderName == "Moved Sync")
    #expect(try sync.pairingStore.load() == sync.pairing)
    await runtime.close()
  }

  @Test("A sync status that arrives late doesn't replace the result of the last sync", .timeLimit(.minutes(1)))
  func lateUnavailableStatus() async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let (runtime, sync) = try await syncing(scratch)
    runtime.receive(.syncStatusChanged(status: .unavailable, chainSeen: true, pending: 0))
    for _ in 0..<100 { await Task.yield() }
    guard case .ok = sync.health else {
      Issue.record("a late status left sync at \(sync.health)")
      return
    }
    await runtime.close()
  }

  @Test("A sync folder that is gone is reported as missing, and sync resumes when it is back", .timeLimit(.minutes(1)))
  func folderGoneWhileSyncing() async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let (runtime, sync) = try await syncing(scratch)
    let folder = scratch.root.appending(path: "Ardia Sync", directoryHint: .isDirectory)
    let copy = scratch.root.appending(path: "Copy", directoryHint: .isDirectory)
    try FileManager.default.copyItem(at: folder, to: copy)
    try FileManager.default.removeItem(at: folder)
    #expect(await sync.cycleNow() == false)
    #expect(sync.health == .folderProblem)
    #expect(sync.session != nil)
    try FileManager.default.moveItem(at: copy, to: folder)
    #expect(await sync.cycleNow())
    await runtime.close()
  }

  @Test("Connecting with a new code replaces a start that already read the old key", .timeLimit(.minutes(1)))
  func newCodeDuringStart() async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let (runtime, sync, starting) = try await startHeldBeforeItsSession(scratch)
    let replacement = Data((32..<64).map { UInt8($0) })
    let phrase = try syncPhraseOf(entropy: replacement)
    #expect(sync.usePhrase(phrase))
    let folder = scratch.root.appending(path: "New Sync", directoryHint: .isDirectory)
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    let opening = Task { await runtime.open(paths: scratch.paths) }
    #expect(await sync.useFolder(folder))
    _ = await opening.value
    await starting.value
    let pairing = try #require(sync.pairing)
    #expect(pairing.deviceId != device)
    #expect(sync.session?.deviceId == pairing.deviceId)
    #expect(try secrets.startSecret(deviceId: pairing.deviceId) == (try derived(replacement)))
    await runtime.close()
  }

  @Test("Turning sync off while it is still starting leaves it off", .timeLimit(.minutes(1)))
  func stopDuringStart() async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let (runtime, sync, starting) = try await startHeldBeforeItsSession(scratch)
    #expect(await sync.stop())
    _ = await runtime.open(paths: scratch.paths)
    await starting.value
    #expect(sync.pairing == nil)
    #expect(sync.session == nil)
    #expect(sync.health == .off)
    await runtime.close()
  }

  @Test("Stopping while a new code is being saved leaves sync off and removes the new key", .timeLimit(.minutes(1)))
  func stopDuringConnection() async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let (runtime, _) = await scratch.openRuntime()
    _ = try pair(scratch)
    let sync = SyncCoordinator(runtime: runtime, paths: scratch.paths, deviceName: "iPhone", secrets: secrets)
    await sync.start()
    let phrase = try syncPhraseOf(entropy: entropy)
    #expect(sync.usePhrase(phrase))
    let folder = scratch.root.appending(path: "New Sync", directoryHint: .isDirectory)
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    await keys.onNextSeal { #expect(await sync.stop()) }
    #expect(await sync.useFolder(folder) == false)
    #expect(sync.pairing == nil)
    #expect(sync.session == nil)
    #expect(sync.health == .off)
    #expect(sync.folderProblem == nil)
    #expect(sync.phraseAdded)
    let empty = items.state.withLock { $0.items.isEmpty }
    #expect(empty)
    #expect(!FileManager.default.fileExists(atPath: sync.pairingStore.file.path(percentEncoded: false)))
    await runtime.close()
  }

  @Test("The Face ID window closes after five minutes")
  func windowLength() {
    var window = PresenceWindow()
    let start = ContinuousClock.now
    #expect(!window.isOpen(at: start))
    window.begin(at: start)
    #expect(window.isOpen(at: start + .seconds(299)))
    #expect(!window.isOpen(at: start + .seconds(300)))
    window.end()
    #expect(!window.isOpen(at: start))
  }
}
