import Foundation
import SwiftUI

extension AppModel {
  public var isShowingPrivate: Bool {
    if shell.search?.incognito == true { return true }
    if shell.cover == .browseForMe, isIncognito { return true }
    switch shell.surface {
    case .browsing: return selectedTab?.isPrivate == true
    case .deck: return isIncognito || selectedTab?.isPrivate == true
    case .start: return isIncognito
    }
  }

  public var showsPrivatePage: Bool {
    if shell.search != nil || shell.cover == .browseForMe || shell.cover == .voiceSearch { return isIncognito }
    if shell.surface == .deck { return isIncognito && deckShowsIncognito() }
    return isShowingPrivate
  }

  public func hidesPrivateContent(in phase: ScenePhase) -> Bool {
    phase != .active && (isShowingPrivate || isClosingPrivateCover || isPrivateDeckBehindDetour || isIncognitoOnScreen)
  }

  private var isPrivateDeckBehindDetour: Bool {
    shell.surface == .deck && modeBeforeDetour == true
  }

  private var isIncognitoOnScreen: Bool {
    !incognitoViews.isEmpty || (shell.surface == .deck && deckShowsIncognito())
  }

  func setIncognitoView(_ id: UUID, isShowing: Bool) {
    if isShowing {
      incognitoViews.insert(id)
    } else {
      incognitoViews.remove(id)
    }
  }
}
