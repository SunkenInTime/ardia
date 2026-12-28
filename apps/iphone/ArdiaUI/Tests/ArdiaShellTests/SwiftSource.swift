struct SwiftSource {
  private let text: [Unicode.Scalar]
  private var at = 0

  static func code(of source: String) -> String {
    var reader = SwiftSource(text: Array(source.unicodeScalars))
    return reader.read(untilParenthesis: false)
  }

  private init(text: [Unicode.Scalar]) {
    self.text = text
  }

  private func sees(_ expected: String, at index: Int? = nil) -> Bool {
    text[(index ?? at)...].starts(with: expected.unicodeScalars)
  }

  private func isNewline(_ scalar: Unicode.Scalar) -> Bool {
    scalar == "\n" || scalar == "\r"
  }

  private var hashes: String {
    String(repeating: "#", count: text[at...].prefix { $0 == "#" }.count)
  }

  private mutating func skip(_ count: Int) {
    at = min(at + count, text.count)
  }

  private mutating func read(untilParenthesis: Bool) -> String {
    var code = String.UnicodeScalarView()
    var depth = 0
    while at < text.count {
      if skipRegex(after: code) {
        code.append(contentsOf: "\"\"".unicodeScalars)
      } else if let string = readString() {
        code.append(contentsOf: string.unicodeScalars)
      } else if sees("//") {
        while at < text.count, !isNewline(text[at]) { at += 1 }
      } else if sees("/*") {
        skipComment()
        code.append(" ")
      } else {
        let scalar = text[at]
        at += 1
        if untilParenthesis {
          if scalar == ")", depth == 0 { return String(code) }
          if scalar == "(" { depth += 1 }
          if scalar == ")" { depth -= 1 }
        }
        code.append(scalar)
      }
    }
    return String(code)
  }

  private mutating func skipComment() {
    var depth = 0
    repeat {
      if sees("/*") {
        depth += 1
        skip(2)
      } else if sees("*/") {
        depth -= 1
        skip(2)
      } else {
        skip(1)
      }
    } while depth > 0 && at < text.count
  }

  private mutating func skipRegex(after code: String.UnicodeScalarView) -> Bool {
    let hashes = hashes
    let start = at + hashes.count
    guard start + 1 < text.count, text[start] == "/" else { return false }
    if hashes.isEmpty {
      let first = text[start + 1]
      guard first != "/", first != "*", !first.properties.isWhitespace, opensRegex(code) else { return false }
    }
    var next = start + 1
    var groups = 0
    var inClass = false
    while next < text.count, !hashes.isEmpty || !isNewline(text[next]) {
      if sees("/" + hashes, at: next) {
        at = next + 1 + hashes.count
        return true
      }
      switch text[next] {
      case "\\": next += 1
      case "[": inClass = true
      case "]": inClass = false
      case "(" where !inClass: groups += 1
      case ")" where !inClass: groups -= 1
      default: break
      }
      if hashes.isEmpty, groups < 0 { return false }
      next += 1
    }
    return false
  }

  private func opensRegex(_ code: String.UnicodeScalarView) -> Bool {
    guard let end = code.lastIndex(where: { !$0.properties.isWhitespace }) else { return true }
    if code[code.index(after: end)...].contains(where: isNewline) { return true }
    if "(,=:[{&|;~".unicodeScalars.contains(code[end]) { return true }
    if "!?".unicodeScalars.contains(code[end]) { return code.index(after: end) != code.endIndex }
    let word = String(String.UnicodeScalarView(code[...end].reversed().prefix { $0.properties.isIDContinue }.reversed()))
    return ["return", "in", "case", "try", "await"].contains(word)
  }

  private mutating func readString() -> String? {
    let hashes = hashes
    guard sees(hashes + "\"") else { return nil }
    skip(hashes.count)
    var code = "\"\""
    let isBlock = sees("\"\"\"") && text[(at + 3)...].first { $0 != " " && $0 != "\t" }.map(isNewline) == true
    let quote = isBlock ? "\"\"\"" : "\""
    let end = quote + hashes
    let escape = "\\" + hashes
    skip(quote.count)
    while at < text.count, !sees(end), isBlock || !isNewline(text[at]) {
      guard sees(escape) else {
        skip(1)
        continue
      }
      skip(escape.count)
      let interpolates = sees("(")
      skip(1)
      if interpolates { code += "(" + read(untilParenthesis: true) + ")" }
    }
    if sees(end) { skip(end.count) }
    return code
  }
}
