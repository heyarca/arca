import SwiftUI
import QuickLook
import ArcaMaxKit

/// Agent/worker text arrives as markdown (**bold**, `code`); render it instead of showing the markers.
func md(_ s: String) -> AttributedString {
  (try? AttributedString(markdown: s, options: .init(interpretedSyntax: .inlineOnlyPreservingWhitespace))) ?? AttributedString(s)
}

/// Light block rendering on top of inline markdown: headings, bullets, fenced code, paragraphs.
struct MarkdownText: View {
  let text: String; var size: CGFloat = 15
  private enum Block { case p(String), h(String), li(String), code(String), table([[String]]) }
  private var blocks: [Block] {
    var out: [Block] = []; var code: [String]? = nil
    for line in text.components(separatedBy: "\n") {
      if line.hasPrefix("```") { if let c = code { out.append(.code(c.joined(separator: "\n"))); code = nil } else { code = [] }; continue }
      if code != nil { code!.append(line); continue }
      let t = line.trimmingCharacters(in: .whitespaces)
      if t.isEmpty { continue }
      if t.hasPrefix("|") {
        let cells = t.trimmingCharacters(in: CharacterSet(charactersIn: "|")).components(separatedBy: "|").map { $0.trimmingCharacters(in: .whitespaces) }
        if cells.allSatisfy({ $0.allSatisfy { "-: ".contains($0) } }) { continue }   // |---|---| separator
        if case var .table(rows) = out.last { rows.append(cells); out[out.count - 1] = .table(rows) } else { out.append(.table([cells])) }
        continue
      }
      if t.hasPrefix("#") { out.append(.h(t.drop { $0 == "#" }.trimmingCharacters(in: .whitespaces))) }
      else if t.hasPrefix("- ") || t.hasPrefix("* ") { out.append(.li(String(t.dropFirst(2)))) }
      else { out.append(.p(t)) }
    }
    if let c = code { out.append(.code(c.joined(separator: "\n"))) }
    return out
  }
  var body: some View {
    VStack(alignment: .leading, spacing: 10) {
      ForEach(Array(blocks.enumerated()), id: \.offset) { _, b in
        switch b {
        case let .p(s): Text(md(s)).font(MaxFont.body(size)).lineSpacing(size * 0.5)
        case let .h(s): Text(md(s)).font(MaxFont.body(size + 2, .semibold)).padding(.top, 4)
        case let .li(s):
          HStack(alignment: .firstTextBaseline, spacing: 8) {
            Circle().fill(MaxTheme.muted).frame(width: 4, height: 4).offset(y: -3)
            Text(md(s)).font(MaxFont.body(size)).lineSpacing(size * 0.5)
          }
        case let .table(rows):
          Grid(alignment: .leading, horizontalSpacing: 14, verticalSpacing: 7) {
            ForEach(Array(rows.enumerated()), id: \.offset) { r, row in
              GridRow {
                ForEach(Array(row.enumerated()), id: \.offset) { _, c in
                  Text(md(c)).font(MaxFont.body(size - 1, r == 0 ? .semibold : .regular)).foregroundStyle(r == 0 ? MaxTheme.muted : MaxTheme.text)
                }
              }
              if r == 0 { Divider().overlay(MaxTheme.hairline) }
            }
          }.padding(12).frame(maxWidth: .infinity, alignment: .leading).background(MaxTheme.card.opacity(0.6), in: .rect(cornerRadius: 12))
        case let .code(s):
          Text(s).font(.system(size: size - 2, design: .monospaced)).textSelection(.enabled).padding(12)
            .frame(maxWidth: .infinity, alignment: .leading).background(MaxTheme.panel, in: .rect(cornerRadius: 12))
        }
      }
    }.foregroundStyle(MaxTheme.text).textSelection(.enabled)
  }
}

