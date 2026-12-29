#if canImport(WebKit)
import Foundation
import Testing
#if os(iOS)
import UIKit
#endif
import WebKit
@testable import ArdiaWeb

@Suite struct WalletPassTests {
  @Test(arguments: [
    ("card.pkpass", "application/vnd.apple.pkpass", false, true),
    ("card.pkpass", "application/octet-stream", false, true),
    ("ticket", "application/vnd.apple.pkpass", true, true),
    ("CARD.PKPASS", "application/octet-stream", true, true),
    ("bundle.pkpasses", "application/vnd.apple.pkpasses", false, false),
    ("notes.txt", "text/plain", false, false),
  ])
  func `a finished download is offered to Wallet only when it is a pass`(
    name: String, mimeType: String, isPrivate: Bool, isPass: Bool
  ) async throws {
    let folder = FileManager.default.temporaryDirectory.appending(path: "ardia-pass-\(UUID().uuidString)", directoryHint: .isDirectory)
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: folder) }
    let source = folder.appending(path: name)
    try Data(count: 512).write(to: source)
    let center = DownloadCenter(directory: folder.appending(path: "Downloads"), privateRoot: folder.appending(path: "Private"))
    var offered: [WalletQueue.Offer] = []
    center.onPass = { file, privacy in offered.append(.init(file: file, isPrivate: privacy)) }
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
    #expect(offered == (isPass ? [.init(file: target, isPrivate: isPrivate)] : []))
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
