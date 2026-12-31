#if canImport(WebKit)
import ArdiaShell
import ArdiaSystem
import Foundation
import Observation
import Synchronization
import WebKit

@Observable
public final class DownloadCenter: NSObject {
  public struct Item: Identifiable, Hashable {
    public enum Phase: Hashable {
      case running
      case finished(URL)
      case failed(DownloadFailureReason)
    }

    public let id: UUID
    public var name: String
    public var isPrivate: Bool
    public var startedAt: TimeInterval
    public var startedDate: Date = .now
    public var received: Int64 = 0
    public var expected: Int64?
    public var phase: Phase = .running
    public var site: String?
    public var finishedAt: TimeInterval?
    public var finishedDate: Date?
    public var sourceURL: URL?
    public var walletPass: WalletPassKind?
  }

  public private(set) var items: [Item] = []
  public private(set) var unseenFailures = 0
  public private(set) var lastFinishedAt: TimeInterval?
  @ObservationIgnored public var onFailure: ((String, DownloadFailureReason) -> Void)?
  @ObservationIgnored public var onPublicPassFinished: (() -> Void)?
  @ObservationIgnored private var afterWallet: (() -> Void)?
  @ObservationIgnored var onPass: ((WalletQueue.Offer) -> Bool)?
  @ObservationIgnored public var observer: (any DownloadObserving)?
  @ObservationIgnored private var downloads: [ObjectIdentifier: (id: UUID, download: WKDownload, isPrivate: Bool)] = [:]
  @ObservationIgnored private var unconfirmed: [UUID: (item: Item, confirm: Confirmation)] = [:]
  @ObservationIgnored private(set) var partialFiles: [UUID: URL] = [:]
  @ObservationIgnored var stopDownload: (WKDownload, @escaping @MainActor @Sendable () -> Void) -> Void = { download, done in
    download.cancel { _ in Task { @MainActor in done() } }
  }
  @ObservationIgnored private var progressWatches: [UUID: [NSKeyValueObservation]] = [:]
  @ObservationIgnored private let directory: URL?
  @ObservationIgnored private let privateRoot: URL?
  @ObservationIgnored private var privateSession = UUID()
  @ObservationIgnored private var cleanup: Task<Void, Never>?
  @ObservationIgnored private let wallClock: () -> Date
  @ObservationIgnored private let now: () -> TimeInterval

  public static let keptFailures = 20

  public init(
    directory: URL? = DownloadCenter.standardDirectory(), privateRoot: URL? = DownloadCenter.privateDirectory(),
    wallClock: @escaping () -> Date = { .now },
    now: @escaping () -> TimeInterval = { ProcessInfo.processInfo.systemUptime }
  ) {
    self.directory = directory
    self.privateRoot = privateRoot
    self.wallClock = wallClock
    self.now = now
    super.init()
    if let privateRoot {
      let trash = Self.privateTrashDirectory(for: privateRoot)
      Self.quarantine(privateRoot, into: trash)
      cleanup = Self.sweep(trash, after: nil)
    }
  }

  nonisolated static func privateTrashDirectory(for privateRoot: URL) -> URL {
    privateRoot.deletingLastPathComponent().appending(path: "\(privateRoot.lastPathComponent)-Discarded", directoryHint: .isDirectory)
  }

  @discardableResult
  nonisolated static func quarantine(_ item: URL, into trash: URL) -> URL? {
    let fm = FileManager.default
    guard fm.fileExists(atPath: item.path(percentEncoded: false)) else { return nil }
    do {
      try fm.createDirectory(at: trash, withIntermediateDirectories: true)
      let doomed = trash.appending(path: UUID().uuidString)
      try fm.moveItem(at: item, to: doomed)
      return doomed
    } catch {
      return nil
    }
  }

  nonisolated static func sweep(_ trash: URL, after previous: Task<Void, Never>?) -> Task<Void, Never>? {
    guard previous != nil || FileManager.default.fileExists(atPath: trash.path(percentEncoded: false)) else { return nil }
    return Task.detached(priority: .utility) {
      if let previous { await previous.value }
      let fm = FileManager.default
      guard let entries = try? fm.contentsOfDirectory(at: trash, includingPropertiesForKeys: nil) else { return }
      for entry in entries {
        try? fm.removeItem(at: entry)
      }
    }
  }