struct Chip: View {
  let text: String; var icon: String? = nil
  var body: some View {
    HStack(spacing: 4) {
      if let icon { Image(systemName: icon).font(.system(size: 9, weight: .bold)) }
      Text(text).font(MaxFont.body(11, .medium))
    }.foregroundStyle(MaxTheme.muted)
      .padding(.horizontal, 8).padding(.vertical, 3).background(MaxTheme.panel, in: .capsule).overlay(Capsule().strokeBorder(MaxTheme.hairline))
  }
}

struct StatusDot: View {
  let color: Color; let pulsing: Bool
  @Environment(\.accessibilityReduceMotion) private var reduce
  @State private var on = false
  var body: some View {
    ZStack {
      if pulsing && !reduce { Circle().fill(color.opacity(0.35)).frame(width: 14, height: 14).scaleEffect(on ? 1.0 : 0.5).opacity(on ? 0 : 1) }
      Circle().fill(color).frame(width: 7, height: 7)
    }.frame(width: 14, height: 14)
      .onAppear { if pulsing && !reduce { withAnimation(.easeOut(duration: 1.3).repeatForever(autoreverses: false)) { on = true } } }
  }
}

struct CardView: View {
  let item: Item
  let start: Date?; let end: Date?
  var body: some View {
    switch item {
    case let .user(_, text, acked, project):
      VStack(alignment: .trailing, spacing: 5) {
        Text(text).font(MaxFont.body(15)).lineSpacing(3).foregroundStyle(MaxTheme.userText).textSelection(.enabled)
          .padding(.horizontal, 16).padding(.vertical, 11).background(MaxTheme.userBubble, in: .rect(cornerRadius: 20))
          .frame(maxWidth: 460, alignment: .trailing)
        HStack(spacing: 6) {
          if let project { Chip(text: project, icon: "arrow.turn.down.right") }
          if !acked { Text("보내는 중").font(MaxFont.body(11)).foregroundStyle(MaxTheme.muted).transition(.opacity) }
        }.padding(.trailing, 4)
      }.frame(maxWidth: .infinity, alignment: .trailing)
    case let .agent(_, text, refs):
      if refs.isEmpty {
        MarkdownText(text: text).padding(.horizontal, 16).padding(.vertical, 11)
          .background(MaxTheme.card, in: .rect(cornerRadius: 20))
          .frame(maxWidth: 500, alignment: .leading).frame(maxWidth: .infinity, alignment: .leading)
      } else {
        StatusCard(text: text, refs: refs)
      }
    case let .worker(_, project, model, steps, done, ok, summary):
      WorkerCard(project: project, model: model, steps: steps, done: done, ok: ok, summary: summary, start: start, end: end)
    case let .artifact(path):
      ArtifactCard(path: path)
    case let .error(text):
      Label(text, systemImage: "exclamationmark.circle.fill").font(MaxFont.body(13)).foregroundStyle(MaxTheme.bad)
        .padding(.horizontal, 14).padding(.vertical, 9).background(MaxTheme.bad.opacity(0.08), in: .rect(cornerRadius: 14))
        .frame(maxWidth: .infinity, alignment: .leading)
    }
  }
}

/// Task card shell: #F4F4F4 container, header row, optional white inner panel.
struct TaskShell<Header: View, Content: View>: View {
  @ViewBuilder var header: Header
  @ViewBuilder var content: Content
  var body: some View {
    VStack(alignment: .leading, spacing: 0) {
      header.padding(.horizontal, 14).padding(.top, 12).padding(.bottom, 10)
      content
    }
    .padding(.bottom, 6).padding(.horizontal, 6)
    .background(MaxTheme.card, in: .rect(cornerRadius: 22))
    .frame(maxWidth: 520, alignment: .leading).frame(maxWidth: .infinity, alignment: .leading)
  }
}

struct IconTile: View {
  let symbol: String; var tint: Color = MaxTheme.text
  var body: some View {
    Image(systemName: symbol).font(.system(size: 14, weight: .semibold)).foregroundStyle(tint)
      .frame(width: 36, height: 36).background(MaxTheme.panel, in: .rect(cornerRadius: 11))
      .overlay(RoundedRectangle(cornerRadius: 11).strokeBorder(MaxTheme.hairline))
  }
}

