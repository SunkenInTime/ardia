import Foundation
import SwiftUI
import Testing
@testable import ArdiaShell

struct BrowsingModeTests {
  let core = PreviewCoreServices(
    tabs: [
      CoreTab(id: "regular", url: "https://example.com/", title: "Example", isPrivate: false, lastActiveMs: 1),
      CoreTab(id: "private", url: "https://secret.example/", title: "Secret", isPrivate: true, lastActiveMs: 2),
    ],
    selectedId: "regular")

  func model(on tab: String) -> AppModel {
    let model = AppModel(core: core, signer: SignedWith(key: "secret"), toastClock: ManualClock())
    model.selectTab(id: tab)
    return model
  }

  func page() throws -> ValidatedUrl {
    try core.validateExternalUrl("https://source.example/", source: .typed)
  }

  func handOverToBrowseForMe(_ model: AppModel, incognito: Bool) {
    model.openSearch(SearchSession(anchor: nil, incognito: incognito))
    model.handOverSearch(to: .browseForMe)
  }

  @Test(arguments: [("private", false), ("regular", true)])
  func `a search decides whether a private page is on show`(tab: String, incognito: Bool) {
    let model = model(on: tab)
    #expect(model.showsPrivatePage == !incognito)
    model.openSearch(SearchSession(anchor: nil, incognito: incognito))
    #expect(model.showsPrivatePage == incognito)
  }

  @Test func `an Incognito search switched to regular stops showing private`() {
    let model = model(on: "private")
    model.openSearch(SearchSession(anchor: nil, incognito: true))
    model.isIncognito = false
    #expect(!model.showsPrivatePage)
  }

  @Test func `a regular search switched to Incognito can show a private pass`() {
    let model = model(on: "regular")
    model.openSearch(SearchSession(anchor: nil, incognito: false))
    model.isIncognito = true
    #expect(model.showsPrivatePage)
  }

  @Test(arguments: [false, true])
  func `Browse for Me over a private tab follows its own mode`(incognito: Bool) {
    let model = model(on: "private")
    handOverToBrowseForMe(model, incognito: incognito)
    #expect(model.showsPrivatePage == incognito)
  }

  @Test func `the regular side of Tabs over a private tab does not show it`() {
    let model = model(on: "private")
    model.send(.openDeck)
    model.deckShowsIncognito = { false }
    #expect(!model.showsPrivatePage)
    model.deckShowsIncognito = { true }
    #expect(model.showsPrivatePage)
    model.isIncognito = false
    #expect(!model.showsPrivatePage)
  }

  @Test(arguments: [("regular", true), ("private", false)])
  func `a page opened from Browse for Me keeps the mode of its search`(tab: String, incognito: Bool) throws {
    let model = model(on: tab)
    handOverToBrowseForMe(model, incognito: incognito)
    #expect(model.shell.search == nil)
    #expect(model.shell.cover == .browseForMe)
    #expect(model.isIncognito == incognito)
    model.send(.dismissCover)
    model.openPage(try page(), isPrivate: incognito)
    model.send(.coverDismissed)
    #expect(model.isIncognito == incognito)
  }

  @Test(arguments: [("regular", true), ("private", false)])
  func `closing Browse for Me without opening a page goes back to the mode you were in`(tab: String, incognito: Bool) {
    let model = model(on: tab)
    handOverToBrowseForMe(model, incognito: incognito)
    model.send(.dismissCover)
    #expect(model.isIncognito == !incognito)
  }

  @Test(arguments: [Surface.browsing, .deck])
  func `an Incognito Browse for Me over a regular page or deck stays hidden in the app switcher`(surface: Surface) {
    let model = model(on: "regular")
    if surface == .deck { model.send(.openDeck) }
    #expect(model.shell.surface == surface)
    handOverToBrowseForMe(model, incognito: true)
    #expect(model.hidesPrivateContent(in: .inactive))
    model.send(.dismissCover)
    #expect(!model.isIncognito)
    #expect(model.hidesPrivateContent(in: .inactive))
    model.send(.coverDismissed)
    #expect(!model.hidesPrivateContent(in: .inactive))
  }

