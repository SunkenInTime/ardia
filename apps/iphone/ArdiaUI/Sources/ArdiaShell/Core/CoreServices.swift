import Foundation

public nonisolated protocol CoreServices: AnyObject, Sendable {
  func validateExternalUrl(_ text: String, source: UrlSource) throws(CoreError) -> ValidatedUrl
  func displayUrl(_ url: String) -> DisplayUrl
  func readableUrl(_ url: String) -> String
  func cleanUrl(_ url: String) -> String
  func markdownLink(title: String, url: String) -> String
  func cleanLinkTitle(_ title: String, url: String) -> String
  var tabsRevision: UInt64 { get }
  func tabsSnapshot() -> CoreTabsSnapshot
  @discardableResult func apply(_ action: CoreTabAction, nowMs: Int64) throws(CoreError) -> CoreTabsSnapshot
  func ingestOutbox() async throws(CoreError) -> UInt32
  func ingestOutboxReport() async throws(CoreError) -> OutboxReport
  func runSyncCycle() async
  func checkpoint() async throws(CoreError)
  func trimMemory()
  func close() async
  func events() -> AsyncStream<CoreEvent>
  var omnibox: (any OmniboxServices)? { get }
  var isOpening: Bool { get }
}

extension CoreServices {
  nonisolated public var isOpening: Bool { false }
  nonisolated public func readableUrl(_ url: String) -> String { url }
  nonisolated public func cleanUrl(_ url: String) -> String { url }
  nonisolated public func markdownLink(title: String, url: String) -> String { cleanUrl(url) }
  nonisolated public func cleanLinkTitle(_ title: String, url: String) -> String { title }

  nonisolated public func cleanLink(_ url: URL) -> CleanLink {
    CleanLink(url: URL(string: cleanUrl(url.absoluteString)) ?? url)
  }

  nonisolated public func cleanMarkdownLink(_ url: URL, title: String) -> CleanLink {
    CleanLink(url: cleanLink(url).url, markdown: markdownLink(title: title, url: url.absoluteString))
  }

  nonisolated public func cleanShareItems(_ items: [Any]) -> [Any] {
    items.map { item -> Any in
      guard let url = item as? URL else { return item }
      return cleanLink(url).url
    }
  }
}

public nonisolated struct CleanLink: Equatable, Sendable {
  public let url: URL
  public let markdown: String?

  public var text: String { markdown ?? url.absoluteString }

  fileprivate init(url: URL, markdown: String? = nil) {
    self.url = url
    self.markdown = markdown
  }
}
