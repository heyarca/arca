import SwiftUI
import PhotosUI
import ArcaVoiceKit

extension ConnectError {
    /// One sentence for the editor or the Profile card.
    var message: String {
        switch self {
        case .signInRequired: L("명함을 저장하려면 ARCA 계정에 로그인해주세요.", "Sign in to your ARCA account to save your card.")
        case .handleTaken: L("이미 쓰이는 핸들이에요. 다른 핸들을 골라주세요.", "That handle is taken. Pick another one.")
        case .badHandle: L("핸들은 영문 소문자, 숫자, _, - 로 1~32자이고 영문이나 숫자로 시작해요.", "A handle is 1 to 32 lowercase letters, numbers, _ or -, starting with a letter or number.")
        case .badCard: L("이름(필수, 40자까지)과 다른 칸의 길이를 확인해주세요.", "Check the name (required, up to 40 characters) and the length of the other fields.")
        case .badLinks: L("링크는 https:// 로 시작하고, 3개까지, 각각 200자까지예요.", "Links start with https://, up to 3, each up to 200 characters.")
        case .badPhoto: L("이 사진은 쓸 수 없어요. 다른 사진을 골라주세요.", "This photo can't be used. Pick another one.")
        case .photoTooLarge: L("사진을 줄여도 150KB보다 커요. 다른 사진을 골라주세요.", "This photo is still over 150 KB after shrinking. Pick another one.")
        case .tooManyCards: L("한 계정에는 명함을 3개까지 만들 수 있어요.", "An ARCA account can have up to 3 cards.")
        case .notYourCard: L("이 명함은 내 ARCA 계정에 연결돼 있지 않아요.", "This card isn't linked to your ARCA account.")
        case .renameNeedsOwnerToken: L("이 명함의 핸들은 iPhone의 ARCA Connect에서 바꿀 수 있어요.", "This card's handle can be changed in ARCA Connect on iPhone.")
        case .badProof: L("ARCA 계정을 확인하지 못했어요. 다시 시도해주세요.", "Couldn't confirm your ARCA account. Try again.")
        case .unavailable, .network, .rateLimited, .unexpected:
            L("ARCA Connect에 연결할 수 없어요. 잠시 뒤에 다시 시도해주세요.", "Can't reach ARCA Connect. Try again in a moment.")
        }
    }
}

enum ConnectCopy {
    static var title: String { "ARCA Connect" }
    static var myCard: String { L("내 명함", "My card") }
    static var ringNote: String {
        L("반지는 iPhone의 ARCA Connect에서 기록해요.", "Your ring is written in ARCA Connect on iPhone.")
    }
    static var handleReadOnly: String {
        L("핸들은 iPhone의 ARCA Connect에서 바꿀 수 있어요. 반지도 거기서 다시 기록해요.",
          "You can change the handle in ARCA Connect on iPhone, where the ring is written again.")
    }
    static func renameWarning(old: String, new: String) -> String {
        L("핸들을 \(old)에서 \(new)(으)로 바꿔요. 예전 핸들로 기록한 반지는 iPhone의 ARCA Connect에서 다시 기록할 때까지 이 명함을 열지 못해요. 예전 핸들은 누구나 가져갈 수 있게 돼요.",
          "This changes your handle from \(old) to \(new). A ring written with the old handle stops opening this card until you write it again in ARCA Connect on iPhone. The old handle becomes free for anyone to take.")
    }
    static func ringLink(_ handle: String) -> String { "hi.heyarca.app/\(handle)" }
}