  @Test func `a plain search link over the deck's Incognito side keeps it hidden and gives Incognito back`() throws {
    let model = model(on: "regular")
    model.send(.openDeck)
    model.isIncognito = true
    model.receive(url: try #require(URL(string: "ardiarust://search")))
    #expect(model.shell.search == SearchSession(anchor: nil, incognito: false))
    #expect(!model.isIncognito)
    #expect(!model.isShowingPrivate)
    #expect(model.hidesPrivateContent(in: .inactive))
    model.send(.closeSearch)
    #expect(model.isIncognito)
  }

  @Test(arguments: [
    "ardiarust://search", "ardiarust://voice", "ardiarust://voice?sig=secret",
    "ardiarust://search?q=swift&sig=secret", "ardiarust://tab/regular?sig=secret",
  ])
  func `a search link keeps the Incognito Browse for Me it closes hidden`(text: String) throws {
    let model = model(on: "regular")
    handOverToBrowseForMe(model, incognito: true)
    model.receive(url: try #require(URL(string: text)))
    #expect(!model.isIncognito)
    #expect(model.shell.cover == nil)
    #expect(model.hidesPrivateContent(in: .inactive))
    model.send(.coverDismissed)
    #expect(!model.hidesPrivateContent(in: .inactive))
  }

  @Test func `a plain search link keeps a search that was switched to regular`() throws {
    let model = model(on: "regular")
    model.openSearch(SearchSession(anchor: nil, incognito: true))
    model.isIncognito = false
    let epoch = model.searchEpoch
    model.receive(url: try #require(URL(string: "ardiarust://search")))
    #expect(model.searchEpoch == epoch)
    #expect(!model.isSearchClosing)
    #expect(model.shell.search?.incognito == false)
  }

  @Test(arguments: [false, true])
  func `a plain search link replaces an Incognito search a view opened itself`(askedAgainWhileFolding: Bool) throws {
    let model = model(on: "regular")
    let session = SearchSession(anchor: nil, incognito: true)
    model.send(.openSearch(session))
    if askedAgainWhileFolding {
      model.isIncognito = false
      _ = model.beginSearchClose()
      model.send(.openSearch(session))
    }
    #expect(model.isIncognito)
    let epoch = model.searchEpoch
    model.receive(url: try #require(URL(string: "ardiarust://search")))
    #expect(model.searchEpoch != epoch)
    #expect(model.shell.search == SearchSession(anchor: nil, incognito: false))
    #expect(!model.isIncognito)
    model.send(.closeSearch)
    #expect(!model.isIncognito)
  }

  @Test(arguments: [false, true])
  func `a plain search link replaces a regular search that was switched to Incognito`(folding: Bool) throws {
    let model = model(on: "regular")
    model.openSearch(SearchSession(anchor: nil, incognito: false))
    model.isIncognito = true
    let epoch = folding ? model.beginSearchClose() : model.searchEpoch
    let requests = model.searchResumeRequests
    model.receive(url: try #require(URL(string: "ardiarust://search")))
    #expect(model.searchEpoch != epoch)
    #expect(model.searchResumeRequests == requests)
    #expect(!model.isSearchClosing)
    #expect(!model.isIncognito)
    model.finishSearchClose(epoch)
    #expect(model.shell.search == SearchSession(anchor: nil, incognito: false))
  }

  @Test func `a regular Browse for Me stays visible in the app switcher`() {
    let model = model(on: "regular")
    handOverToBrowseForMe(model, incognito: false)
    #expect(!model.hidesPrivateContent(in: .inactive))
    model.send(.dismissCover)
    #expect(!model.hidesPrivateContent(in: .inactive))
  }

  @Test func `Voice Search from the Home Screen gives the mode back when it closes or hands over`() throws {
    let model = model(on: "private")
    #expect(model.isIncognito)
    let voice = try #require(URL(string: "ardiarust://voice?sig=secret"))
    model.receive(url: voice)
    #expect(model.shell.cover == .voiceSearch)
    #expect(!model.isIncognito)
    model.send(.presentCover(.browseForMe))
    model.send(.coverDismissed)
    #expect(model.shell.cover == .browseForMe)
    #expect(!model.isIncognito)
    model.send(.dismissCover)
    #expect(model.isIncognito)
  }

  @Test(arguments: [("regular", false), ("private", true)])
  func `launch search opens in the page's mode and gives it back after the other mode is asked for`(tab: String, incognito: Bool) {
    let model = model(on: tab)
    model.scenePhaseChanged(.active)
    model.openSearchOnLaunch()
    #expect(model.shell.search == SearchSession(anchor: nil, incognito: incognito))
    model.openSearch(SearchSession(anchor: nil, incognito: !incognito))
    #expect(model.isIncognito == !incognito)
    model.send(.closeSearch)
    #expect(model.isIncognito == incognito)
  }

  @Test(arguments: [("regular", false), ("private", true)])
  func `Voice Search that closes launch search gives the page's mode back`(tab: String, incognito: Bool) throws {
    let model = model(on: tab)
    model.scenePhaseChanged(.active)
    model.openSearchOnLaunch()
    #expect(model.shell.search != nil)
    model.receive(url: try #require(URL(string: "ardiarust://voice?sig=secret")))
    #expect(model.shell.search == nil)
    #expect(model.shell.cover == .voiceSearch)
    #expect(!model.isIncognito)
    model.send(.dismissCover)
    #expect(model.isIncognito == incognito)
  }

  @Test func `a sheet that replaces Voice Search gives the mode back`() throws {
    let model = model(on: "private")
    model.receive(url: try #require(URL(string: "ardiarust://voice?sig=secret")))
    #expect(!model.isIncognito)
    model.receive(url: try #require(URL(string: "ardiarust://downloads")))
    model.send(.coverDismissed)
    #expect(model.shell.sheet == .library(.downloads))
    #expect(model.isIncognito)
  }

  @Test(arguments: [("regular", false), ("private", true)])
  func `leaving the deck without picking a tab follows the page`(tab: String, incognito: Bool) {
    let model = model(on: tab)
    model.send(.openDeck)
    model.isIncognito = !incognito
    model.send(.closeDeck(selectedHasPage: true))
    #expect(model.shell.surface == .browsing)
    #expect(model.isIncognito == incognito)
  }

  @Test(arguments: Surface.allCases, [ShellEvent.dismissAll, .dismissForNavigation])
  func `only navigation restores the mode under a dismissed search or cover`(surface: Surface, event: ShellEvent) {
    for original in [false, true] {
      for search in [false, true] {
        for choice in [false, true] {
          for cover in [nil, CoverRoute.voiceSearch, .browseForMe] {
            let model = surface == .start ? AppModel(core: PreviewCoreServices()) : model(on: original ? "private" : "regular")
            if surface == .deck { model.send(.openDeck) }
            model.isIncognito = original
            model.openSearch(SearchSession(anchor: nil, incognito: search))
            model.isIncognito = choice
            if let cover { model.handOverSearch(to: cover) }
            model.send(event)
            let expected = event == .dismissForNavigation && surface != .start ? original : choice
            #expect(model.isIncognito == expected)
            #expect(model.shell.surface == surface)
            #expect(!model.shell.isDetour)
            #expect(model.modeBeforeDetour == nil)
          }
        }
      }
    }
  }

  @Test(
    arguments: ["regular", "private"],
    ["https://linked.example/", "ardiarust://search?q=swift&sig=secret", "ardiarust://tab/regular?sig=secret", "ardiarust://tab/private?sig=secret"])
  func `a link that fails to open during a search goes back to the page's mode`(tab: String, link: String) async throws {
    let model = model(on: tab)
    let incognito = model.isIncognito
    #expect(incognito == (tab == "private"))
    model.openSearch(SearchSession(anchor: nil, incognito: !incognito))
    #expect(model.isIncognito != incognito)
    await core.close()
    model.receive(url: try #require(URL(string: link)))
    #expect(model.shell.search == nil)
    #expect(model.selectedTab?.id == tab)
    #expect(model.isIncognito == incognito)
  }

  @Test func `picking the page you're on from an Incognito search leaves Incognito`() {
    let model = model(on: "regular")
    model.openSearch(SearchSession(anchor: nil, incognito: true))
    model.selectTab(id: "regular")
    #expect(!model.isIncognito)
  }

  @Test func `a search that finishes closing under Voice Search leaves its mode alone`() throws {
    let model = model(on: "private")
    model.openSearch(SearchSession(anchor: nil, incognito: true))
    let closing = model.beginSearchClose()
    model.receive(url: try #require(URL(string: "ardiarust://voice?sig=secret")))
    model.finishSearchClose(closing)
    #expect(model.shell.search == nil)
    #expect(model.shell.cover == .voiceSearch)
    #expect(!model.isIncognito)
    model.send(.dismissCover)
    #expect(model.isIncognito)
  }

  @Test(arguments: [("regular", "private", true), ("private", "regular", false)])
  func `switching to a tab from a search in the other mode follows the tab`(tab: String, target: String, incognito: Bool) {
    let model = model(on: tab)
    model.openSearch(SearchSession(anchor: nil, incognito: !incognito))
    model.selectTab(id: target)
    #expect(model.isIncognito == incognito)
  }

  @Test(arguments: [true, false])
  func `a page opened in the other mode from a search result sets that mode`(incognito: Bool) throws {
    let model = model(on: "regular")
    model.openSearch(SearchSession(anchor: nil, incognito: !incognito))
    model.openPage(try page(), isPrivate: incognito)
    #expect(model.isIncognito == incognito)
  }

  @Test(arguments: [true, false])
  func `closing the last Incognito tab onto a regular page leaves Incognito`(throughTheModel: Bool) throws {
    let model = model(on: "private")
    #expect(model.isIncognito)
    _ = try core.apply(.select(id: "regular"), nowMs: 3)
    if throughTheModel {
      model.closeTab(id: "private")
    } else {
      _ = try core.apply(.close(id: "private"), nowMs: 4)
      model.refreshTabs()
    }
    #expect(model.selectedTab?.id == "regular")
    #expect(!model.isIncognito)
  }

  @Test func `cancelling a search after its page closed goes back to the mode of the page now shown`() throws {
    let model = model(on: "private")
    model.openSearch(SearchSession(anchor: nil, incognito: true))
    _ = try core.apply(.select(id: "regular"), nowMs: 3)
    model.closeTab(id: "private")
    #expect(model.isIncognito)
    model.send(.closeSearch)
    #expect(!model.isIncognito)
  }

  @Test(arguments: [true, false])
  func `a link opened in the background keeps the mode you chose`(incognito: Bool) throws {
    let model = model(on: "regular")
    model.isIncognito = incognito
    model.openPageInBackground(try page(), isPrivate: false)
    #expect(model.selectedTab?.id == "regular")
    #expect(model.tabs.tabs.contains { $0.url == "https://source.example/" })
    #expect(model.isIncognito == incognito)
  }

  @Test func `a cancelled search on the start page keeps the mode it was opened in`() {
    let model = AppModel(core: PreviewCoreServices(), toastClock: ManualClock())
    #expect(model.shell.surface == .start)
    model.openSearch(SearchSession(anchor: nil, incognito: true))
    model.send(.closeSearch)
    #expect(model.isIncognito)
  }

  @Test func `a plain search link replaces an Incognito search after the page under it closed`() throws {
    let model = model(on: "regular")
    model.openPage(try page())
    let closing = try #require(model.selectedTab)
    model.openSearch(SearchSession(anchor: nil, incognito: true))
    _ = try core.apply(.select(id: "regular"), nowMs: 3)
    model.closeTab(id: closing.id)
    let selected = try #require(model.selectedTab)
    #expect(selected.id == "regular")
    model.followMode(of: selected)
    #expect(model.isIncognito)
    let epoch = model.searchEpoch
    model.receive(url: try #require(URL(string: "ardiarust://search")))
    #expect(model.searchEpoch == epoch + 1)
    #expect(model.shell.search == SearchSession(anchor: nil, incognito: false))
    #expect(!model.isIncognito)
    model.send(.closeSearch)
    #expect(!model.isIncognito)
  }
}
