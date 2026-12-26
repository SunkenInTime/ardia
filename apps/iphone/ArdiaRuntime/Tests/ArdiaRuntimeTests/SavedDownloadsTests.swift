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

  private func listed(
    _ files: [Saved], recordedAs name: String, from started: Int64 = 100, to finished: Int64 = 110, state: MobileDownloadState = .finished
  ) throws -> String? {
    let directory = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString, directoryHint: .isDirectory)
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: directory) }
    for file in files {
      let path = directory.appending(path: file.name)
      try Data(count: 7).write(to: path)
      try FileManager.default.setAttributes([.creationDate: Date(timeIntervalSince1970: file.createdAt)], ofItemAtPath: path.path(percentEncoded: false))
    }
    let record = DownloadRecord(
      id: "a", sourceUrl: "", fileName: cleanFileName(name: name), mimeType: nil, expectedBytes: 3, receivedBytes: 3, state: state,
      failure: nil, startedMs: started * 1000, finishedMs: finished * 1000)
    return LiveLibrarySource.items([record], savedIn: directory).first?.fileURL?.lastPathComponent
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

  @Test func anotherFileNeverOpensInstead() throws {
    #expect(try listed([Saved(name: "tax  report.pdf", createdAt: 500)], recordedAs: "tax report.pdf") == nil)
    #expect(try listed([Saved(name: "tax  report.pdf", createdAt: 50)], recordedAs: "tax report.pdf") == nil)
    #expect(try listed([Saved(name: "tax  report.pdf"), Saved(name: "tax   report.pdf")], recordedAs: "tax report.pdf") == nil)
    #expect(try listed([Saved(name: "other.txt")], recordedAs: "tax report.pdf") == nil)
  }
}
