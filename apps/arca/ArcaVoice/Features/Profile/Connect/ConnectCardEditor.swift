import SwiftUI
import PhotosUI
import ArcaVoiceKit

/// Field-level messages, shown once a value breaks a rule (and for an empty
/// name only after the first save attempt).
extension ConnectEditorModel {
    func message(for field: ConnectCardField) -> String? {
        let limit = switch field {
        case .name: ConnectCard.nameLimit
        case .role: ConnectCard.roleLimit
        case .company: ConnectCard.companyLimit
        case .bio: ConnectCard.bioLimit
        }
        if problems.contains(.tooLong(field)) {
            return L("\(limit)자까지 쓸 수 있어요.", "Up to \(limit) characters.")
        }
        if field == .name, attempted, problems.contains(.nameMissing) {
            return L("이름을 입력해주세요.", "Enter your name.")
        }
        return nil
    }

    func linkMessage(_ index: Int) -> String? {
        let compact = links.enumerated().filter { !$0.element.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }.map(\.offset)
        guard let position = compact.firstIndex(of: index) else { return nil }
        for problem in problems {
            switch problem {
            case .linkNotHTTPS(position): return L("https://로 시작해야 해요.", "Must start with https://.")
            case .linkTooLong(position): return L("200자까지 쓸 수 있어요.", "Up to 200 characters.")
            case .linkInvalid(position): return L("웹 주소 형식이 아니에요.", "This isn't a web address.")
            default: continue
            }
        }
        return nil
    }

    var handleMessage: String? {
        guard handleEditable, !handle.isEmpty || attempted, !handleValid else { return nil }
        return L("핸들은 1~32자예요. 영문 소문자, 숫자, 밑줄, 하이픈만 쓸 수 있고 첫 글자는 영문이나 숫자예요.", "1 to 32 lowercase letters, numbers, _ or -, starting with a letter or number.")
    }

    /// Text binding that keeps the card and the editor in step.
    func binding(_ keyPath: WritableKeyPath<ConnectCard, String>) -> Binding<String> {
        Binding(get: { self.card[keyPath: keyPath] }, set: { self.card[keyPath: keyPath] = $0; self.saved = false })
    }

    func linkBinding(_ index: Int) -> Binding<String> {
        Binding(get: { self.links[index] }, set: { self.links[index] = $0; self.saved = false })
    }

    var handleBinding: Binding<String> {
        Binding(get: { self.handle }, set: { self.handle = $0.lowercased(); self.saved = false; self.confirmingRename = false })
    }
}

/// The confirmation a handle change needs (contract §7 and §8).
struct ConnectRenameConfirmation: View {
    let editor: ConnectEditorModel
    var onConfirm: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Label(L("핸들을 바꿀까요?", "Change your handle?"), systemImage: "exclamationmark.triangle")
                .arcaTypography(size: 15, lineHeight: 20, weight: .semibold, tracking: -0.15)
                .foregroundStyle(ArcaTheme.o1)
            Text(ConnectCopy.renameWarning(old: editor.existing?.handle ?? "", new: editor.handle))
                .arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.dim)
                .fixedSize(horizontal: false, vertical: true)
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 10) { actions }
                VStack(spacing: 10) { actions }
            }
        }
    }

    @ViewBuilder private var actions: some View {
        ConnectPill(title: L("핸들 바꾸기", "Change handle"), action: onConfirm)
        ConnectPill(title: L("예전 핸들 유지", "Keep the old handle")) { editor.cancelRename() }
    }
}

