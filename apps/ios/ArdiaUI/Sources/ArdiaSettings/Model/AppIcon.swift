import Foundation

nonisolated public struct AppIcon: Hashable, Sendable, Identifiable {
  public enum Artwork: String, CaseIterable, Sendable {
    case standard = "default"
    case midnight, daylight, plum, ocean, mono, noir

    public var title: String {
      switch self {
      case .standard: String(localized: "Default")
      case .midnight: String(localized: "Midnight")
      case .daylight: String(localized: "Daylight")
      case .plum: String(localized: "Plum")
      case .ocean: String(localized: "Ocean")
      case .mono: String(localized: "Mono")
      case .noir: String(localized: "Noir")
      }
    }
  }

  public enum Style: String, CaseIterable, Sendable, Identifiable {
    case paint, minimal

    public var id: String { rawValue }

    public var title: String {
      switch self {
      case .paint: String(localized: "Paint")
      case .minimal: String(localized: "Minimal")
      }
    }
  }

  public var artwork: Artwork {
    didSet { if artwork != oldValue { tintedID = nil } }
  }
  public var style: Style {
    didSet { if style != oldValue { tintedID = nil } }
  }
  private var tintedID: String?

  public init(_ artwork: Artwork, style: Style = .paint) {
    self.artwork = artwork
    self.style = style
  }

  public init(alternateName: String?) {
    guard let alternateName, alternateName.hasPrefix(Self.prefix) else {
      self = .standard
      return
    }
    let id = String(alternateName.dropFirst(Self.prefix.count))
    if Self.tintedIDs.contains(id) {
      self = .standard
      tintedID = id
      return
    }
    let minimal = id.hasSuffix(Self.minimalSuffix)
    let artwork = Artwork(rawValue: minimal ? String(id.dropLast(Self.minimalSuffix.count)) : id)
    self = artwork.map { AppIcon($0, style: minimal ? .minimal : .paint) } ?? .standard
  }

  public static let standard = AppIcon(.standard)
  private static let prefix = "AppIcon-"
  private static let minimalSuffix = "-flat"
  private static let tintedIDs = Set(
    ["plum", "blue", "purple", "pink", "red", "orange", "yellow", "green"].flatMap {
      ["tinted-\($0)", "tinted-\($0)-dark"]
    }
  )

  public static func choices(in style: Style) -> [AppIcon] {
    Artwork.allCases.map { AppIcon($0, style: style) }
  }

  private var previewID: String { artwork.rawValue + (style == .minimal ? Self.minimalSuffix : "") }

  public var id: String { tintedID ?? previewID }

  public var alternateName: String? { self == .standard ? nil : Self.prefix + id }

  public var previewName: String { "AppIconPreview-" + previewID }

  public var summary: String {
    style == .minimal ? String(localized: "\(artwork.title), \(Style.minimal.title)") : artwork.title
  }
}
