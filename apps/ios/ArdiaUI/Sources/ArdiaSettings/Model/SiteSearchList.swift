import ArdiaShell
import Foundation
import Observation

nonisolated public struct SiteSearchDraft: Hashable, Sendable, Identifiable {
  public var searchID: String?
  public var name: String
  public var keyword: String
  public var url: String
  public var brandColor: String

  public init(searchID: String? = nil, name: String = "", keyword: String = "", url: String = "", brandColor: String = "") {
    self.searchID = searchID
    self.name = name
    self.keyword = keyword
    self.url = url
    self.brandColor = brandColor
  }

  public init(editing search: OmniboxSiteSearch) {
    self.init(searchID: search.id, name: search.name, keyword: search.keyword, url: search.url, brandColor: search.brandColor ?? "")
  }

  public var id: String { searchID ?? SiteSearchDraft.newID }

  public var isNew: Bool { searchID == nil }

  public var canSave: Bool {
    [name, keyword, url].allSatisfy { !$0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
  }

  static let newID = "new"
}

nonisolated public enum SiteSearchCopy {
  public static let title = String(localized: "Site Searches")
  public static let couldNotSave = String(localized: "Ardia couldn’t save this site search. Try again.")
  public static let couldNotRemove = String(localized: "Ardia couldn’t remove this site search. Try again.")
  public static let footer = String(localized: "Type a shortcut and a space in the address bar to search that site.")
  public static let urlFooter = String(localized: "Put %s where your search words go, like https://example.com/search?q=%s.")

  public static func summary(_ count: Int) -> String {
    switch count {
    case 0: String(localized: "None")
    default: count.formatted()
    }
  }
}

nonisolated public struct SavedSearchWords: Sendable {
  let kind: OmniboxSavedKind
  let systemImage: String
  var header: String?
  let footer: String
  let addRow: String
  let add: String
  let edit: String
  let editHint: String
  let delete: String
  let confirmDelete: String
  let couldNotSave: String
  let couldNotRemove: String
  let sample: SiteSearchDraft

  public static let site = SavedSearchWords(
    kind: .site,
    systemImage: "globe",
    footer: SiteSearchCopy.footer,
    addRow: String(localized: "Add Site Search…"),
    add: String(localized: "Add Site Search"),
    edit: String(localized: "Edit Site Search"),
    editHint: String(localized: "Edits this site search."),
    delete: String(localized: "Delete Site Search"),
    confirmDelete: String(localized: "Delete This Site Search?"),
    couldNotSave: SiteSearchCopy.couldNotSave,
    couldNotRemove: SiteSearchCopy.couldNotRemove,
    sample: SiteSearchDraft(name: "YouTube", keyword: "yt", url: "https://youtube.com/results?search_query=%s")
  )

  public static let engine = SavedSearchWords(
    kind: .engine,
    systemImage: "magnifyingglass",
    header: String(localized: "Your Search Engines"),
    footer: String(localized: "Add a search engine, then choose it above. You can also type its shortcut and a space in the address bar."),
    addRow: String(localized: "Add Search Engine…"),
    add: String(localized: "Add Search Engine"),
    edit: String(localized: "Edit Search Engine"),
    editHint: String(localized: "Edits this search engine."),
    delete: String(localized: "Delete Search Engine"),
    confirmDelete: String(localized: "Delete This Search Engine?"),
    couldNotSave: String(localized: "Ardia couldn’t save this search engine. Try again."),
    couldNotRemove: String(localized: "Ardia couldn’t remove this search engine. Try again."),
    sample: SiteSearchDraft(name: "Wikipedia", keyword: "wiki", url: "https://en.wikipedia.org/w/index.php?search=%s")
  )
}

@Observable
public final class SiteSearchList {
  public private(set) var searches: [OmniboxSiteSearch] = []
  public private(set) var failure: String?
  @ObservationIgnored private let omnibox: (any OmniboxServices)?

  let words: SavedSearchWords

  public init(omnibox: (any OmniboxServices)?, words: SavedSearchWords = .site) {
    self.omnibox = omnibox
    self.words = words
    reload()
  }

  public var isAvailable: Bool { omnibox != nil }

  public func reload() {
    let next = omnibox?.siteSearches(words.kind) ?? []
    if next != searches { searches = next }
  }

  public func follow(_ events: AsyncStream<CoreEvent>) async {
    for await event in events where Self.reloads(on: event) { reload() }
  }

  public nonisolated static func reloads(on event: CoreEvent) -> Bool {
    switch event {
    case .resync, .settingsChanged: true
    default: false
    }
  }

  public func save(_ draft: SiteSearchDraft) -> String? {
    guard let omnibox else { return OmniboxSiteSearchCopy.unavailable }
    guard draft.canSave else { return nil }
    do throws(CoreError) {
      let result = try omnibox.saveSiteSearch(
        words.kind,
        id: draft.searchID,
        name: draft.name.trimmingCharacters(in: .whitespacesAndNewlines),
        keyword: draft.keyword.trimmingCharacters(in: .whitespacesAndNewlines),
        url: draft.url.trimmingCharacters(in: .whitespacesAndNewlines),
        brandColor: draft.brandColor.trimmingCharacters(in: .whitespacesAndNewlines)
      )
      switch result {
      case .saved:
        failure = nil
        reload()
        return nil
      case .refused(let message):
        return message.isEmpty ? words.couldNotSave : message
      }
    } catch {
      return words.couldNotSave
    }
  }

  @discardableResult
  public func remove(id: String) -> Bool {
    guard let omnibox else { return false }
    do throws(CoreError) {
      let removed = try omnibox.removeSiteSearch(words.kind, id: id)
      failure = nil
      reload()
      return removed
    } catch {
      failure = words.couldNotRemove
      return false
    }
  }

  public func remove(at offsets: IndexSet) {
    let ids = offsets.compactMap { searches.indices.contains($0) ? searches[$0].id : nil }
    for id in ids { remove(id: id) }
  }
}
