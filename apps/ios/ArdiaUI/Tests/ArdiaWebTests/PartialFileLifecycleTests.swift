#if canImport(WebKit)
import Foundation
import Testing
import WebKit
@testable import ArdiaWeb

@Suite struct PartialFileLifecycleTests {
  enum Act: Hashable {
    case decide(Int), create(Int), cancel(Int), complete(Int), fail(Int), failCancelled(Int), lateFail(Int), finish(Int)
    case removePrivate, forgetPrivate
  }

  enum Phase { case fresh, decided, created, finished, failed, cancelled }

  struct Sim {
    var phases: [Phase]
    var completionPending: [Bool]
    var lateUsed: [Bool]
    var exists: [Bool]
    var occupied: [Bool]
    var globalUsed = false
    let privateGroup: Bool

    init(privateGroup: Bool) {
      self.privateGroup = privateGroup
      phases = [.fresh, .fresh]
      completionPending = [false, false]
      lateUsed = [false, false]
      exists = [false, false]
      occupied = [false, false]
    }

    var enabled: [Act] {
      var acts: [Act] = []
      for i in 0..<2 {
        switch phases[i] {
        case .fresh: acts += [.decide(i), .cancel(i)]
        case .decided: acts += [.create(i), .cancel(i), .fail(i)] + (privateGroup ? [] : [.failCancelled(i)])
        case .created: acts += [.cancel(i), .fail(i), .finish(i)] + (privateGroup ? [] : [.failCancelled(i)])
        case .cancelled: if !lateUsed[i], !privateGroup { acts.append(.lateFail(i)) }
        case .finished, .failed: break
        }
        if completionPending[i] { acts.append(.complete(i)) }
      }
      if privateGroup, !globalUsed { acts += [.removePrivate, .forgetPrivate] }
      return acts
    }

    var quiescent: Bool { enabled.isEmpty }

    mutating func apply(_ act: Act) {
      switch act {
      case .decide(let i): phases[i] = .decided; occupied[i] = true
      case .create(let i): phases[i] = .created; exists[i] = true
      case .cancel(let i):
        phases[i] = .cancelled
        completionPending[i] = true
      case .complete(let i):
        completionPending[i] = false
        exists[i] = false
        occupied[i] = false
      case .fail(let i), .failCancelled(let i):
        phases[i] = .failed
        exists[i] = false
        occupied[i] = false
      case .lateFail(let i): lateUsed[i] = true
      case .finish(let i): phases[i] = .finished
      case .removePrivate, .forgetPrivate:
        globalUsed = true
        for i in 0..<2 {
          switch phases[i] {
          case .fresh, .decided, .created:
            phases[i] = .cancelled
            completionPending[i] = true
            if act == .forgetPrivate { exists[i] = false }
          case .finished:
            exists[i] = false
            occupied[i] = false
          case .failed, .cancelled:
            if act == .forgetPrivate { exists[i] = false }
          }
        }
      }
    }
  }

  static func sequences(_ sim: Sim, _ prefix: [Act], into all: inout [[Act]]) {
    let next = sim.enabled
    if next.isEmpty {
      all.append(prefix)
      return
    }
    for act in next {
      var after = sim
      after.apply(act)
      sequences(after, prefix + [act], into: &all)
    }
  }

  static func files(under roots: [URL]) -> Set<UInt8> {
    var found: Set<UInt8> = []
    for root in roots {
      guard let walker = FileManager.default.enumerator(at: root, includingPropertiesForKeys: [.isRegularFileKey]) else { continue }
      for case let url as URL in walker {
        if let data = try? Data(contentsOf: url), data.count == 1 { found.insert(data[0]) }
      }
    }
    return found
  }

