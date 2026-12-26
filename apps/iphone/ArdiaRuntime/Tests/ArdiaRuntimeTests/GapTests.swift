import ArdiaCoreKit
import ArdiaSettings
import ArdiaShell
import ArdiaTestSupport
import ArdiaWeb
import Foundation
import Synchronization
import Testing
import WebKit
@testable import ArdiaRuntime

nonisolated final class ListServer: Sendable {
  let answers: [String: Result<Data, URLError>]
  let calls = Mutex(0)

  init(answers: [String: Result<Data, URLError>]) {
    self.answers = answers
  }

  func fetch(_ url: URL) throws -> Data {
    calls.withLock { $0 += 1 }
    guard let answer = answers[url.absoluteString] else { throw URLError(.cannotFindHost) }
    return try answer.get()
  }
}

final class Meanwhile {
  var beforeChange: (FilterListFiles.Change) async -> Void = { _ in }
  var beforeAnswer: () async -> Void = {}

  func change(_ change: FilterListFiles.Change) async { await beforeChange(change) }

  func answer() async { await beforeAnswer() }
}

@Suite("Custom filter lists on disk", .timeLimit(.minutes(1)))
struct CustomFilterListsTests {
  let scratch: Scratch
  let defaults: UserDefaults

  init() throws {
    scratch = try Scratch()
    defaults = ScratchDefaults()
  }

  func lists(_ server: ListServer) -> CustomFilterLists {
    CustomFilterLists(directory: scratch.root.appending(path: "Lists"), defaults: defaults) { try server.fetch($0) }
  }

  func lists(_ server: ListServer, _ meanwhile: Meanwhile) -> CustomFilterLists {
    let files = FilterListFiles(directory: scratch.root.appending(path: "Lists")) { await meanwhile.change($0) }
    return CustomFilterLists(files: files, legacyDirectory: nil, defaults: defaults) { url in
      await meanwhile.answer()
      return try server.fetch(url)
    }
  }

  func file(_ id: String) -> URL { scratch.root.appending(path: "Lists").appending(path: id + ".txt") }

  func exists(_ id: String) -> Bool { FileManager.default.fileExists(atPath: file(id).path(percentEncoded: false)) }

  @Test("A list removed and added again at once keeps its file when the delete comes last")
  func addedAgainAtOnce() async throws {
    let address = "https://lists.example.com/a.txt"
    let server = ListServer(answers: [address: .success(Data("||ads.example^\n".utf8))])
    let meanwhile = Meanwhile()
    let store = lists(server, meanwhile)
    let id = try await store.add(address, known: []).get()
    var again: Result<String, FilterListRefusal>?
    meanwhile.beforeChange = { change in
      guard change == .delete else { return }
      again = await store.add(address, known: [])
    }
    store.remove(id)
    await store.lastRemoval?.value
    #expect(again == .success(id))
    let reopened = lists(server)
    await reopened.load()
    #expect(reopened.ruleTexts[id] == "||ads.example^\n")
    scratch.remove()
  }

  @Test("A list removed while its update is saved leaves nothing behind", arguments: [true, false])
  func removedDuringUpdate(whileWriting: Bool) async throws {
    let address = "https://lists.example.com/a.txt"
    let server = ListServer(answers: [address: .success(Data("||ads.example^\n".utf8))])
    let meanwhile = Meanwhile()
    let store = lists(server, meanwhile)
    let id = try await store.add(address, known: []).get()
    #expect(exists(id))
    let remove = {
      store.remove(id)
      await store.lastRemoval?.value
    }
    if whileWriting {
      meanwhile.beforeChange = { change in if change != .delete { await remove() } }
    } else {
      meanwhile.beforeAnswer = remove
    }
    await store.refresh()
    #expect(store.ids.isEmpty)
    #expect(store.ruleTexts.isEmpty)
    #expect(store.updated.isEmpty)
    #expect(store.failures.isEmpty)
    #expect(!exists(id))
    scratch.remove()
  }

