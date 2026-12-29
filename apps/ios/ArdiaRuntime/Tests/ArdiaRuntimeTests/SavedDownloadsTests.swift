import ArdiaCoreKit
import ArdiaLibrary
import Foundation
import Testing
import WebKit

@testable import ArdiaRuntime
@testable import ArdiaWeb

@Suite struct SavedDownloadsTests {
  private struct Saved {
    let name: String
    var createdAt: TimeInterval = 105
    var bytes = 7
  }

  private static func row(
    _ name: String, id: String = "a", from started: Int64, to finished: Int64, bytes: Int64 = 3, state: MobileDownloadState = .finished
  ) -> DownloadRecord {
    DownloadRecord(
      id: id, sourceUrl: "", fileName: cleanFileName(name: name), mimeType: nil, expectedBytes: bytes, receivedBytes: bytes, state: state,
      failure: nil, startedMs: started * 1000, finishedMs: finished * 1000)
  }

  private func listed(
    _ files: [Saved], recordedAs name: String, from started: Int64 = 100, to finished: Int64 = 110, state: MobileDownloadState = .finished
  ) throws -> String? {
    try opened(files, rows: [Self.row(name, from: started, to: finished, state: state)]).first ?? nil
  }

  private func opened(_ files: [Saved], rows: [DownloadRecord]) throws -> [String?] {
    let directory = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString, directoryHint: .isDirectory)
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: directory) }
    for file in files {
      let path = directory.appending(path: file.name)
      try Data(count: file.bytes).write(to: path)
      try FileManager.default.setAttributes([.creationDate: Date(timeIntervalSince1970: file.createdAt)], ofItemAtPath: path.path(percentEncoded: false))
    }
    return LiveLibrarySource.items(rows, savedIn: directory).map { $0.fileURL?.lastPathComponent }
  }

  @Test func everyFinishedDownloadHasItsFile() throws {
    let thumbs = String(repeating: "\u{1F44D}\u{1F3FD}", count: 25) + ".txt"
    let accents = String(repeating: "e\u{0301}", count: 70) + ".txt"
    for raw in ["plain.pdf", "two  spaces.txt", "a \u{00A0}b.txt", thumbs, accents] {
      let name = DownloadName.clean(raw)
      #expect(try listed([Saved(name: name), Saved(name: "other.txt")], recordedAs: name) == name)
    }
  }

  @Test func theFileThatHasTheNameWins() throws {
    #expect(try listed([Saved(name: "a  b.txt"), Saved(name: "a b.txt", createdAt: 900)], recordedAs: "a b.txt") == "a b.txt")
    #expect(try listed([Saved(name: "a b.txt")], recordedAs: "a b.txt", state: .failed) == nil)
  }

  @Test func filesWhoseNamesTidyToTheSameEachBelongToTheirOwnRow() throws {
    let files = [Saved(name: "a  b.txt"), Saved(name: "a   b.txt", createdAt: 205)]
    #expect(try listed(files, recordedAs: "a b.txt") == "a  b.txt")
    #expect(try listed(files, recordedAs: "a b.txt", from: 200, to: 210) == "a   b.txt")
  }

  @Test func aDeletedDownloadsRowDoesNotOpenANewerFileWithItsName() throws {
    let rows = [Self.row("report.pdf", id: "new", from: 500, to: 510), Self.row("report.pdf", id: "old", from: 100, to: 110)]
    #expect(try opened([Saved(name: "report.pdf", createdAt: 505)], rows: rows) == ["report.pdf", nil])
    #expect(try opened([Saved(name: "report.pdf", createdAt: 9_000)], rows: rows) == ["report.pdf", "report.pdf"], "restored files still open")
    let next = [Self.row("report.pdf", id: "new", from: 111, to: 115), rows[1]]
    #expect(try opened([Saved(name: "report.pdf", createdAt: 110.5)], rows: next) == ["report.pdf", nil], "one right after the other")
    let failed = [Self.row("report.pdf", id: "new", from: 500, to: 510, state: .failed), rows[1]]
    #expect(try opened([Saved(name: "report.pdf", createdAt: 505)], rows: failed) == [nil, "report.pdf"])
  }

  @Test func aRestoredFileOpensFromTheRowThatHasItsSize() throws {
    let rows = [
      Self.row("report.pdf", id: "new", from: 500, to: 510, bytes: 9), Self.row("report.pdf", id: "old", from: 100, to: 110, bytes: 7),
    ]
    for createdAt in [105.0, 505, 9_000] {
      #expect(try opened([Saved(name: "report.pdf", createdAt: createdAt, bytes: 7)], rows: rows) == [nil, "report.pdf"])
      #expect(try opened([Saved(name: "report.pdf", createdAt: createdAt, bytes: 9)], rows: rows) == ["report.pdf", nil])
    }
    #expect(try opened([Saved(name: "report.pdf", createdAt: 505, bytes: 8)], rows: rows) == ["report.pdf", nil], "an edited file")
    let spaced = [Self.row("a b.txt", id: "new", from: 500, to: 510, bytes: 9), Self.row("a b.txt", id: "old", from: 100, to: 110, bytes: 7)]
    #expect(try opened([Saved(name: "a  b.txt", createdAt: 505, bytes: 7)], rows: spaced) == [nil, "a  b.txt"], "a name that is tidied")
    let same = [Saved(name: "a  b.txt", bytes: 7), Saved(name: "a   b.txt", createdAt: 900, bytes: 7)]
    #expect(try opened(same, rows: [spaced[1]]) == ["a  b.txt"], "two files with its size")
  }

  @MainActor @Test(arguments: [-1, 5, 900]) func aFinishedDownloadIsSavedWithTheSizeOfItsFile(announced: Int) async throws {
    let folder = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString, directoryHint: .isDirectory)
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: folder) }
    let source = folder.appending(path: "report.pdf")
    try Data(count: 5).write(to: source)
    let center = DownloadCenter(directory: folder.appending(path: "Downloads", directoryHint: .isDirectory), privateRoot: nil)
    let window = try PageWindow()
    defer { window.close() }
    let download = try await window.show(WKWebView()).startDownload(using: URLRequest(url: source))
    center.track(download, isPrivate: false)
    download.delegate = nil
    let response = URLResponse(url: source, mimeType: "application/pdf", expectedContentLength: announced, textEncodingName: nil)
    let target = try #require(await center.download(download, decideDestinationUsing: response, suggestedFilename: "report.pdf"))
    try Data(count: 5).write(to: target)
    center.downloadDidFinish(download)
    let item = try #require(center.items.first)
    let record = try #require(DownloadRecorder(runtime: CoreRuntime(), forwardingTo: nil).record(for: item))
    #expect(record.state == .finished)
    #expect(record.receivedBytes == 5)
    #expect(record.expectedBytes == 5)
  }

  @Test func anotherFileNeverOpensInstead() throws {
    #expect(try listed([Saved(name: "tax  report.pdf", createdAt: 500)], recordedAs: "tax report.pdf") == nil)
    #expect(try listed([Saved(name: "tax  report.pdf", createdAt: 50)], recordedAs: "tax report.pdf") == nil)
    #expect(try listed([Saved(name: "tax  report.pdf"), Saved(name: "tax   report.pdf")], recordedAs: "tax report.pdf") == nil)
    #expect(try listed([Saved(name: "other.txt")], recordedAs: "tax report.pdf") == nil)
  }
}
