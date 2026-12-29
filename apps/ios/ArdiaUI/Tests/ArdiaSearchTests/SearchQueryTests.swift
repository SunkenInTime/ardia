import ArdiaDesign
import ArdiaShell
import CoreGraphics
import Foundation
import Testing
@testable import ArdiaSearch

struct SearchQueryTests {
  let sleeper = ManualSleeper()

  func makeQuery(
    omnibox: FakeOmnibox = FakeOmnibox(),
    fetcher: FakeFetcher = FakeFetcher(),
    context: SearchContext = SearchContext(),
    incognito: Bool = false
  ) -> SearchQuery {
    let sleeper = sleeper
    return SearchQuery(
      core: PreviewCoreServices(),
      omnibox: omnibox,
      fetcher: fetcher,
      context: context,
      incognito: incognito,
      sleep: { try await sleeper.sleep($0) },
      nowMs: { 1_000 }
    )
  }

  @Test func `a long address keeps its end when its host is shown in letters`() {
    let start = "https://" + String(repeating: "å", count: 50) + ".dk/?q="
    let address = start + String(repeating: "x", count: SearchInput.longestQuery - start.utf16.count)
    #expect(address.utf8.count > SearchInput.longestQuery)
    let query = makeQuery()
    query.update(address)
    #expect(query.text == address)
    #expect(SearchInput.typed(address) == address)
    query.update(address + "y")
    #expect(query.text == address)
  }

  @Test func `typing quickly asks the core once, for the last text`() async {
    let omnibox = FakeOmnibox(remote: false)
    let query = makeQuery(omnibox: omnibox)
    query.update("s")
    query.update("sw")
    query.update("swi")
    await settle { sleeper.pending == 1 }
    #expect(omnibox.calls.isEmpty)
    sleeper.advance()
    await settle { !query.rows.isEmpty }
    #expect(omnibox.calls.map(\.query) == ["swi"])
    #expect(query.rows.first?.queryText == "swi")
    #expect(sleeper.durations.allSatisfy { $0 == SearchTiming.localDebounce })
  }

  @Test func `a warm local hit fills rows and completion on the keystroke without the debounce`() {
    let omnibox = FakeOmnibox(remote: false, warm: true, completion: { $0 == "git" ? "hub.com" : "" })
    let query = makeQuery(omnibox: omnibox)
    query.update("git")
    #expect(query.rows.map(\.queryText) == ["git"])
    #expect(query.completion == "hub.com")
    #expect(omnibox.warmCalls.map(\.query) == ["git"])
    #expect(omnibox.calls.isEmpty)
    #expect(sleeper.durations.isEmpty)
    #expect(query.publishedGenerations.count == 1)
  }

  @Test func `settings keep Browse for Me and the highest ranked suggestions in a full list`() {
    var items = (0..<SearchTiming.typedLimit).map {
      OmniboxSuggestion.page(key: "page\($0)", url: "https://example.com/\($0)", title: "", favicon: nil, tabId: nil)
    }
    let settings = ["searchEngine", "search"].map {
      SettingsSearchResult(page: $0, title: $0, path: nil, systemImage: "gear")
    }
    func ids() -> [String] { SearchQuery.typedRows(items, browseForMe: "search", settings: settings).map(\.id) }
    #expect(ids() == ["page0", "settings:searchEngine", "settings:search", "page1", "page2", "page3", "page4", "page5", "browseForMe"])
    items[0] = .search(key: "query", query: "search", url: "", engine: "Example", suggested: false, bang: false)
    #expect(ids() == ["query", "settings:searchEngine", "settings:search", "browseForMe", "page1", "page2", "page3", "page4", "page5"])
  }

  @Test func `a warm hit on delete never completes inline`() {
    let omnibox = FakeOmnibox(remote: false, warm: true, completion: { _ in "hub.com" })
    let query = makeQuery(omnibox: omnibox)
    query.update("git")
    query.update("gi", isDeletion: true)
    #expect(query.completion.isEmpty)
    #expect(omnibox.warmCalls.last?.options.preventInline == true)
    #expect(sleeper.durations.isEmpty)
  }

  @Test func `a cold miss falls back to the debounced core query`() async {
    let omnibox = FakeOmnibox(remote: false, warm: false)
    let query = makeQuery(omnibox: omnibox)
    query.update("swi")
    #expect(omnibox.warmCalls.map(\.query) == ["swi"])
    #expect(query.rows.isEmpty)
    await settle { sleeper.pending == 1 }
    #expect(sleeper.durations == [SearchTiming.localDebounce])
    sleeper.advance()
    await settle { !query.rows.isEmpty }
    #expect(omnibox.calls.map(\.query) == ["swi"])
  }

  @Test func `a warm hit still waits the remote debounce before fetching`() async {
    let omnibox = FakeOmnibox(remote: true, warm: true)
    let fetcher = FakeFetcher()
    let query = makeQuery(omnibox: omnibox, fetcher: fetcher)
    query.update("swift")
    #expect(query.rows.compactMap(\.queryText) == ["swift"])
    await settle { sleeper.pending == 1 }
    #expect(sleeper.durations == [SearchTiming.remoteDebounce])
    #expect(fetcher.requests.isEmpty)
    sleeper.advance()
    await settle { query.rows.count == 3 }
    #expect(query.rows.compactMap(\.queryText) == ["swift", "alpha", "beta"])
    #expect(fetcher.requests.count == 1)
  }

  @Test(arguments: [200, 429]) func `the core hears how the search engine answered`(status: Int) async {
    let omnibox = FakeOmnibox(remote: true, warm: true)
    let query = makeQuery(omnibox: omnibox, fetcher: FakeFetcher(status: status))
    query.update("swift")
    await settle { sleeper.pending == 1 }
    sleeper.advance()
    await settle { !omnibox.answered.isEmpty }
    #expect(omnibox.answered == [status])
  }

