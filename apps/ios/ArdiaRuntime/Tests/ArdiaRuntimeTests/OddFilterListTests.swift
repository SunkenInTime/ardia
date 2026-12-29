import ArdiaShell
import Foundation
import Testing
import WebKit
@testable import ArdiaRuntime
@testable import ArdiaWeb

private final class PageServer: NSObject, WKURLSchemeHandler {
  static let scheme = "ardia-test"
  private(set) var asked: [String] = []

  func webView(_ webView: WKWebView, start task: any WKURLSchemeTask) {
    guard let url = task.request.url, let host = url.host() else { return }
    asked.append(host)
    let isPage = host == "page.example"
    let body = isPage
      ? "<!doctype html><title>page</title><script src=\"\(Self.scheme)://ads.example/x.js\"></script><script src=\"\(Self.scheme)://fine.example/x.js\"></script>"
      : "document.title = 'ran'"
    task.didReceive(URLResponse(url: url, mimeType: isPage ? "text/html" : "text/javascript", expectedContentLength: body.utf8.count, textEncodingName: "utf-8"))
    task.didReceive(Data(body.utf8))
    task.didFinish()
  }

  func webView(_ webView: WKWebView, stop task: any WKURLSchemeTask) {}
}

@Suite("Lists with unusual characters", .serialized, .loadsPages, .timeLimit(.minutes(5)))
struct OddFilterListTests {
  @Test("Lists with unusual characters work beside other lists", arguments: ["/x.js", "/x\u{0}y.js", "/x\u{1}y.js", "/x\u{7F}y.js", "/ü.js"])
  func worksBesideOtherLists(path: String) async throws {
    let scratch = try Scratch()
    defer { scratch.remove() }
    let (runtime, _) = await scratch.openRuntime()
    let lists = [
      CoreFilterList(id: "ads", source: .filters(text: "||ads.example^\n")),
      CoreFilterList(id: "other", source: .filters(text: "||other.example^\n@@||cdn.example\(path)\n")),
    ]
    let source = LiveContentRuleSource(runtime: runtime, bundledDirectory: nil, lists: { lists }, exemptHosts: { [] })
    let blocker = ContentBlocker(source: source)
    let server = PageServer()
    let configuration = WKWebViewConfiguration()
    configuration.websiteDataStore = .nonPersistent()
    configuration.setURLSchemeHandler(server, forURLScheme: PageServer.scheme)
    blocker.prepare(configuration.userContentController, forHost: "page.example", isPrivate: false)
    await blocker.refresh(isPrivate: false)
    #expect(blocker.installedRuleIdentifiers(on: configuration.userContentController).count == 2)

    let window = try PageWindow()
    defer { window.close() }
    let view = try window.show(WKWebView(frame: .zero, configuration: configuration))
    view.load(URLRequest(url: try #require(URL(string: "\(PageServer.scheme)://page.example/"))))
    do {
      try await waitForPage("the page's script", seen: { ", the title is \(view.title ?? "")" }) { view.title == "ran" }
    } catch {
      await runtime.close()
      throw error
    }
    #expect(server.asked.contains("fine.example"))
    #expect(!server.asked.contains("ads.example"))
    await runtime.close()
  }
}