  private func discard(_ item: URL) {
    guard let privateRoot else { return }
    let trash = Self.privateTrashDirectory(for: privateRoot)
    guard Self.quarantine(item, into: trash) != nil else { return }
    cleanup = Self.sweep(trash, after: cleanup)
  }

  func waitForCleanup() async {
    if let cleanup { await cleanup.value }
  }

  public var currentUptime: TimeInterval { now() }

  public nonisolated static func retryableURL(_ url: URL?) -> URL? {
    guard let url,
      let scheme = url.scheme?.lowercased(),
      scheme == "https" || scheme == "http",
      url.absoluteString.utf8.count <= 8192
    else { return nil }
    return url
  }

  nonisolated static func isRepeatable(_ request: URLRequest?) -> Bool {
    (request?.httpMethod ?? "GET").uppercased() == "GET"
  }

  public func retryURL(for id: String) -> URL? {
    guard let uuid = UUID(uuidString: id),
      let item = items.first(where: { $0.id == uuid && $0.isPrivate }),
      case .failed = item.phase
    else { return nil }
    return Self.retryableURL(item.sourceURL)
  }

  public func finishedFile(for id: UUID, allowPrivate: Bool = true) -> URL? {
    guard let item = items.first(where: { $0.id == id }),
      allowPrivate || !item.isPrivate,
      case .finished(let file) = item.phase,
      let directory = folder(isPrivate: item.isPrivate)
    else { return nil }
    let expected = directory.resolvingSymlinksInPath().standardizedFileURL
    let standard = file.resolvingSymlinksInPath().standardizedFileURL
    guard standard.deletingLastPathComponent() == expected, standard.lastPathComponent == file.lastPathComponent,
      FileManager.default.fileExists(atPath: standard.path(percentEncoded: false))
    else { return nil }
    return standard
  }

  public nonisolated static func privateDirectory() -> URL? {
    FileManager.default.temporaryDirectory.appending(path: "PrivateDownloads", directoryHint: .isDirectory)
  }

  var privateFolder: URL? {
    privateRoot?.appending(path: privateSession.uuidString, directoryHint: .isDirectory)
  }

  func folder(isPrivate: Bool) -> URL? {
    isPrivate ? privateFolder : directory
  }

  public nonisolated static func standardDirectory() -> URL? {
    FileManager.default.urls(for: .documentDirectory, in: .userDomainMask).first?.appending(path: "Downloads", directoryHint: .isDirectory)
  }

  public var running: [RunningDownload] {
    items.compactMap { item in
      guard item.phase == .running else { return nil }
      return RunningDownload(startedAt: item.startedAt, received: item.received, expected: item.expected)
    }
  }

  public func indicator(at time: TimeInterval? = nil) -> DownloadIndicatorState {
    DownloadIndicatorRules.state(running: running, unseenFailures: unseenFailures, lastFinishedAt: lastFinishedAt, now: time ?? now())
  }

  public func nextIndicatorChange(at time: TimeInterval? = nil) -> TimeInterval? {
    DownloadIndicatorRules.nextChange(running: running, lastFinishedAt: lastFinishedAt, now: time ?? now())
  }

  @discardableResult
  public func openWalletPass(_ file: URL, kind: WalletPassKind, isPrivate: Bool) -> Bool {
    let directory = file.deletingLastPathComponent().resolvingSymlinksInPath().standardizedFileURL
    let canonical = directory.appending(path: file.lastPathComponent, directoryHint: .notDirectory)
    return onPass?(.init(file: canonical, isPrivate: isPrivate, kind: kind)) == true
  }

  func walletDidFinish() {
    let action = afterWallet
    afterWallet = nil
    action?()
  }

  public func markFailuresSeen() {
    unseenFailures = 0
  }

  public typealias Confirmation = @MainActor (String) async -> Bool

  public func track(_ download: WKDownload, isPrivate: Bool, site: String? = nil, confirm: Confirmation? = nil) {
    let id = UUID()
    download.delegate = self
    downloads[ObjectIdentifier(download)] = (id, download, isPrivate)
    let request = download.originalRequest
    let sourceURL = Self.isRepeatable(request) ? Self.retryableURL(request?.url) : nil
    let item = Item(id: id, name: DownloadName.fallback, isPrivate: isPrivate, startedAt: now(), startedDate: wallClock(), site: site, sourceURL: sourceURL)
    if let confirm { unconfirmed[id] = (item, confirm) } else { items.append(item) }
    let progress = download.progress
    let throttle = Mutex(DownloadProgressThrottle())
    progressWatches[id] = [
      progress.observe(\.completedUnitCount, options: [.new]) { [weak self] observed, _ in
        let received = observed.completedUnitCount
        let expected = observed.totalUnitCount > 0 ? observed.totalUnitCount : nil
        let uptime = ProcessInfo.processInfo.systemUptime
        guard throttle.withLock({ $0.admits(received: received, expected: expected, at: uptime) }) else { return }
        Task { @MainActor in self?.update(id, received: received, expected: expected) }
      }
    ]
  }