  @Test func `typing over a warm hit cancels its pending remote fetch`() async {
    let omnibox = FakeOmnibox(remote: true, warm: true)
    let fetcher = FakeFetcher()
    let query = makeQuery(omnibox: omnibox, fetcher: fetcher)
    query.update("swif")
    await settle { sleeper.pending == 1 }
    query.update("swift")
    #expect(query.rows.compactMap(\.queryText) == ["swift"])
    await settle { sleeper.pending == 1 && sleeper.durations.count == 2 }
    sleeper.advance()
    await settle { query.rows.count == 3 }
    #expect(fetcher.requests.count == 1)
    #expect(fetcher.requests.first?.0.absoluteString.hasSuffix("swift") == true)
  }

  @Test func `web rows stay under the next letters until an answer replaces them or fails`() async {
    let fetcher = FakeFetcher()
    let query = makeQuery(omnibox: FakeOmnibox(remote: true, warm: true), fetcher: fetcher)
    func shown() -> [String] { query.rows.compactMap(\.queryText) }
    query.update("alph")
    await settle { sleeper.pending == 1 }
    sleeper.advance()
    await settle { query.rows.count == 3 }
    query.update("alpha")
    #expect(shown() == ["alpha", "beta", "alph"])
    await settle { sleeper.pending == 1 }
    query.update("alphab")
    await settle { sleeper.pending == 1 && sleeper.durations.count == 3 }
    #expect(shown() == ["alphab", "beta", "alph"])
    fetcher.answers("gamma")
    sleeper.advance()
    await settle { query.rows.count == 2 }
    #expect(shown() == ["alphab", "gamma"])
    fetcher.answers("", status: 500)
    query.update("alphabe")
    #expect(shown() == ["alphabe", "gamma"])
    await settle { sleeper.pending == 1 }
    sleeper.advance()
    await settle { query.rows.count == 1 }
    #expect(shown() == ["alphabe"])
  }

  @Test func `the highlight follows a held row the web answer moves and clears when it is gone`() async {
    let fetcher = FakeFetcher()
    let query = makeQuery(omnibox: FakeOmnibox(remote: true, warm: true), fetcher: fetcher)
    query.update("swift")
    await settle { sleeper.pending == 1 }
    sleeper.advance()
    await settle { query.rows.count == 3 }
    query.update("swifty")
    query.highlighted = 2
    #expect(query.rows.last?.queryText == "beta")
    fetcher.answers("beta,gamma")
    await settle { sleeper.pending == 1 }
    sleeper.advance()
    await settle { query.rows.last?.queryText == "gamma" }
    #expect(query.highlighted == 1)
    query.update("swiftya")
    query.highlighted = 1
    fetcher.answers("delta,epsilon")
    await settle { sleeper.pending == 1 }
    sleeper.advance()
    await settle { query.rows.last?.queryText == "epsilon" }
    #expect(query.rows.count == 3)
    #expect(query.highlighted == nil)
  }

  private func coldWithWebRows(_ omnibox: FakeOmnibox) async -> SearchQuery {
    let query = makeQuery(omnibox: omnibox)
    query.update("swift")
    await settle { sleeper.pending == 1 }
    sleeper.advance()
    await settle { !query.rows.isEmpty && sleeper.pending == 1 }
    sleeper.advance()
    await settle { query.rows.count == 3 }
    #expect(query.rows.count == 3)
    return query
  }

  @Test func `turning Incognito on drops web rows before a cold core answers`() async {
    let query = await coldWithWebRows(FakeOmnibox(remote: true))
    query.setIncognito(true)
    #expect(query.rows.compactMap(\.queryText) == ["swift"])
  }

  @Test func `a cold core that fails drops web rows and keeps the last local ones`() async {
    let omnibox = FakeOmnibox(remote: true)
    let query = await coldWithWebRows(omnibox)
    omnibox.fail("swifty")
    query.update("swifty")
    await settle { sleeper.pending == 1 }
    #expect(query.rows.count == 3)
    sleeper.advance()
    await settle { query.rows.count == 1 }
    #expect(query.rows.compactMap(\.queryText) == ["swift"])
  }

  @Test func `new text cancels the suggestion still running in the core`() async {
    let omnibox = FakeOmnibox(remote: false)
    omnibox.hold("swi")
    let query = makeQuery(omnibox: omnibox)
    query.update("swi")
    await settle { sleeper.pending == 1 }
    sleeper.advance()
    await settle { omnibox.calls.count == 1 }
    query.update("swif")
    await settle { omnibox.cancelled == ["swi"] }
    #expect(omnibox.cancelled == ["swi"])
    await settle { sleeper.pending == 1 }
    sleeper.advance()
    await settle { query.rows.first?.queryText == "swif" }
    #expect(query.rows.map(\.queryText) == ["swif"])
  }

  @Test func `reopening a folding search reruns the suggestions its close cancelled`() async {
    let omnibox = FakeOmnibox(remote: false, warm: false)
    let query = makeQuery(omnibox: omnibox)
    query.update("swi")
    await settle { sleeper.pending == 1 }
    query.cancel()
    await settle { sleeper.pending == 0 }
    #expect(query.rows.isEmpty)
    query.resume()
    await settle { sleeper.pending == 1 }
    sleeper.advance()
    await settle { !query.rows.isEmpty }
    #expect(omnibox.calls.map(\.query) == ["swi"])
    #expect(query.rows.first?.queryText == "swi")
    #expect(query.text == "swi")
  }

