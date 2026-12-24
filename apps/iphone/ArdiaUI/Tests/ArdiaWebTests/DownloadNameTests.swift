import Foundation
import Testing
@testable import ArdiaWeb

@Suite struct DownloadNameTests {
  @Test func `bidi overrides cannot disguise an extension`() {
    let spoof = "invoice\u{202E}fdp.exe"
    let cleaned = DownloadName.clean(spoof)
    #expect(cleaned == "invoicefdp.exe")
    #expect(!cleaned.unicodeScalars.contains { $0.properties.generalCategory == .format })
  }

  @Test(arguments: ["\u{200E}", "\u{200F}", "\u{2066}", "\u{2069}", "\u{061C}", "\u{FEFF}", "\u{0000}", "\u{001B}", "\u{2028}", "\u{E000}"])
  func `control and format characters are removed`(_ scalar: String) {
    #expect(DownloadName.clean("a" + scalar + "b.txt") == "ab.txt")
  }

  @Test func `path separators and reserved characters cannot escape the folder`() {
    #expect(DownloadName.clean("../../etc/passwd") == "etc-passwd")
    #expect(DownloadName.clean("a\\b:c*d?e\"f<g>h|i.txt") == "a-b-c-d-e-f-g-h-i.txt")
    #expect(DownloadName.clean(".hidden") == "hidden")
    #expect(DownloadName.clean("trailing...") == "trailing")
  }

  @Test func `names are capped at 80 characters and keep their extension`() {
    let long = String(repeating: "a", count: 200) + ".pdf"
    let capped = DownloadName.clean(long)
    #expect(capped.count == DownloadName.longest)
    #expect(capped.hasSuffix(".pdf"))
  }

  @Test func `an implausible extension is not protected by the cap`() {
    let long = String(repeating: "b", count: 100) + "." + String(repeating: "x", count: 40)
    #expect(DownloadName.clean(long).count == DownloadName.longest)
  }

  @Test func `the shown name prefers the suggestion, then the path, then a fallback`() {
    #expect(DownloadName.shown(suggested: "report.pdf", url: URL(string: "https://e.com/x.zip")) == "report.pdf")
    #expect(DownloadName.shown(suggested: "\u{202E}", url: URL(string: "https://e.com/x.zip")) == "x.zip")
    #expect(DownloadName.shown(suggested: nil, url: URL(string: "https://e.com/")) == DownloadName.fallback)
    #expect(DownloadName.shown(suggested: nil, url: URL(string: "data:text/plain,hi")) == DownloadName.fallback)
  }

  @Test func `unique names count up and stay within the cap`() {
    let taken: Set<String> = ["a.txt", "a 2.txt"]
    #expect(DownloadName.unique("a.txt") { taken.contains($0) } == "a 3.txt")
    #expect(DownloadName.unique("b.txt") { taken.contains($0) } == "b.txt")
    let long = String(repeating: "c", count: 76) + ".txt"
    let next = DownloadName.unique(long) { $0 == long }
    #expect(next.count <= DownloadName.longest)
    #expect(next.hasSuffix(" 2.txt"))
  }

  @Test func `attachments in any frame and unshowable main frame responses download`() {
    #expect(ResponseDownload.wanted(canShow: true, isMainFrame: true, disposition: "attachment; filename=a.pdf"))
    #expect(ResponseDownload.wanted(canShow: true, isMainFrame: true, disposition: " Attachment"))
    #expect(ResponseDownload.wanted(canShow: false, isMainFrame: true, disposition: nil))
    #expect(!ResponseDownload.wanted(canShow: true, isMainFrame: true, disposition: "inline"))
    #expect(ResponseDownload.wanted(canShow: true, isMainFrame: false, disposition: "attachment; filename=clip.mp4"))
    #expect(ResponseDownload.wanted(canShow: false, isMainFrame: false, disposition: "attachment"))
    #expect(!ResponseDownload.wanted(canShow: true, isMainFrame: false, disposition: nil))
    #expect(!ResponseDownload.wanted(canShow: false, isMainFrame: false, disposition: nil))
  }

  @Test func `a link preview never loads media, which would play over the menu`() {
    #expect(ResponseDownload.isMedia("video/mp4"))
    #expect(ResponseDownload.isMedia("Audio/MPEG"))
    #expect(ResponseDownload.isMedia("application/vnd.apple.mpegurl"))
    #expect(ResponseDownload.isMedia("application/x-mpegURL"))
    #expect(!ResponseDownload.isMedia("text/html"))
    #expect(!ResponseDownload.isMedia(nil))
  }

  @Test(arguments: [(200, false), (206, false), (403, true), (404, true), (500, true)])
  func `an error page is never saved as the file`(status: Int, refused: Bool) throws {
    let url = try #require(URL(string: "https://e.com/clip.mp4"))
    let response = try #require(HTTPURLResponse(url: url, statusCode: status, httpVersion: nil, headerFields: nil))
    #expect(ResponseDownload.isRefused(response) == refused)
  }

  @Test(arguments: [
    ("https://a.example/page?q=1#top", "https://a.example/file", "https://a.example/page?q=1"),
    ("https://a.example/page?q=1", "https://b.example/file", "https://a.example/"),
    ("https://a.example/page", "http://a.example/file", nil),
    ("http://a.example/page", "https://b.example/file", "http://a.example/"),
    ("https://me:secret@a.example/page", "https://a.example:443/file", "https://a.example/page"),
    ("about:blank", "https://b.example/file", nil),
  ] as [(String, String, String?)])
  func `a linked file is asked for with the page it was on`(page: String, file: String, referrer: String?) throws {
    #expect(DownloadReferrer.value(from: URL(string: page), to: try #require(URL(string: file))) == referrer)
  }
}
