import ArdiaCoreKit
import ArdiaLibrary
import ArdiaWeb
import Foundation
import Testing

@testable import ArdiaRuntime

@Suite struct SavedDownloadsTests {
  private struct Saved {
    let name: String
    var createdAt: TimeInterval = 105
  }

  private static func row(
    _ name: String, id: String = "a", from started: Int64, to finished: Int64, state: MobileDownloadState = .finished
  ) -> DownloadRecord {
    DownloadRecord(
      id: id, sourceUrl: "", fileName: cleanFileName(name: name), mimeType: nil, expectedBytes: 3, receivedBytes: 3, state: state,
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
      try Data(count: 7).write(to: path)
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

  @Test func anotherFileNeverOpensInstead() throws {
    #expect(try listed([Saved(name: "tax  report.pdf", createdAt: 500)], recordedAs: "tax report.pdf") == nil)
    #expect(try listed([Saved(name: "tax  report.pdf", createdAt: 50)], recordedAs: "tax report.pdf") == nil)
    #expect(try listed([Saved(name: "tax  report.pdf"), Saved(name: "tax   report.pdf")], recordedAs: "tax report.pdf") == nil)
    #expect(try listed([Saved(name: "other.txt")], recordedAs: "tax report.pdf") == nil)
  }
}
