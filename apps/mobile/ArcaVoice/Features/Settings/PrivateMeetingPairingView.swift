#if os(iOS)
import SwiftUI
import ArcaVoiceKit

struct PrivateMeetingPairingView: View {
    @State private var code = ""
    @State private var pairs = PrivateMeetingInbox.pairs
    @State private var busy = false
    @State private var notice: String?

    var body: some View {
        Form {
            Section {
                SecureField(L("Mac에서 만든 연결 코드", "Pairing code from your Mac"), text: $code)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                Button(L("이 iPhone 연결", "Pair this iPhone")) { pair() }
                    .disabled(busy || PrivateMeetingInbox.parsePairingCode(code) == nil)
            } footer: {
                Text(L("Mac의 설정 > Auto Yes에서 연결 코드를 만든 뒤 여기에 붙여 넣으세요. Wi-Fi에 연결하고 두 기기에서 같은 Arca 계정을 사용하세요. Mac에서 허용한 녹음과 초안만 이 iPhone에 저장돼요.",
                       "Create a pairing code in Settings > Auto Yes on your Mac and paste it here. Connect to Wi-Fi and use the same Arca account on both devices. Only recordings and drafts allowed on the Mac are saved on this iPhone."))
            }
            if !pairs.isEmpty {
                Section(L("연결된 Mac", "Paired Macs")) {
                    ForEach(pairs) { pair in
                        LabeledContent("Mac (\(pair.host.suffix(8)))") {
                            Button(L("연결 해제", "Unpair"), role: .destructive) { unpair(pair) }.disabled(busy)
                        }
                    }
                }
            }
            if let notice { Text(notice).font(.footnote).foregroundStyle(.secondary) }
        }
        .navigationTitle(L("비공개 회의 사본", "Private meeting copies"))
        .onAppear { pairs = PrivateMeetingInbox.pairs }
    }

    private func pair() {
        busy = true
        notice = nil
        Task { @MainActor in
            defer { busy = false; pairs = PrivateMeetingInbox.pairs }
            do {
                try await PhoneRelay.shared.pairPrivateMeetings(code)
                code = ""
                notice = L("연결했어요. Mac에서 보낼 항목을 허용할 수 있어요.", "Paired. You can now allow transfers on your Mac.")
            } catch {
                notice = L("연결하지 못했어요. Wi-Fi, Arca 계정, Mac의 새 연결 코드를 확인하세요.",
                           "Could not pair. Check Wi-Fi and your Arca account, then create a new pairing code on your Mac.")
            }
        }
    }

    private func unpair(_ pair: PrivateMeetingInbox.Pair) {
        busy = true
        notice = nil
        Task { @MainActor in
            defer { busy = false; pairs = PrivateMeetingInbox.pairs }
            do {
                try await PhoneRelay.shared.unpairPrivateMeetings(pair)
                notice = L("연결을 해제했어요. 이미 받은 사본은 남아 있어요.", "Unpaired. Previously received copies are still on this iPhone.")
            } catch {
                notice = L("이 iPhone의 수신을 중지했어요. Mac에서도 연결을 삭제해 주세요.",
                           "Receiving stopped on this iPhone. Remove this iPhone from the Mac's paired devices as well.")
            }
        }
    }
}
#endif