func modelName(_ m: String) -> String {
  let l = m.lowercased()
  for (k, v) in [("opus", "Opus"), ("sonnet", "Sonnet"), ("haiku", "Haiku"), ("fable", "Fable"), ("codex", "Codex"), ("gpt", "GPT")] where l.contains(k) { return v }
  return m.isEmpty ? "워커" : m
}

/// Live elapsed clock; static once `end` is known.
struct Elapsed: View {
  let start: Date?; let end: Date?
  var body: some View {
    if let start {
      if let end { Text(clock(end.timeIntervalSince(start))) }
      else { TimelineView(.periodic(from: .now, by: 1)) { c in Text(clock(c.date.timeIntervalSince(start))) } }
    }
  }
}

/// "On a job" card: live step ticker in people words, timer, expandable timeline, ✓ + clamped result.
struct WorkerCard: View {
  let project: String?; let model: String; let steps: [String]; let done: Bool; let ok: Bool?; let summary: String?
  let start: Date?; let end: Date?
  @State private var expanded = false
  private var labels: [String] { steps.map(StepLabel.human) }
  var body: some View {
    TaskShell {
      HStack(spacing: 11) {
        if done {
          Image(systemName: ok == true ? "checkmark" : "xmark").font(.system(size: 13, weight: .heavy)).foregroundStyle(MaxTheme.onInk)
            .frame(width: 26, height: 26).background(ok == true ? MaxTheme.ink : MaxTheme.bad, in: .circle).transition(.scale.combined(with: .opacity))
        } else {
          IconTile(symbol: "hammer.fill", tint: MaxTheme.ember)
        }
        VStack(alignment: .leading, spacing: 2) {
          Text(done ? (ok == true ? "끝냈어요" : "막혔어요") : "작업 중…").font(MaxFont.body(15, .semibold))
            + Text("  \(project ?? "")").font(MaxFont.body(15)).foregroundStyle(MaxTheme.muted)
          Text("\(modelName(model)) 워커").font(MaxFont.body(12)).foregroundStyle(MaxTheme.muted)
        }
        Spacer(minLength: 8)
        HStack(spacing: 5) {
          if !done { Image(systemName: "waveform").symbolEffect(.variableColor.iterative) }
          Elapsed(start: start, end: end)
        }.font(.system(size: 13, weight: .medium).monospacedDigit()).foregroundStyle(done ? MaxTheme.muted : MaxTheme.emberText)
      }
    } content: {
      VStack(alignment: .leading, spacing: 8) {
        if done, let summary {
          Clamped(long: summary.count > 120 || summary.contains("\n"), height: 66) { MarkdownText(text: summary, size: 14) }
        } else {
          let shown = expanded ? labels : Array(labels.suffix(3))
          if shown.isEmpty { StepRow(text: "시작하는 중", live: true, faded: false) }
          ForEach(Array(shown.enumerated()), id: \.offset) { i, s in
            StepRow(text: s, live: !done && i == shown.count - 1, faded: !expanded && i < shown.count - 1)
              .transition(.asymmetric(insertion: .modifier(active: SlideIn(on: true), identity: SlideIn(on: false)), removal: .opacity))
          }
        }
        if steps.count > 3 || (done && !steps.isEmpty) {
          Button { withAnimation(.smooth(duration: 0.3)) { expanded.toggle() } } label: {
            HStack(spacing: 4) {
              Text(expanded ? "타임라인 접기" : "타임라인 \(steps.count)단계")
              Image(systemName: "chevron.down").rotationEffect(.degrees(expanded ? 180 : 0))
            }.font(MaxFont.body(12, .medium)).foregroundStyle(MaxTheme.muted)
          }.buttonStyle(.plain)
          if expanded && done {
            ForEach(Array(labels.enumerated()), id: \.offset) { _, s in StepRow(text: s, live: false, faded: true) }
          }
        }
      }
      .padding(14).frame(maxWidth: .infinity, alignment: .leading)
      .background(MaxTheme.panel, in: .rect(cornerRadius: 16))
      .animation(.spring(duration: 0.4, bounce: 0.12), value: steps.count)
    }
    .animation(.smooth(duration: 0.35), value: done)
  }
}

