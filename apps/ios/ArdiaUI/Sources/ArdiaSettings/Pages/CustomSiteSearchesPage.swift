#if os(iOS)
import ArdiaDesign
import ArdiaShell
import SwiftUI

struct CustomSiteSearchesPage: View {
  let core: any CoreServices
  @State private var list: SiteSearchList
  @State private var editing: SiteSearchDraft?

  init(core: any CoreServices) {
    self.core = core
    _list = State(initialValue: SiteSearchList(omnibox: core.omnibox))
  }

  var body: some View {
    Form { SavedSearchSections(list: list, editing: $editing) }
      .settingsChrome(SiteSearchCopy.title)
      .toolbar {
        if !list.searches.isEmpty { EditButton() }
      }
      .onAppear { list.reload() }
      .task { await list.follow(core.events()) }
      .sheet(item: $editing) { SiteSearchEditor(list: list, draft: $0) }
  }
}

struct SavedSearchSections: View {
  let list: SiteSearchList
  @Binding var editing: SiteSearchDraft?

  var body: some View {
    if !list.searches.isEmpty {
      Section {
        ForEach(list.searches) { search in
          Button {
            editing = SiteSearchDraft(editing: search)
          } label: {
            LabeledContent {
              Text(search.keyword)
                .textRole(.supporting)
                .foregroundStyle(SemanticColor.supporting.color)
            } label: {
              TileLabel(title: search.name, systemImage: list.words.systemImage, tint: SettingsTint.blue, detail: search.host)
                .foregroundStyle(SemanticColor.text.color)
            }
          }
          .buttonStyle(.ardiaRow)
          .accessibilityHint(list.words.editHint)
        }
        .onDelete { list.remove(at: $0) }
      } header: {
        if let header = list.words.header { Text(header) }
      } footer: {
        if let failure = list.failure {
          Text(failure)
            .textRole(.tiny)
            .foregroundStyle(SemanticColor.destructive.color)
        }
      }
    }
    Section {
      SettingsActionRow(title: list.words.addRow, systemImage: "plus") { editing = SiteSearchDraft() }
        .disabled(!list.isAvailable)
    } footer: {
      Text(list.isAvailable ? list.words.footer : OmniboxSiteSearchCopy.unavailable)
        .textRole(.tiny)
    }
  }
}

struct SiteSearchEditor: View {
  let list: SiteSearchList
  @State private var draft: SiteSearchDraft
  @State private var refusal: String?
  @State private var removing = false
  @Environment(\.dismiss) private var dismiss
  @Environment(\.haptics) private var haptics
  @FocusState private var focused: Field?

  enum Field: Hashable {
    case name
    case keyword
    case url
  }

  init(list: SiteSearchList, draft: SiteSearchDraft) {
    self.list = list
    _draft = State(initialValue: draft)
  }

  var body: some View {
    NavigationStack {
      Form {
        Section {
          TextField(String(localized: "Name"), text: $draft.name, prompt: Text(verbatim: list.words.sample.name))
            .textInputAutocapitalization(.words)
            .submitLabel(.next)
            .focused($focused, equals: .name)
            .onSubmit { focused = .keyword }
          TextField(String(localized: "Shortcut"), text: $draft.keyword, prompt: Text(verbatim: list.words.sample.keyword))
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()
            .submitLabel(.next)
            .focused($focused, equals: .keyword)
            .onSubmit { focused = .url }
          TextField(String(localized: "URL"), text: $draft.url, prompt: Text(verbatim: list.words.sample.url))
            .keyboardType(.URL)
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()
            .submitLabel(.done)
            .focused($focused, equals: .url)
            .onSubmit(save)
        } footer: {
          if let refusal {
            Label(refusal, systemImage: "exclamationmark.triangle.fill")
              .textRole(.tiny)
              .foregroundStyle(SemanticColor.destructive.color)
          } else {
            Text(SiteSearchCopy.urlFooter)
              .textRole(.tiny)
          }
        }
        if !draft.isNew {
          Section {
            SettingsActionRow(title: list.words.delete, systemImage: "trash.fill", role: .destructive) { removing = true }
          }
        }
      }
      .navigationTitle(draft.isNew ? list.words.add : list.words.edit)
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button(String(localized: "Cancel")) { dismiss() }
        }
        ToolbarItem(placement: .confirmationAction) {
          Button(String(localized: "Save"), action: save)
            .disabled(!draft.canSave)
        }
      }
      .onChange(of: draft) { refusal = nil }
      .asks {
        $0.confirmationDialog(list.words.confirmDelete, isPresented: $removing, titleVisibility: .visible) {
          Button(String(localized: "Delete"), role: .destructive, action: remove)
        }
      }
    }
    .presentationDetents([.medium, .large])
    .onAppear { if draft.isNew { focused = .name } }
  }

  private func save() {
    guard draft.canSave else { return }
    if let message = list.save(draft) {
      haptics?.play(.error)
      refusal = message
      return
    }
    haptics?.play(.success)
    dismiss()
  }

  private func remove() {
    guard let id = draft.searchID else { return }
    if list.remove(id: id) {
      haptics?.play(.warning)
      dismiss()
    } else {
      haptics?.play(.error)
      refusal = list.failure ?? list.words.couldNotRemove
    }
  }
}
#endif