  public func acceptCancels(from links: SystemLinkCenter) {
    links.installDownloadCanceler { [weak self] id in self?.cancel(id) }
  }

  public func cancel(activityID: String) {
    guard let id = UUID(uuidString: activityID) else { return }
    cancel(id)
  }

  public func cancel(_ id: UUID) {
    guard let entry = downloads.values.first(where: { $0.id == id }) else { return }
    let isPrivate = entry.isPrivate
    stopDownload(entry.download) { [weak self] in
      guard let self, let partial = self.partialFiles.removeValue(forKey: id) else { return }
      self.discardPartial(partial, isPrivate: isPrivate)
    }
    finish(id, phase: .failed(.cancelled))
  }

  private func discardPartial(_ file: URL, isPrivate: Bool) {
    if isPrivate {
      discard(file)
      if FileManager.default.fileExists(atPath: file.path(percentEncoded: false)) { try? FileManager.default.removeItem(at: file) }
    } else {
      try? FileManager.default.removeItem(at: file)
    }
  }

  @discardableResult
  public func removePrivate(ids: [String]) -> Set<String> {
    let targets = Set(ids.compactMap(UUID.init(uuidString:)))
    guard !targets.isEmpty else { return [] }
    var removed: Set<String> = []
    for item in items where item.isPrivate && targets.contains(item.id) {
      removed.insert(item.id.uuidString.lowercased())
    }
    let runningIDs = downloads.values.filter { $0.isPrivate && targets.contains($0.id) }.map(\.id)
    for id in runningIDs { cancel(id) }
    for item in items where item.isPrivate && targets.contains(item.id) {
      if let file = finishedFile(for: item.id) { discard(file) }
    }
    items.removeAll { $0.isPrivate && targets.contains($0.id) }
    return removed
  }

  public func forgetPrivate() {
    let runningIDs = downloads.values.filter(\.isPrivate).map(\.id)
    for id in runningIDs { cancel(id) }
    items.removeAll(where: \.isPrivate)
    if let privateFolder { discard(privateFolder) }
    privateSession = UUID()
  }

  private func update(_ id: UUID, received: Int64, expected: Int64?) {
    guard let index = items.firstIndex(where: { $0.id == id }), items[index].phase == .running else { return }
    items[index].received = max(received, 0)
    items[index].expected = expected
    observer?.downloadChanged(items[index])
  }

  private func item(for download: WKDownload) -> UUID? {
    downloads[ObjectIdentifier(download)]?.id
  }

  private func tracked(_ download: WKDownload) -> (id: UUID, isPrivate: Bool)? {
    downloads[ObjectIdentifier(download)].map { ($0.id, $0.isPrivate) }
  }

  private func finish(_ id: UUID, phase: Item.Phase) {
    progressWatches[id]?.forEach { $0.invalidate() }
    progressWatches[id] = nil
    downloads = downloads.filter { $0.value.id != id }
    unconfirmed[id] = nil
    guard let index = items.firstIndex(where: { $0.id == id }), items[index].phase == .running else { return }
    items[index].phase = phase
    if case .finished = phase {
      let finished = now()
      items[index].finishedAt = finished
      items[index].finishedDate = wallClock()
      lastFinishedAt = finished
    }
    observer?.downloadChanged(items[index])
    switch phase {
    case .finished(let file):
      partialFiles[id] = nil
      if let kind = items[index].walletPass {
        let isPrivate = items[index].isPrivate
        if !isPrivate, kind.isSupported { afterWallet = onPublicPassFinished }
        openWalletPass(file, kind: kind, isPrivate: isPrivate)
      }
    case .failed(let reason) where reason != .cancelled:
      if let partial = partialFiles.removeValue(forKey: id) { discardPartial(partial, isPrivate: items[index].isPrivate) }
      unseenFailures += 1
      onFailure?(items[index].name, reason)
    default:
      break
    }
    let failures = items.indices.filter { if case .failed = items[$0].phase { true } else { false } }
    if failures.count > Self.keptFailures {
      let drop = Set(failures.prefix(failures.count - Self.keptFailures).map { items[$0].id })
      items.removeAll { drop.contains($0.id) }
    }
  }

