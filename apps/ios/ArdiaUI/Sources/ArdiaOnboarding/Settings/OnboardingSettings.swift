import ArdiaDesign
import Observation

public protocol OnboardingSettings: AnyObject, Observable {
  var offersDefaultBrowser: Bool { get }
  var offersSync: Bool { get }
  var offersSearchEngine: Bool { get }
  var isSyncConnected: Bool { get }
  var startedFromSettings: Bool { get }
  var archiveInterval: ArchiveInterval { get }
  var selectedPreset: SpacePreset { get }
  var appearanceScheme: String { get }
  var searchEngineID: String { get }
  var searchEngineName: String { get }
  var searchEngineSite: String? { get }
  var deckGrid: Bool { get }
  func value(for key: OnboardingSettingKey) -> Bool
  func set(_ key: OnboardingSettingKey, to value: Bool)
  func setPreset(_ preset: SpacePreset)
  func setAppearanceScheme(_ scheme: String)
  func setSearchEngine(_ id: String)
  func setDeckGrid(_ grid: Bool)
  func setArchiveInterval(_ interval: ArchiveInterval)
  func willOpenDefaultBrowserSettings()
}

extension OnboardingSettings {
  public var offer: OnboardingOffer {
    OnboardingOffer(defaultBrowser: offersDefaultBrowser, sync: offersSync, searchEngine: offersSearchEngine)
  }

  public var offersSearchEngine: Bool { true }
  public var selectedPreset: SpacePreset { .plum }
  public var appearanceScheme: String { "system" }
  public var searchEngineID: String { "google" }
  public var searchEngineName: String { "Google" }
  public var searchEngineSite: String? { nil }
  public var deckGrid: Bool { false }
  public func setPreset(_ preset: SpacePreset) {}
  public func setAppearanceScheme(_ scheme: String) {}
  public func setSearchEngine(_ id: String) {}
  public func setDeckGrid(_ grid: Bool) {}
  public func setArchiveInterval(_ interval: ArchiveInterval) {}
}
