#if canImport(WebKit)
import ArdiaShell
import Foundation
import Testing
#if os(iOS)
import UIKit
#endif
import WebKit
@testable import ArdiaWeb

@Suite struct WalletPassTests {
  @Test(arguments: [
    ("card.pkpass", "application/vnd.apple.pkpass", false, WalletPassKind.single),
    ("card.pkpass", "application/octet-stream", false, WalletPassKind.single),
    ("ticket", "application/vnd.apple.pkpass", true, WalletPassKind.single),
    ("CARD.PKPASS", "application/octet-stream", true, WalletPassKind.single),
    ("bundle.pkpasses", "application/vnd.apple.pkpasses", false, WalletPassKind.bundle),
    ("Order 4.PKPASSES", "application/octet-stream", true, WalletPassKind.bundle),
    ("tickets", "application/vnd.apple.pkpasses", false, WalletPassKind.bundle),
    ("tickets.pkpasses.zip", "application/zip", false, nil),
  ])
  func `a finished download is offered to Wallet only when it is a pass`(
    name: String, mimeType: String, isPrivate: Bool, kind: WalletPassKind?
  ) async throws {
    let folder = FileManager.default.temporaryDirectory.appending(path: "ardia-pass-\(UUID().uuidString)", directoryHint: .isDirectory)
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: folder) }
    let source = folder.appending(path: name)
    try Data(count: 512).write(to: source)
    let alias = folder.appending(path: "alias", directoryHint: .isDirectory)
    try FileManager.default.createSymbolicLink(at: alias, withDestinationURL: folder)
    let center = DownloadCenter(directory: alias.appending(path: "Downloads"), privateRoot: alias.appending(path: "Private"))
    var offered: [WalletQueue.Offer] = []
    var completions = 0
    center.onPublicPassFinished = { completions += 1 }
    center.onPass = {
      offered.append($0)
      return false
    }
    let view = WKWebView()
    #if os(iOS)
    let window = try #require((UIWindow.self as NSObject.Type).init() as? UIWindow)
    window.frame = CGRect(x: 0, y: 0, width: 390, height: 844)
    window.isHidden = false
    defer { window.isHidden = true }
    view.frame = window.bounds
    window.addSubview(view)
    try #require(view.window != nil)
    #endif
    let download = await view.startDownload(using: URLRequest(url: source))
    center.track(download, isPrivate: isPrivate)
    download.delegate = nil
    let response = URLResponse(url: source, mimeType: mimeType, expectedContentLength: 512, textEncodingName: nil)
    let target = try #require(await center.download(download, decideDestinationUsing: response, suggestedFilename: name))
    try Data(count: 512).write(to: target)
    #expect(offered.isEmpty)
    center.downloadDidFinish(download)
    center.downloadDidFinish(download)
    #expect(center.items.first?.walletPass == kind)
    let id = try #require(center.items.first?.id)
    let reopened = try #require(center.finishedFile(for: id))
    #expect(offered == (kind.map { [.init(file: reopened, isPrivate: isPrivate, kind: $0)] } ?? []))
    #expect(completions == 0)
    center.walletDidFinish()
    center.walletDidFinish()
    #expect(completions == (kind?.isSupported == true && !isPrivate ? 1 : 0))
    if kind == .bundle {
      let replacement = target.deletingLastPathComponent().appending(path: "another.pkpasses")
      try FileManager.default.moveItem(at: target, to: replacement)
      try FileManager.default.createSymbolicLink(at: target, withDestinationURL: replacement)
      #expect(center.finishedFile(for: id) == nil)
    }
  }

  private let regular = WalletQueue.Offer(file: URL(filePath: "/card.pkpass"), isPrivate: false)
  private let hidden = WalletQueue.Offer(file: URL(filePath: "/private.pkpass"), isPrivate: true)

  @Test func `a pass waits until Ardia is active and its sheet then stays`() {
    var queue = WalletQueue()
    queue.add(regular)
    #expect(queue.next(isActive: false, showsPrivate: false) == .keep)
    #expect(queue.next(isActive: true, showsPrivate: false) == .show(regular))
    #expect(queue.next(isActive: false, showsPrivate: false) == .keep)
    #expect(queue.current == regular)
  }

  @Test(arguments: [(false, true), (true, false)])
  func `a private sheet is hidden and comes back`(isActive: Bool, showsPrivate: Bool) {
    var queue = WalletQueue()
    queue.add(hidden)
    #expect(queue.next(isActive: true, showsPrivate: true) == .show(hidden))
    #expect(queue.next(isActive: isActive, showsPrivate: showsPrivate) == .hide)
    #expect(queue.next(isActive: isActive, showsPrivate: showsPrivate) == .keep)
    #expect(queue.next(isActive: true, showsPrivate: true) == .show(hidden))
  }

  @Test func `one sheet at a time and closing it offers the next`() {
    var queue = WalletQueue()
    queue.add(hidden)
    queue.add(regular)
    queue.add(hidden)
    #expect(queue.next(isActive: true, showsPrivate: false) == .show(regular))
    #expect(queue.next(isActive: true, showsPrivate: true) == .keep)
    queue.closed()
    #expect(queue.next(isActive: true, showsPrivate: true) == .show(hidden))
  }

  @Test func `opening a queued or visible pass does not stack a second sheet`() {
    var queue = WalletQueue()
    queue.add(regular)
    queue.add(regular)
    #expect(queue.next(isActive: true, showsPrivate: false) == .show(regular))
    queue.add(regular)
    queue.closed()
    #expect(queue.next(isActive: true, showsPrivate: false) == .keep)
    queue.add(regular)
    #expect(queue.next(isActive: true, showsPrivate: false) == .show(regular))
  }

  @Test func `ending the private session drops private passes only`() {
    var queue = WalletQueue()
    queue.add(hidden)
    #expect(queue.next(isActive: true, showsPrivate: true) == .show(hidden))
    queue.add(hidden)
    queue.add(regular)
    let dismissesFirst = queue.forgetPrivate()
    #expect(dismissesFirst)
    #expect(!queue.holdsPrivate)
    #expect(queue.next(isActive: true, showsPrivate: true) == .show(regular))
    let dismissesSecond = queue.forgetPrivate()
    #expect(!dismissesSecond)
  }

  @Test func `no reachable queue exposes a private pass or loses one`() {
    struct State: Hashable {
      var queue = WalletQueue()
      var added: Set<WalletQueue.Offer> = []
      var closed: Set<WalletQueue.Offer> = []
    }
    let offers = ["/a", "/b"].flatMap { path in [false, true].map { WalletQueue.Offer(file: URL(filePath: path + "\($0)"), isPrivate: $0) } }
    var seen: Set<State> = [State()]
    var unexplored = [State()]
    func reach(_ state: State) {
      let held = state.queue.waiting + [state.queue.current].compactMap(\.self)
      #expect(Set(held) == state.added.subtracting(state.closed))
      #expect(held.count == Set(held).count)
      #expect(state.queue.holdsPrivate == held.contains { $0.isPrivate })
      if seen.insert(state).inserted { unexplored.append(state) }
    }
    while let state = unexplored.popLast() {
      for offer in offers where !state.added.contains(offer) {
        var next = state
        next.queue.add(offer)
        next.added.insert(offer)
        reach(next)
      }
      for (isActive, showsPrivate) in [(false, false), (false, true), (true, false), (true, true)] {
        func allows(_ offer: WalletQueue.Offer) -> Bool { isActive && (!offer.isPrivate || showsPrivate) }
        var next = state
        let step = next.queue.next(isActive: isActive, showsPrivate: showsPrivate)
        #expect(next.queue.current.map { !$0.isPrivate || allows($0) } ?? true)
        if case .show(let offer) = step { #expect(allows(offer) && next.queue.current == offer) }
        reach(next)
        _ = next.queue.next(isActive: isActive, showsPrivate: showsPrivate)
        #expect(next.queue.current != nil || !next.queue.waiting.contains(where: allows))
        reach(next)
      }
      if let current = state.queue.current {
        var next = state
        next.queue.closed()
        next.closed.insert(current)
        reach(next)
        next = state
        next.queue.putBack()
        reach(next)
      }
      var next = state
      let dismisses = next.queue.forgetPrivate()
      #expect(dismisses == (state.queue.current?.isPrivate == true))
      #expect(!next.queue.holdsPrivate)
      next.closed.formUnion(state.added.filter(\.isPrivate))
      reach(next)
    }
    #expect(seen.count > 100)
  }

  @Test func `a bundle that is not a complete archive with files is refused`() throws {
    let archive = try #require(
      Data(base64Encoded: "UEsDBBQAAAAAAAAAIQCsKpPYAgAAAAIAAAAIAAAAYS5wa3Bhc3NoaVBLAQIUABQAAAAAAAAAIQCsKpPYAgAAAAIAAAAIAAAAAAAAAAAAAACAAQAAAABhLnBrcGFzc1BLBQYAAAAAAQABADYAAAAoAAAAAAA="))
    #expect(WalletPass.isArchive(archive))
    for cut in 1...archive.count {
      #expect(!WalletPass.isArchive(archive.dropLast(cut)), "cut by \(cut)")
    }
    #expect(WalletPass.isArchive((Data([1, 2, 3]) + archive).dropFirst(3)))
    #expect(!WalletPass.isArchive(archive.suffix(22)))
    let footer = archive.count - 22
    func changed(_ offset: Int, to value: UInt8) -> Data {
      var copy = archive
      copy[footer + offset] = value
      return copy
    }
    #expect(!WalletPass.isArchive(changed(10, to: 0)))
    #expect(!WalletPass.isArchive(changed(12, to: 0xFF)))
    #expect(!WalletPass.isArchive(changed(15, to: 0xFF)))
    #expect(!WalletPass.isArchive(changed(16, to: 0)))
    #expect(!WalletPass.isArchive(changed(19, to: 0xFF)))
    let commented = changed(20, to: 2)
    #expect(!WalletPass.isArchive(commented + Data([0x68])))
    #expect(WalletPass.isArchive(commented + Data([0x68, 0x69])))
    #expect(!WalletPass.isArchive(Data("<!doctype html><title>Sign in</title>".utf8)))
  }

  @Test func `only complete regular files up to 32 MiB are read`() throws {
    let folder = FileManager.default.temporaryDirectory.appending(path: "ardia-pass-\(UUID().uuidString)", directoryHint: .isDirectory)
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: folder) }
    let file = folder.appending(path: "pass.pkpass")
    let link = folder.appending(path: "link.pkpass")
    let bytes = Data([1, 2, 3])
    try bytes.write(to: file)
    try FileManager.default.createSymbolicLink(at: link, withDestinationURL: file)
    #expect(WalletPass.read(file) == bytes)
    #expect(WalletPass.read(link) == nil)
    #expect(WalletPass.read(folder) == nil)
    let handle = try FileHandle(forWritingTo: file)
    defer { try? handle.close() }
    let limit = 32 * 1024 * 1024
    try handle.truncate(atOffset: UInt64(limit))
    #expect(WalletPass.read(file)?.count == limit)
    try handle.truncate(atOffset: UInt64(limit + 1))
    #expect(WalletPass.read(file) == nil)
  }
}
#endif
