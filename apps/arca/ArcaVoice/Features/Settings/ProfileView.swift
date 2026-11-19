import SwiftUI
import PhotosUI
import ImageIO
import ArcaVoiceKit

/// Settings → 프로필. One screen, one job: who you are to ARCA.
///
/// Name, one-liner and company go to ARCA Cloud (`ArcaProfileClient`). The
/// photo shown is the one you pick here (kept on this device — the server only
/// stores a URL), else the Google picture the server already holds.
struct ProfileView: View {
    @Environment(\.dismiss) private var dismiss
    @AppStorage("ownerName") private var ownerName = ""

    @State private var profile = ArcaProfileClient.Profile()
    @State private var loaded = false
    @State private var saving = false
    @State private var notice: String?
    @State private var pickedItem: PhotosPickerItem?
    @State private var localPhoto: Data? = ProfilePhotoStore.load()
    #if os(macOS)
    /// Avatar fallback only, read once per visit in `load()`; never written to a field or to defaults.
    @State private var accountName = ""
    #endif

    #if os(macOS)
    var body: some View {
        MacProfileEditor(profile: $profile, pickedItem: $pickedItem, localPhoto: localPhoto,
                         fallbackNames: [accountName, ownerName],
                         loaded: loaded, saving: saving, notice: notice, onSave: save)
            .navigationTitle(L("프로필", "Profile"))
            .task { await load() }
            .onChange(of: pickedItem) { _, item in
                Task { await adopt(item) }
            }
    }
    #else
    var body: some View {
        Form {
            Section {
                VStack(spacing: 12) {
                    PhotosPicker(selection: $pickedItem, matching: .images) {
                        avatar
                    }
                    .buttonStyle(.plain)
                    Text(L("사진 바꾸기", "Change photo"))
                        .font(.footnote.weight(.semibold))
                        .foregroundStyle(ArcaTheme.o1)
                }
                .frame(maxWidth: .infinity)
                .listRowBackground(Color.clear)
            }
            #if os(iOS)
            .listRowBackground(ArcaTheme.surface)
            #endif

            Section {
                TextField(L("이름", "Name"), text: $profile.displayName)
                    .textContentType(.name)
                TextField(L("한 줄 소개", "One-line intro"), text: $profile.headline)
                TextField(L("회사", "Company"), text: $profile.company)
                    .textContentType(.organizationName)
            } footer: {
                Text(L("이름은 녹음 기록에서 내 말에 붙어요.", "Your name labels what you say in transcripts."))
            }
            #if os(iOS)
            .listRowBackground(ArcaTheme.surface)
            #endif

            Section {
                Button {
                    save()
                } label: {
                    HStack {
                        Spacer()
                        if saving { ProgressView() } else { Text(L("저장", "Save")).fontWeight(.semibold) }
                        Spacer()
                    }
                }
                .disabled(saving || !loaded)
                if let notice {
                    Text(notice).font(.footnote).foregroundStyle(ArcaTheme.mute)
                }
            }
            #if os(iOS)
            .listRowBackground(ArcaTheme.surface)
            #endif
        }
        .formStyle(.grouped)
        #if os(iOS)
        .scrollContentBackground(.hidden)
        .background(ArcaTheme.bg)
        #endif
        .navigationTitle(L("프로필", "Profile"))
        #if os(iOS)
        .navigationBarTitleDisplayMode(.inline)
        #endif
        .task { await load() }
        .onChange(of: pickedItem) { _, item in
            Task { await adopt(item) }
        }
    }

    // MARK: - Avatar

    private var avatar: some View {
        Group {
            if let localPhoto, let image = platformImage(localPhoto) {
                image.resizable().scaledToFill()
            } else if let url = URL(string: profile.avatarUrl), !profile.avatarUrl.isEmpty {
                AsyncImage(url: url) { phase in
                    if let image = phase.image { image.resizable().scaledToFill() } else { initial }
                }
            } else {
                initial
            }
        }
        .frame(width: 96, height: 96)
        .clipShape(Circle())
        .overlay(Circle().stroke(ArcaTheme.line2, lineWidth: 1))
        .accessibilityLabel(L("프로필 사진", "Profile photo"))
    }

    private var initial: some View {
        ZStack {
            ArcaTheme.surface3
            Text(String(profile.displayName.trimmingCharacters(in: .whitespaces).prefix(1)).uppercased())
                .font(.system(size: 36, weight: .semibold))
                .foregroundStyle(ArcaTheme.o1)
        }
    }

    private func platformImage(_ data: Data) -> Image? {
        UIImage(data: data).map(Image.init(uiImage:))
    }
    #endif

    private func adopt(_ item: PhotosPickerItem?) async {
        guard let item, let data = try? await item.loadTransferable(type: Data.self),
              let small = ProfilePhotoStore.save(data) else { return }
        localPhoto = small
    }

    // MARK: - Cloud

