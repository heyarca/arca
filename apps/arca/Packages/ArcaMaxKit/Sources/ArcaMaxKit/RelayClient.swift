import Foundation
public actor RelayClient {
  let base: URL; let token: String
  public init(base: URL, token: String) { self.base = base; self.token = token }
  private func req(_ path: String, _ method: String = "GET", body: Data? = nil) -> URLRequest {
    var r = URLRequest(url: base.appending(path: path)); r.httpMethod = method; r.httpBody = body
    r.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization"); r.setValue("application/json", forHTTPHeaderField: "Content-Type"); r.timeoutInterval = 35
    return r
  }
  /// `source: "voice"` marks a dictated message (transcript only — audio never leaves the Mac).
  public func send(text: String, source: String? = nil, clientId: UUID = UUID()) async throws -> MaxEvent {
    var payload = ["text": text]; if let source { payload["source"] = source }
    let body = try JSONSerialization.data(withJSONObject: ["kind": "user_msg", "actor": "user", "payload": payload, "clientId": clientId.uuidString])
    let (d, response) = try await URLSession.shared.data(for: req("api/arca/max/events", "POST", body: body))
    guard let http = response as? HTTPURLResponse, (200..<300).contains(http.statusCode) else {
      throw URLError(.badServerResponse)
    }
    struct R: Decodable { let event: MaxEvent }; return try JSONDecoder().decode(R.self, from: d).event
  }
  public nonisolated func stream(after start: Int) -> AsyncStream<MaxEvent> {
    let base = self.base, token = self.token   // immutable lets: safe to capture from nonisolated
    return AsyncStream { cont in
      let task = Task {
        var after = start
        while !Task.isCancelled {
          do {
            var u = URLComponents(url: base.appending(path: "api/arca/max/events"), resolvingAgainstBaseURL: false)!
            u.queryItems = [.init(name: "after", value: "\(after)"), .init(name: "wait", value: "25")]
            var r = URLRequest(url: u.url!); r.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization"); r.timeoutInterval = 35
            let (d, _) = try await URLSession.shared.data(for: r)
            struct R: Decodable { let events: [MaxEvent] }
            for e in try JSONDecoder().decode(R.self, from: d).events { after = max(after, e.id); cont.yield(e) }
          } catch { try? await Task.sleep(for: .seconds(2)) }
        }
      }
      cont.onTermination = { _ in task.cancel() }
    }
  }
  public func runners() async throws -> [Runner] {
    let (d, _) = try await URLSession.shared.data(for: req("api/arca/max/runners"))
    struct R: Decodable { let runners: [Runner] }; return try JSONDecoder().decode(R.self, from: d).runners
  }
}

/// The relay emits ISO-8601 with milliseconds ("…44.398Z"), which a default ISO8601DateFormatter rejects.
public func parseRelayDate(_ s: String) -> Date? {
  let f = ISO8601DateFormatter(); f.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
  return f.date(from: s) ?? ISO8601DateFormatter().date(from: s)
}
