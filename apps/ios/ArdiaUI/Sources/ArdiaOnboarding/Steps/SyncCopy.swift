nonisolated public enum SyncCopy {
  public static let offer = "Your computer’s tabs, right here. End-to-end encrypted."
  public static let connected = "Your computer’s tabs are here, end-to-end encrypted."

  public static func subtitle(connected isConnected: Bool) -> String {
    isConnected ? connected : offer
  }
}
