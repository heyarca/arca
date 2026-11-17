import SwiftUI
import AVFoundation
import Speech
import ArcaMaxKit

/// Shared list chrome for the non-chat tabs: list rows (icon tile, bold line, gray detail, hairline).
struct ListPage<Content: View>: View {
  let emptyIcon: String; let emptyText: String; let isEmpty: Bool
  @ViewBuilder var content: Content
  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: 0) { content }
        .frame(maxWidth: 640).padding(.horizontal, 24).padding(.bottom, 24).frame(maxWidth: .infinity)
    }
    .scrollIndicators(.hidden)
    .overlay {
      if isEmpty {
        VStack(spacing: 10) {
          Image(systemName: emptyIcon).font(.system(size: 26, weight: .medium)).foregroundStyle(MaxTheme.faint)
          Text(emptyText).font(MaxFont.body(14)).foregroundStyle(MaxTheme.muted).multilineTextAlignment(.center)
        }.padding(.bottom, 80)
      }
    }
  }
}

struct Row<Trailing: View>: View {
  let icon: String; let tint: Color; let title: String; let detail: String
  @ViewBuilder var trailing: Trailing
  var body: some View {
    VStack(spacing: 0) {
      HStack(alignment: .center, spacing: 14) {
        Image(systemName: icon).font(.system(size: 15, weight: .semibold)).foregroundStyle(tint)
          .frame(width: 40, height: 40).background(tint.opacity(0.12), in: .rect(cornerRadius: 12))
        VStack(alignment: .leading, spacing: 3) {
          Text(title).font(MaxFont.body(15, .semibold)).lineLimit(1)
          Text(detail).font(MaxFont.body(13)).foregroundStyle(MaxTheme.muted).lineLimit(2)
        }
        Spacer(minLength: 8)
        trailing
      }.padding(.vertical, 13)
      Divider().overlay(MaxTheme.hairline).padding(.leading, 54)
    }
  }
}

struct ProjectsView: View {
  let timeline: Timeline
  var body: some View {
    let ps = timeline.projects
    ListPage(emptyIcon: "square.stack.3d.up", emptyText: "아직 맡긴 프로젝트가 없어요.\n대화에서 일을 맡기면 여기 모여요.", isEmpty: ps.isEmpty) {
      ForEach(ps) { p in
        Row(icon: "folder.fill", tint: p.running > 0 ? MaxTheme.ember : Color(red: 0.36, green: 0.55, blue: 0.98),
            title: p.id, detail: "메시지 \(p.messages) · 작업 \(p.workers)") {
          if p.running > 0 {
            HStack(spacing: 5) { StatusDot(color: MaxTheme.ember, pulsing: true); Text("실행 \(p.running)") }
              .font(MaxFont.body(12, .semibold)).foregroundStyle(MaxTheme.emberText)
          }
        }
      }
    }
  }
}

struct InboxView: View {
  let timeline: Timeline
  @State private var preview: URL?
  var body: some View {
    let entries = timeline.inbox
    ListPage(emptyIcon: "tray", emptyText: "끝난 작업과 결과물이 여기 쌓여요.", isEmpty: entries.isEmpty) {
      ForEach(entries) { e in
        switch e.kind {
        case let .artifact(path):
          Row(icon: "doc.richtext.fill", tint: MaxTheme.ember, title: e.title, detail: (e.detail as NSString).abbreviatingWithTildeInPath) {
            Button { preview = URL(fileURLWithPath: path) } label: {
              Text("열기").font(MaxFont.body(13, .semibold)).foregroundStyle(MaxTheme.onInk)
                .padding(.horizontal, 14).frame(height: 30).background(MaxTheme.ink, in: .capsule)
            }.buttonStyle(PressStyle())
          }
        case let .result(ok):
          Row(icon: ok ? "checkmark" : "xmark", tint: ok ? MaxTheme.ok : MaxTheme.bad, title: e.title, detail: e.detail.replacingOccurrences(of: "**", with: "").replacingOccurrences(of: "`", with: "")) { EmptyView() }
        }
      }
    }
    .quickLookPreview($preview)
  }
}

struct MeView: View {
  let m: ChatModel
  var body: some View {
    ListPage(emptyIcon: "", emptyText: "", isEmpty: false) {
      Row(icon: "desktopcomputer", tint: m.runnerOnline ? MaxTheme.ok : MaxTheme.muted, title: "실행 기기",
          detail: m.runnerOnline ? "연결됨" : (m.runnerLastSeen.map { "마지막 연결 \($0.formatted(.relative(presentation: .named)))" } ?? "아직 연결된 적 없어요")) { EmptyView() }
      Row(icon: "antenna.radiowaves.left.and.right", tint: Color(red: 0.36, green: 0.55, blue: 0.98), title: "중계 서버", detail: m.relayURL.absoluteString) {
        Text(m.hasToken ? "페어링됨" : "토큰 없음").font(MaxFont.body(12, .medium)).foregroundStyle(m.hasToken ? MaxTheme.ok : MaxTheme.bad)
      }
      Row(icon: "mic.fill", tint: MaxTheme.ember, title: "마이크", detail: micText) { EmptyView() }
      Row(icon: "waveform", tint: MaxTheme.ember, title: "받아쓰기", detail: "이 Mac 안에서 글자로 바꿔요. 녹음 파일은 보내지 않아요.") { EmptyView() }
    }
  }
  private var micText: String {
    switch AVCaptureDevice.authorizationStatus(for: .audio) {
    case .authorized: "허용됨"
    case .denied, .restricted: "꺼짐 · 시스템 설정에서 켜 주세요"
    default: "처음 말할 때 물어봐요"
    }
  }
}