  @MainActor static func run(_ sequence: [Act], privateGroup: Bool, downloads: [WKDownload], source: URL, folder: URL) async throws {
    let name = privateGroup ? "p.bin" : "a.bin"
    let normal = folder.appending(path: "Downloads", directoryHint: .isDirectory)
    let privateRoot = folder.appending(path: "Private", directoryHint: .isDirectory)
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: folder) }
    let center = DownloadCenter(directory: normal, privateRoot: privateRoot)
    var completions: [Int: [@MainActor @Sendable () -> Void]] = [:]
    var stopping: [ObjectIdentifier: Int] = [:]
    center.stopDownload = { download, done in completions[stopping[ObjectIdentifier(download)] ?? -1, default: []].append(done) }
    var ids: [UUID] = []
    for (index, download) in downloads.enumerated() {
      center.track(download, isPrivate: privateGroup)
      download.delegate = nil
      stopping[ObjectIdentifier(download)] = index
      ids.append(try #require(center.items.last?.id))
    }
    var sim = Sim(privateGroup: privateGroup)
    var paths: [URL?] = [nil, nil]
    let response = URLResponse(url: source, mimeType: "application/octet-stream", expectedContentLength: 1, textEncodingName: nil)
    for (step, act) in sequence.enumerated() {
      let label = "step \(step) \(act) of \(sequence)"
      switch act {
      case .decide(let i):
        paths[i] = await center.download(downloads[i], decideDestinationUsing: response, suggestedFilename: name)
        let path = try #require(paths[i], Comment(rawValue: label))
        for j in 0..<2 where j != i && sim.occupied[j] { #expect(paths[j] != path, Comment(rawValue: "shared path \(label)")) }
      case .create(let i):
        try Data([UInt8(i)]).write(to: try #require(paths[i]))
      case .cancel(let i):
        center.cancel(ids[i])
      case .complete(let i):
        guard !(completions[i] ?? []).isEmpty else { Issue.record("no completion \(label)"); return }
        completions[i]!.removeFirst()()
      case .fail(let i):
        center.download(downloads[i], didFailWithError: URLError(.networkConnectionLost), resumeData: nil)
      case .failCancelled(let i), .lateFail(let i):
        center.download(downloads[i], didFailWithError: URLError(.cancelled), resumeData: nil)
      case .finish(let i):
        center.downloadDidFinish(downloads[i])
      case .removePrivate:
        center.removePrivate(ids: ids.map { $0.uuidString })
      case .forgetPrivate:
        center.forgetPrivate()
      }
      sim.apply(act)
      let expected = Set((0..<2).filter { sim.exists[$0] }.map { UInt8($0) })
      #expect(Self.files(under: [normal, privateRoot]) == expected, Comment(rawValue: "files \(label)"))
      for i in 0..<2 where sim.occupied[i] && sim.phases[i] != .finished {
        if let path = paths[i] {
          #expect(center.destination(for: name, isPrivate: privateGroup) != path, Comment(rawValue: "path \(i) free too early \(label)"))
        }
      }
      if case .complete = act { #expect(center.partialFiles.count <= 1) }
    }
    #expect(center.partialFiles.isEmpty, Comment(rawValue: "entry left in \(sequence)"))
    for i in 0..<2 {
      switch sim.phases[i] {
      case .finished: break
      case .failed, .cancelled: #expect(!sim.exists[i])
      default: Issue.record("not finished \(sequence)")
      }
    }
  }

  @MainActor static func downloads(_ source: URL) async -> [WKDownload] {
    var made: [WKDownload] = []
    for _ in 0..<2 { made.append(await WKWebView().startDownload(using: URLRequest(url: source))) }
    return made
  }

  @Test(arguments: [false, true])
  @MainActor func `every valid order of a pair of same-name downloads keeps each partial file until its own cleanup`(privateGroup: Bool) async throws {
    let base = FileManager.default.temporaryDirectory.appending(path: "ardia-lifecycle-\(UUID().uuidString)", directoryHint: .isDirectory)
    try FileManager.default.createDirectory(at: base, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: base) }
    let source = base.appending(path: "source.bin")
    try Data(count: 64).write(to: source)
    let downloads = await Self.downloads(source)
    var all: [[Act]] = []
    Self.sequences(Sim(privateGroup: privateGroup), [], into: &all)
    for (index, sequence) in all.enumerated() {
      try await Self.run(sequence, privateGroup: privateGroup, downloads: downloads, source: source, folder: base.appending(path: "run-\(index % 2)", directoryHint: .isDirectory))
      await Task.yield()
    }
    #expect(all.count == (privateGroup ? 3_024 : 5_128))
  }
}
#endif
