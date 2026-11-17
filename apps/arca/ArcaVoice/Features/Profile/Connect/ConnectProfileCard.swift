import SwiftUI
import PhotosUI
import ArcaVoiceKit

extension ConnectError {
    /// One sentence for the editor or the Profile card.
    var message: String {
        switch self {
        case .signInRequired: L("명함을 저장하려면 Arca 계정에 로그인해주세요.", "Sign in to your Arca account to save your card.")
        case .handleTaken: L("이미 쓰이는 핸들이에요. 다른 핸들을 골라주세요.", "That handle is taken. Pick another one.")
        case .badHandle: L("핸들은 1~32자예요. 영문 소문자, 숫자, 밑줄, 하이픈만 쓸 수 있고 첫 글자는 영문이나 숫자예요.", "A handle is 1 to 32 lowercase letters, numbers, _ or -, starting with a letter or number.")
        case .badCard: L("이름(필수, 40자까지)과 다른 칸의 길이를 확인해주세요.", "Check the name (required, up to 40 characters) and the length of the other fields.")
        case .badLinks: L("링크는 https://로 시작해야 해요. 3개까지 넣을 수 있고, 하나에 200자까지예요.", "Links start with https://, up to 3, each up to 200 characters.")
        case .badPhoto: L("이 사진은 쓸 수 없어요. 다른 사진을 골라주세요.", "This photo can't be used. Pick another one.")
        case .photoTooLarge: L("사진을 줄여도 150KB보다 커요. 다른 사진을 골라주세요.", "This photo is still over 150 KB after shrinking. Pick another one.")
        case .tooManyCards: L("한 계정에는 명함을 3개까지 만들 수 있어요.", "An Arca account can have up to 3 cards.")
        case .notYourCard: L("이 명함은 내 Arca 계정에 연결돼 있지 않아요.", "This card isn't linked to your Arca account.")
        case .renameNeedsOwnerToken: L("핸들은 이 명함을 만든 기기에서 바꿀 수 있어요.", "You can change the handle on the device where this card was made.")
        case .badProof: L("Arca 계정을 확인하지 못했어요. 다시 시도해주세요.", "Couldn't confirm your Arca account. Try again.")
        case .unavailable, .network, .rateLimited, .unexpected:
            L("Arca Connect에 연결할 수 없어요. 잠시 뒤에 다시 시도해주세요.", "Can't reach Arca Connect. Try again in a moment.")
        }
    }
}

enum ConnectCopy {
    static var title: String { "Arca Connect" }
    static var myCard: String { L("내 명함", "My card") }
    static var ringNote: String {
        L("반지에는 iPhone의 Arca Connect에서 기록해요.", "Your ring is written in Arca Connect on iPhone.")
    }
    static var handleReadOnly: String {
        L("핸들은 이 명함을 만든 기기에서 바꿀 수 있어요. 핸들을 바꾸면 반지에는 iPhone의 Arca Connect에서 다시 기록해야 해요.",
          "You can change the handle on the device where this card was made. After a change, write your ring again in Arca Connect on iPhone.")
    }
    static func renameWarning(old: String, new: String) -> String {
        L("핸들을 바꿔요. 지금 핸들: \(old), 새 핸들: \(new). 예전 핸들이 기록된 반지는 iPhone의 Arca Connect에서 다시 기록할 때까지 이 명함을 열지 못해요. 예전 핸들은 누구나 가져갈 수 있게 돼요.",
          "This changes your handle from \(old) to \(new). A ring written with the old handle stops opening this card until you write it again in Arca Connect on iPhone. The old handle becomes free for anyone to take.")
    }
    static func ringLink(_ handle: String) -> String { "hi.heyarca.app/\(handle)" }
    static var publicCardNote: String {
        L("여기 있는 내용은 모두 공개 명함에 보여요. 만난 사람은 반지를 한 번 대면 이 내용을 모두 받아요.",
          "Everything here is on your public card. One tap gives all of it to the person you meet.")
    }
    /// Contract §10: the owner token of a card made on a Mac stays in the Mac
    /// Keychain, and the inbox reader is ARCA Connect on iPhone.
    static var macCreateNote: String {
        L("Mac에서 만든 명함으로 사람들이 보낸 연락처는 아직 읽을 수 없어요. iPhone에서 만들면 Arca Connect에서 읽을 수 있어요.",
          "If you make your card on a Mac, you can't read the contact details people send back to it yet. Make it on your iPhone to read them in Arca Connect.")
    }
    static let website = URL(string: "https://ring.heyarca.app")!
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

/// The public web card's address. Mac: a link that opens it. iPhone: selectable
/// text, as on main (the card's "Share link" and "Copy link" carry the actions).
struct ConnectHandleLink: View {
    var card: ConnectOwnerCard
    var body: some View {
        let address = ConnectCopy.ringLink(card.handle)
        #if os(macOS)
        if let url = card.ringURL {
            Link(destination: url) {
                Text(address)
                    .arcaTypography(size: 13, lineHeight: 16, weight: .medium)
                    .foregroundStyle(ArcaTheme.dim).lineLimit(1).truncationMode(.middle)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(address)
            .accessibilityHint(L("공개 명함 열기", "Opens your public card"))
            .arcaInteractiveCursor()
        }
        #else
        Text(address)
            .arcaTypography(size: 13, lineHeight: 16, weight: .medium)
            .foregroundStyle(ArcaTheme.dim).lineLimit(1).truncationMode(.middle)
            .textSelection(.enabled)
        #endif
    }
}

/// Main's actions for a pairing ARCA already lists, unchanged per platform:
/// iPhone link text with "Share link" + "Copy link", Mac "Open ARCA Connect" + "Share link".
struct ConnectPairingLink: View {
    let handle: ConnectHandle
    #if os(iOS)
    @State private var copied = false
    #endif