/// The photo, name, role, company and one-liner the way the public card shows them.
struct ConnectCardPreview: View {
    var name: String
    var role: String
    var company: String
    var bio: String
    var photo: Data? = nil
    var photoURL: String? = nil

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 12) {
                ProfileIdentityAvatar(name: name.isEmpty ? "?" : name, photo: photo, url: photoURL ?? "", size: 48)
                VStack(alignment: .leading, spacing: 2) {
                    Text(name.isEmpty ? L("이름", "Your name") : name)
                        .arcaTypography(size: 16, lineHeight: 20, weight: .semibold, tracking: -0.16)
                        .foregroundStyle(name.isEmpty ? ArcaTheme.mute : ArcaTheme.ink)
                    let line = [role, company].filter { !$0.isEmpty }.joined(separator: " · ")
                    if !line.isEmpty {
                        Text(line).arcaTypography(size: 13, lineHeight: 16).foregroundStyle(ArcaTheme.dim)
                    }
                }.frame(maxWidth: .infinity, alignment: .leading)
            }
            if !bio.isEmpty { Text(bio).arcaTypography(size: 15, lineHeight: 20, tracking: -0.15) }
        }
        .padding(14).frame(maxWidth: .infinity, alignment: .leading)
        .background(ArcaTheme.surface2, in: RoundedRectangle(cornerRadius: 20))
        .overlay(RoundedRectangle(cornerRadius: 20).strokeBorder(ArcaTheme.ink.opacity(0.05)))
    }
}

extension ConnectCardPreview {
    init(card: ConnectOwnerCard, photo: Data?) {
        let c = card.card ?? ConnectCard()
        self.init(name: c.name, role: c.role, company: c.company, bio: c.bio, photo: photo, photoURL: card.photoUrl)
    }
}

/// A capsule action whose whole capsule is clickable.
struct ConnectPill: View {
    var title: String
    var symbol: String? = nil
    var action: () -> Void

    var body: some View {
        Button(action: action) {
            ArcaInsetPill {
                if let symbol { Label(title, systemImage: symbol) } else { Text(title) }
            }
            .contentShape(Capsule())
        }
        .buttonStyle(.plain)
        #if os(macOS)
        .arcaInteractiveCursor()
        #endif
    }
}

struct ConnectSharePill: View {
    var url: URL
    var body: some View {
        ShareLink(item: url) {
            ArcaInsetPill { Text(L("링크 공유", "Share link")) }.contentShape(Capsule())
        }
        .buttonStyle(.plain)
        #if os(macOS)
        .arcaInteractiveCursor()
        #endif
    }
}

/// The public web card's address; opens it.
struct ConnectHandleLink: View {
    var card: ConnectOwnerCard
    var body: some View {
        if let url = card.ringURL {
            Link(destination: url) {
                Text(ConnectCopy.ringLink(card.handle))
                    .arcaTypography(size: 13, lineHeight: 16, weight: .medium)
                    .foregroundStyle(ArcaTheme.dim).lineLimit(1).truncationMode(.middle)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(L("공개 명함 열기", "Open your public card"))
            #if os(macOS)
            .arcaInteractiveCursor()
            #endif
        }
    }
}

/// The state-specific part of the Profile card: sentence and actions.
/// Title and preview belong to the caller (the Mac keeps its own "My card" layout).
struct ConnectCardStateContent<AccountPage: View>: View {
    let model: ConnectCardModel
    var onEdit: (ConnectEditorRequest) -> Void
    @ViewBuilder var accountPage: () -> AccountPage
    @State private var signingIn = false