  @Test("A list removed during a failing update shows no failure, and one removed before its turn isn't downloaded")
  func removedDuringFailingUpdate() async throws {
    let addresses = ["https://lists.example.com/a.txt", "https://lists.example.com/b.txt"]
    let text = Result<Data, URLError>.success(Data("||ads.example^\n".utf8))
    for address in addresses {
      _ = try await lists(ListServer(answers: [address: text])).add(address, known: []).get()
    }
    let meanwhile = Meanwhile()
    let gone = ListServer(answers: [:])
    let store = lists(gone, meanwhile)
    #expect(store.ids.count == 2)
    meanwhile.beforeAnswer = { store.removeAll() }
    await store.refresh()
    await store.lastRemoval?.value
    #expect(gone.calls.withLock { $0 } == 1)
    #expect(store.failures.isEmpty)
    scratch.remove()
  }

  @Test("The newest change of a file wins in whatever order they land")
  func everyOrder() throws {
    let changes: [FilterListFiles.Change] = [.write("a"), .delete, .write("b")]
    for wanted in 0..<27 {
      let picked = [wanted / 9, wanted / 3 % 3, wanted % 3].map { changes[$0] }
      for order in [[0, 1, 2], [0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]] {
        let id = "\(wanted)-\(order.map(String.init).joined())"
        let files = FilterListFiles(directory: scratch.root.appending(path: "Lists"))
        let turns = picked.map { _ in files.take(id) }
        for at in order { files.apply(picked[at], at: turns[at]) }
        let left = try? String(contentsOf: file(id), encoding: .utf8)
        let last: String? = if case .write(let text) = picked[2] { text } else { nil }
        #expect(left == last)
        #expect(files.isLatest(turns[2]) && !files.isLatest(turns[0]))
      }
    }
    scratch.remove()
  }

  @Test("A write that fails doesn't stop an older delete")
  func failedWrite() throws {
    let folder = scratch.root.appending(path: "Lists")
    let files = FilterListFiles(directory: folder)
    #expect(files.apply(.write("a"), at: files.take("list")))
    let (delete, write) = (files.take("list"), files.take("list"))
    let path = folder.path(percentEncoded: false)
    try FileManager.default.setAttributes([.posixPermissions: 0o500], ofItemAtPath: path)
    #expect(!files.apply(.write("b"), at: write))
    try FileManager.default.setAttributes([.posixPermissions: 0o700], ofItemAtPath: path)
    files.apply(.delete, at: delete)
    #expect(!exists("list"))
    scratch.remove()
  }

  @Test("Adding a list downloads, validates, saves and survives a relaunch")
  func addsAndReloads() async throws {
    let server = ListServer(answers: ["https://lists.example.com/a.txt": .success(Data("! Title: Example List\n||ads.example^\n".utf8))])
    let store = lists(server)
    let added = try await store.add("https://lists.example.com/a.txt", known: []).get()
    #expect(store.entries.map(\.title) == ["Example List"])
    #expect(store.ruleTexts[added]?.contains("||ads.example^") == true)
    let reopened = lists(server)
    #expect(reopened.ids == [added])
    await reopened.load()
    #expect(reopened.ruleTexts[added]?.contains("||ads.example^") == true)
    reopened.remove(added)
    #expect(lists(server).ids.isEmpty)
    scratch.remove()
  }

