import ArdiaCoreKit
import ArdiaLibrary
import ArdiaShell
import ArdiaWeb
import Foundation

nonisolated public enum LibraryProblem: Error, Hashable, Sendable {
  case unavailable
  case failed(String)
}

public nonisolated final class LiveLibrarySource: LibrarySource {
  public static let historyLimit = 1000
  public static let pageLimit: UInt32 = 200

  private let runtime: CoreRuntime
  private let downloadsDirectory: URL?
  private let actions: LibraryActions

  public init(runtime: CoreRuntime, downloadsDirectory: URL?, actions: LibraryActions) {
    self.runtime = runtime
    self.downloadsDirectory = downloadsDirectory
    self.actions = actions
  }

  private func client() async throws -> CoreClient {
    guard let client = await runtime.openedClient() else { throw LibraryProblem.unavailable }
    return client
  }

  private func failed(_ error: any Error) -> LibraryProblem {
    .failed(UserMessage.text(for: CoreMapping.error(folding: error)))
  }

  static func host(_ url: String) -> String {
    let display = mobileDisplay(url)
    return display.hostUnicode.isEmpty ? display.host : display.hostUnicode
  }

  public func archived(query: String) async throws -> [ArchivedTab] {
    let client = try await client()
    do {
      let rows = try await client.tabs.archivePage(before: nil, query: String(query.prefix(256)), spaceId: nil, limit: 500)
      return rows.map {
        ArchivedTab(id: $0.id, url: $0.url, title: $0.title, host: Self.host($0.url), archivedAt: Date(unixMilliseconds: $0.archivedAtMs ?? $0.lastActiveMs))
      }
    } catch {
      throw failed(error)
    }
  }

  public func deleteArchived(ids: [String]) async throws {
    guard !ids.isEmpty else { return }
    _ = try await client()
    do {
      try runtime.applyMobile(.deleteArchived(ids: ids))
    } catch {
      throw failed(error)
    }
  }

  public func clearArchive() async throws {
    _ = try await client()
    do {
      try runtime.applyMobile(.clearArchive)
    } catch {
      throw failed(error)
    }
  }

  public func archiveInterval() -> ArchiveInterval {
    guard let client = runtime.client, case .text(let raw) = client.settings.get(key: .autoArchiveInterval) else { return .default }
    return ArchiveInterval(rawValue: raw) ?? .default
  }

  public func setArchiveInterval(_ interval: ArchiveInterval) throws {
    guard let client = runtime.client else { throw LibraryProblem.unavailable }
    do {
      try client.settings.set(key: .autoArchiveInterval, value: .text(interval.rawValue))
    } catch {
      throw failed(error)
    }
  }

  public func history(query: String) async throws -> [HistoryVisit] {
    let client = try await client()
    var visits: [HistoryVisit] = []
    var cursor: VisitCursor?
    let offset = Int32(clamping: TimeZone.current.secondsFromGMT())
    do {
      while visits.count < Self.historyLimit {
        try Task.checkCancellation()
        let page = try await client.history.days(before: cursor, query: String(query.prefix(256)), limit: Self.pageLimit, utcOffsetSeconds: offset)
        for day in page.days {
          visits += day.visits.map {
            HistoryVisit(
              id: String($0.id), url: $0.url, title: $0.title, host: Self.host($0.url), visitedAt: Date(unixMilliseconds: $0.visitedMs),
              fromThisDevice: true)
          }
        }
        guard let next = page.next else { break }
        cursor = next
      }
    } catch is CancellationError {
      throw CancellationError()
    } catch {
      throw failed(error)
    }
    return Array(visits.prefix(Self.historyLimit))
  }

  public func recentHistory(limit: Int) async throws -> [HistoryVisit] {
    guard limit > 0 else { return [] }
    let client = try await client()
    do {
      let visits = try await client.historyPage(before: nil, query: "", limit: UInt32(clamping: min(limit, Int(Self.pageLimit))))
      return visits.map {
        HistoryVisit(id: String($0.id), url: $0.url, title: $0.title, host: Self.host($0.url), visitedAt: Date(unixMilliseconds: $0.visitedMs), fromThisDevice: true)
      }
    } catch {
      throw failed(error)
    }
  }

  public func deleteVisits(ids: [String]) async throws {
    let numbers = ids.compactMap(Int64.init)
    guard !numbers.isEmpty else { return }
    let client = try await client()
    do {
      _ = try await client.history.deleteVisits(ids: numbers)
    } catch {
      throw failed(error)
    }
  }

  static func node(_ bookmark: MobileBookmark) -> BookmarkNode {
    BookmarkNode(
      id: bookmark.id, parentId: bookmark.parentId, title: bookmark.title, url: bookmark.kind == .folder ? nil : bookmark.url,
      host: bookmark.url.map(host) ?? "")
  }

  static func syncedNode(_ item: ViewBookmark, parent: String?) -> BookmarkNode {
    BookmarkNode(
      id: item.key, parentId: parent, title: item.title, url: item.url, host: item.url.map(host) ?? "",
      childCount: item.children?.count ?? 0, inBookmarksBar: item.root == .bar)
  }

  static func children(_ items: [ViewBookmark], of key: String) -> [ViewBookmark]? {
    for item in items {
      guard let nested = item.children else { continue }
      if item.key == key { return nested }
      if let result = children(nested, of: key) { return result }
    }
    return nil
  }

  public func bookmarks(parent: String?) async throws -> [BookmarkNode] {
    if let roots = actions.bookmarks() {
      let items = parent.map { Self.children(roots, of: $0) ?? [] } ?? roots
      return items.map { Self.syncedNode($0, parent: parent) }
    }
    let client = try await client()
    do {
      return try await client.bookmarks.children(spaceId: nil, parentId: parent).map(Self.node)
    } catch {
      throw failed(error)
    }
  }

  public func searchBookmarks(query: String) async throws -> [BookmarkNode] {
    let trimmed = query.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !trimmed.isEmpty else { return [] }
    if let roots = actions.bookmarks() {
      let words = trimmed.lowercased().split(whereSeparator: \.isWhitespace)
      var matches: [BookmarkNode] = []
      func visit(_ items: [ViewBookmark], parent: String?) {
        for item in items {
          guard matches.count < 200, !Task.isCancelled else { return }
          if let url = item.url {
            let text = (item.title + " " + url).lowercased()
            if words.allSatisfy({ text.contains($0) }) { matches.append(Self.syncedNode(item, parent: parent)) }
          }
          if let children = item.children { visit(children, parent: item.key) }
        }
      }
      visit(roots, parent: nil)
      return matches
    }
    let client = try await client()
    do {
      return try await client.searchBookmarks(String(trimmed.prefix(256)), limit: 200).map(Self.node)
    } catch {
      throw failed(error)
    }
  }

  static func entry(_ item: ReadingItem) -> ReadingListEntry {
    ReadingListEntry(
      url: item.url, title: item.title, host: host(item.url), addedAt: Date(unixMilliseconds: item.addedMs),
      readAt: item.readMs.map(Date.init(unixMilliseconds:)))
  }

  public func readingList(unreadOnly: Bool, limit: Int) async throws -> [ReadingListEntry] {
    guard limit > 0 else { return [] }
    let client = try await client()
    do {
      return try await client.core.readingList().list(unreadOnly: unreadOnly, limit: UInt32(clamping: limit)).map(Self.entry)
    } catch {
      throw failed(error)
    }
  }

  @discardableResult
  public func addToReadingList(url: String, title: String) async throws -> ReadingListEntry {
    let client = try await client()
    do {
      return Self.entry(try await client.core.readingList().add(url: url, title: String(title.prefix(512))))
    } catch {
      throw failed(error)
    }
  }

  public func markReadingListItem(url: String, read: Bool) async throws {
    let client = try await client()
    do {
      _ = try await client.core.readingList().markRead(url: url, read: read)
    } catch {
      throw failed(error)
    }
  }

  public func removeFromReadingList(urls: [String]) async throws {
    guard !urls.isEmpty else { return }
    let client = try await client()
    do {
      _ = try await client.core.readingList().remove(urls: urls)
    } catch {
      throw failed(error)
    }
  }

  static func items(_ records: [DownloadRecord], savedIn directory: URL?) -> [DownloadItem] {
    let saved = SavedDownloads(directory: directory, listed: records)
    return records.map { item($0, saved: saved) }
  }

  private static func item(_ record: DownloadRecord, saved: SavedDownloads) -> DownloadItem {
    let state: ArdiaLibrary.DownloadState =
      switch record.state {
      case .running: .running
      case .finished: .finished
      case .failed, .cancelled: .failed
      }
    let failure: String?
    if record.state == .cancelled {
      failure = String(localized: "Cancelled")
    } else if record.state == .failed, let code = record.failure, let reason = DownloadFailureReason(rawValue: code) {
      failure = reason.detail
    } else {
      failure = record.failure
    }
    return DownloadItem(
      id: record.id, fileName: shownFileName(name: record.fileName), mimeType: record.mimeType, expectedBytes: record.expectedBytes,
      receivedBytes: record.receivedBytes, state: state, failure: failure,
      startedAt: Date(unixMilliseconds: record.startedMs), finishedAt: record.finishedMs.map(Date.init(unixMilliseconds:)),
      fileURL: record.state == .finished ? saved.file(of: record) : nil)
  }

  @MainActor static func privateItems(from downloads: DownloadCenter, showingPrivate: Bool) -> [DownloadItem] {
    guard showingPrivate else { return [] }
    return downloads.items.compactMap { item in
      guard item.isPrivate else { return nil }
      let state: ArdiaLibrary.DownloadState
      let failure: String?
      switch item.phase {
      case .running:
        state = .running
        failure = nil
      case .finished:
        state = .finished
        failure = nil
      case .failed(let reason):
        state = .failed
        failure = reason == .cancelled ? String(localized: "Cancelled") : reason.detail
      }
      return DownloadItem(
        id: item.id.uuidString.lowercased(),
        fileName: shownFileName(name: item.name),
        mimeType: item.walletPass?.rawValue,
        expectedBytes: item.expected,
        receivedBytes: item.received,
        state: state,
        failure: failure,
        startedAt: item.startedDate,
        finishedAt: item.finishedDate,
        fileURL: downloads.finishedFile(for: item.id), isPrivate: true
      )
    }
  }

  @MainActor static func removePrivateDownloads(_ ids: [String], showingPrivate: Bool, from downloads: DownloadCenter) -> Set<String> {
    guard showingPrivate else { return [] }
    return downloads.removePrivate(ids: ids)
  }

  @MainActor static func clearsUpRetries(of web: WebSession, in runtime: CoreRuntime, recorder: DownloadRecorder) {
    web.retryStarted = { [weak recorder] failed, started in recorder?.replace(failed, with: started) }
    web.emptyTabClosed = { [weak runtime] id in
      _ = try? runtime?.applyMobile(.deleteArchived(ids: [id]))
    }
  }

  @MainActor static func retryPrivateDownload(_ id: String, model: AppModel, web: WebSession) -> Bool {
    guard model.isShowingPrivate,
      let url = web.downloads.retryURL(for: id),
      let validated = try? model.core.validateExternalUrl(url.absoluteString, source: .typed)
    else { return false }
    let previous = model.isIncognito
    let cameFrom = model.tabs.selectedId
    model.isIncognito = true
    guard model.openPage(validated, isPrivate: true) else {
      model.isIncognito = previous
      return false
    }
    if let tab = model.selectedTab { web.retries(download: id, in: tab, cameFrom: cameFrom) }
    model.send(.dismissSheet)
    return true
  }

  @MainActor static func retryDownload(_ id: String, from url: URL, model: AppModel, web: WebSession) -> Bool {
    let cameFrom = model.tabs.selectedId
    guard let validated = try? model.core.validateExternalUrl(url.absoluteString, source: .typed), model.openPage(validated) else { return false }
    if let tab = model.selectedTab { web.retries(download: id, in: tab, cameFrom: cameFrom) }
    model.isIncognito = false
    model.send(.dismissSheet)
    return true
  }

  public func downloads() async throws -> [DownloadItem] {
    let client = try await client()
    do {
      let records = try await client.downloads.page(before: nil, limit: Self.pageLimit)
      let persisted = Self.items(records, savedIn: downloadsDirectory)
      return persisted + actions.privateDownloads()
    } catch {
      throw failed(error)
    }
  }

  func savedDownload(id: String) async throws -> DownloadItem? {
    let client = try await client()
    var records: [DownloadRecord] = []
    var cursor: DownloadCursor?
    repeat {
      let page = try await client.downloads.page(before: cursor, limit: Self.pageLimit)
      records += page
      if page.contains(where: { $0.id == id }) {
        return Self.items(records, savedIn: downloadsDirectory).first { $0.id == id }
      }
      cursor = page.last.map { DownloadCursor(startedMs: $0.startedMs, id: $0.id) }
    } while cursor != nil
    return nil
  }

  public func removeDownloads(ids: [String]) async throws {
    guard !ids.isEmpty else { return }
    let removedPrivate = actions.removePrivateDownloads(ids)
    let remaining = ids.filter { !removedPrivate.contains($0.lowercased()) }
    guard !remaining.isEmpty else { return }
    let client = try await client()
    do {
      _ = try await client.downloads.remove(ids: remaining)
    } catch {
      throw failed(error)
    }
  }

  public func cancelDownload(id: String) async throws {
    actions.cancelDownload(id)
  }

  public func retryDownload(id: String) async throws {
    if actions.retryPrivateDownload(id) { return }
    let client = try await client()
    let records = (try? await client.downloads.page(before: nil, limit: Self.pageLimit)) ?? []
    guard let record = records.first(where: { $0.id == id }), let url = URL(string: record.sourceUrl),
      DownloadCenter.retryableURL(url) != nil, actions.retryDownload(id, url)
    else { throw LibraryProblem.unavailable }
  }

  public func spaces() async -> SpacesState {
    actions.spaces()
  }

  public func syncNow() async {
    await runtime.runSyncCycle()
  }
}