struct StepRow: View {
  let text: String; let live: Bool; let faded: Bool
  var body: some View {
    HStack(spacing: 9) {
      if live { StatusDot(color: MaxTheme.ember, pulsing: true) }
      else { Circle().fill(MaxTheme.faint).frame(width: 5, height: 5).frame(width: 14) }
      Text(text).font(MaxFont.body(13.5, live ? .medium : .regular)).foregroundStyle(faded ? MaxTheme.muted : MaxTheme.text).lineLimit(1)
    }
  }
}

/// An answer backed by records: clean card + "근거 N개" chip that unfolds the sources.
struct StatusCard: View {
  let text: String; let refs: [String]
  @State private var open = false
  var body: some View {
    TaskShell {
      HStack(spacing: 11) {
        IconTile(symbol: "text.magnifyingglass", tint: MaxTheme.ember)
        Text("기록에서 찾았어요").font(MaxFont.body(15, .semibold))
        Spacer()
        Button { withAnimation(.smooth(duration: 0.3)) { open.toggle() } } label: {
          Chip(text: "근거 \(refs.count)개", icon: open ? "chevron.up" : "link")
        }.buttonStyle(.plain)
      }
    } content: {
      VStack(alignment: .leading, spacing: 12) {
        Clamped(long: text.count > 320, height: 168) { MarkdownText(text: text, size: 14.5) }
        if open {
          VStack(alignment: .leading, spacing: 6) {
            ForEach(Array(refs.enumerated()), id: \.offset) { i, r in
              HStack(alignment: .firstTextBaseline, spacing: 8) {
                Text("\(i + 1)").font(.system(size: 10, weight: .bold).monospacedDigit()).foregroundStyle(MaxTheme.muted)
                  .frame(width: 16, height: 16).background(MaxTheme.card, in: .circle)
                Text(r).font(MaxFont.body(12)).foregroundStyle(MaxTheme.muted).lineLimit(2)
              }
            }
          }.transition(.opacity.combined(with: .move(edge: .top)))
        }
      }.padding(14).frame(maxWidth: .infinity, alignment: .leading).background(MaxTheme.panel, in: .rect(cornerRadius: 16))
    }
  }
}

/// File result: real Finder icon, name, black 열기 (QuickLook).
struct ArtifactCard: View {
  let path: String
  @State private var preview: URL?
  var body: some View {
    TaskShell {
      HStack(spacing: 12) {
        Image(nsImage: NSWorkspace.shared.icon(forFile: path)).resizable().frame(width: 40, height: 40)
        VStack(alignment: .leading, spacing: 2) {
          Text((path as NSString).lastPathComponent).font(MaxFont.body(15, .semibold)).lineLimit(1)
          Text(((path as NSString).deletingLastPathComponent as NSString).abbreviatingWithTildeInPath).font(MaxFont.body(12)).foregroundStyle(MaxTheme.muted).lineLimit(1).truncationMode(.middle)
        }
        Spacer(minLength: 8)
      }
    } content: {
      Button { preview = URL(fileURLWithPath: path) } label: {
        Text("열기").font(MaxFont.body(14, .semibold)).foregroundStyle(MaxTheme.onInk)
          .frame(maxWidth: .infinity).frame(height: 40).background(MaxTheme.ink, in: .capsule)
      }.buttonStyle(PressStyle()).padding(.horizontal, 4).padding(.bottom, 2)
    }
    .quickLookPreview($preview)
  }
}

struct PressStyle: ButtonStyle {
  func makeBody(configuration: Configuration) -> some View {
    configuration.label.scaleEffect(configuration.isPressed ? 0.97 : 1).opacity(configuration.isPressed ? 0.85 : 1)
      .animation(.spring(duration: 0.2), value: configuration.isPressed)
  }
}

struct ThinkingBubble: View {
  var body: some View {
    Shimmer(text: "생각하는 중").padding(.horizontal, 16).padding(.vertical, 11)
      .background(MaxTheme.card, in: .rect(cornerRadius: 20)).frame(maxWidth: .infinity, alignment: .leading)
  }
}

