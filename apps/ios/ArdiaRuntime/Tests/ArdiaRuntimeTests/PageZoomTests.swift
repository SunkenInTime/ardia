@testable import ArdiaWeb
import Foundation
import Testing
import WebKit

@Suite("Page zoom", .serialized, .loadsPages, .timeLimit(.minutes(5)))
struct PageZoomTests {
  @Test("A page that forbids zooming can still be pinched, as in Safari", arguments: ["user-scalable=no", "maximum-scale=1"])
  func pinchWorksWhereThePageForbidsIt(limit: String) async throws {
    let session = WebSession(
      snapshots: TabSnapshotStore(directory: nil), downloads: DownloadCenter(directory: nil), sessions: SessionStateStore(directory: nil))
    let window = try PageWindow()
    defer { window.close() }
    let webView = try window.show(WKWebView(frame: .zero, configuration: session.configuration(isPrivate: true)))
    webView.loadHTMLString(
      "<meta name=viewport content='width=device-width, initial-scale=1, \(limit)'><body style='height:3000px'>Fixed</body>", baseURL: nil)
    while webView.isLoading || webView.scrollView.contentSize.height < 3000 {
      try await Task.sleep(for: .milliseconds(50))
    }
    #expect(webView.scrollView.maximumZoomScale > webView.scrollView.minimumZoomScale)
    #expect(webView.scrollView.pinchGestureRecognizer?.isEnabled == true)
    #expect(webView.scrollView.zoomScale == webView.scrollView.minimumZoomScale)
  }
}
