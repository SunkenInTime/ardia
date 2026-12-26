import ArdiaDesign

nonisolated enum PageStatusColor {
  static func color(themeColor: RGB?, backgroundColor: RGB?, failed: Bool, painted: Bool, fullscreen: Bool, nightShade: RGB? = nil) -> RGB? {
    guard painted, !failed, !fullscreen else { return nil }
    if let nightShade { return nightShade }
    return themeColor ?? backgroundColor
  }
}
