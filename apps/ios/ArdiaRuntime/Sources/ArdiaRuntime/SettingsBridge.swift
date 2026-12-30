import ArdiaCoreKit
import ArdiaSettings
import ArdiaShell
import ArdiaWeb
import Foundation

nonisolated enum SettingsBridge {
  static func coreKeys(_ settings: MobileSettings) -> [SettingsKey: SettingKey] {
    var keys: [SettingsKey: SettingKey] = [:]
    for entry in settings.all() {
      if let key = SettingsKey(rawValue: entry.name) { keys[key] = entry.key }
    }
    return keys
  }

  static let phoneDefaults: Set<SettingsKey> = [.barTint]

  static func unchosen(_ settings: MobileSettings) -> [SettingsKey] {
    settings.all().filter { !$0.isExplicit }.compactMap { SettingsKey(rawValue: $0.name) }.filter(phoneDefaults.contains)
  }

  @MainActor static func carryReaderPreferences(
    _ settings: MobileSettings, defaults: UserDefaults, persist: @Sendable (MobileSettings) async throws -> Void = persistReaderPreferences
  ) async {
    var markers: [String] = []
    for entry in settings.all() {
      let name: String
      let value: SettingValue
      switch entry.key {
      case .readerSizeStep:
        name = "reader.step"
        guard let step = defaults.object(forKey: name) as? Int else { continue }
        value = .number(Double(step))
      case .readerSerif:
        name = "reader.serif"
        guard let serif = defaults.object(forKey: name) as? Bool else { continue }
        value = .bool(serif)
      case .readerTheme:
        name = "reader.theme"
        guard let theme = defaults.string(forKey: name) else { continue }
        value = .text(theme)
      default: continue
      }
      let marker = name + ".carried"
      if defaults.bool(forKey: marker) && entry.isExplicit {
        defaults.removeObject(forKey: name)
        defaults.removeObject(forKey: marker)
      } else if (try? settings.set(key: entry.key, value: value)) != nil {
        markers.append(marker)
      }
    }
    guard !markers.isEmpty, (try? await persist(settings)) != nil else { return }
    for marker in markers { defaults.set(true, forKey: marker) }
  }

  @concurrent private static func persistReaderPreferences(_ settings: MobileSettings) async throws {
    try settings.persistWaiting()
  }

  static func appValue(_ value: SettingValue, for key: SettingsKey) -> SettingsValue {
    switch (key, value) {
    case (.mediaSkipSeconds, .text(let raw)): Double(raw).map(SettingsValue.number) ?? .unset
    case (.telemetrySharing, .text(let raw)): .bool(raw == "on")
    case (_, .bool(let flag)): .bool(flag)
    case (_, .number(let number)): number.isFinite ? .number(number) : .unset
    case (_, .text(let text)): .text(text)
    case (_, .unset): .unset
    }
  }

  static func coreValue(_ value: SettingsValue, for key: SettingsKey) -> SettingValue? {
    switch (key, value) {
    case (.mediaSkipSeconds, .number(let seconds)):
      guard seconds.isFinite, [10, 15, 30].contains(Int(seconds)) else { return nil }
      return .text(String(Int(seconds)))
    case (.telemetrySharing, .bool(let on)): return .text(on ? "on" : "off")
    case (_, .bool(let flag)): return .bool(flag)
    case (_, .number(let number)): return number.isFinite ? .number(number) : nil
    case (_, .text(let text)): return .text(text)
    case (_, .unset): return .unset
    }
  }

  static let oldTalkToMeNames: [SettingsKey: String] = [
    .talkToMe: "ArdiaTalkToMeOn", .talkToMeVoice: "ArdiaTalkToMeVoice", .talkToMeSpeed: "ArdiaTalkToMeSpeed",
  ]

  @MainActor static func carryTalkToMe(_ settings: MobileSettings, defaults: UserDefaults) {
    for entry in settings.all() {
      guard let key = SettingsKey(rawValue: entry.name), let name = oldTalkToMeNames[key], let old = defaults.object(forKey: name) else { continue }
      if entry.isExplicit {
        defaults.removeObject(forKey: name)
      } else if let value = usableTalkToMe(old, for: key) {
        try? settings.set(key: entry.key, value: value)
      }
    }
  }

  @MainActor private static func usableTalkToMe(_ old: Any, for key: SettingsKey) -> SettingValue? {
    switch key {
    case .talkToMe: (old as? Bool).map(SettingValue.bool)
    case .talkToMeVoice: (old as? String).flatMap { name in TalkToMe.voices.contains { $0.id == name } ? .text(name) : nil }
    case .talkToMeSpeed: (old as? Double).flatMap { TalkToMe.speeds.contains($0) ? .number($0) : nil }
    default: nil
    }
  }

  static func updateOldTalkToMe(_ key: SettingsKey, to value: SettingsValue, defaults: UserDefaults) {
    guard let name = oldTalkToMeNames[key], defaults.object(forKey: name) != nil else { return }
    switch value {
    case .bool(let flag): defaults.set(flag, forKey: name)
    case .number(let number): defaults.set(number, forKey: name)
    case .text(let text): defaults.set(text, forKey: name)
    case .unset: defaults.removeObject(forKey: name)
    }
  }

  static func hosts(_ value: SettingValue) -> [String] {
    guard case .text(let raw) = value, raw.utf8.count <= 256 * 1024, let data = raw.data(using: .utf8),
      let hosts = try? JSONDecoder().decode([String].self, from: data)
    else { return [] }
    return hosts
  }

  static func hostsValue(_ hosts: [String]) -> SettingValue {
    guard let data = try? JSONEncoder().encode(hosts), let text = String(data: data, encoding: .utf8) else { return .text("[]") }
    return .text(text)
  }

  static func ids(_ value: SettingValue) -> [String]? {
    guard case .text(let raw) = value, let data = raw.data(using: .utf8), let ids = try? JSONDecoder().decode([String].self, from: data) else {
      return nil
    }
    return ids
  }

  static func nightShade(_ value: SettingValue) -> SiteNightShade {
    guard case .text(let raw) = value else { return .disabled }
    return SiteNightShade(rawValue: raw) ?? .disabled
  }
}