  @Test func `reopening after the suggestions finished asks nothing again`() async {
    let omnibox = FakeOmnibox(remote: false, warm: false)
    let query = makeQuery(omnibox: omnibox)
    query.update("swi")
    await settle { sleeper.pending == 1 }
    sleeper.advance()
    await settle { !query.rows.isEmpty }
    let rows = query.rows
    query.cancel()
    query.resume()
    #expect(omnibox.warmCalls.count == 1)
    #expect(sleeper.pending == 0)
    #expect(query.rows == rows)
  }

  @Test func `a late answer for older text never replaces newer rows`() async {
    let omnibox = FakeOmnibox(remote: false, ignoresCancellation: true)
    omnibox.hold("old")
    let query = makeQuery(omnibox: omnibox)
    query.update("old")
    await settle { sleeper.pending == 1 }
    sleeper.advance()
    await settle { omnibox.calls.count == 1 }
    query.update("new")
    await settle { sleeper.pending == 1 }
    sleeper.advance()
    await settle { query.rows.first?.queryText == "new" }
    omnibox.release("old")
    for _ in 0..<200 { await Task.yield() }
    #expect(query.rows.map(\.queryText) == ["new"])
    #expect(query.publishedGenerations.count == 1)
  }

  @Test func `remote suggestions arrive after local rows and are size capped`() async throws {
    let omnibox = FakeOmnibox(remote: true)
    let fetcher = FakeFetcher()
    let query = makeQuery(omnibox: omnibox, fetcher: fetcher)
    query.update("swift")
    await settle { sleeper.pending == 1 }
    sleeper.advance()
    await settle { !query.rows.isEmpty && sleeper.pending == 1 }
    #expect(query.rows.count == 1)
    #expect(fetcher.requests.isEmpty)
    sleeper.advance()
    await settle { query.rows.count == 3 }
    let request = try #require(fetcher.requests.first)
    #expect(request.1 == SearchTiming.longestRemoteBody)
    #expect(query.rows.compactMap(\.queryText) == ["swift", "alpha", "beta"])
    #expect(sleeper.durations == [SearchTiming.localDebounce, SearchTiming.remoteDebounce])
  }

  @Test func `an oversized remote reply is dropped and local rows stay`() async {
    let fetcher = FakeFetcher(body: Data(repeating: 0x61, count: SearchTiming.longestRemoteBody + 1))
    let query = makeQuery(omnibox: FakeOmnibox(remote: true), fetcher: fetcher)
    query.update("swift")
    await settle { sleeper.pending == 1 }
    sleeper.advance()
    await settle { sleeper.pending == 1 }
    sleeper.advance()
    await settle { fetcher.requests.count == 1 }
    for _ in 0..<100 { await Task.yield() }
    #expect(query.rows.compactMap(\.queryText) == ["swift"])
  }

  @Test func `incognito never fetches remote suggestions`() async {
    let fetcher = FakeFetcher()
    let omnibox = FakeOmnibox(remote: true)
    let query = makeQuery(omnibox: omnibox, fetcher: fetcher, incognito: true)
    query.update("swift")
    await settle { sleeper.pending == 1 }
    sleeper.advance()
    await settle { !query.rows.isEmpty }
    for _ in 0..<100 { await Task.yield() }
    #expect(sleeper.pending == 0)
    #expect(fetcher.requests.isEmpty)
    #expect(query.remoteFetches == 0)
  }

  @Test func `switching to incognito while a remote fetch waits drops it`() async {
    let fetcher = FakeFetcher()
    let query = makeQuery(omnibox: FakeOmnibox(remote: true), fetcher: fetcher)
    query.update("swift")
    await settle { sleeper.pending == 1 }
    sleeper.advance()
    await settle { !query.rows.isEmpty && sleeper.pending == 1 }
    query.setIncognito(true)
    await settle { sleeper.pending == 1 }
    sleeper.advance()
    await settle { sleeper.pending == 0 }
    for _ in 0..<100 { await Task.yield() }
    #expect(fetcher.requests.isEmpty)
  }

  @Test func `private addresses and remote-off settings skip the network`() async {
    let fetcher = FakeFetcher()
    let off = makeQuery(omnibox: FakeOmnibox(remote: false), fetcher: fetcher)
    off.update("swift")
    await settle { sleeper.pending == 1 }
    sleeper.advance()
    await settle { !off.rows.isEmpty }
    let address = makeQuery(omnibox: FakeOmnibox(remote: true), fetcher: fetcher)
    address.update("localhost:3000")
    await settle { sleeper.pending == 1 }
    sleeper.advance()
    await settle { !address.rows.isEmpty }
    for _ in 0..<100 { await Task.yield() }
    #expect(sleeper.pending == 0)
    #expect(fetcher.requests.isEmpty)
  }

  @Test func `a public address asks for suggestions like the React app`() async throws {
    let fetcher = FakeFetcher()
    let query = makeQuery(omnibox: FakeOmnibox(remote: true), fetcher: fetcher)
    query.update("example.com")
    await settle { sleeper.pending == 1 }
    sleeper.advance()
    await settle { !query.rows.isEmpty && sleeper.pending == 1 }
    sleeper.advance()
    await settle { fetcher.requests.count == 1 }
    let request = try #require(fetcher.requests.first)
    #expect(request.0.absoluteString == "https://suggest.example/?q=example%2Ecom")
  }

  @Test(arguments: [
    "localhost:3000", "http://example.com", "https://example.com/", "user@example.com", "192.168.1.1", "10.0.0.1/admin",
    "printer.local", "router.lan", "build.internal", "example.com/reset?token=1", "example.com#secret", "example.com/a=b",
    "intranet", "[::1]", "example..com",
  ])
  func `private or secret-bearing addresses never leave the device`(text: String) {
    #expect(SearchInput.suggestable(text, isAddress: true) == nil)
  }