  @Test("Refusals: http, duplicates, web pages, oversize, network errors")
  func refusals() async throws {
    let html = Data("<!doctype html><html>Not found</html>".utf8)
    let server = ListServer(answers: [
      "https://lists.example.com/page": .success(html),
      "https://lists.example.com/big": .success(Data(count: CustomFilterList.largestText + 1)),
      "https://lists.example.com/offline": .failure(URLError(.notConnectedToInternet)),
      "https://lists.example.com/ok": .success(Data("||a.example^".utf8)),
    ])
    let store = lists(server)
    #expect(await store.add("http://lists.example.com/ok", known: []) == .failure(.invalidAddress))
    #expect(server.calls.withLock { $0 } == 0)
    #expect(await store.add("https://lists.example.com/page", known: []) == .failure(.notAFilterList))
    #expect(await store.add("https://lists.example.com/big", known: []) == .failure(.tooLarge))
    #expect(await store.add("https://lists.example.com/offline", known: []) == .failure(.offline))
    let id = try await store.add("https://lists.example.com/ok", known: []).get()
    #expect(await store.add("https://lists.example.com/ok", known: []) == .failure(.alreadyAdded))
    #expect(await store.add("https://lists.example.com/ok", known: [id]) == .failure(.alreadyAdded))
    #expect(store.ids == [id])
    scratch.remove()
  }

  @Test("Refresh keeps the old text and records a failure when a list goes away")
  func refreshFailureKeepsText() async throws {
    let good = ListServer(answers: ["https://lists.example.com/ok": .success(Data("||a.example^".utf8))])
    let id = try await lists(good).add("https://lists.example.com/ok", known: []).get()
    let gone = lists(ListServer(answers: [:]))
    await gone.refresh()
    #expect(gone.ruleTexts[id] == "||a.example^")
    #expect(gone.failures[id] == .cannotFindHost)
    scratch.remove()
  }

  @Test("Tampered stored entries are dropped")
  func tamperedEntries() throws {
    let entries = [CustomListEntry(id: "custom-000000000000", url: try #require(URL(string: "https://a.example/x")), title: "x")]
    defaults.set(try JSONEncoder().encode(entries), forKey: CustomFilterLists.defaultsKey)
    #expect(lists(ListServer(answers: [:])).ids.isEmpty)
    scratch.remove()
  }
}

@Suite("Page menu gaps over the real core", .timeLimit(.minutes(1)))
struct PageMenuGapTests {
  @Test("Trusted sites switch blockers off for the host and its subdomains")
  func trustedSites() async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let (runtime, _) = await scratch.openRuntime()
    let source = LiveContentRuleSource(runtime: runtime, bundledDirectory: nil, lists: { [] }, exemptHosts: { ["example.com"] })
    #expect(!source.blockersEnabled(forHost: "example.com", isPrivate: false))
    #expect(!source.blockersEnabled(forHost: "www.news.example.com", isPrivate: false))
    #expect(source.blockersEnabled(forHost: "notexample.com", isPrivate: false))
    #expect(source.blockersEnabled(forHost: nil, isPrivate: false))
    #expect(await source.ruleLists(isPrivate: false).isEmpty)
    await runtime.close()
  }

  @Test("My Filters and selected lists reach the rule compiler")
  func myFiltersCompile() async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let (runtime, _) = await scratch.openRuntime()
    let lists = [CoreFilterList(id: LiveContentRuleSource.myFiltersId, source: .filters(text: "||ads.example^\n"))]
    let source = LiveContentRuleSource(runtime: runtime, bundledDirectory: nil, lists: { lists }, exemptHosts: { [] })
    let specs = await source.ruleLists(isPrivate: false)
    #expect(!specs.isEmpty)
    #expect((source.ruleCount(for: LiveContentRuleSource.myFiltersId) ?? 0) > 0)
    await runtime.close()
  }

  @Test("Cold launch rule preparation loads persisted blocking flags and custom lists before settings.start")
  func coldLaunchPrepareRuleInputs() async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let (runtime, _) = await scratch.openRuntime()
    let client = try #require(await runtime.openedClient())
    try client.settings.set(key: .blockingAds, value: .bool(false))
    try client.settings.set(key: .blockingTrackers, value: .bool(false))
    try client.settings.set(key: .blockingCookieBanners, value: .bool(false))