    var body: some View {
        #if os(iOS)
        VStack(alignment: .leading, spacing: 12) {
            if let ringURL = handle.ringURL {
                Text(ringURL.absoluteString.replacingOccurrences(of: "https://", with: ""))
                    .arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.dim)
                    .textSelection(.enabled)
            }
            if let shareURL = handle.shareURL {
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: 10) { actions(shareURL) }
                    VStack(spacing: 10) { actions(shareURL) }
                }
            }
        }
        .task(id: copied) {
            guard copied else { return }
            do { try await Task.sleep(for: .seconds(2)) } catch { return }
            copied = false
        }
        #else
        VStack(alignment: .leading, spacing: 8) {
            if let ringURL = handle.ringURL {
                Text(ringURL.absoluteString.replacingOccurrences(of: "https://", with: ""))
                    .arcaTypography(size: 13, lineHeight: 16, weight: .medium)
                    .foregroundStyle(ArcaTheme.dim).lineLimit(1).textSelection(.enabled)
            }
            HStack(spacing: 8) {
                Link(destination: handle.ringURL ?? ConnectCopy.website) {
                    ArcaInsetPill { Text(L("Arca Connect 열기", "Open Arca Connect")) }.contentShape(Capsule())
                }.arcaInteractiveCursor()
                if let url = handle.shareURL { ConnectSharePill(url: url) }
            }.buttonStyle(.plain)
        }
        #endif
    }

    #if os(iOS)
    @ViewBuilder private func actions(_ url: URL) -> some View {
        ConnectSharePill(url: url)
        Button {
            UIPasteboard.general.url = url
            copied = true
            UIAccessibility.post(notification: .announcement, argument: L("복사했어요", "Copied"))
        } label: { ArcaInsetPill { Text(copied ? L("복사했어요", "Copied") : L("링크 복사", "Copy link")) }.contentShape(Capsule()) }
            .buttonStyle(.plain)
    }
    #endif
}

/// The ARCA Connect website, where main had "Open website".
struct ConnectWebsiteLink: View {
    var body: some View {
        Link(destination: ConnectCopy.website) {
            ArcaInsetPill { Label(L("웹사이트 열기", "Open website"), systemImage: "arrow.up.right") }.contentShape(Capsule())
        }
        .buttonStyle(.plain)
        #if os(macOS)
        .arcaInteractiveCursor()
        #endif
    }
}

/// One card of the account: preview, Edit card, Share link (and Copy link on iPhone, as on main).
struct ConnectOwnedCard: View {
    let card: ConnectOwnerCard
    var photo: Data?
    var onEdit: (ConnectEditorRequest) -> Void
    #if os(iOS)
    @State private var copied = false
    #endif

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            ConnectCardPreview(card: card, photo: photo)
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 10) { actions }
                VStack(spacing: 10) { actions }
            }
        }
    }

    @ViewBuilder private var actions: some View {
        ConnectPill(title: L("명함 편집", "Edit card")) { onEdit(ConnectEditorRequest(ownerId: card.ownerId)) }
        if let url = card.shareURL {
            ConnectSharePill(url: url)
            #if os(iOS)
            ConnectPill(title: copied ? L("복사했어요", "Copied") : L("링크 복사", "Copy link")) {
                UIPasteboard.general.url = url
                copied = true
                UIAccessibility.post(notification: .announcement, argument: L("복사했어요", "Copied"))
            }
            .task(id: copied) {
                guard copied else { return }
                do { try await Task.sleep(for: .seconds(2)) } catch { return }
                copied = false
            }
            #endif
        }
    }
}

/// Everything under the card title: the account's cards, or the pairings with
/// main's actions, then the state sentence and its actions (contract §10).
struct ConnectCardStateContent<AccountPage: View>: View {
    let model: ConnectCardModel
    var onEdit: (ConnectEditorRequest) -> Void
    @ViewBuilder var accountPage: () -> AccountPage
    @State private var signingIn = false

