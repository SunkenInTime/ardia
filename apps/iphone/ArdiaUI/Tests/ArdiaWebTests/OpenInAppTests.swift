#if canImport(UIKit) && canImport(WebKit)
import ArdiaShell
import ArdiaTestSupport
import Foundation
import Testing
@testable import ArdiaWeb

@MainActor @Suite struct OpenInAppTests {
  private func makeHarness(url: String) -> (AppModel, WebSession, WebTab, URL) {
    let directory = FileManager.default.temporaryDirectory.appending(path: "open-in-app-\(UUID().uuidString)", directoryHint: .isDirectory)
    let tab = CoreTab(id: "tab-1", url: url, title: "Example", isPrivate: false, lastActiveMs: 1)
    let core = PreviewCoreServices(tabs: [tab], selectedId: tab.id)
    let model = AppModel(core: core)
    let session = WebSession(
      snapshots: TabSnapshotStore(directory: directory),
      downloads: DownloadCenter(directory: directory),
      sessions: SessionStateStore(directory: directory))
    session.attach(model)
    let webTab = session.tab(for: tab)
    return (model, session, webTab, directory)
  }

  @Test func `shows a toast when no installed app handles the link and no store link exists`() async throws {
    let (model, session, webTab, directory) = makeHarness(url: "https://example.com/article")
    defer { try? FileManager.default.removeItem(at: directory) }
    var attempted: [URL] = []
    session.openUniversalLink = { url in
      attempted.append(url)
      return false
    }
    await webTab.openInAppNow()
    #expect(attempted == [try #require(URL(string: "https://example.com/article"))])
    #expect(model.toasts.current?.key == "no-app")
    #expect(webTab.state.requests.isEmpty)
  }

  @Test func `asks to open the App Store when universal link fails and the page advertises an app`() async throws {
    let (model, session, webTab, directory) = makeHarness(url: "https://www.youtube.com/watch?v=1")
    defer { try? FileManager.default.removeItem(at: directory) }
    let page = try #require(URL(string: "https://www.youtube.com/watch?v=1"))
    let app = try #require(PageApp(meta: "app-id=544007664", page: page))
    webTab.state.app = app
    session.openUniversalLink = { _ in false }
    await webTab.openInAppNow()
    #expect(model.toasts.current == nil)
    #expect(webTab.state.requests.count == 1)
  }

  @Test func `shows neither a toast nor a prompt when the universal link opens`() async {
    let (model, session, webTab, directory) = makeHarness(url: "https://example.com/app")
    defer { try? FileManager.default.removeItem(at: directory) }
    session.openUniversalLink = { _ in true }
    await webTab.openInAppNow()
    #expect(model.toasts.current == nil)
    #expect(webTab.state.requests.isEmpty)
  }

  @Test func `falls back to the selected tab URL when no live web tab exists yet`() async throws {
    let directory = FileManager.default.temporaryDirectory.appending(path: "open-in-app-unloaded-\(UUID().uuidString)", directoryHint: .isDirectory)
    defer { try? FileManager.default.removeItem(at: directory) }
    let tab = CoreTab(id: "tab-1", url: "https://example.com/unloaded", title: "Example", isPrivate: false, lastActiveMs: 1)
    let core = PreviewCoreServices(tabs: [tab], selectedId: tab.id)
    let model = AppModel(core: core)
    let session = WebSession(
      snapshots: TabSnapshotStore(directory: directory),
      downloads: DownloadCenter(directory: directory),
      sessions: SessionStateStore(directory: directory))
    session.attach(model)
    var attempted: [URL] = []
    session.openUniversalLink = { url in
      attempted.append(url)
      return false
    }
    await session.openInAppNow()
    #expect(attempted == [try #require(URL(string: "https://example.com/unloaded"))])
    #expect(model.toasts.current?.key == "no-app")
  }
}
#endif
