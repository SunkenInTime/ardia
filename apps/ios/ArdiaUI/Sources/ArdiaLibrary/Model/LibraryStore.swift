import ArdiaShell
import Foundation
import Observation

@Observable
public final class LibraryStore {
  public enum Load<Value: Sendable>: Sendable {
    case loading
    case loaded(Value)
    case failed
  }

  public var openWalletPass: (URL, WalletPassKind, Bool) -> Bool = { _, _, _ in false }

  func openDownload(_ item: DownloadItem, showingPrivate: Bool, preview: (URL) -> Void) {
    guard item.state == .finished, let file = item.fileURL, !item.isPrivate || showingPrivate else { return }
    if let kind = item.walletPass, openWalletPass(file, kind, item.isPrivate) { return }
    preview(file)
  }

  public let source: any LibrarySource
  public var now: () -> Date
  public var calendar: Calendar
  public var locale: Locale
  public private(set) var interval: ArchiveInterval

  public init(source: any LibrarySource, now: @escaping () -> Date = { Date() }, calendar: Calendar = .current, locale: Locale = .current) {
    self.source = source
    self.now = now
    self.calendar = calendar
    self.locale = locale
    interval = source.archiveInterval()
  }

  public func setInterval(_ interval: ArchiveInterval) {
    do {
      try source.setArchiveInterval(interval)
      self.interval = interval
    } catch {
      self.interval = source.archiveInterval()
    }
  }

  public func archiveSections(_ items: [ArchivedTab], searching: Bool) -> [DaySection<ArchivedTab>] {
    if searching { return items.isEmpty ? [] : [DaySection(id: "results", title: "", items: items)] }
    return DaySections.group(items, date: \.archivedAt, now: now(), calendar: calendar, locale: locale, style: .archive)
  }

  public func historySections(_ items: [HistoryVisit]) -> [DaySection<HistoryVisit>] {
    DaySections.group(items, date: \.visitedAt, now: now(), calendar: calendar, locale: locale, style: .history)
  }

  public func open(_ url: String, app: AppModel) {
    guard let validated = try? app.core.validateExternalUrl(url, source: .typed) else { return }
    app.send(.dismissSheet)
    app.openPage(validated, isPrivate: app.isIncognito)
  }
}