    private var linkOnScreen: Bool { !model.cards.isEmpty || !model.pairings.isEmpty }
    /// No card and no pairing on screen: main always offered the website here.
    private var noLink: Bool { !linkOnScreen }

    var body: some View {
        let cards = model.cards
        ForEach(Array(cards.enumerated()), id: \.element.ownerId) { index, card in
            if index > 0 {
                HStack(spacing: 8) {
                    Text(L("다른 명함", "Another card")).arcaTypography(size: 13, lineHeight: 16, weight: .medium).foregroundStyle(ArcaTheme.mute)
                    ConnectHandleLink(card: card)
                }
            }
            ConnectOwnedCard(card: card, photo: model.uploadedPhotos[card.ownerId], onEdit: onEdit)
        }
        ForEach(model.shownPairings, id: \.relayOwnerId) { handle in
            ConnectPairingLink(handle: handle)
        }
        switch model.shownPhase {
        case .loading:
            HStack(spacing: 8) {
                ProgressView().controlSize(.small)
                note(L("명함을 확인하는 중이에요", "Checking your card"))
            }
            if noLink { ConnectWebsiteLink() }
        case .notSignedIn:
            note(L("Arca 앱에서 명함을 만들고 편집하려면 Arca 계정에 로그인해야 해요. 이 기기를 계정에 연결하면 돼요.",
                   "To make and edit your card in the Arca app, sign in to your Arca account. This links this device to the account."))
            stack { signInActions }
            if noLink { ConnectWebsiteLink() }
        case .noCard where !model.pairings.isEmpty:
            note(L("Arca Connect에서 만든 명함은 iPhone에서 최신 Arca Connect를 한 번 열면 여기서 편집할 수 있어요.",
                   "The card you made in Arca Connect can be edited here after you open the updated Arca Connect on your iPhone once."))
            ConnectPill(title: L("대신 새 명함 만들기", "Create a new card instead")) { onEdit(ConnectEditorRequest(ownerId: nil)) }
        case .noCard:
            note(L("반지를 대거나 링크를 연 사람이 받는 명함이에요. 이름, 하는 일, 사진, 링크를 넣을 수 있어요.",
                   "This is the card people get when they tap your ring or open your link: your name, what you do, a photo and links."))
            stack {
                ConnectPill(title: L("명함 만들기", "Create your card")) { onEdit(ConnectEditorRequest(ownerId: nil)) }
                ConnectWebsiteLink()
            }
        case .cards:
            if model.refreshFailed {
                note(L("새로 불러오지 못했어요. 이전에 불러온 명함을 표시해요.", "Couldn't refresh. Showing the card loaded earlier."))
                ConnectPill(title: L("다시 시도", "Try again")) { Task { await model.load() } }
            }
            note(ConnectCopy.ringNote)
        case .unreachable:
            note(linkOnScreen
                 ? L("지금은 Arca Connect에 연결할 수 없어요. 명함은 그대로 있어요. 잠시 뒤에 다시 시도해주세요.",
                     "Can't reach Arca Connect right now. Your card is unchanged. Try again in a moment.")
                 : L("지금은 Arca Connect에 연결할 수 없어요. 잠시 뒤에 다시 시도해주세요.",
                     "Can't reach Arca Connect right now. Try again in a moment."))
            stack {
                ConnectPill(title: L("다시 시도", "Try again")) { Task { await model.load() } }
                if noLink { ConnectWebsiteLink() }
            }
        }
    }

    private func stack<Content: View>(@ViewBuilder _ content: () -> Content) -> some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 10) { content() }
            VStack(spacing: 10) { content() }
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
        #if os(iOS)
        AppleSignInButton { email in
            guard email != nil else { return }
            Task { @MainActor in await model.load() }
        }
        .frame(height: 44)
        .disabled(signingIn)
        #endif
        NavigationLink { accountPage() } label: {
            ArcaInsetPill { Text(L("기기 연결 코드", "Device link code")) }.contentShape(Capsule())
        }
        .buttonStyle(.plain)
        #if os(macOS)
        .arcaInteractiveCursor()
        #endif
    }

    private func note(_ text: String) -> some View {
        Text(text).arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.dim)
            .fixedSize(horizontal: false, vertical: true)
    }
}

/// The iPhone Profile card (Figma `tab-profile`): "My card" with the first
/// card's link once the account has a card, "ARCA Connect" before.
struct ConnectProfileCard<AccountPage: View>: View {
    let model: ConnectCardModel
    var onEdit: (ConnectEditorRequest) -> Void
    @ViewBuilder var accountPage: () -> AccountPage

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            if let card = model.cards.first {
                HStack(spacing: 8) {
                    ProfileCardTitle(title: ConnectCopy.myCard, symbol: "person.text.rectangle")
                    ConnectHandleLink(card: card)
                }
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
            .navigationTitle(L("Arca 계정", "Arca account"))
            #if os(iOS)
            .navigationBarTitleDisplayMode(.inline)
            #endif
    }
}
