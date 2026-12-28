import ArdiaDesign
import Foundation
import Testing
@testable import ArdiaShell

struct AddressEditingTests {
  nonisolated static let stored = "https://xn--blbr-roah.dk/opskrifter?side=2"
  nonisolated static let readable = "https://blåbær.dk/opskrifter?side=2"
  nonisolated static let lookalike = "https://xn--ggle-graa.com/"

  let model = AppModel(core: PreviewCoreServices(readableUrls: [stored: readable]), haptics: Haptics(recordsPlayed: true))

  @Test(arguments: [(stored, readable), (lookalike, lookalike), ("", "")])
  func `editing an address opens search with its readable form`(url: String, shown: String) {
    model.editAddress(url, incognito: false)
    #expect(model.shell.search == SearchSession(anchor: .address, query: shown))
  }

  @Test func `text handed to search stays as it was entered`() {
    model.send(.openSearch(SearchSession(anchor: .address, query: Self.stored)))
    #expect(model.shell.search?.query == Self.stored)
  }

  static func queries(in source: String) -> [String] {
    let code = SwiftSource.code(of: source)
    return code.matches(of: /(?:SearchSession|\.init)\s*\(\s*anchor\s*:/).compactMap { call in
      var depth = 0
      var arguments = [""]
      for character in code[call.range.upperBound...] {
        if depth == 0, character == ")" { break }
        if depth == 0, character == "," {
          arguments.append("")
          continue
        }
        if "([{".contains(character) { depth += 1 }
        if ")]}".contains(character) { depth -= 1 }
        arguments[arguments.count - 1].append(character)
      }
      let query = arguments.lazy.compactMap { $0.wholeMatch(of: /\s*query\s*:\s*((?s:.*?))\s*/) }.first
      return query.map { String($0.1) }
    }
  }

  @Test(arguments: [
    ("SearchSession(anchor: .address, query: url, incognito: false)", ["url"]),
    ("SearchSession(anchor: .address, query: url)", ["url"]),
    ("SearchSession(anchor:.address,query:url)", ["url"]),
    ("SearchSession(\n  anchor: .address,\n  query: url,\n  incognito: false\n)", ["url"]),
    ("SearchSession(\n  anchor: .address,\n  query: url\n)", ["url"]),
    ("send(.openSearch(.init(anchor: .address, query: url)))", ["url"]),
    ("SearchSession(anchor: pick(a, b), query: core.readableUrl(url))", ["core.readableUrl(url)"]),
    ("SearchSession(anchor: nil, query: String(text.prefix(max(1, 2))), incognito: false)", ["String(text.prefix(max(1, 2)))"]),
    ("SearchSession(anchor: nil, query: a) + SearchSession(anchor: nil, query: b)", ["a", "b"]),
    ("SearchSession(anchor: .address, /* current page */ query: url)", ["url"]),
    ("SearchSession(/* a) */ anchor: .address, // b)\n  query: url)", ["url"]),
    ("SearchSession(anchor: SearchAnchorID(rawValue: \")\"), query: url, incognito: false)", ["url"]),
    ("SearchSession(anchor: id(\"\\\"(, query: no\"), query: url)", ["url"]),
    ("load(\"https://a.example\"); SearchSession(anchor: .address, query: url)", ["url"]),
    ("let a = #\"the \" mark\"#\nSearchSession(anchor: .address, query: url)\nlet b = \"Page\"", ["url"]),
    ("let a = \"\"\"\n  the \" mark\n  \"\"\"\nSearchSession(anchor: .address, query: url)\nlet b = \"Page\"", ["url"]),
    ("let a = #\"\"\"#; let b = #\"\\\"#\nSearchSession(anchor: .address, query: url)\nlet c = \"Page\"", ["url"]),
    ("let a = \"\\(name(\"a)\", \"b\")) \\\\\"\nSearchSession(anchor: .address, query: url)\nlet b = \"Page\"", ["url"]),
    ("let a = \"/*\"; SearchSession(anchor: .address, query: url); let b = \"*/\"", ["url"]),
    ("let r = /[\"]/; SearchSession(anchor: nil, query: url, incognito: false)", ["url"]),
    ("let r = #/\"a/*b/#\nSearchSession(anchor: .address, query: url)", ["url"]),
    ("text.split(separator: /\\/*\"/); SearchSession(anchor: .address, query: url)", ["url"]),
    ("return /\"/; SearchSession(anchor: .address, query: url)", ["url"]),
    ("let half = width/2; load(\"a/b)\"); SearchSession(anchor: .address, query: url)", ["url"]),
    ("_ = [8, 2].reduce(1, /); print(\"a/b\"); SearchSession(anchor: .address, query: url)", ["url"]),
    ("_ = my_return/2; print(\"a/b\"); SearchSession(anchor: .address, query: url)", ["url"]),
    ("_ = width!/2; print(\"a/b\"); SearchSession(anchor: .address, query: url)", ["url"]),
    ("let r = wide ? /[)\"]/ : /(\"\\))/; SearchSession(anchor: .address, query: url)", ["url"]),
    ("let label = \"\u{301}\"; SearchSession(anchor: .address, query: url, incognito: false)", ["url"]),
    ("let a = \"\\(SearchSession(anchor: .address, query: url, incognito: false))\"", ["url"]),
    ("let a = #\"\\(no) \\#(SearchSession(anchor: .address, query: url))\"#", ["url"]),
    ("let a = \"\\(\"\\(SearchSession(anchor: .address, query: url))\")\"", ["url"]),
    ("_ = \"\\({ send(.openSearch(SearchSession(anchor: .address, query: url))); return \"opened\" }())\"", ["url"]),
    ("SearchSession(anchor: id(\"\\(a, b))\"), query: url)", ["url"]),
    ("/* outer /* inner */ SearchSession(anchor: .address, query: url) */", []),
    ("let a = \"SearchSession(anchor: .address, query: url)\"", []),
    ("// SearchSession(anchor: .address, query: url)", []),
    ("SearchSession(anchor: nil)\nfind(in: page, query: url)", []),
    ("SearchSession(anchor: nil, incognito: true)", []),
    ("public init(anchor: SearchAnchorID?, query: String = \"\", incognito: Bool = false)", []),
  ])
  func `a call that opens search is found however it is laid out`(source: String, found: [String]) {
    #expect(Self.queries(in: source) == found)
  }

  @Test func `every page address reaches search through editAddress`() throws {
    let iphone = URL(filePath: #filePath).deletingLastPathComponent().appending(path: "../../..").standardizedFileURL
    var queries: [String] = []
    for folder in ["ArdiaUI/Sources", "ArdiaRuntime/Sources"] {
      let files = try #require(FileManager.default.enumerator(at: iphone.appending(path: folder), includingPropertiesForKeys: nil))
      for case let file as URL in files where file.pathExtension == "swift" {
        for query in Self.queries(in: try String(contentsOf: file, encoding: .utf8)) {
          queries.append("\(file.lastPathComponent): \(query)")
        }
      }
    }
    #expect(queries.sorted() == [
      "AppModel.swift: core.readableUrl(url)",
      "AppModel.swift: query",
      "AppModel.swift: search.query",
      "BrowsingRoot.swift: String(text.prefix(2048))",
    ])
  }
}