    let customDir = scratch.root.appending(path: "custom-lists", directoryHint: .isDirectory)
    let defaults = ScratchDefaults()
    let listURL = try #require(URL(string: "https://lists.example.test/custom.txt"))
    let listId = CustomFilterList.id(for: listURL)
    let entry = CustomListEntry(id: listId, url: listURL, title: "Custom")
    defaults.set(try JSONEncoder().encode([entry]), forKey: CustomFilterLists.defaultsKey)
    let files = FilterListFiles(directory: customDir)
    #expect(files.apply(.write("||custom-ad.example^\n"), at: files.take(listId)))
    try client.settings.set(key: .filterSelection, value: SettingsBridge.hostsValue([listId]))

    let sync = SyncCoordinator(runtime: runtime, paths: scratch.paths, deviceName: "Test")
    let vault = LiveLoginVault(sync: sync, currentSpace: { nil })
    let customLists = CustomFilterLists(directory: customDir, defaults: defaults)
    let settings = LiveSettings(
      runtime: runtime,
      sync: sync,
      vault: vault,
      bundledLists: [],
      offers: SettingsOffers(pinchToSummarize: false, defaultBrowser: false, isDefaultBrowser: false),
      customLists: customLists
    )
    let source = LiveContentRuleSource(
      runtime: runtime,
      bundledDirectory: nil,
      lists: { await settings.prepareRuleInputs() },
      exemptHosts: { settings.trustedHosts }
    )
    let specs = await source.ruleLists(isPrivate: false)
    #expect(!specs.isEmpty)
    #expect((source.ruleCount(for: listId) ?? 0) > 0)
    #expect(source.ruleCount(for: BuiltInBlockRules.adsId) == nil)
    await runtime.close()
  }

  @Test("Recent searches come from history, newest first, and forgetting removes every visit")
  func recentSearches() async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let (runtime, _) = await scratch.openRuntime()
    let now = Date().unixMilliseconds
    let tabId = try #require(try runtime.apply(.open(url: "https://a.example/", isPrivate: false, fromAnotherApp: false), nowMs: now).selectedId)
    let urls = [
      "https://www.google.com/search?q=sintra", "https://example.com/", "https://duckduckgo.com/?q=tides", "https://www.bing.com/search?q=Sintra",
    ]
    for (index, url) in urls.enumerated() {
      _ = try await runtime.commitNavigation(
        CoreNavigationCommit(
          tabId: tabId, navigationId: UInt64(index + 1), url: url, title: url, faviconUrl: nil, transition: .link, canGoBack: index > 0,
          canGoForward: false, committedMs: now + Int64(index) * 1000))
    }
    let omnibox = LiveOmnibox(runtime: runtime)
    #expect(await omnibox.idle(limit: 8).recentSearches == ["Sintra", "tides"])
    try await omnibox.forgetSearch("sintra")
    #expect(await omnibox.idle(limit: 8).recentSearches == ["tides"])
    await runtime.close()
  }

  @Test("Pinned links match across tiles, folders and nested groups")
  func pinnedURLs() {
    let tab = { (url: String) in ViewPinnedTab(key: url, title: url, url: url, icon: nil) }
    let pinned = ViewPinned(
      tiles: [ViewPinnedTile(tab: tab("https://tile.example/"), folder: [tab("https://Folder.example/a#x")])],
      sections: [.group(ViewPinnedGroup(key: "g", name: "G", icon: nil, color: nil, items: [.tab(tab("https://deep.example/b"))]))])
    #expect(PinnedURLs.contains("https://tile.example", in: pinned))
    #expect(PinnedURLs.contains("https://folder.example/a", in: pinned))
    #expect(PinnedURLs.contains("https://deep.example/b", in: pinned))
    #expect(!PinnedURLs.contains("https://other.example/", in: pinned))
  }

  @Test("Translation remembers the language and the first confirmation")
  func translationPreferences() throws {
    let defaults = ScratchDefaults()
    let preferences = TranslationPreferences(runtime: nil, defaults: defaults)
    #expect(!preferences.confirmed)
    preferences.confirm()
    preferences.remember("fr")
    preferences.remember("<script>")
    let reopened = TranslationPreferences(runtime: nil, defaults: defaults)
    #expect(reopened.confirmed)
    #expect(reopened.target == "fr")
  }

  @Test("Night Shade resolves per site over the global mode and installs once")
  func nightShade() throws {
    let defaults = ScratchDefaults()
    let sites = SiteStore(defaults: defaults)
    var global = SiteNightShade.automatic
    let webView = WKWebView(frame: .zero, configuration: WKWebViewConfiguration())
    let controller = NightShadeController(sites: sites, globalMode: { global }, webViews: { [(webView, nil, false)] }, defaults: defaults)
    #expect(controller.isOn(for: "a.example", isPrivate: false, dark: true))
    #expect(!controller.isOn(for: "a.example", isPrivate: false, dark: false))
    controller.setSite(false, host: "a.example", isPrivate: false)
    #expect(!controller.isOn(for: "a.example", isPrivate: false, dark: true))
    global = .always
    #expect(controller.isOn(for: "b.example", isPrivate: false, dark: false))
    controller.recordTone(host: "www.dark.example", isPrivate: false, dark: true)
    #expect(controller.knownDark(for: "dark.example", isPrivate: false))
    controller.recordTone(host: "secret.example", isPrivate: true, dark: true)
    #expect(controller.knownDark(for: "secret.example", isPrivate: true))
    #expect(!controller.knownDark(for: "secret.example", isPrivate: false))
    controller.endPrivateBrowsing()
    #expect(!controller.knownDark(for: "secret.example", isPrivate: true))
    let reopened = NightShadeController(sites: sites, globalMode: { global }, webViews: { [] }, defaults: defaults)
    #expect(reopened.knownDark(for: "dark.example", isPrivate: false))
    controller.installAll()
    controller.installAll()
    let scripts = webView.configuration.userContentController.userScripts.filter { $0.source.contains("__ardiaNightShade") }
    #expect(scripts.count == 1)
    #expect(NightShadeScript.source(nil).contains("html{filter:invert(1) hue-rotate(180deg) contrast(0.7241) brightness(1.16)!important"))
    #expect(NightShadeScript.source(nil).contains("if (wanted() && !knownDark)"))
    #expect(NightShadeScript.apply(.always) == "window.__ardiaNightShade && window.__ardiaNightShade(\"always\")")
  }

  @Test("Blocking category toggles filter bundled lists and fall back to built-in rules")
  func blockingCategoryToggles() {
    let bundled = ["easylist", "easyprivacy", "annoyances-cookies"]
    let allSelected = Set(bundled)
    let all = BuiltInBlockRules.inputs(
      bundled: bundled, selected: allSelected, adsEnabled: true, trackersEnabled: true, cookieBannersEnabled: true
    )
    #expect(all.map(\.id) == bundled)

    let noCookies = BuiltInBlockRules.inputs(
      bundled: bundled, selected: allSelected, adsEnabled: true, trackersEnabled: true, cookieBannersEnabled: false
    )
    #expect(noCookies.map(\.id) == ["easylist", "easyprivacy"])

    let onlyCookies = BuiltInBlockRules.inputs(
      bundled: bundled, selected: allSelected, adsEnabled: false, trackersEnabled: false, cookieBannersEnabled: true
    )
    #expect(onlyCookies.map(\.id) == ["annoyances-cookies"])

    let fallback = BuiltInBlockRules.inputs(
      bundled: [], selected: [], adsEnabled: true, trackersEnabled: false, cookieBannersEnabled: true
    )
    #expect(fallback.map(\.id) == [BuiltInBlockRules.adsId, BuiltInBlockRules.cookieBannersId])

    let allOff = BuiltInBlockRules.inputs(
      bundled: [], selected: [], adsEnabled: false, trackersEnabled: false, cookieBannersEnabled: false
    )
    #expect(allOff.isEmpty)
  }
}