  @Test func `suggestion text keeps public addresses and plain searches and drops bangs`() {
    #expect(SearchInput.suggestable("example.com", isAddress: true) == "example.com")
    #expect(SearchInput.suggestable("github.com/apple/swift", isAddress: true) == "github.com/apple/swift")
    #expect(SearchInput.suggestable("  swift tutorials ", isAddress: false) == "swift tutorials")
    #expect(SearchInput.suggestable("? example.com", isAddress: false) == "?example.com")
    #expect(SearchInput.suggestable("?https://example.com", isAddress: false) == "?https://example.com")
    #expect(SearchInput.suggestable("!w swift", isAddress: false) == nil)
    #expect(SearchInput.suggestable("swift !w", isAddress: false) == nil)
    #expect(SearchInput.suggestable("javascript:alert(1)", isAddress: false) == nil)
    #expect(SearchInput.suggestable(String(repeating: "a", count: SearchInput.longestSuggestQuery + 1), isAddress: false) == nil)
  }

  @Test func `incognito idle hides remembered searches and Mac tabs and shows the caption`() async {
    let idle = OmniboxIdle(
      recentSearches: ["swift"],
      macTabs: [OmniboxMacTab(url: "https://swift.org/", title: "Swift", device: "Mac")]
    )
    let regular = makeQuery(omnibox: FakeOmnibox(idle: idle))
    await regular.start()
    #expect(regular.rows.count == 2)
    #expect(!regular.showsIncognitoCaption)
    let incognito = makeQuery(omnibox: FakeOmnibox(idle: idle), incognito: true)
    await incognito.start()
    #expect(incognito.rows.isEmpty)
    #expect(incognito.showsIncognitoCaption)
  }

  @Test func `idle rows stop at five with the current page lowest`() async {
    let idle = OmniboxIdle(recentSearches: (1...8).map { "search \($0)" })
    let query = makeQuery(
      omnibox: FakeOmnibox(idle: idle),
      context: SearchContext(currentPage: .init(url: "https://ardia.dev/", title: "Ardia", tabID: "t1"))
    )
    await query.start()
    #expect(query.rows.count == 6)
    #expect(query.rows.first?.id == "currentPage")
    #expect(!query.rows.contains { $0.id == "paste" })
    #expect(!query.showsPins)
  }




  @Test(arguments: [
    "data:text/html,<h1>hi</h1>",
    "javascript:alert(1)",
    "file:///private/var",
    "blob:https://a.example/1",
  ])
  func `typed script and local schemes never open`(text: String) {
    let query = makeQuery()
    query.update(text)
    #expect(query.commitTyped() == .refused)
  }



  @Test func `inline completion completes the typed text and stops on delete`() async {
    let omnibox = FakeOmnibox(remote: false, completion: { $0 == "git" ? "hub.com" : "" })
    let query = makeQuery(omnibox: omnibox)
    query.update("git")
    await settle { sleeper.pending == 1 }
    sleeper.advance()
    await settle { !query.completion.isEmpty }
    #expect(query.completion == "hub.com")
    guard case .open(let url, _) = query.commitTyped() else {
      Issue.record("expected the completed address to open")
      return
    }
    #expect(url.url == "https://github.com")
    query.update("git", isDeletion: true)
    #expect(query.completion.isEmpty)
    await settle { sleeper.pending == 1 }
    sleeper.advance()
    await settle { omnibox.calls.count == 2 }
    #expect(omnibox.calls.last?.options.preventInline == true)
  }

  private func completing(_ omnibox: FakeOmnibox) async -> SearchQuery {
    let query = makeQuery(omnibox: omnibox)
    query.update("git")
    await settle { sleeper.pending == 1 }
    sleeper.advance()
    await settle { query.completion == "hub.com" }
    return query
  }

  @Test func `typing the next letters of the completion keeps the rest showing`() async {
    let query = await completing(FakeOmnibox(remote: false, completion: { "github.com".hasPrefix($0) && $0.count < 10 ? String("github.com".dropFirst($0.count)) : "" }))
    query.update("gith")
    #expect(query.completion == "ub.com")
    query.update("githU")
    #expect(query.completion == "b.com")
  }

  @Test func `typing a letter the completion does not expect clears it`() async {
    let query = await completing(FakeOmnibox(remote: false, completion: { $0 == "git" ? "hub.com" : "" }))
    query.update("gitl")
    #expect(query.completion.isEmpty)
  }

  @Test func `backspace removes the completion before any typed letter`() async {
    let omnibox = FakeOmnibox(remote: false, completion: { $0 == "git" ? "hub.com" : "" })
    let query = await completing(omnibox)
    #expect(query.dismissCompletion())
    #expect(query.text == "git")
    #expect(query.completion.isEmpty)
    await settle { sleeper.pending == 1 }
    sleeper.advance()
    await settle { omnibox.calls.count == 2 }
    #expect(omnibox.calls.last?.options.preventInline == true)
    #expect(query.completion.isEmpty)
    #expect(!query.dismissCompletion())
  }

  @Test func `accepting the completion makes it typed text`() async {
    let query = await completing(FakeOmnibox(remote: false, completion: { $0 == "git" ? "hub.com" : "" }))
    #expect(query.acceptCompletion())
    #expect(query.text == "github.com")
    #expect(query.completion.isEmpty)
    #expect(!query.acceptCompletion())
  }