    private func load() async {
        #if os(macOS)
        accountName = AccountDefaults.string("cloudAccountName") ?? ""
        #endif
        let remote = await ArcaProfileClient.fetch()
        if let remote { profile = remote }
        // Nothing on the server yet: start from what Google told the app at
        // sign-in, so the name field is never blank for a signed-in user.
        if profile.displayName.isEmpty {
            profile.displayName = AccountDefaults.string("cloudAccountName") ?? ""
        }
        if remote == nil {
            notice = ArcaCloudAccount.storedToken == nil
                ? L("프로필을 저장하려면 Arca 계정을 연결하세요.", "Link your Arca account to save a profile.")
                : L("지금은 연결할 수 없어요. 저장은 나중에 다시 눌러주세요.", "Can't reach Arca right now. Try saving again later.")
        }
        loaded = true
        #if DEBUG
        if ProcessInfo.processInfo.arguments.contains("-profileDemo") {
            profile = .init(displayName: "민성", headline: "회의를 기록으로 바꾸는 사람", company: "THE ZONE")
            notice = nil
        }
        #endif
    }

    private func save() {
        guard ArcaCloudAccount.storedToken != nil else { return }
        saving = true
        notice = nil
        Task { @MainActor in
            let saved = await ArcaProfileClient.save(profile)
            saving = false
            guard let saved else {
                notice = L("저장하지 못했어요. 다시 눌러주세요.", "Couldn't save. Tap to try again.")
                return
            }
            profile = saved
            let name = saved.displayName.trimmingCharacters(in: .whitespacesAndNewlines)
            if !name.isEmpty { ownerName = name }
            dismiss()
        }
    }
}

#if os(macOS)
/// Presentation only: the destination owns loading, photo import and saving.
struct MacProfileEditor: View {
    @Binding var profile: ArcaProfileClient.Profile
    @Binding var pickedItem: PhotosPickerItem?
    let localPhoto: Data?
    /// What the Profile page shows for the owner while the name field is blank.
    let fallbackNames: [String]
    let loaded: Bool
    let saving: Bool
    let notice: String?
    let onSave: () -> Void

    var body: some View {
        MacSettingsPage {
            Section {
                HStack(spacing: 16) {
                    let name = ([profile.displayName] + fallbackNames)
                        .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
                        .first { !$0.isEmpty } ?? L("나", "Me")
                    let remotePhoto = profile.avatarUrl
                    PhotosPicker(selection: $pickedItem, matching: .images) {
                        ProfileIdentityAvatar(name: name, photo: localPhoto, url: remotePhoto, size: 64)
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(L("프로필 사진", "Profile photo"))
                    .pointerStyle(.link)
                    PhotosPicker(selection: $pickedItem, matching: .images) {
                        Text(L("사진 바꾸기", "Change photo"))
                    }
                    .pointerStyle(.link)
                }
            }
            Section {
                TextField(L("이름", "Name"), text: $profile.displayName)
                    .textContentType(.name)
                    .macSettingsField(L("이름", "Name"))
                TextField(L("한 줄 소개", "One-line intro"), text: $profile.headline, axis: .vertical)
                    .padding(.vertical, 12)
                    .macSettingsField(L("한 줄 소개", "One-line intro"))
                TextField(L("회사", "Company"), text: $profile.company, axis: .vertical)
                    .textContentType(.organizationName)
                    .padding(.vertical, 12)
                    .macSettingsField(L("회사", "Company"))
                HStack(spacing: 12) {
                    Button(action: onSave) {
                        Text(L("저장", "Save"))
                            .opacity(saving ? 0 : 1)
                            .overlay { if saving { ProgressView().controlSize(.small) } }
                    }
                    .fixedSize()
                    .disabled(saving || !loaded)
                    .pointerStyle(saving || !loaded ? nil : .link)
                    if let notice {
                        Text(notice)
                            .arcaTypography(size: 13, lineHeight: 18)
                            .foregroundStyle(ArcaTheme.dim)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
            } footer: {
                Text(L("이름은 녹음 기록에서 내 말에 붙어요.", "Your name labels what you say in transcripts."))
            }
        }
    }
}

#endif
/// The picked photo, downscaled to a small JPEG in Application Support.
enum ProfilePhotoStore {
    private static var url: URL? {
        try? FileManager.default.url(for: .applicationSupportDirectory, in: .userDomainMask,
                                     appropriateFor: nil, create: true)
            .appendingPathComponent("profile-photo.jpg")
    }

    static func load() -> Data? { url.flatMap { try? Data(contentsOf: $0) } }

    /// Returns the stored (resized) bytes, or nil if the data isn't an image.
    static func save(_ data: Data) -> Data? {
        guard let url, let source = CGImageSourceCreateWithData(data as CFData, nil),
              let thumb = CGImageSourceCreateThumbnailAtIndex(source, 0, [
                  kCGImageSourceCreateThumbnailFromImageAlways: true,
                  kCGImageSourceCreateThumbnailWithTransform: true,
                  kCGImageSourceThumbnailMaxPixelSize: 512,
              ] as CFDictionary),
              let out = CFDataCreateMutable(nil, 0),
              let dest = CGImageDestinationCreateWithData(out, "public.jpeg" as CFString, 1, nil)
        else { return nil }
        CGImageDestinationAddImage(dest, thumb, [kCGImageDestinationLossyCompressionQuality: 0.85] as CFDictionary)
        guard CGImageDestinationFinalize(dest) else { return nil }
        let bytes = out as Data
        try? bytes.write(to: url, options: .atomic)
        return bytes
    }
}
