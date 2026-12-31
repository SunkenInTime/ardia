import Foundation

nonisolated public enum WalletPassKind: String, Sendable {
  case single = "application/vnd.apple.pkpass"
  case bundle = "application/vnd.apple.pkpasses"

  public var isSupported: Bool {
    if #available(iOS 27, *) { return true }
    return self == .single
  }

  public init?(name: String, mimeType: String?) {
    if let mimeType, let kind = Self(rawValue: mimeType.lowercased()) {
      self = kind
      return
    }
    switch (name as NSString).pathExtension.lowercased() {
    case "pkpass": self = .single
    case "pkpasses": self = .bundle
    default: return nil
    }
  }
}