  @Test func `pasting over a completion keeps only the pasted text`() async {
    let query = await completing(FakeOmnibox(remote: false, completion: { $0 == "git" ? "hub.com" : "" }))
    query.dismissCompletion()
    query.update("git status docs")
    #expect(query.text == "git status docs")
    #expect(query.completion.isEmpty)
    guard case .open(let url, _) = query.commitTyped() else {
      Issue.record("expected a search for the pasted text")
      return
    }
    #expect(!url.url.contains("github.com"))
  }

  @Test func `VoiceOver hears the typed text and the suggested address`() {
    #expect(InlineCompletion.spoken(typed: "git", completion: "hub.com") == "git, suggested: github.com")
    #expect(InlineCompletion.spoken(typed: "git", completion: "") == "git")
  }

  @Test(arguments: [false, true]) func `arrow keys walk away from the field and back into it`(rowsBelowField: Bool) async {
    let query = makeQuery(omnibox: FakeOmnibox(remote: true))
    query.update("swift")
    await settle { sleeper.pending == 1 }
    sleeper.advance()
    await settle { sleeper.pending == 1 }
    sleeper.advance()
    await settle { query.rows.count == 3 }
    let away = !rowsBelowField
    query.moveHighlight(up: !away, rowsBelowField: rowsBelowField)
    #expect(query.highlighted == nil)
    query.moveHighlight(up: away, rowsBelowField: rowsBelowField)
    #expect(query.highlighted == 0)
    query.moveHighlight(up: away, rowsBelowField: rowsBelowField)
    query.moveHighlight(up: away, rowsBelowField: rowsBelowField)
    query.moveHighlight(up: away, rowsBelowField: rowsBelowField)
    #expect(query.highlighted == 2)
    query.moveHighlight(up: !away, rowsBelowField: rowsBelowField)
    #expect(query.highlighted == 1)
    query.moveHighlight(up: !away, rowsBelowField: rowsBelowField)
    query.moveHighlight(up: !away, rowsBelowField: rowsBelowField)
    #expect(query.highlighted == nil)
  }

  @Test func `the phone's field rests just above the keyboard whatever is listed`() {
    let height = SearchGeometry.fieldHeight(fontScale: 1)
    for container in [CGSize(width: 402, height: 520), CGSize(width: 874, height: 181)] {
      let field = SearchGeometry.fieldFrame(container: container, height: height)
      #expect(container.height - field.maxY == SearchGeometry.belowField)
    }
  }

  @Test func `a calculator row copies its value`() {
    let row = SearchRow(id: "calc", kind: .calculator(expression: "2+2", value: "4"))
    #expect(makeQuery().commit(row) == .copy("4"))
  }

  @Test func `an open tab row switches to that tab`() {
    let row = SearchRow(id: "tab", kind: .page(url: "https://a.example/", title: "A", tabID: "t9"))
    #expect(makeQuery().commit(row) == .switchTab(id: "t9"))
  }

  @Test func `forgetting a remembered search removes it from the idle rows`() async {
    let omnibox = FakeOmnibox(idle: OmniboxIdle(recentSearches: ["one", "two"]))
    let query = makeQuery(omnibox: omnibox)
    await query.start()
    await query.forget("one")
    #expect(omnibox.forgotten == ["one"])
    #expect(query.rows.compactMap(\.queryText) == ["two"])
  }

  @Test func `asking for Incognito again while it folds undoes a switch to normal made in the field`() async {
    let session = SearchSession(anchor: nil, incognito: true)
    let fetcher = FakeFetcher()
    let omnibox = FakeOmnibox(remote: true, warm: true)
    let query = makeQuery(omnibox: omnibox, fetcher: fetcher, incognito: SearchQuery.privacy(for: session, appIncognito: true))
    query.setIncognito(false)
    query.update("swift")
    await settle { sleeper.pending == 1 }
    query.cancel()
    await settle { sleeper.pending == 0 }
    query.resume(requestedIncognito: SearchQuery.privacy(for: session, appIncognito: true))
    #expect(query.incognito)
    for _ in 0..<100 { await Task.yield() }
    #expect(sleeper.pending == 0)
    #expect(fetcher.requests.isEmpty)
    #expect(query.remoteFetches == 0)
    guard case .open(_, let incognito) = query.commitTyped() else {
      Issue.record("expected a search to open")
      return
    }
    #expect(incognito)
  }

  @Test func `catching the fold by tapping it keeps the privacy chosen in the field`() {
    let query = makeQuery(incognito: true)
    query.setIncognito(false)
    query.update("swift")
    query.cancel()
    query.resume()
    #expect(!query.incognito)
  }

  @Test func `a reused stage takes the privacy a new stage would`() {
    #expect(SearchQuery.privacy(for: SearchSession(anchor: nil, incognito: true), appIncognito: false))
    #expect(SearchQuery.privacy(for: SearchSession(anchor: nil, incognito: false), appIncognito: true))
    #expect(!SearchQuery.privacy(for: SearchSession(anchor: nil, incognito: false), appIncognito: false))
  }

  @Test func `incognito searches open on the incognito side`() {
    let query = makeQuery(incognito: true)
    query.update("swift")
    guard case .open(_, let incognito) = query.commitTyped() else {
      Issue.record("expected a search to open")
      return
    }
    #expect(incognito)
  }
}

struct SearchRowTests {
  @Test func `the typed prefix is measured case insensitively`() {
    let row = SearchRow(id: "q", kind: .query(text: "Swift Testing", url: "", bangEngine: nil, remembered: false))
    #expect(row.typedPrefixLength(for: "swift") == 5)
    #expect(row.typedPrefixLength(for: "Swift Testing") == nil)
    #expect(row.typedPrefixLength(for: "kotlin") == nil)
  }