struct ConnectEditorStatus: View {
    let editor: ConnectEditorModel
    var body: some View {
        if editor.keyLost {
            Text(L("이 기기에 명함 열쇠를 저장하지 못했어요. 핸들은 나중에 바꿀 수 없고, 이 명함으로 보낸 연락처는 ARCA Connect에서 읽을 수 없어요.",
                   "This device couldn't keep the card's key. You can't change the handle later, and ARCA Connect can't read contact details sent to this card."))
                .arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.o1)
                .fixedSize(horizontal: false, vertical: true)
        }
        if let error = editor.error {
            Text(error.message).arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.o1)
                .fixedSize(horizontal: false, vertical: true)
        } else if editor.saved {
            Label(L("저장했어요", "Saved"), systemImage: "checkmark")
                .arcaTypography(size: 13, lineHeight: 18).foregroundStyle(SettingsStatusColor.success)
        } else if editor.attempted && (!editor.problems.isEmpty || !editor.handleValid) {
            Text(L("표시한 칸을 고친 뒤 다시 저장해주세요.", "Fix the marked fields, then save again."))
                .arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.o1)
        }
    }
}

/// Loading and load-failure screens of an editor that opens an existing card.
struct ConnectEditorGate<Content: View>: View {
    let editor: ConnectEditorModel
    @ViewBuilder var content: () -> Content
    var body: some View {
        switch editor.stage {
        case .loading:
            HStack(spacing: 8) {
                ProgressView().controlSize(.small)
                Text(L("ARCA Connect에서 명함을 불러오는 중이에요", "Loading your card from ARCA Connect"))
                    .arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.dim)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        case .failed:
            VStack(alignment: .leading, spacing: 12) {
                Text((editor.error ?? .network).message)
                    .arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.dim)
                    .fixedSize(horizontal: false, vertical: true)
                ConnectPill(title: L("다시 시도", "Try again")) { Task { await editor.start() } }
            }
        case .ready:
            content()
        }
    }
}

#if os(iOS)
/// iPhone card editor (Figma `tab-card`).
struct ConnectCardEditor: View {
    let model: ConnectCardModel?
    @State private var editor: ConnectEditorModel
    @State private var pickedItem: PhotosPickerItem?
    @State private var copied = false
    /// Bumped after Done so the page scrolls to the first thing to fix.
    @State private var scrollRequest = 0
    @FocusState private var focused: Bool
    @Environment(\.dismiss) private var dismiss

    init(model: ConnectCardModel?, editor: ConnectEditorModel) {
        self.model = model
        _editor = State(initialValue: editor)
    }