    var body: some View {
        switch model.phase {
        case .loading:
            HStack(spacing: 8) {
                ProgressView().controlSize(.small)
                note(L("명함을 확인하는 중이에요", "Checking your card"))
            }
        case .notSignedIn:
            note(L("ARCA 앱에서 명함을 만들고 고치려면 ARCA 계정에 로그인해야 해요. 이 기기를 계정에 연결하면 돼요.",
                   "To make and edit your card in the ARCA app, sign in to your ARCA account. This links this device to the account."))
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 10) { signInActions }
                VStack(spacing: 10) { signInActions }
            }
        case .create:
            note(L("반지를 대거나 링크를 연 사람이 받는 명함이에요. 이름, 하는 일, 사진, 링크를 넣을 수 있어요.",
                   "This is the card people get when they tap your ring or open your link: your name, what you do, a photo and links."))
            ConnectPill(title: L("명함 만들기", "Create your card")) { onEdit(ConnectEditorRequest(ownerId: nil)) }
        case .olderPairing(let handles):
            note(L("ARCA Connect에서 만든 명함(\(handles.map { ConnectCopy.ringLink($0.handle) }.joined(separator: ", ")))은 iPhone에서 최신 ARCA Connect를 한 번 열면 여기에 나타나요.",
                   "The card you made in ARCA Connect (\(handles.map { ConnectCopy.ringLink($0.handle) }.joined(separator: ", "))) appears here after you open the updated ARCA Connect on your iPhone once."))
            ConnectPill(title: L("대신 새 명함 만들기", "Create a new card instead")) { onEdit(ConnectEditorRequest(ownerId: nil)) }
        case .cards(let cards):
            if let card = cards.first {
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: 10) { cardActions(card) }
                    VStack(spacing: 10) { cardActions(card) }
                }
                .contextMenu {
                    ForEach(cards) { other in
                        Button(L("\(other.handle) 편집", "Edit \(other.handle)")) { onEdit(ConnectEditorRequest(ownerId: other.ownerId)) }
                    }
                }
                note(ConnectCopy.ringNote)
            }
        case .unreachable:
            note(L("지금은 ARCA Connect에 연결할 수 없어요. 명함은 그대로 있어요. 잠시 뒤에 다시 시도해주세요.",
                   "Can't reach ARCA Connect right now. Your card is unchanged. Try again in a moment."))
            ConnectPill(title: L("다시 시도", "Try again")) { Task { await model.load() } }
        }
    }

    @ViewBuilder private var signInActions: some View {
        ConnectPill(title: signingIn ? L("여는 중이에요", "Opening") : L("Google로 로그인", "Sign in with Google")) {
            signingIn = true
            Task { @MainActor in
                if await GoogleSignIn.shared.signIn() != nil {
                    NotificationCenter.default.post(name: .arcaCloudLinked, object: nil)
                    await model.load()
                }
                signingIn = false
            }
        }
        .disabled(signingIn)
        NavigationLink { accountPage() } label: {
            ArcaInsetPill { Text(L("기기 연결 코드", "Device link code")) }.contentShape(Capsule())
        }
        .buttonStyle(.plain)
        #if os(macOS)
        .arcaInteractiveCursor()
        #endif
    }

    @ViewBuilder private func cardActions(_ card: ConnectOwnerCard) -> some View {
        ConnectPill(title: L("명함 편집", "Edit card")) { onEdit(ConnectEditorRequest(ownerId: card.ownerId)) }
        if let url = card.shareURL { ConnectSharePill(url: url) }
    }

    private func note(_ text: String) -> some View {
        Text(text).arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.dim)
            .fixedSize(horizontal: false, vertical: true)
    }
}

/// The iPhone Profile card (Figma `tab-profile`): "My card" with the handle
/// and a preview once a card exists, "ARCA Connect" before.
struct ConnectProfileCard<AccountPage: View>: View {
    let model: ConnectCardModel
    var onEdit: (ConnectEditorRequest) -> Void
    @ViewBuilder var accountPage: () -> AccountPage

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            if let card = model.card {
                HStack(spacing: 8) {
                    ProfileCardTitle(title: ConnectCopy.myCard, symbol: "person.text.rectangle")
                    ConnectHandleLink(card: card)
                }
                ConnectCardPreview(card: card, photo: model.uploadedPhotos[card.ownerId])
            } else {
                ProfileCardTitle(title: ConnectCopy.title, symbol: "person.crop.rectangle")
            }
            ConnectCardStateContent(model: model, onEdit: onEdit, accountPage: accountPage)
        }
        .task { await model.load() }
    }
}

/// The existing ARCA account page (ARCA Cloud section with the device link
/// code), reached from the "not signed in" state.
struct ConnectAccountPage: View {
    var body: some View {
        Form {
            ArcaCloudSection()
                #if os(iOS)
                .listRowBackground(ArcaTheme.surface)
                #endif
        }.formStyle(.grouped)
            #if os(iOS)
            .scrollContentBackground(.hidden)
            .background(ArcaTheme.bg)
            #endif
            .navigationTitle(L("ARCA 계정", "ARCA account"))
            #if os(iOS)
            .navigationBarTitleDisplayMode(.inline)
            #endif
    }
}