  @Test func `rows carry the spec copy`() {
    #expect(SearchRow(id: "t", kind: .page(url: "https://a.example", title: "A", tabID: "1")).detail == "Switch to Tab")
    #expect(SearchRow(id: "b", kind: .query(text: "!w cats", url: "", bangEngine: "Wikipedia", remembered: false)).detail == "Search Wikipedia")
    #expect(SearchRow(id: "c", kind: .calculator(expression: "2*3", value: "6")).title == "= 6")
  }
}

struct SearchDismissTests {
  @Test(arguments: [
    (CGFloat(10), CGFloat(900), true),
    (CGFloat(300), CGFloat(-300), false),
    (CGFloat(100), CGFloat(200), true),
    (CGFloat(40), CGFloat(0), false),
    (CGFloat(120), CGFloat(0), true),
  ])
  func `drag dismissal follows the thresholds`(translation: CGFloat, velocity: CGFloat, dismisses: Bool) {
    #expect(SearchDismiss.shouldDismiss(translation: translation, velocity: velocity, height: 874) == dismisses)
  }

  @Test func `upward drag rubber bands within 36 points`() {
    #expect(SearchDismiss.offset(for: 40) == 40)
    #expect(SearchDismiss.offset(for: -1000) > -SearchDismiss.upwardLimit)
    #expect(SearchDismiss.offset(for: -10) < 0)
  }
}

struct SearchGeometryTests {
  @Test func `field height follows the text size and stays capped`() {
    #expect(SearchGeometry.fieldHeight(fontScale: 1) == 47.5)
    #expect(SearchGeometry.fieldHeight(fontScale: 0.8) == 47.5)
    #expect(abs(SearchGeometry.fieldHeight(fontScale: 3) - 47.5 * 1.35) < 0.001)
  }

  @Test func `without an anchor the field rises from a narrower capsule below it`() {
    let field = CGRect(x: 16, y: 500, width: 370, height: 47.5)
    let lead = SearchGeometry.leadFrame(anchor: nil, field: field)
    #expect(abs(lead.width - 222) < 0.001)
    #expect(lead.midX == field.midX)
    #expect(lead.minY == field.minY + 36)
  }

  @Test func `the morph starts exactly on the anchor so the fold lands where the control is`() {
    let field = CGRect(x: 16, y: 500, width: 370, height: 47.5)
    let anchor = CGRect(x: 100, y: 800, width: 200, height: 48)
    #expect(SearchGeometry.leadFrame(anchor: anchor, field: field) == anchor)
  }

  @Test func `halfway through the morph the capsule is halfway between the anchor and the field`() {
    let lead = CGRect(x: 300, y: 520, width: 48, height: 48)
    let field = CGRect(x: 16, y: 520, width: 370, height: 47.5)
    let frame = SearchGeometry.morphFrame(from: lead, to: field, progress: 0.5)
    #expect(frame.minX == 158)
    #expect(frame.width == 209)
    #expect(frame.midY == lead.midY + (field.midY - lead.midY) / 2)
  }

  @Test func `a spring overshoot past the field never gives the capsule a negative size`() {
    let lead = CGRect(x: 300, y: 520, width: 48, height: 48)
    let field = CGRect(x: 16, y: 520, width: 370, height: 47.5)
    let frame = SearchGeometry.morphFrame(from: field, to: lead, progress: 1.2)
    #expect(frame.width >= 0)
    #expect(frame.height >= 0)
  }

  @Test func `a fold keeps the layout search landed in while the keyboard leaves`() {
    let height = SearchGeometry.fieldHeight(fontScale: 1)
    let reserve = SearchGeometry.pinsReserve(hasPins: true)
    let landed = SearchGeometry.phoneLayout(container: CGSize(width: 874, height: 181), height: height, safeTop: 0, pinsReserve: reserve)
    let live = SearchGeometry.phoneLayout(container: CGSize(width: 874, height: 402), height: height, safeTop: 0, pinsReserve: reserve)
    #expect(landed != live)
    #expect(PhoneSearchLayout.shown(live: live, landed: landed, tracks: false) == landed)
    #expect(PhoneSearchLayout.shown(live: live, landed: landed, tracks: true) == live)
    #expect(PhoneSearchLayout.shown(live: live, landed: nil, tracks: false) == live)
    var machine = MorphMachine()
    #expect(machine.tracksLayout)
    _ = machine.close()
    #expect(!machine.tracksLayout)
    _ = machine.reopen()
    #expect(!machine.tracksLayout)
    _ = machine.settled(machine.generation)
    #expect(machine.tracksLayout)
  }

  @Test func `every pin the core offers fits the phone row`() {
    for screen in [320, 375, 402] as [CGFloat] {
      #expect(PinMetrics.columns(width: screen - 2 * PinMetrics.side, limit: PinMetrics.phoneColumns) == 5)
    }
  }

  @Test func `a short landscape screen keeps two rows and moves the pins into the list`() {
    let landscape = CGSize(width: 874, height: 181)
    let height = SearchGeometry.fieldHeight(fontScale: 1)
    #expect(!SearchGeometry.pinsFitAboveField(container: landscape, height: height, safeTop: 0))
    let rows = SearchGeometry.phoneRows(container: landscape, height: height, safeTop: 0, pinsReserve: 0)
    #expect(rows == SearchGeometry.phoneRowsFloor)
    let field = SearchGeometry.fieldFrame(container: landscape, height: height)
    #expect(field.minY - SearchGeometry.aboveField - rows - SearchGeometry.rowsTop >= 0)
    let small = CGSize(width: 375, height: 407)
    #expect(SearchGeometry.pinsFitAboveField(container: small, height: height, safeTop: 20))
    let reserve = SearchGeometry.pinsReserve(hasPins: true)
    #expect(SearchGeometry.phoneRows(container: small, height: height, safeTop: 20, pinsReserve: reserve) > SearchGeometry.phoneRowsFloor)
  }

