#if os(iOS)
import ArdiaDesign
import SwiftUI

struct RustCrateNoticesPage: View {
  let title: String
  let footer: String
  let notices: RustCrateNotices

  var body: some View {
    Form {
      Section {
        ForEach(notices.crates) { crate in
          NavigationLink {
            RustCrateLicensePage(crate: crate, texts: notices.texts(for: crate))
          } label: {
            VStack(alignment: .leading, spacing: Spacing.scale[2]) {
              Text(verbatim: "\(crate.name) \(crate.version)")
                .textRole(.body)
              Text(verbatim: crate.license)
                .textRole(.tiny)
                .foregroundStyle(SemanticColor.supporting.scheme.style)
            }
          }
        }
      } footer: {
        Text(footer)
          .textRole(.tiny)
      }
    }
    .settingsChrome(title)
  }
}

struct RustCrateLicensePage: View {
  let crate: RustCrateNotices.Crate
  let texts: [RustCrateNotices.LicenseText]
  @Environment(\.settingsActions) private var actions

  var body: some View {
    Form {
      Section {
        LabeledContent(String(localized: "Version"), value: crate.version)
        LabeledContent(String(localized: "License"), value: crate.license)
        if !crate.source.isEmpty {
          ExternalLinkRow(title: String(localized: "Source Code"), systemImage: "chevron.left.forwardslash.chevron.right") {
            actions.run(.openInNewTab(crate.source))
          }
        }
      }
      ForEach(Array(texts.enumerated()), id: \.offset) { _, text in
        Section(text.file) {
          Text(verbatim: text.text)
            .textRole(.tiny)
            .textSelection(.enabled)
        }
      }
    }
    .settingsChrome(crate.name)
  }
}
#endif
