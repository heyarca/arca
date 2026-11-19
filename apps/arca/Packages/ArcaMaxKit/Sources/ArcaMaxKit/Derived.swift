import Foundation

/// Worker step lines ("Edit README.md", "init", free text) → what a person would say.
public enum StepLabel {
  static let tools: [String: String] = [
    "Edit": "파일 수정 중", "MultiEdit": "파일 수정 중", "Write": "파일 쓰는 중", "NotebookEdit": "노트북 수정 중",
    "Read": "파일 읽는 중", "Bash": "명령 실행 중", "Grep": "찾는 중", "Glob": "파일 찾는 중", "LS": "폴더 보는 중",
    "WebFetch": "웹페이지 읽는 중", "WebSearch": "웹 검색 중", "Task": "도우미에게 맡기는 중", "Agent": "도우미에게 맡기는 중",
    "TodoWrite": "할 일 정리 중",
  ]
  /// Tools whose summary is a path: show only the file name.
  static let pathTools: Set<String> = ["Edit", "MultiEdit", "Write", "Read", "NotebookEdit", "LS", "Glob"]

  public static func human(_ line: String) -> String {
    let t = line.trimmingCharacters(in: .whitespacesAndNewlines)
    if t == "init" { return "시작하는 중" }
    let parts = t.split(separator: " ", maxSplits: 1).map(String.init)
    guard let head = parts.first, let label = tools[head] ?? (head.hasPrefix("mcp__") ? "도구 쓰는 중" : nil) else {
      return t.isEmpty ? "생각하는 중" : "답 정리 중"
    }
    if head == "Bash" { return parts.count > 1 ? bash(parts[1]) : label }
    guard parts.count > 1, tools[head] != nil else { return label }
    let rest = parts[1].trimmingCharacters(in: CharacterSet(charactersIn: "'\" "))
    let detail = pathTools.contains(head) ? (rest as NSString).lastPathComponent : String(rest.prefix(40))
    return detail.isEmpty ? label : "\(label) · \(detail)"
  }
}

/// Mm:ss (or h:mm:ss) for card timers.
extension StepLabel {
  /// A shell command → what it is doing, from its first meaningful word (`cd x &&` and env prefixes skipped).
  static func bash(_ cmd: String) -> String {
    let words = cmd.components(separatedBy: "&&").last.map { $0.split(separator: " ").map(String.init) } ?? []
    let w = words.drop { $0.contains("=") }
    let first = (w.first ?? "").split(separator: "/").last.map(String.init) ?? ""
    let second = w.dropFirst().first ?? ""
    switch first {
    case "cat", "head", "tail", "sed", "less", "wc", "jq": return "파일 읽는 중"
    case "ls", "find", "tree", "fd": return "폴더 둘러보는 중"
    case "grep", "rg", "ag": return "찾는 중"
    case "curl", "wget": return "웹에서 가져오는 중"
    case "python", "python3", "node", "bun", "deno", "ruby": return second == "test" ? "테스트 중" : "스크립트 실행 중"
    case "npm", "pnpm", "yarn", "swift", "xcodebuild", "make", "cargo", "go", "xcodegen": return "빌드·테스트 중"
    case "gh": return "GitHub 보는 중"
    case "git":
      switch second {
      case "commit": return "커밋하는 중"
      case "push": return "올리는 중"
      case "ls-files": return "폴더 둘러보는 중"
      case "status", "log", "diff", "show": return "변경 내역 보는 중"
      default: return "git 작업 중"
      }
    default: return "명령 실행 중"
    }
  }
}

public func clock(_ seconds: TimeInterval) -> String {
  let s = max(0, Int(seconds))
  return s >= 3600 ? String(format: "%d:%02d:%02d", s / 3600, s / 60 % 60, s % 60) : String(format: "%d:%02d", s / 60, s % 60)
}

public struct ProjectSummary: Sendable, Equatable, Identifiable {
  public let id: String; public var messages: Int; public var workers: Int; public var running: Int
}
public struct InboxEntry: Sendable, Equatable, Identifiable {
  public enum Kind: Sendable, Equatable { case artifact(path: String), result(ok: Bool) }
  public let id: String; public let kind: Kind; public let title: String; public let detail: String; public let project: String?
}

extension Timeline {
  private func isRunning(worker id: String, done: Bool, at now: Date) -> Bool {
    guard !done, let started = workerStart[id] else { return false }
    return now.timeIntervalSince(started) < 30 * 60
  }

  public func runningCount(at now: Date) -> Int {
    items.count { item in
      guard case let .worker(id, _, _, _, done, _, _) = item else { return false }
      return isRunning(worker: id, done: done, at: now)
    }
  }

  /// Projects seen in route events and worker cards, busiest first.
  public func projects(at now: Date) -> [ProjectSummary] {
    var by: [String: ProjectSummary] = [:]; var order: [String] = []
    func bump(_ p: String?, _ f: (inout ProjectSummary) -> Void) {
      guard let p, !p.isEmpty else { return }
      if by[p] == nil { by[p] = ProjectSummary(id: p, messages: 0, workers: 0, running: 0); order.append(p) }
      f(&by[p]!)
    }
    for it in items {
      switch it {
      case let .user(_, _, _, project): bump(project) { $0.messages += 1 }
      case let .worker(id, project, _, _, done, _, _):
        bump(project) { $0.workers += 1; if isRunning(worker: id, done: done, at: now) { $0.running += 1 } }
      default: break
      }
    }
    return order.compactMap { by[$0] }.sorted { ($0.running, $0.messages + $0.workers) > ($1.running, $1.messages + $1.workers) }
  }

  /// Finished worker reports and artifacts, newest first.
  public var inbox: [InboxEntry] {
    var out: [InboxEntry] = []
    for (i, it) in items.enumerated() {
      switch it {
      case let .artifact(path):
        out.append(InboxEntry(id: "a\(i)", kind: .artifact(path: path), title: (path as NSString).lastPathComponent, detail: path, project: nil))
      case let .worker(id, project, _, _, true, ok, summary):
        let first = (summary ?? "").split(separator: "\n").first.map(String.init) ?? ""
        out.append(InboxEntry(id: "w\(id)", kind: .result(ok: ok == true), title: project ?? "작업", detail: first, project: project))
      default: break
      }
    }
    return out.reversed()
  }
}
