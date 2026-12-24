import ArdiaDesign
import Foundation
import SwiftUI

struct PrivacyCover: ViewModifier {
  let model: AppModel
  @Environment(\.scenePhase) private var scenePhase

  func body(content: Content) -> some View {
    content.overlay {
      if model.hidesPrivateContent(in: scenePhase) {
        ZStack {
          IncognitoColors.panel.color
          IncognitoEyes(size: IncognitoEyes.Size.bar * 2)
            .foregroundStyle(IncognitoColors.caption.color)
        }
        .ignoresSafeArea()
        .accessibilityHidden(true)
        .transaction { $0.animation = nil }
      }
    }
  }
}

private struct IncognitoViewReport: ViewModifier {
  let isShowing: Bool
  @Environment(AppModel.self) private var model
  @State private var id = UUID()

  func body(content: Content) -> some View {
    content
      .onAppear { model.setIncognitoView(id, isShowing: isShowing) }
      .onChange(of: isShowing) { _, showing in model.setIncognitoView(id, isShowing: showing) }
      .onDisappear { model.setIncognitoView(id, isShowing: false) }
  }
}

extension View {
  func privacyCover(_ model: AppModel) -> some View {
    modifier(PrivacyCover(model: model))
  }

  public func hidesInAppSwitcher(whileShowingIncognito isShowing: Bool) -> some View {
    modifier(IncognitoViewReport(isShowing: isShowing))
  }
}
