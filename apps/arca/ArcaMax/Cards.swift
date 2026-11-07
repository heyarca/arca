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
  private enum Block { case p(String), h(String), li(String), code(String) }
  private var blocks: [Block] {
    var out: [Block] = []; var code: [String]? = nil
    for line in text.components(separatedBy: "\n") {
      if line.hasPrefix("```") { if let c = code { out.append(.code(c.joined(separator: "\n"))); code = nil } else { code = [] }; continue }
      if code != nil { code!.append(line); continue }
      let t = line.trimmingCharacters(in: .whitespaces)
      if t.isEmpty { continue }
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
        case let .code(s):
          Text(s).font(.system(size: size - 2, design: .monospaced)).textSelection(.enabled).padding(12)
            .frame(maxWidth: .infinity, alignment: .leading).background(MaxTheme.surface, in: .rect(cornerRadius: 12))
        }
      }
    }.foregroundStyle(MaxTheme.text).textSelection(.enabled)
  }
}

struct Chip: View {
  let text: String
  var body: some View {
    Text(text).font(MaxFont.body(11, .medium)).foregroundStyle(MaxTheme.muted)
      .padding(.horizontal, 8).padding(.vertical, 2.5).background(MaxTheme.hairline, in: .capsule)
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
  @State private var expanded = false
  @State private var preview: URL?
  @State private var hover = false
  var body: some View {
    switch item {
    case let .user(_, text, acked, project):
      VStack(alignment: .trailing, spacing: 5) {
        Text(text).font(MaxFont.body(15)).lineSpacing(4).foregroundStyle(MaxTheme.text).textSelection(.enabled)
          .padding(.horizontal, 15).padding(.vertical, 10).background(MaxTheme.bubble, in: .rect(cornerRadius: 20))
          .frame(maxWidth: 520, alignment: .trailing)
        HStack(spacing: 6) {
          if let project { Chip(text: project) }
          if !acked { Text("보내는 중").font(MaxFont.body(11)).foregroundStyle(MaxTheme.muted).transition(.opacity) }
        }.padding(.trailing, 4)
      }.frame(maxWidth: .infinity, alignment: .trailing)
    case let .agent(_, text, refs):
      VStack(alignment: .leading, spacing: 8) {
        MarkdownText(text: text)
        if !refs.isEmpty { Text("근거 \(refs.count)개").font(MaxFont.body(11)).foregroundStyle(MaxTheme.muted) }
      }.frame(maxWidth: .infinity, alignment: .leading)
    case let .worker(_, project, model, steps, done, ok, summary):
      let color = done ? (ok == true ? MaxTheme.ok : Color.red) : MaxTheme.ember
      VStack(alignment: .leading, spacing: 0) {
        Button { withAnimation(.smooth(duration: 0.3)) { expanded.toggle() } } label: {
          HStack(spacing: 10) {
            StatusDot(color: color, pulsing: !done)
            VStack(alignment: .leading, spacing: 2) {
              HStack(spacing: 6) {
                Text(project ?? "워커").font(MaxFont.body(13, .semibold)).foregroundStyle(MaxTheme.text)
                Text(model).font(MaxFont.body(12)).foregroundStyle(MaxTheme.muted)
              }
              if !expanded, let last = steps.last, !done {
                Text(last).id(steps.count).font(.system(size: 12, design: .monospaced)).foregroundStyle(MaxTheme.muted).lineLimit(1)
                  .transition(.asymmetric(insertion: .modifier(active: SlideIn(on: true), identity: SlideIn(on: false)), removal: .opacity))
              } else if done && !expanded {
                Text(ok == true ? "완료" : "실패").font(MaxFont.body(12)).foregroundStyle(MaxTheme.muted)
              }
            }.animation(.spring(duration: 0.35, bounce: 0.1), value: steps.count)
            Spacer(minLength: 8)
            if !steps.isEmpty { Text("\(steps.count)").font(.system(size: 11).monospacedDigit()).foregroundStyle(MaxTheme.muted) }
            Image(systemName: "chevron.right").font(.system(size: 10, weight: .semibold)).foregroundStyle(MaxTheme.muted)
              .rotationEffect(.degrees(expanded ? 90 : 0))
          }.contentShape(.rect)
        }.buttonStyle(.plain)
        if expanded && !steps.isEmpty {
          VStack(alignment: .leading, spacing: 6) {
            ForEach(Array(steps.enumerated()), id: \.offset) { _, s in
              Text(s).font(.system(size: 12, design: .monospaced)).foregroundStyle(MaxTheme.muted).fixedSize(horizontal: false, vertical: true)
            }
          }.padding(.top, 12).padding(.leading, 24).frame(maxWidth: .infinity, alignment: .leading).transition(.opacity.combined(with: .move(edge: .top)))
        }
        if let summary {
          MarkdownText(text: summary, size: 14).padding(.top, 12).padding(.leading, 24).frame(maxWidth: .infinity, alignment: .leading)
        }
      }.padding(.horizontal, 14).padding(.vertical, 12).background(MaxTheme.surface, in: .rect(cornerRadius: 16))
        .overlay(RoundedRectangle(cornerRadius: 16).strokeBorder(MaxTheme.hairline))
        .clipShape(.rect(cornerRadius: 16)).animation(.smooth(duration: 0.3), value: done)
    case let .artifact(path):
      Button { preview = URL(fileURLWithPath: path) } label: {
        HStack(spacing: 10) {
          Image(systemName: "doc.richtext").font(.system(size: 16)).foregroundStyle(MaxTheme.ember)
          Text((path as NSString).lastPathComponent).font(MaxFont.body(13, .medium)).foregroundStyle(MaxTheme.text).lineLimit(1)
        }.padding(.horizontal, 14).padding(.vertical, 10).background(MaxTheme.surface, in: .rect(cornerRadius: 14))
          .overlay(RoundedRectangle(cornerRadius: 14).strokeBorder(hover ? MaxTheme.ember.opacity(0.4) : MaxTheme.hairline))
          .shadow(color: .black.opacity(hover ? 0.25 : 0), radius: 10, y: 5).offset(y: hover ? -2 : 0)
      }.buttonStyle(.plain).onHover { h in withAnimation(.spring(duration: 0.25)) { hover = h } }
        .quickLookPreview($preview).frame(maxWidth: .infinity, alignment: .leading)
    case let .error(text):
      Text(text).font(MaxFont.body(12)).foregroundStyle(.red).frame(maxWidth: .infinity, alignment: .leading)
    }
  }
}

enum Keychain {
  static func read(service: String, account: String) throws -> String {
    let q: [String: Any] = [kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: service, kSecAttrAccount as String: account, kSecReturnData as String: true]
    var out: CFTypeRef?; guard SecItemCopyMatching(q as CFDictionary, &out) == errSecSuccess, let d = out as? Data else { throw NSError(domain: "keychain", code: 1) }
    return String(decoding: d, as: UTF8.self)
  }
}