  @Test func `a tap catches the folding field where it is drawn, not the band it travels through`() {
    let plus = CGRect(x: 120, y: 800, width: 160, height: 48)
    let lowered = CGRect(x: 8, y: 770, width: 386, height: 52)
    let halfway = SearchGeometry.morphFrame(from: plus, to: lowered, progress: 0.5)
    let target = SearchGeometry.foldTarget(halfway)
    #expect(target.contains(CGPoint(x: halfway.midX, y: halfway.midY)))
    #expect(target.contains(CGPoint(x: halfway.minX - SearchGeometry.foldSlop + 1, y: halfway.midY)))
    #expect(!target.contains(CGPoint(x: 201, y: 505)))
    #expect(!target.contains(CGPoint(x: lowered.minX + 1, y: lowered.midY)))
    #expect(SearchGeometry.foldTarget(lowered) == lowered.insetBy(dx: -SearchGeometry.foldSlop, dy: -SearchGeometry.foldSlop))
  }

  @Test func `the plus never shows over the field text or the sheet`() {
    for step in 0...100 {
      let progress = Double(step) / 100
      let glyph = SearchMorph.glyphOpacity(progress)
      let content = SearchMorph.contentOpacity(progress)
      #expect(glyph == 0 || content == 0, "progress \(progress): glyph \(glyph), content \(content)")
      #expect(SearchMorph.companionOpacity(progress) == 0 || glyph == 0, "the sheet shows while the plus is still visible at \(progress)")
    }
    #expect(SearchMorph.glyphOpacity(0) == 1)
    #expect(SearchMorph.contentOpacity(0) == 0)
    #expect(SearchMorph.glyphOpacity(1) == 0)
    #expect(SearchMorph.contentOpacity(1) == 1)
  }

  @Test func `the sheet fades on one curve whichever way the field travels`() {
    #expect(SearchMorph.companionOpacity(0) == 0)
    #expect(SearchMorph.companionOpacity(SearchMorph.companionStart) == 0)
    #expect(SearchMorph.companionOpacity(1) == 1)
    var last = 0.0
    for step in 0...100 {
      let opacity = SearchMorph.companionOpacity(Double(step) / 100)
      #expect(opacity >= last)
      last = opacity
    }
  }

  @Test func `the sheet's rows clear out before its glass on the way back`() {
    for step in 0...100 {
      let progress = Double(step) / 100
      #expect(SearchMorph.companionContentOpacity(progress, folding: true) <= SearchMorph.companionOpacity(progress))
      #expect(SearchMorph.companionContentOpacity(progress, folding: false) == SearchMorph.companionOpacity(progress))
    }
    #expect(SearchMorph.companionContentOpacity(SearchMorph.foldContentStart, folding: true) == 0)
    #expect(SearchMorph.companionContentOpacity(1, folding: true) == 1)
  }

  @Test func `the command panel stays hidden until the field starts to travel`() {
    #expect(SearchMorph.commandRise(0, reduceMotion: false).opacity == 0)
    #expect(SearchMorph.commandRise(SearchMorph.companionStart, reduceMotion: false).opacity == 0)
    #expect(SearchMorph.commandRise(1, reduceMotion: false).opacity == 1)
    #expect(SearchMorph.commandRise(1, reduceMotion: false).scale == 1)
    #expect(SearchMorph.commandRise(0, reduceMotion: true).opacity == 0)
    #expect(SearchMorph.commandRise(0.5, reduceMotion: true).opacity == 0.5)
    #expect(SearchMorph.commandRise(0.5, reduceMotion: true).scale == 1)
  }

  @Test func `a rotation during search folds toward the anchor where it now is`() {
    let portrait = CGSize(width: 402, height: 874)
    let landscape = CGSize(width: 874, height: 402)
    let pressed = CGRect(x: 120, y: 800, width: 160, height: 48)
    let moved = CGRect(x: 360, y: 340, width: 160, height: 48)
    let resting = RestingAnchor(frame: pressed, screen: portrait)
    #expect(RestingAnchor.frame(resting, screen: portrait, live: moved) == pressed)
    #expect(RestingAnchor.frame(resting, screen: landscape, live: moved) == moved)
    #expect(RestingAnchor.frame(nil, screen: portrait, live: moved) == moved)
    #expect(RestingAnchor.frame(resting, screen: landscape, live: nil) == nil)
  }