    var body: some View {
        ProfilePage {
            ArcaFloatingHeader {
                ArcaHeaderRoundButton(symbol: "chevron.left", label: L("뒤로", "Back")) { dismiss() }
            } center: {
                ArcaHeaderTitlePill(title: editor.isNew ? L("명함 만들기", "Create card") : L("명함 편집", "Edit card"))
            } trailing: {
                if editor.stage == .ready {
                    ArcaHeaderCapsuleButton(title: editor.saving ? "…" : L("완료", "Done")) { save() }
                        .disabled(!editor.canSubmit)
                        .accessibilityLabel(editor.saving ? L("저장하는 중", "Saving") : L("완료", "Done"))
                }
            }
        } content: {
            ConnectEditorGate(editor: editor) {
              ScrollViewReader { proxy in
               VStack(alignment: .leading, spacing: 12) {
                ArcaInfoCard {
                    ProfileCardTitle(title: L("공개 명함", "Public card"), symbol: "person.text.rectangle")
                    let preview = ConnectCardPreview(name: editor.card.name, role: editor.card.role, company: editor.card.company,
                                                     bio: editor.card.bio, photo: editor.pickedPhoto, photoURL: editor.photoURL)
                    PhotosPicker(selection: $pickedItem, matching: .images) { preview }
                    .buttonStyle(.plain)
                    .accessibilityHint(L("사진 바꾸기", "Change photo"))
                    HStack(spacing: 16) {
                        let pickTitle = editor.hasPhoto ? L("사진 바꾸기", "Change photo") : L("사진 넣기", "Add photo")
                        PhotosPicker(selection: $pickedItem, matching: .images) {
                            Text(pickTitle).foregroundStyle(ArcaTheme.link).frame(minHeight: 44).contentShape(Rectangle())
                        }
                        if editor.hasPhoto {
                            Button { editor.removePhoto() } label: {
                                Text(L("사진 삭제", "Remove photo")).foregroundStyle(ArcaTheme.link).frame(minHeight: 44).contentShape(Rectangle())
                            }
                        }
                    }
                    .arcaTypography(size: 15, lineHeight: 20).buttonStyle(.plain)
                    Text(ConnectCopy.publicCardNote)
                        .arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.dim)
                        .fixedSize(horizontal: false, vertical: true)
                }
                ArcaInfoCard {
                    ProfileCardTitle(title: L("나에 대해", "About you"), symbol: "person")
                        .id("about")
                    ArcaInfoFields {
                        field(L("이름", "Your name"), text: editor.binding(\.name), message: editor.message(for: .name))
                            .textContentType(.name)
                        field(L("하는 일", "What you do"), text: editor.binding(\.role), message: editor.message(for: .role))
                            .textContentType(.jobTitle)
                        field(L("회사", "Company"), text: editor.binding(\.company), message: editor.message(for: .company))
                            .textContentType(.organizationName)
                        field(L("한 줄 소개", "One line"), text: editor.binding(\.bio), message: editor.message(for: .bio), axis: .vertical)
                    }
                }
                ArcaInfoCard {
                    ProfileCardTitle(title: L("링크", "Links"), symbol: "link")
                        .id("links")
                    ArcaInfoFields {
                        ForEach(editor.links.indices, id: \.self) { index in
                            field(L("링크 \(index + 1)", "Link \(index + 1)"), text: editor.linkBinding(index),
                                  message: editor.linkMessage(index), prompt: "https://")
                                .keyboardType(.URL).textInputAutocapitalization(.never).autocorrectionDisabled()
                        }
                    }
                }
                ArcaInfoCard {
                    ProfileCardTitle(title: L("반지 링크", "Your ring link"), symbol: "at")
                        .id("ring")
                    if editor.handleEditable {
                        field(L("핸들", "Handle"), text: editor.handleBinding, message: editor.handleMessage, prompt: L("영문 소문자와 숫자", "lowercase letters and numbers"))
                            .textInputAutocapitalization(.never).autocorrectionDisabled().keyboardType(.asciiCapable)
                        Text(L("반지가 여는 주소: \(ConnectCopy.ringLink(editor.handle.isEmpty ? "…" : editor.handle))",
                               "What the ring opens: \(ConnectCopy.ringLink(editor.handle.isEmpty ? "…" : editor.handle))"))
                            .arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.dim)
                    } else {
                        ArcaInfoField(label: L("반지가 여는 주소", "What the ring opens"), value: ConnectCopy.ringLink(editor.handle))
                        Text(ConnectCopy.handleReadOnly)
                            .arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.dim)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    if !editor.isNew, let url = editor.existing?.shareURL {
                        ConnectPill(title: copied ? L("복사했어요", "Copied") : L("링크 복사", "Copy link")) {
                            UIPasteboard.general.url = url
                            copied = true
                            UIAccessibility.post(notification: .announcement, argument: L("복사했어요", "Copied"))
                        }
                    }
                }
                if editor.confirmingRename {
                    ArcaInfoCard { ConnectRenameConfirmation(editor: editor) { confirmRename() } }
                        .id("confirm")
                }
                VStack(alignment: .leading, spacing: 0) {
                    ConnectEditorStatus(editor: editor).padding(.horizontal, 18)
                    Color.clear.frame(height: 1)
                }
                .id("status")
               }
               .onChange(of: editor.confirmingRename) { _, open in
                   guard open else { return }
                   focused = false
                   withAnimation { proxy.scrollTo("confirm", anchor: .center) }
               }
               .onChange(of: scrollRequest) { _, _ in
                   guard let target = editor.problemAnchor else { return }
                   focused = false
                   withAnimation { proxy.scrollTo(target, anchor: target == "status" ? .bottom : .top) }
               }
               #if DEBUG
               .task {
                   // Simulator screenshots: bring the state on screen once the page has laid out.
                   guard let scene = UserDefaults.standard.string(forKey: "arcaConnectScene"),
                         let target = ConnectFixtures.scrollTarget(String(scene.dropFirst("editor-".count))) else { return }
                   try? await Task.sleep(for: .milliseconds(600))
                   withAnimation(nil) { proxy.scrollTo(target, anchor: target == "links" ? .top : target == "confirm" ? .center : .bottom) }
               }
               #endif
              }
            }
        }
        .task { await editor.start() }
        .onChange(of: pickedItem) { _, item in
            guard let item else { return }
            Task {
                // Cleared so picking the same photo again (after "Remove photo") still arrives.
                pickedItem = nil
                guard let data = try? await item.loadTransferable(type: Data.self) else {
                    editor.error = .badPhoto
                    return
                }
                editor.pick(data)
            }
        }
        .task(id: copied) {
            guard copied else { return }
            try? await Task.sleep(for: .seconds(2))
            copied = false
        }
    }

    private func field(_ label: String, text: Binding<String>, message: String?, prompt: String? = nil,
                       axis: Axis = .horizontal) -> some View {
        VStack(alignment: .leading, spacing: 1) {
            Text(label).arcaTypography(size: 13, lineHeight: 16).foregroundStyle(ArcaTheme.dim)
            TextField(label, text: text, prompt: Text(prompt ?? label).foregroundStyle(ArcaTheme.placeholder), axis: axis)
                .arcaTypography(size: 15, lineHeight: 20, tracking: -0.15).foregroundStyle(ArcaTheme.ink)
                .frame(minHeight: 28)
                .focused($focused)
            if let message {
                Text(message).arcaTypography(size: 12, lineHeight: 16).foregroundStyle(ArcaTheme.o1)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func save() {
        let start = editor.requestSave()
        scrollRequest += 1
        guard start else { return }
        focused = false
        Task { finish(await editor.save(into: model)) }
    }

    private func confirmRename() {
        Task { finish(await editor.save(into: model, confirmedRename: true)) }
    }

    /// Closes after a clean save. A lost key keeps the editor open so its line is read.
    private func finish(_ ok: Bool) {
        if ok && !editor.keyLost { dismiss() } else { scrollRequest += 1 }
    }
}
#endif

#if os(macOS)
/// Mac card editor, in the Settings style of the profile editor.
struct ConnectCardEditor: View {
    let model: ConnectCardModel?
    @State private var editor: ConnectEditorModel
    @State private var pickedItem: PhotosPickerItem?

    init(model: ConnectCardModel?, editor: ConnectEditorModel) {
        self.model = model
        _editor = State(initialValue: editor)
    }

    var body: some View {
        Group {
            if editor.stage == .ready {
                form
            } else {
                MacSettingsPage {
                    Section { ConnectEditorGate(editor: editor) { EmptyView() } } header: { Text(ConnectCopy.myCard) }
                }
            }
        }
        .navigationTitle(editor.isNew ? L("명함 만들기", "Create card") : L("명함 편집", "Edit card"))
        .task { await editor.start() }
        .onChange(of: pickedItem) { _, item in
            guard let item else { return }
            Task {
                // Cleared so picking the same photo again (after "Remove photo") still arrives.
                pickedItem = nil
                guard let data = try? await item.loadTransferable(type: Data.self) else {
                    editor.error = .badPhoto
                    return
                }
                editor.pick(data)
            }
        }
    }

    private var form: some View {
        MacSettingsPage {
            Section {
                ConnectCardPreview(name: editor.card.name, role: editor.card.role, company: editor.card.company,
                                   bio: editor.card.bio, photo: editor.pickedPhoto, photoURL: editor.photoURL)
                HStack(spacing: 12) {
                    let pickTitle = editor.hasPhoto ? L("사진 바꾸기", "Change photo") : L("사진 넣기", "Add photo")
                    PhotosPicker(selection: $pickedItem, matching: .images) { Text(pickTitle) }
                    .pointerStyle(.link)
                    if editor.hasPhoto {
                        Button(L("사진 삭제", "Remove photo")) { editor.removePhoto() }
                    }
                }
            } header: {
                Text(L("공개 명함", "Public card"))
            } footer: {
                Text(ConnectCopy.publicCardNote)
            }
            Section {
                textField(L("이름", "Your name"), text: editor.binding(\.name), message: editor.message(for: .name))
                textField(L("하는 일", "What you do"), text: editor.binding(\.role), message: editor.message(for: .role))
                textField(L("회사", "Company"), text: editor.binding(\.company), message: editor.message(for: .company))
                textField(L("한 줄 소개", "One line"), text: editor.binding(\.bio), message: editor.message(for: .bio), vertical: true)
            } header: {
                Text(L("나에 대해", "About you"))
            }
            Section {
                ForEach(editor.links.indices, id: \.self) { index in
                    textField(L("링크 \(index + 1)", "Link \(index + 1)"), text: editor.linkBinding(index),
                              message: editor.linkMessage(index), prompt: "https://")
                }
            } header: {
                Text(L("링크", "Links"))
            } footer: {
                Text(L("https://로 시작하는 주소를 3개까지 넣을 수 있어요.", "Up to 3 addresses that start with https://."))
            }
            Section {
                if editor.handleEditable {
                    textField(L("핸들", "Handle"), text: editor.handleBinding, message: editor.handleMessage,
                              prompt: L("영문 소문자와 숫자", "lowercase letters and numbers"))
                    LabeledContent(L("반지가 여는 주소", "What the ring opens"),
                                   value: ConnectCopy.ringLink(editor.handle.isEmpty ? "…" : editor.handle))
                } else {
                    LabeledContent(L("반지가 여는 주소", "What the ring opens"), value: ConnectCopy.ringLink(editor.handle))
                }
                if editor.confirmingRename {
                    ConnectRenameConfirmation(editor: editor) { Task { _ = await editor.save(into: model, confirmedRename: true) } }
                }
                if editor.isNew {
                    Text(ConnectCopy.macCreateNote)
                        .arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.dim)
                        .fixedSize(horizontal: false, vertical: true)
                }
                HStack(spacing: 12) {
                    Button(action: save) {
                        Text(editor.isNew ? L("명함 만들기", "Create card") : L("저장", "Save"))
                            .opacity(editor.saving ? 0 : 1)
                            .overlay { if editor.saving { ProgressView().controlSize(.small) } }
                    }
                    .fixedSize()
                    .disabled(!editor.canSubmit)
                    .accessibilityLabel(editor.saving ? L("저장하는 중", "Saving") : (editor.isNew ? L("명함 만들기", "Create card") : L("저장", "Save")))
                    ConnectEditorStatus(editor: editor)
                }
            } header: {
                Text(L("반지 링크", "Your ring link"))
            } footer: {
                Text(editor.handleEditable ? ConnectCopy.ringNote : ConnectCopy.handleReadOnly)
            }
        }
    }

    private func textField(_ title: String, text: Binding<String>, message: String?, prompt: String? = nil,
                           vertical: Bool = false) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            TextField(title, text: text, prompt: Text(prompt ?? title), axis: vertical ? .vertical : .horizontal)
                .padding(.vertical, vertical ? 12 : 0)
                .macSettingsField(title)
            if let message {
                Text(message).arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.o1)
            }
        }
    }

    private func save() {
        guard editor.requestSave() else { return }
        Task { _ = await editor.save(into: model) }
    }
}
#endif
