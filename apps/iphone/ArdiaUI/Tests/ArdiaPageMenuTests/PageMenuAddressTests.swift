import ArdiaShell
import Testing
@testable import ArdiaPageMenu

struct PageMenuAddressTests {
  @Test func `editing the address from the page menu shows it in letters`() {
    let stored = "https://xn--blbr-roah.dk/"
    let tab = CoreTab(id: "t1", url: stored, title: "", isPrivate: false, lastActiveMs: 1)
    let model = AppModel(core: PreviewCoreServices(tabs: [tab], selectedId: "t1", readableUrls: [stored: "https://blåbær.dk/"]))
    model.selectTab(id: "t1")
    ShellPageMenuSource(model: model).perform(.editAddress)
    #expect(model.shell.search?.query == "https://blåbær.dk/")
  }
}
