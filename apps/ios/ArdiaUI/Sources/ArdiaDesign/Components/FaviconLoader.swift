import CoreGraphics
import Foundation

nonisolated public struct FetchedIcon: Sendable, Equatable {
  public let data: Data
  public let mayStore: Bool

  public init(data: Data, mayStore: Bool) {
    self.data = data
    self.mayStore = mayStore
  }
}

public final class FaviconLoader {
  public typealias Fetch = @Sendable (URL) async -> FetchedIcon?

  private struct Site {
    let host: String
    let appIcon: String?

    var key: String { appIcon ?? host }
    var addresses: [URL] { [appIcon.flatMap { URL(string: $0) }].compactMap(\.self) + FaviconLoader.addresses(for: host) }
  }

  public static let shared: FaviconLoader = {
    URLCache.shared.removeAllCachedResponses()
    return FaviconLoader(files: .standard())
  }()

  public nonisolated static let largestFile = 1024 * 1024
  nonisolated static let largestSide = 4096
  nonisolated static let shownSide = 192
  nonisolated static let mostImages = 256

  public var fetch: Fetch
  public var appIcon: (String) -> String? = { _ in nil }
  private let files: FaviconFiles?
  private var images: [String: CGImage] = [:]
  private var order: [String] = []
  private var failed = Set<String>()
  private var loading: [String: Task<CGImage?, Never>] = [:]
  private(set) var generation = 0

  init(files: FaviconFiles? = nil, fetch: @escaping Fetch = { _ in nil }) {
    self.files = files
    self.fetch = fetch
  }

  public func cached(for pageURL: String?) -> CGImage? {
    findSite(of: pageURL).flatMap { images[$0.key] }
  }

  public func load(for pageURL: String?, isPrivate: Bool) async -> CGImage? {
    guard let site = findSite(of: pageURL) else { return nil }
    let key = site.key
    if let image = images[key] { return image }
    guard !isPrivate, !failed.contains(key) else { return nil }
    let started = generation
    if let running = loading[key] {
      let image = await running.value
      return started == generation ? image : nil
    }
    let task = Task { await find(site) }
    loading[key] = task
    let image = await task.value
    guard started == generation else { return nil }
    loading[key] = nil
    if let image { keep(image, for: key) } else if !task.isCancelled { failed.insert(key) }
    return image
  }

  public func dropUnlisted(_ listedIcons: () async -> (sites: [String], icons: [String])?) async {
    let running = loading
    guard let listed = await listedIcons() else { return }
    let keys = await Self.siteHosts(of: listed.sites).union(listed.icons)
    let dropped = running.filter { !keys.contains($0.key) }.values
    for task in dropped { task.cancel() }
    for task in dropped { _ = await task.value }
    await files?.removeAll(except: keys)
  }

  public func forget() async -> Bool {
    generation &+= 1
    images.removeAll()
    order.removeAll()
    failed.removeAll()
    let running = Array(loading.values)
    loading.removeAll()
    URLCache.shared.removeAllCachedResponses()
    for task in running { task.cancel() }
    _ = await files?.removeAll()
    for task in running { _ = await task.value }
    return await files?.removeAll() ?? true
  }

  private func findSite(of pageURL: String?) -> Site? {
    guard let pageURL, let host = Self.siteHost(of: pageURL) else { return nil }
    return Site(host: host, appIcon: appIcon(pageURL))
  }

  private func find(_ site: Site) async -> CGImage? {
    if let data = await files?.data(for: site.key), let image = await Self.shown(data) { return image }
    for address in site.addresses {
      guard !Task.isCancelled else { return nil }
      guard let icon = await fetch(address), let image = await Self.shown(icon.data) else { continue }
      guard !Task.isCancelled else { return nil }
      if icon.mayStore, site.appIcon == nil || site.appIcon == address.absoluteString { await files?.save(icon.data, for: site.key) }
      return image
    }
    return nil
  }

  private func keep(_ image: CGImage, for key: String) {
    if images.updateValue(image, forKey: key) == nil { order.append(key) }
    if order.count > Self.mostImages { images[order.removeFirst()] = nil }
  }

  nonisolated static func siteHost(of pageURL: String?) -> String? {
    guard let pageURL, let url = URL(string: pageURL),
      let scheme = url.scheme?.lowercased(), scheme == "https" || scheme == "http",
      let host = url.host()?.lowercased(), host.contains("."),
      !host.hasSuffix(".localhost"), !host.hasSuffix(".local"), !host.hasSuffix(".internal")
    else { return nil }
    return host
  }

  @concurrent
  private nonisolated static func siteHosts(of sites: [String]) async -> Set<String> {
    Set(sites.compactMap(siteHost))
  }

  nonisolated static func addresses(for host: String) -> [URL] {
    ["/apple-touch-icon.png", "/favicon.ico"].compactMap { path in
      var address = URLComponents()
      address.scheme = "https"
      address.host = host
      address.path = path
      return address.url
    }
  }

  private nonisolated static func shown(_ data: Data) async -> CGImage? {
    await WebImage.decode(data, shownSide: shownSide, largestSide: largestSide)
  }
}
