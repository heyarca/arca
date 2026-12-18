import Foundation
public enum Item: Sendable {
  case user(id: Int, text: String, acked: Bool, project: String?)
  case agent(id: Int, text: String, refs: [String])
  case worker(workerId: String, project: String?, model: String, steps: [String], done: Bool, ok: Bool?, summary: String?)
  case artifact(path: String)
  case error(text: String)
}
public struct Timeline: Sendable {
  public private(set) var items: [Item] = []
  /// When each worker started / finished (relay createdAt), for the card's elapsed timer.
  public private(set) var workerStart: [String: Date] = [:]
  public private(set) var workerEnd: [String: Date] = [:]
  private var seen = Set<Int>()
  public init() {}
  private func index(user id: Int) -> Int? { items.firstIndex { if case .user(let i, _, _, _) = $0 { i == id } else { false } } }
  private func index(worker w: String) -> Int? { items.firstIndex { if case .worker(let i, _, _, _, _, _, _) = $0 { i == w } else { false } } }
  public mutating func apply(_ e: MaxEvent) {
    guard seen.insert(e.id).inserted else { return }
    let p = e.payload
    switch e.kind {
    case "user_msg": items.append(.user(id: e.id, text: p["text"]?.string ?? "", acked: false, project: nil))
    case "ack", "route":
      guard let f = p["forId"]?.int, let i = index(user: f), case let .user(id, text, _, project) = items[i] else { return }
      items[i] = .user(id: id, text: text, acked: true, project: e.kind == "route" ? (p["projectId"]?.string ?? project) : project)
    case "agent_msg": items.append(.agent(id: e.id, text: p["text"]?.string ?? "", refs: e.refs))
    case "worker_started":
      if let w = p["workerId"]?.string { workerStart[w] = parseRelayDate(e.createdAt) }
      items.append(.worker(workerId: p["workerId"]?.string ?? "", project: e.projectId, model: p["model"]?.string ?? "", steps: [], done: false, ok: nil, summary: nil))
    case "worker_step":
      guard let w = p["workerId"]?.string, let i = index(worker: w), case let .worker(id, pr, m, steps, d, ok, s) = items[i], let step = p["step"] else { return }
      let line = step["kind"]?.string == "tool" ? "\(step["name"]?.string ?? "") \(step["summary"]?.string ?? "")" : (step["text"]?.string ?? step["kind"]?.string ?? "")
      items[i] = .worker(workerId: id, project: pr, model: m, steps: step["kind"]?.string == "result" ? steps : steps + [line], done: d, ok: ok, summary: s)
    case "worker_done":
      guard let w = p["workerId"]?.string, let i = index(worker: w), case let .worker(id, pr, m, steps, _, _, _) = items[i] else { return }
      workerEnd[w] = parseRelayDate(e.createdAt)
      items[i] = .worker(workerId: id, project: pr, model: m, steps: steps, done: true, ok: p["ok"]?.bool, summary: p["text"]?.string)
    case "artifact": if let path = p["path"]?.string { items.append(.artifact(path: path)) }
    case "error": items.append(.error(text: p["message"]?.string ?? "오류"))
    default: break
    }
  }
}
