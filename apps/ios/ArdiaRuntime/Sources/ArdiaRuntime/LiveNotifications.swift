import ArdiaLibrary
import ArdiaSettings
import ArdiaShell
import ArdiaSystem
import ArdiaWeb
import Foundation
import QuickLook
import UIKit
import UserNotifications

public final class LiveNotifications: NSObject {
  public private(set) var state = NotificationsState()
  public var stateChanged: ((NotificationsState) -> Void)?

  private let center: UNUserNotificationCenter
  private let preferences: NotificationPreferences
  private let downloads: DownloadCenter
  private weak var model: AppModel?
  weak var library: LiveLibrarySource?
  private var forward: (any DownloadObserving)?
  private var askedThisLaunch = false
  private var preview: FilePreview?
  private weak var privatePreviewController: UIViewController?

  public init(model: AppModel, downloads: DownloadCenter, center: UNUserNotificationCenter = .current(), preferences: NotificationPreferences = NotificationPreferences()) {
    self.model = model
    self.downloads = downloads
    self.center = center
    self.preferences = preferences
    super.init()
    center.delegate = self
    center.setNotificationCategories(SystemNotices.categories())
    state = NotificationsState(access: .notAsked, downloads: preferences.isOn(.downloads), macTabs: preferences.isOn(.macTabs))
    NotificationCenter.default.addObserver(self, selector: #selector(appWillResignActive), name: UIApplication.willResignActiveNotification, object: nil)
  }

  @objc private func appWillResignActive() {
    dismissPrivatePreview()
  }

  public func dismissPrivatePreview() {
    guard let controller = privatePreviewController else { return }
    privatePreviewController = nil
    preview = nil
    controller.dismiss(animated: false)
  }

  public func watch(_ downloads: DownloadCenter) {
    forward = downloads.observer
    downloads.observer = self
    downloads.onPublicPassFinished = { [weak self] in self?.askIfUseful(.downloads) }
  }

  public func refresh() async {
    let status = await center.notificationSettings().authorizationStatus
    let access: NotificationAccess =
      switch status {
      case .notDetermined: .notAsked
      case .denied: .denied
      default: .allowed
      }
    update { $0.access = access }
  }

  public func set(_ kind: NotificationKind, on: Bool) {
    preferences.set(Self.topic(kind), on)
    update {
      switch kind {
      case .downloads: $0.downloads = on
      case .macTabs: $0.macTabs = on
      }
    }
  }

  public func receivedTabs(_ notices: [ReceivedTabNotice]) {
    guard !notices.isEmpty else { return }
    if isActive {
      askIfUseful(.macTabs)
    } else {
      post(SystemNotices.macTabs(notices), topic: .macTabs)
    }
  }

  public func showFinishedDownload(id: UUID, name: String, isPrivate: Bool) {
    if isActive {
      if !isPrivate { askIfUseful(.downloads) }
    } else {
      post([SystemNotices.download(id: id, name: name, isPrivate: isPrivate)], topic: .downloads)
    }
  }

  private var isActive: Bool { UIApplication.shared.applicationState == .active }

  private func update(_ change: (inout NotificationsState) -> Void) {
    var next = state
    change(&next)
    guard next != state else { return }
    state = next
    stateChanged?(next)
  }

  private func askIfUseful(_ topic: NotificationTopic) {
    guard preferences.isOn(topic), isActive, !askedThisLaunch else { return }
    askedThisLaunch = true
    let center = center
    Task {
      guard await center.notificationSettings().authorizationStatus == .notDetermined else { return }
      _ = try? await center.requestAuthorization(options: [.alert, .sound, .providesAppNotificationSettings])
      await refresh()
    }
  }

  private func post(_ drafts: [NotificationDraft], topic: NotificationTopic) {
    guard preferences.isOn(topic), !drafts.isEmpty else { return }
    let center = center
    let requests = drafts.map { $0.request() }
    Task {
      switch await center.notificationSettings().authorizationStatus {
      case .authorized, .provisional, .ephemeral:
        for request in requests { try? await center.add(request) }
      default:
        break
      }
    }
  }

  static func topic(_ kind: NotificationKind) -> NotificationTopic {
    switch kind {
    case .downloads: .downloads
    case .macTabs: .macTabs
    }
  }

  func handle(_ response: NotificationResponse) async {
    guard let model else { return }
    switch response {
    case .openDownload(let id):
      let item = downloads.items.first { $0.id == id }
      if item == nil, let library, await Self.openSavedPass(id, library: library, downloads: downloads) { return }
      let isPrivate = item?.isPrivate == true
      if isPrivate {
        guard Self.enterPrivateContext(model) else { return }
      }
      guard let file = finishedFile(id) else { return showDownloads(model) }
      if let kind = item?.walletPass, downloads.openWalletPass(file, kind: kind, isPrivate: isPrivate) { return }
      guard await present(file, isPrivate: isPrivate) else {
        showDownloads(model)
        return
      }
    case .showDownloadInFiles(let id):
      if downloads.items.contains(where: { $0.id == id && $0.isPrivate }) {
        guard Self.enterPrivateContext(model) else { return }
        guard let file = finishedFile(id), await present(file, isPrivate: true) else {
          showDownloads(model)
          return
        }
        return
      }
      guard let folder = finishedFile(id, allowPrivate: false) ?? DownloadCenter.standardDirectory(),
        let url = URL(string: "shareddocuments://" + folder.path(percentEncoded: true))
      else { return }
      let opened = await UIApplication.shared.open(url)
      if !opened { showDownloads(model) }
    case .showDownloads:
      showDownloads(model)
    case .openTab(let url):
      guard let page = try? model.core.validateExternalUrl(url, source: .sync), page.kind == .web else { return }
      model.send(.dismissForNavigation)
      if let open = model.tabs.tabs.first(where: { !$0.isPrivate && $0.url == page.url }) {
        model.selectTab(id: open.id)
      } else {
        model.openPage(page)
      }
    case .showTabs:
      model.send(.dismissAll)
      model.isIncognito = false
      model.send(.openDeck)
    }
  }

  static func openSavedPass(_ id: UUID, library: LiveLibrarySource, downloads: DownloadCenter) async -> Bool {
    guard let saved = try? await library.savedDownload(id: id.uuidString.lowercased()),
      let file = saved.fileURL, let kind = saved.walletPass
    else { return false }
    return downloads.openWalletPass(file, kind: kind, isPrivate: false)
  }

  public static func openPass(_ file: URL, kind: WalletPassKind, isPrivate: Bool, model: AppModel, downloads: DownloadCenter) -> Bool {
    guard kind.isSupported, !isPrivate || enterPrivateContext(model) else { return false }
    return downloads.openWalletPass(file, kind: kind, isPrivate: isPrivate)
  }

  private func showDownloads(_ model: AppModel) {
    model.send(.closeSearch)
    model.send(.present(.library(.downloads)))
  }

  static func enterPrivateContext(_ model: AppModel) -> Bool {
    if model.isShowingPrivate, model.showsPrivatePage { return true }
    let selected = model.selectedTab
    guard let tab = selected?.isPrivate == true ? selected : model.tabs.tabs.first(where: \.isPrivate) else { return false }
    let previous = model.isIncognito
    model.isIncognito = true
    guard model.selectTab(id: tab.id) else {
      model.isIncognito = previous
      return false
    }
    return model.isShowingPrivate && model.showsPrivatePage
  }

  static func finishedFile(for id: UUID, in downloads: DownloadCenter, allowPrivate: Bool = true) -> URL? {
    downloads.finishedFile(for: id, allowPrivate: allowPrivate)
  }

  private func finishedFile(_ id: UUID, allowPrivate: Bool = true) -> URL? {
    Self.finishedFile(for: id, in: downloads, allowPrivate: allowPrivate)
  }

  private func present(_ file: URL, isPrivate: Bool) async -> Bool {
    for _ in 0..<20 {
      if isActive, !isPrivate || model?.isShowingPrivate == true, let presenter = FolderPicker.topController() {
        let preview = FilePreview(file: file)
        self.preview = preview
        let controller = QLPreviewController()
        controller.dataSource = preview
        if isPrivate { privatePreviewController = controller }
        presenter.present(controller, animated: true)
        return true
      }
      try? await Task.sleep(for: .milliseconds(100))
    }
    return false
  }

  private func openSettings() {
    guard let model else { return }
    model.send(.closeSearch)
    model.send(.present(.settings(page: "notifications")))
  }
}

extension LiveNotifications: DownloadObserving {
  public func downloadChanged(_ item: DownloadCenter.Item) {
    forward?.downloadChanged(item)
    switch item.phase {
    case .running:
      if !item.isPrivate, item.walletPass?.isSupported != true { askIfUseful(.downloads) }
    case .finished:
      guard !isActive else { return }
      showFinishedDownload(id: item.id, name: item.name, isPrivate: item.isPrivate)
    case .failed:
      break
    }
  }
}

extension LiveNotifications: UNUserNotificationCenterDelegate {
  nonisolated public func userNotificationCenter(_ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse) async {
    let content = response.notification.request.content
    guard
      let parsed = NotificationResponse.parse(
        action: response.actionIdentifier, category: content.categoryIdentifier, info: NotificationResponse.strings(content.userInfo))
    else { return }
    await handle(parsed)
  }

  nonisolated public func userNotificationCenter(_ center: UNUserNotificationCenter, willPresent notification: UNNotification) async -> UNNotificationPresentationOptions {
    []
  }

  nonisolated public func userNotificationCenter(_ center: UNUserNotificationCenter, openSettingsFor notification: UNNotification?) {
    Task { @MainActor in self.openSettings() }
  }
}

final class FilePreview: NSObject, QLPreviewControllerDataSource {
  let file: URL

  init(file: URL) {
    self.file = file
  }

  func numberOfPreviewItems(in controller: QLPreviewController) -> Int { 1 }

  func previewController(_ controller: QLPreviewController, previewItemAt index: Int) -> any QLPreviewItem {
    file as NSURL
  }
}
