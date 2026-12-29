import ArdiaCoreKit

typealias MobileError = CoreError
typealias MobileUrlSource = UrlSource
typealias MobileValidatedUrl = ValidatedUrl
typealias MobileDisplayUrl = DisplayUrl
typealias MobileUrlKind = UrlKind
typealias MobileInvalidReason = InvalidReason
typealias MobileStorageCode = StorageCode
typealias MobileSyncCode = SyncCode
typealias MobileEvent = CoreEvent
typealias MobileOutboxReport = OutboxReport
typealias MobileDeviceKind = DeviceKind
typealias MobileSyncAttention = SyncAttention
typealias MobileDownloadState = DownloadState
typealias MobileTab = Tab
typealias MobileSpace = Space
typealias MobileBookmark = Bookmark
typealias MobileTransition = Transition
typealias MobileSettings = Settings

nonisolated func mobileValidate(_ text: String, _ source: MobileUrlSource) throws -> MobileValidatedUrl {
  try validateExternalUrl(text: text, source: source)
}

nonisolated func mobileDisplay(_ url: String) -> MobileDisplayUrl {
  displayUrl(url: url)
}

nonisolated func mobileReadableUrl(_ url: String) -> String {
  readableUrl(url: url)
}

nonisolated func mobileCleanUrl(_ url: String) -> String {
  cleanUrl(url: url)
}

public nonisolated func mobileAppIcon(_ url: String) -> String? {
  sharedAppIcon(url: url)
}

nonisolated func mobileRulesPrefix() -> String {
  contentRulesPrefix()
}

nonisolated func mobileCoreVersion() -> String {
  coreVersion()
}

nonisolated func mobileMarkdownLink(title: String, url: String) -> String {
  markdownLink(title: title, url: url)
}

nonisolated func mobileCleanLinkTitle(_ title: String, url: String) -> String {
  cleanLinkTitle(title: title, url: url)
}