public struct LibraryActions: Sendable {
  public var cancelDownload: @MainActor @Sendable (String) -> Void
  public var retryDownload: @MainActor @Sendable (String, URL) -> Bool
  public var retryPrivateDownload: @MainActor @Sendable (String) -> Bool
  public var bookmarks: @MainActor @Sendable () -> [ViewBookmark]?
  public var spaces: @MainActor @Sendable () -> SpacesState
  public var privateDownloads: @MainActor @Sendable () -> [DownloadItem]
  public var removePrivateDownloads: @MainActor @Sendable ([String]) -> Set<String>

  public init(
    cancelDownload: @escaping @MainActor @Sendable (String) -> Void,
    retryDownload: @escaping @MainActor @Sendable (String, URL) -> Bool,
    retryPrivateDownload: @escaping @MainActor @Sendable (String) -> Bool = { _ in false },
    bookmarks: @escaping @MainActor @Sendable () -> [ViewBookmark]? = { nil },
    spaces: @escaping @MainActor @Sendable () -> SpacesState,
    privateDownloads: @escaping @MainActor @Sendable () -> [DownloadItem] = { [] },
    removePrivateDownloads: @escaping @MainActor @Sendable ([String]) -> Set<String> = { _ in [] }
  ) {
    self.cancelDownload = cancelDownload
    self.retryDownload = retryDownload
    self.retryPrivateDownload = retryPrivateDownload
    self.bookmarks = bookmarks
    self.spaces = spaces
    self.privateDownloads = privateDownloads
    self.removePrivateDownloads = removePrivateDownloads
  }

  public static let none = LibraryActions(cancelDownload: { _ in }, retryDownload: { _, _ in false }, spaces: { SpacesState(sync: .off) })
}
