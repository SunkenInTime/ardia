import SwiftUI

nonisolated public enum SearchAnchorID: String, CaseIterable, Sendable, Codable {
  case address = "searchStageAnchor"
  case barPlus = "searchStagePlus"
  case startPlus = "searchStageStartPlus"
  case deckPlus = "searchStageDeckPlus"

  public var faceID: String { rawValue + "Face" }
}

nonisolated public enum SearchAnchorShape: Hashable, Sendable {
  case circle
  case capsule
}

nonisolated public enum SearchAnchorGlyph: Hashable, Sendable {
  case symbol(String)
  case host(String)
  case none
}

nonisolated public struct SearchAnchorEnds: Hashable, Sendable {
  public let leading: String
  public let leadingSize: CGFloat
  public let trailing: String
  public let trailingSize: CGFloat

  public init(leading: String, leadingSize: CGFloat, trailing: String, trailingSize: CGFloat) {
    self.leading = leading
    self.leadingSize = leadingSize
    self.trailing = trailing
    self.trailingSize = trailingSize
  }
}

nonisolated public protocol SearchAnchor: Sendable {
  var id: SearchAnchorID { get }
  var frame: CGRect { get }
  var shape: SearchAnchorShape { get }
  var glyph: SearchAnchorGlyph { get }
  var tint: RGBA? { get }
  var scheme: ColorScheme? { get }
  var glyphLeading: CGFloat? { get }
  var ends: SearchAnchorEnds? { get }
}

nonisolated public struct ResolvedSearchAnchor: SearchAnchor, Hashable {
  public let id: SearchAnchorID
  public let frame: CGRect
  public let shape: SearchAnchorShape
  public let glyph: SearchAnchorGlyph
  public let tint: RGBA?
  public let scheme: ColorScheme?
  public let glyphLeading: CGFloat?
  public let ends: SearchAnchorEnds?

  public init(
    id: SearchAnchorID,
    frame: CGRect,
    shape: SearchAnchorShape,
    glyph: SearchAnchorGlyph,
    tint: RGBA? = nil,
    scheme: ColorScheme? = nil,
    glyphLeading: CGFloat? = nil,
    ends: SearchAnchorEnds? = nil
  ) {
    self.id = id
    self.frame = frame
    self.shape = shape
    self.glyph = glyph
    self.tint = tint
    self.scheme = scheme
    self.glyphLeading = glyphLeading
    self.ends = ends
  }
}

nonisolated public struct SearchAnchorSource {
  public let id: SearchAnchorID
  public let bounds: Anchor<CGRect>
  public let shape: SearchAnchorShape
  public let glyph: SearchAnchorGlyph
  public let tint: RGBA?
  public let scheme: ColorScheme?
  public let glyphLeading: CGFloat?
  public let ends: SearchAnchorEnds?

  public func resolved(in proxy: GeometryProxy) -> ResolvedSearchAnchor {
    ResolvedSearchAnchor(
      id: id,
      frame: proxy[bounds],
      shape: shape,
      glyph: glyph,
      tint: tint,
      scheme: scheme,
      glyphLeading: glyphLeading,
      ends: ends
    )
  }
}

nonisolated public struct SearchAnchorPreferenceKey: PreferenceKey {
  public static var defaultValue: [SearchAnchorID: SearchAnchorSource] { [:] }

  public static func reduce(value: inout [SearchAnchorID: SearchAnchorSource], nextValue: () -> [SearchAnchorID: SearchAnchorSource]) {
    value.merge(nextValue()) { _, newer in newer }
  }
}

nonisolated extension EnvironmentValues {
  @Entry public var searchMorphNamespace: Namespace.ID?
}

extension View {
  public func searchAnchor(
    _ id: SearchAnchorID,
    shape: SearchAnchorShape,
    glyph: SearchAnchorGlyph,
    tint: RGBA? = nil,
    glyphLeading: CGFloat? = nil,
    ends: SearchAnchorEnds? = nil
  ) -> some View {
    modifier(SearchAnchorReport(id: id, shape: shape, glyph: glyph, tint: tint, glyphLeading: glyphLeading, ends: ends))
  }
}

private struct SearchAnchorReport: ViewModifier {
  let id: SearchAnchorID
  let shape: SearchAnchorShape
  let glyph: SearchAnchorGlyph
  let tint: RGBA?
  let glyphLeading: CGFloat?
  let ends: SearchAnchorEnds?
  @Environment(\.colorScheme) private var scheme

  func body(content: Content) -> some View {
    content.anchorPreference(key: SearchAnchorPreferenceKey.self, value: .bounds) { [id, shape, glyph, tint, scheme, glyphLeading, ends] bounds in
      [id: SearchAnchorSource(
        id: id,
        bounds: bounds,
        shape: shape,
        glyph: glyph,
        tint: tint,
        scheme: scheme,
        glyphLeading: glyphLeading,
        ends: ends
      )]
    }
  }
}
