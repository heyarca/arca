import SwiftUI
import QuickLook
import ArcaMaxKit

/// Agent/worker text arrives as markdown (**bold**, `code`); render it instead of showing the markers.
func md(_ s: String) -> AttributedString {
  (try? AttributedString(markdown: s, options: .init(interpretedSyntax: .inlineOnlyPreservingWhitespace))) ?? AttributedString(s)
}

struct CardView: View {
  let item: Item
  @State private var expanded = false
  @State private var preview: URL?
  var body: some View {
    switch item {
    case let .user(_, text, acked, project):
      VStack(alignment: .trailing, spacing: 4) {
        Text(text).padding(10).background(MaxTheme.ember.opacity(0.12), in: .rect(cornerRadius: 12))
        HStack(spacing: 6) { if let project { Text(project).font(.system(size: 11)).padding(.horizontal, 6).background(.quaternary, in: .capsule) }
          Text(acked ? "받음" : "보내는 중").font(.system(size: 11)).foregroundStyle(.secondary) }
      }.frame(maxWidth: .infinity, alignment: .trailing)
    case let .agent(_, text, refs):
      VStack(alignment: .leading, spacing: 4) { Text(md(text)).textSelection(.enabled)
        if !refs.isEmpty { Text("근거 \(refs.count)개").font(.system(size: 11)).foregroundStyle(.secondary) } }
    case let .worker(_, project, model, steps, done, ok, summary):
      VStack(alignment: .leading, spacing: 6) {
        HStack { Circle().fill(done ? (ok == true ? .green : .red) : MaxTheme.ember).frame(width: 8, height: 8)
          Text("워커 · \(project ?? "-") · \(model)").font(.system(size: 13, weight: .semibold)); Spacer()
          Button(expanded ? "접기" : "단계 \(steps.count)") { expanded.toggle() }.buttonStyle(.borderless).font(.system(size: 12)) }
        if expanded { ForEach(steps, id: \.self) { Text($0).font(.system(size: 12, design: .monospaced)).foregroundStyle(.secondary) } }
        else if let last = steps.last, !done { Text(last).font(.system(size: 12, design: .monospaced)).foregroundStyle(.secondary).lineLimit(1) }
        if let summary { Text(md(summary)).font(.system(size: 13)) }
      }.padding(12).background(.background.secondary, in: .rect(cornerRadius: 12))
    case let .artifact(path):
      Button { preview = URL(fileURLWithPath: path) } label: { Label((path as NSString).lastPathComponent, systemImage: "doc.richtext") }
        .quickLookPreview($preview)
    case let .error(text):
      Text(text).font(.system(size: 12)).foregroundStyle(.red)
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

/// Mirrors ArcaTheme.ember (0xFF7A2E). ArcaTheme.swift itself drags in half of ArcaVoice (PetMood, MarkdownBlockParser), so it is not compiled into this target.
enum MaxTheme { static let ember = Color(.sRGB, red: 1.0, green: 0x7A / 255.0, blue: 0x2E / 255.0, opacity: 1) }
