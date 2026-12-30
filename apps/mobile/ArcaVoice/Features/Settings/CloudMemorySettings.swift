import ArcaVoiceKit
import SwiftUI

struct CloudMemoryLink: View {
    var body: some View {
        NavigationLink {
            CloudMemorySettings()
        } label: {
            Label(L("클라우드 기억", "Cloud memory"), systemImage: "icloud")
                .fixedSize(horizontal: false, vertical: true)
        }.accessibilityIdentifier("memory.settings")
    }
}

private struct CloudMemorySettings: View {
    private let copy = PhoneMemory.shared.copy
    @State private var confirm = false
    @State private var everything = false
    @State private var busy = false
    @State private var failed = false
    @State private var share: Export?
    private struct Export: Identifiable { let id: URL }

    var body: some View {
        Form {
            if let status = copy.status, status.on {
                Section {
                    VStack(alignment: .leading, spacing: 6) {
                        Text(L("기억 \(status.records)개", "Records · \(status.records)")).font(.headline)
                        if let time = status.updatedAt {
                            Text(L("마지막 업데이트 ", "Last updated ") + time.formatted(
                                .dateTime.year().month().day().hour().minute().locale(ArcaLanguageResolver.formatterLocale)))
                                .foregroundStyle(.secondary)
                        }
                    }
                    history
                }
                Section {
                    Button(L("서버 사본 지우기", "Delete server copy"), role: .destructive) {
                        everything = false
                        confirm = true
                    }.accessibilityIdentifier("memory.copy")
                    deleteAll
                }
            } else if copy.status?.on == false {
                Section {
                    Text(L("맥의 Arca 앱에서 클라우드 기억을 켤 수 있어요.", "You can turn on cloud memory in Arca on your Mac."))
                        .accessibilityIdentifier("memory.off")
                }
                // What this phone saved on its own is there whether or not the Mac's copy is.
                Section {
                    history
                    deleteAll
                } footer: {
                    Text(L("폰에서 따로 저장한 기억은 서버에 있을 수 있어요.", "Memory this phone saved separately may still be on the server."))
                }
            }
            if busy || (copy.status == nil && !copy.unavailable) { ProgressView() }
            if failed || copy.unavailable {
                Button(L("다시 시도하기", "Try again")) { perform { await copy.refresh(force: true) } }
            }
        }
        .allowsHitTesting(!busy)
        .scrollContentBackground(.hidden)
        .background(ArcaTheme.bg)
        .navigationTitle(L("클라우드 기억", "Cloud memory"))
        .navigationBarTitleDisplayMode(.inline)
        .analyticsPrivate()
        .task { await copy.refresh() }
        .sheet(item: $share) { export in
            MarkdownShare(url: export.id).onDisappear { try? FileManager.default.removeItem(at: export.id) }
        }
        .alert(everything ? L("서버의 기억을 전부 지울까요?", "Delete all server memory?")
                          : L("서버 사본을 지울까요?", "Delete the server copy?"), isPresented: $confirm) {
            Button(L("취소", "Cancel"), role: .cancel) {}
            Button(L("지우기", "Delete"), role: .destructive) {
                perform { try await copy.erase(everything: everything) }
            }
        } message: {
            Text(everything
                 ? L("맥에서 올린 사본과 보낼 답변, 읽은 기록, 이 폰이 예전에 서버에 저장한 기억도 지워요. 맥에 있는 기억은 남아요.",
                     "This removes the Mac copy on the server, waiting answers, read history and memory this phone previously saved on the server. Your Mac keeps its own memory.")
                 : L("맥에서 올린 서버 사본과 보낼 답변을 지워요. 맥의 기억과 이 폰이 예전에 서버에 저장한 기억은 남아요. 맥이 꺼져 있을 때 오던 알림도 멈춰요. 다시 쓰려면 맥에서 켜 주세요.",
                     "This removes the server copy and waiting answers. Your Mac keeps its own memory. Memory this phone previously saved on the server stays there. Alerts while your Mac is off stop too. Turn it on again on your Mac."))
        }
    }

    @ViewBuilder private var history: some View {
        Button(L("기억 내보내기", "Export memory")) {
            perform {
                let data = try await copy.export()
                let url = URL.temporaryDirectory.appending(path: "Arca-\(UUID().uuidString).md")
                try data.write(to: url, options: [.atomic, .completeFileProtection])
                share = Export(id: url)
            }
        }.accessibilityIdentifier("memory.export")
        NavigationLink(L("기억을 읽은 기록", "Memory read history")) { MemoryReads() }
            .accessibilityIdentifier("memory.reads")
    }

    private var deleteAll: some View {
        Button(L("전부 지우기", "Delete everything"), role: .destructive) {
            everything = true
            confirm = true
        }.accessibilityIdentifier("memory.delete")
    }

    private func perform(_ operation: @escaping @MainActor () async throws -> Void) {
        guard !busy else { return }
        busy = true
        failed = false
        Task {
            defer { busy = false }
            do { try await operation() } catch { failed = true }
        }
    }
}

private struct MarkdownShare: UIViewControllerRepresentable {
    let url: URL
    func makeUIViewController(context: Context) -> UIActivityViewController {
        UIActivityViewController(activityItems: [url], applicationActivities: nil)
    }
    func updateUIViewController(_ controller: UIActivityViewController, context: Context) {}
}

private struct MemoryReads: View {
    @State private var reads: [MemoryCopy.Read]?
    @State private var failed = false

    var body: some View {
        List {
            if let reads {
                if reads.isEmpty { Text(L("최근 90일 동안 읽은 기록이 없어요.", "No reads in the past 90 days.")) }
                ForEach(Array(reads.enumerated()), id: \.offset) { _, entry in
                    VStack(alignment: .leading, spacing: 5) {
                        let who = ["mac": L("내 맥", "My Mac"), "device": L("내 기기", "My device"), "web": L("웹", "Web")]
                        let why = ["sync": L("답변 확인", "Check answers"), "phone": L("기억 확인", "Read memory"),
                                   "export": L("내보내기", "Export")]
                        Text([who[entry.who], why[entry.why], L("\(entry.count)건", "\(entry.count) records")]
                            .compactMap { $0 }.joined(separator: " · "))
                        Text(entry.at, format: .dateTime.year().month().day().hour().minute())
                            .foregroundStyle(.secondary)
                    }
                }
            } else if failed {
                Button(L("다시 시도하기", "Try again")) { Task { await load() } }
            } else { ProgressView() }
        }
        .navigationTitle(L("기억을 읽은 기록", "Memory read history"))
        .navigationBarTitleDisplayMode(.inline)
        .onChange(of: PhoneMemory.shared.copy.owner) { reads = nil }
        .onChange(of: PhoneMemory.shared.copy.status?.on) { reads = nil }
        .task { await load() }
    }

    private func load() async {
        failed = false
        do { reads = try await PhoneMemory.shared.copy.reads() } catch { failed = true }
    }
}
