import ArdiaCoreKit
import Foundation

nonisolated struct SavedDownloads {
  private let names: Set<String>
  private let namesByCleanName: [String: [String]]
  private let directory: URL?

  init(directory: URL?) {
    let found = directory.flatMap { try? FileManager.default.contentsOfDirectory(atPath: $0.path(percentEncoded: false)) } ?? []
    self.directory = directory
    names = Set(found)
    namesByCleanName = Dictionary(grouping: found) { cleanFileName(name: $0) }
  }

  func file(of record: DownloadRecord) -> URL? {
    if names.contains(record.fileName) { return directory?.appending(path: record.fileName) }
    let alike = (namesByCleanName[record.fileName] ?? []).compactMap { directory?.appending(path: $0) }
    let fitting = alike.filter { Self.isFile($0, from: record) }
    return fitting.count == 1 ? fitting[0] : nil
  }

  private static func isFile(_ file: URL, from record: DownloadRecord) -> Bool {
    guard let finished = record.finishedMs,
      let created = try? file.resourceValues(forKeys: [.creationDateKey]).creationDate?.unixMilliseconds
    else { return false }
    return created >= record.startedMs - 1000 && created <= finished + 1000
  }
}