/// Live audio card for the mic: level waveform, timer, transcript lines streaming in.
struct ListeningCard: View {
  let l: LiveListener
  var body: some View {
    TaskShell {
      HStack(spacing: 11) {
        IconTile(symbol: "mic.fill", tint: MaxTheme.ember)
        VStack(alignment: .leading, spacing: 2) {
          Text(l.phase == .finishing ? "정리하는 중…" : "듣는 중…").font(MaxFont.body(15, .semibold))
          Text(l.held ? "손을 떼면 보내요" : "다시 누르면 보내요").font(MaxFont.body(12)).foregroundStyle(MaxTheme.muted)
        }
        Spacer(minLength: 8)
        LevelBars(levels: Array(l.levels.suffix(12)))
        Elapsed(start: l.startedAt, end: nil).font(.system(size: 13, weight: .medium).monospacedDigit()).foregroundStyle(MaxTheme.emberText)
      }
    } content: {
      VStack(alignment: .leading, spacing: 8) {
        if l.segments.isEmpty {
          Text("말씀하세요. 이 Mac 안에서 바로 글자로 바꿔요.").font(MaxFont.body(14)).foregroundStyle(MaxTheme.muted)
        }
        ForEach(l.segments.suffix(4)) { s in
          HStack(alignment: .top, spacing: 8) {
            Image(systemName: "waveform").font(.system(size: 10, weight: .semibold)).foregroundStyle(MaxTheme.faint).padding(.top, 4)
            Text(s.text).font(MaxFont.body(14)).foregroundStyle(s.isVolatile ? MaxTheme.muted : MaxTheme.text)
              .padding(.horizontal, 12).padding(.vertical, 8).background(MaxTheme.userBubble.opacity(0.45), in: .rect(cornerRadius: 14))
          }.frame(maxWidth: .infinity, alignment: .trailing).transition(.slideIn)
        }
      }
      .padding(12).frame(maxWidth: .infinity, alignment: .leading).background(MaxTheme.panel, in: .rect(cornerRadius: 16))
      .animation(.spring(duration: 0.35, bounce: 0.1), value: l.segments.count)
    }
  }
}

struct LevelBars: View {
  let levels: [Double]
  var body: some View {
    HStack(spacing: 2) {
      ForEach(Array(levels.enumerated()), id: \.offset) { _, v in
        Capsule().fill(MaxTheme.ember.opacity(0.35 + v * 0.65)).frame(width: 2.5, height: 4 + v * 16)
      }
    }.frame(height: 20).animation(.spring(duration: 0.18), value: levels)
  }
}
enum Keychain {
  static func read(service: String, account: String) throws -> String {
    let q: [String: Any] = [kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: service, kSecAttrAccount as String: account, kSecReturnData as String: true]
    var out: CFTypeRef?; guard SecItemCopyMatching(q as CFDictionary, &out) == errSecSuccess, let d = out as? Data else { throw NSError(domain: "keychain", code: 1) }
    return String(decoding: d, as: UTF8.self)
  }
}

/// Long text clamped to `height` with a soft fade and 더 보기 / 접기.
struct Clamped<Content: View>: View {
  let long: Bool; let height: CGFloat
  @ViewBuilder var content: Content
  @State private var more = false
  var body: some View {
    VStack(alignment: .leading, spacing: 8) {
      if long && !more {
        content.fixedSize(horizontal: false, vertical: true).frame(maxHeight: height, alignment: .top).clipped()
          .mask(LinearGradient(stops: [.init(color: .black, location: 0.7), .init(color: .clear, location: 1)], startPoint: .top, endPoint: .bottom))
      } else { content }
      if long {
        Button(more ? "접기" : "더 보기") { withAnimation(.smooth(duration: 0.3)) { more.toggle() } }
          .buttonStyle(.plain).font(MaxFont.body(13, .semibold)).foregroundStyle(MaxTheme.emberText)
      }
    }
  }
}
