import ArdiaShell
import Foundation
import Testing
@testable import ArdiaLibrary

struct LibraryStoreTests {
  @Test func `opening a saved pass offers Wallet and respects private downloads`() {
    let store = LibraryStore(source: PreviewLibrarySource())
    let file = URL(filePath: "/Downloads/Order 4.pkpasses")
    var item = DownloadItem(id: "a", fileName: file.lastPathComponent, state: .finished, startedAt: .now, fileURL: file)
    var previews: [URL] = []
    func open(showingPrivate: Bool) {
      store.openDownload(item, showingPrivate: showingPrivate) { previews.append($0) }
    }
    open(showingPrivate: false)
    #expect(previews == [file])
    var kinds: [WalletPassKind] = []
    var privacy: [Bool] = []
    store.openWalletPass = { url, kind, isPrivate in
      #expect(url == item.fileURL)
      kinds.append(kind)
      privacy.append(isPrivate)
      return true
    }
    open(showingPrivate: true)
    item.isPrivate = true
    open(showingPrivate: false)
    item.fileURL = URL(filePath: "/Private/ticket")
    item.mimeType = "application/vnd.apple.pkpass"
    open(showingPrivate: true)
    item.state = .running
    open(showingPrivate: true)
    item.state = .finished
    item.mimeType = "application/pdf"
    open(showingPrivate: true)
    #expect(previews == [file, URL(filePath: "/Private/ticket")])
    #expect(kinds == [.bundle, .single])
    #expect(privacy == [false, true])
  }

  @Test func `archive interval defaults to never`() {
    #expect(ArchiveInterval.default == .never)
    let store = LibraryStore(source: PreviewLibrarySource())
    #expect(store.interval == .never)
  }

  @Test func `changing the interval reaches the source`() {
    let source = PreviewLibrarySource()
    let store = LibraryStore(source: source)
    store.setInterval(.week)
    #expect(store.interval == .week)
    #expect(source.archiveInterval() == .week)
  }

  @Test func `search results come back as one untitled section`() {
    let store = LibraryStore(source: PreviewLibrarySource())
    let tab = ArchivedTab(id: "a", url: "https://a.com", title: "A", host: "a.com", archivedAt: .now)
    let sections = store.archiveSections([tab], searching: true)
    #expect(sections.count == 1)
    #expect(sections.first?.title == "")
    #expect(store.archiveSections([], searching: true).isEmpty)
  }

  @Test func `archive search matches title or url and deletes stick`() async throws {
    let now = Date()
    let source = PreviewLibrarySource(archived: [
      ArchivedTab(id: "a", url: "https://swift.org", title: "Swift", host: "swift.org", archivedAt: now),
      ArchivedTab(id: "b", url: "https://rust-lang.org", title: "Rust", host: "rust-lang.org", archivedAt: now.addingTimeInterval(-60)),
    ])
    #expect(try await source.archived(query: "rust").map(\.id) == ["b"])
    #expect(try await source.archived(query: "").map(\.id) == ["a", "b"])
    try await source.deleteArchived(ids: ["a"])
    #expect(try await source.archived(query: "").map(\.id) == ["b"])
    try await source.clearArchive()
    #expect(try await source.archived(query: "").isEmpty)
  }

  @Test func `devices collapse past eight links but not at nine`() {
    let links = (0..<12).map { SpaceLink(id: "\($0)", url: "https://x.com/\($0)", title: "\($0)", host: "x.com") }
    let many = SpaceDevice(id: "mac", name: "Mac", kind: .laptop, links: links)
    #expect(many.needsShowAll)
    #expect(many.shown(expanded: false).count == 8)
    #expect(many.shown(expanded: true).count == 12)
    let nine = SpaceDevice(id: "mac", name: "Mac", kind: .laptop, links: Array(links.prefix(9)))
    #expect(!nine.needsShowAll)
    #expect(nine.shown(expanded: false).count == 9)
  }
}