  @Test(arguments: [false, true], [false, true])
  func `a search asked for in the mode you are in keeps its stage and one in the other mode gets its own`(opened: Bool, switched: Bool) throws {
    for requested in [false, true] {
      let model = AppModel(core: PreviewCoreServices())
      model.openSearch(SearchSession(anchor: nil, incognito: opened))
      model.isIncognito = switched
      let before = SearchStageIdentity(session: try #require(model.shell.search), epoch: model.searchEpoch)
      model.openSearch(SearchSession(anchor: nil, incognito: requested))
      let after = SearchStageIdentity(session: try #require(model.shell.search), epoch: model.searchEpoch)
      #expect((after == before) == (requested == switched))
      #expect(model.isIncognito == requested)
    }
  }

  @Test func `the plus starts centered in its capsule and lands where the text begins`() {
    let start = SearchMorph.glyphLeading(0, capsuleWidth: 44, glyphWidth: 18, rest: nil, landing: SearchGeometry.glyphLanding)
    let end = SearchMorph.glyphLeading(1, capsuleWidth: 370, glyphWidth: 18, rest: nil, landing: SearchGeometry.glyphLanding)
    #expect(start == 13)
    #expect(end == SearchGeometry.glyphLanding)
    let host = SearchMorph.glyphLeading(0, capsuleWidth: 270, glyphWidth: nil, rest: SearchGeometry.hostLeading, landing: SearchGeometry.glyphLanding)
    #expect(host == SearchGeometry.hostLeading)
  }

  @Test func `the page address is selected again once the field lands`() {
    let url = "https://ardia.dev/"
    #expect(SearchMorph.reselectsOnLanding(landed: true, editsPage: true, opened: url, typed: url))
    #expect(!SearchMorph.reselectsOnLanding(landed: false, editsPage: true, opened: url, typed: url))
    #expect(!SearchMorph.reselectsOnLanding(landed: true, editsPage: false, opened: url, typed: url))
    #expect(!SearchMorph.reselectsOnLanding(landed: true, editsPage: true, opened: url, typed: "https://ardia.de"))
    #expect(!SearchMorph.reselectsOnLanding(landed: true, editsPage: true, opened: "", typed: ""))
  }

  @Test func `only a selection the person changed after focus and the first select all counts as a move`() {
    var watch = CursorWatch()
    watch.selectionChanged(coversText: false, ours: false)
    #expect(!watch.moved)
    watch.arm(focused: false)
    watch.selectionChanged(coversText: false, ours: false)
    #expect(!watch.moved)
    watch.focusBegan()
    watch.selectionChanged(coversText: false, ours: false)
    #expect(!watch.moved)
    watch.arm(focused: true)
    watch.selectionChanged(coversText: true, ours: false)
    watch.selectionChanged(coversText: false, ours: true)
    #expect(!watch.moved)
    watch.selectionChanged(coversText: false, ours: false)
    #expect(watch.moved)
  }

  @Test func `a cursor moved before the search closed does not stop the reselect after it reopens`() {
    var watch = CursorWatch()
    watch.focusBegan()
    watch.arm(focused: true)
    watch.selectionChanged(coversText: false, ours: false)
    #expect(watch.moved)
    watch.focusBegan()
    #expect(!watch.moved && !watch.armed)
    watch.arm(focused: true)
    #expect(!watch.moved)
  }

  @Test func `clear and voice accessories share one slot width and center distance to incognito`() throws {
    #expect(SearchGeometry.accessorySlot == HitTarget.minimum)
    #expect(SearchGeometry.accessoryLead == Spacing.small)
    #expect(SearchGeometry.accessoryCenterDistance == 38)
    let sources = URL(fileURLWithPath: #filePath)
      .deletingLastPathComponent()
      .deletingLastPathComponent()
      .deletingLastPathComponent()
      .appendingPathComponent("Sources/ArdiaSearch")
    let leaves = try String(contentsOf: sources.appendingPathComponent("Stage/SearchLeaves.swift"), encoding: .utf8)
    let toggle = try String(contentsOf: sources.appendingPathComponent("Field/IncognitoToggle.swift"), encoding: .utf8)
    let accessoriesStart = try #require(leaves.range(of: "private var accessories: some View")?.lowerBound)
    let accessoriesEnd = try #require(leaves.range(of: "IncognitoToggle(", range: accessoriesStart..<leaves.endIndex)?.upperBound)
    let accessoriesBlock = String(leaves[accessoriesStart..<accessoriesEnd])
    let helperEnd = try #require(toggle.range(of: "struct IncognitoToggle:")?.lowerBound)
    let helperBlock = String(toggle[..<helperEnd])
    #expect(helperBlock.contains(".padding(.leading, SearchGeometry.accessoryLead)"))
    #expect(helperBlock.contains(".frame(width: SearchGeometry.accessorySlot, height: SearchGeometry.accessorySlot)"))
    #expect(accessoriesBlock.contains("SearchFieldAccessoryButton("))
    #expect(accessoriesBlock.contains(#"title: "Clear Text""#))
    #expect(!accessoriesBlock.contains(".padding(.trailing,"))
    #expect(toggle.contains("SearchFieldAccessoryButton("))
    #expect(toggle.contains(#"title: "Voice Search""#))
  }

  @Test func `the app switcher follows the Incognito switch inside search`() throws {
    let stage = URL(fileURLWithPath: #filePath).deletingLastPathComponent().appendingPathComponent("../../Sources/ArdiaSearch/Stage/SearchStage.swift").standardizedFileURL
    let text = try String(contentsOf: stage, encoding: .utf8)
    #expect(text.contains("private var incognito: Bool { query.incognito }"))
    #expect(text.contains(".hidesInAppSwitcher(whileShowingIncognito: incognito)"))
  }

  @Test func `a result row is rebuilt when its stage is handed another search`() {
    let row = SearchRow(id: "q", kind: .query(text: "swift", url: "", bangEngine: nil, remembered: false))
    let actions = SearchRowActions(
      open: { _ in },
      fill: { _ in },
      copyLink: { _ in },
      copyValue: { _ in },
      share: { _ in },
      openOtherSide: { _ in },
      delete: { _ in }
    )
    func view(_ session: SearchSession) -> SearchRowView {
      SearchRowView(
        session: session,
        row: row,
        typedPrefix: nil,
        incognito: true,
        highlighted: false,
        wraps: false,
        placement: .phone,
        actions: actions
      )
    }
    let normal = SearchSession(anchor: nil, incognito: false)
    #expect(view(normal) == view(normal))
    #expect(view(normal) != view(SearchSession(anchor: nil, incognito: true)))
  }
}