  func destination(for name: String, isPrivate: Bool) -> URL? {
    guard let directory = folder(isPrivate: isPrivate) else { return nil }
    do {
      try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    } catch {
      return nil
    }
    let unique = DownloadName.unique(name) { candidate in
      let target = directory.appending(path: candidate)
      return partialFiles.values.contains(target) || FileManager.default.fileExists(atPath: target.path(percentEncoded: false))
    }
    return directory.appending(path: unique)
  }
}

@MainActor public protocol DownloadObserving: AnyObject {
  func downloadChanged(_ item: DownloadCenter.Item)
}

extension DownloadCenter: WKDownloadDelegate {
  public func download(_ download: WKDownload, decideDestinationUsing response: URLResponse, suggestedFilename: String) async -> URL? {
    guard let (id, isPrivate) = tracked(download) else { return nil }
    let name = DownloadName.shown(suggested: suggestedFilename, url: response.url)
    if let waiting = unconfirmed[id] {
      let accepted = await waiting.confirm(name)
      guard unconfirmed.removeValue(forKey: id) != nil else { return nil }
      guard accepted else {
        cancel(id)
        return nil
      }
      items.append(waiting.item)
    }
    if let index = items.firstIndex(where: { $0.id == id }) {
      items[index].name = name
      if response.expectedContentLength > 0 { items[index].expected = response.expectedContentLength }
      if Self.isRepeatable(download.originalRequest), let source = Self.retryableURL(response.url) { items[index].sourceURL = source }
    }
    guard !ResponseDownload.isRefused(response) else {
      finish(id, phase: .failed(.noFile))
      return nil
    }
    guard let url = destination(for: name, isPrivate: isPrivate) else {
      finish(id, phase: .failed(.cannotWrite))
      return nil
    }
    if let index = items.firstIndex(where: { $0.id == id }) {
      items[index].name = url.lastPathComponent
      items[index].walletPass = WalletPassKind(name: url.lastPathComponent, mimeType: response.mimeType)
      observer?.downloadChanged(items[index])
      partialFiles[id] = url
    }
    return url
  }

  public func download(
    _ download: WKDownload, willPerformHTTPRedirection response: HTTPURLResponse, newRequest request: URLRequest
  ) async -> WKDownload.RedirectPolicy {
    let wasSecure = response.url?.scheme?.lowercased() == "https"
    let staysSecure = request.url?.scheme?.lowercased() == "https"
    guard !wasSecure || staysSecure else {
      if let id = item(for: download) { finish(id, phase: .failed(.insecureRedirect)) }
      return .cancel
    }
    return .allow
  }

  public func downloadDidFinish(_ download: WKDownload) {
    guard let id = item(for: download) else { return }
    let final = download.progress
    if let index = items.firstIndex(where: { $0.id == id }), final.completedUnitCount > items[index].received {
      items[index].received = final.completedUnitCount
    }
    partialFiles[id] = nil
    guard let item = items.first(where: { $0.id == id }), let directory = folder(isPrivate: item.isPrivate) else { return }
    let file = directory.appending(path: item.name)
    let protection: FileProtectionType = item.isPrivate ? .complete : .completeUntilFirstUserAuthentication
    try? FileManager.default.setAttributes([.protectionKey: protection], ofItemAtPath: file.path(percentEncoded: false))
    if let size = try? file.resourceValues(forKeys: [.fileSizeKey]).fileSize, let index = items.firstIndex(where: { $0.id == id }) {
      items[index].received = Int64(size)
      items[index].expected = Int64(size)
    }
    finish(id, phase: .finished(file))
  }

  public func download(_ download: WKDownload, didFailWithError error: any Error, resumeData: Data?) {
    guard let id = item(for: download) else { return }
    let error = error as NSError
    if let partial = partialFiles.removeValue(forKey: id) {
      discardPartial(partial, isPrivate: items.first(where: { $0.id == id })?.isPrivate ?? false)
    }
    finish(id, phase: .failed(DownloadFailureReason.from(domain: error.domain, code: error.code)))
  }
}
#endif
