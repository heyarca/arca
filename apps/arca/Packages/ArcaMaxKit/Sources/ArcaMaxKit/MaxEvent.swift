import Foundation
public enum JSONValue: Codable, Sendable, Equatable {
  case string(String), number(Double), bool(Bool), object([String: JSONValue]), array([JSONValue]), null
  public init(from d: Decoder) throws {
    let c = try d.singleValueContainer()
    if c.decodeNil() { self = .null } else if let b = try? c.decode(Bool.self) { self = .bool(b) }
    else if let n = try? c.decode(Double.self) { self = .number(n) } else if let s = try? c.decode(String.self) { self = .string(s) }
    else if let a = try? c.decode([JSONValue].self) { self = .array(a) } else { self = .object(try c.decode([String: JSONValue].self)) }
  }
  public func encode(to e: Encoder) throws {
    var c = e.singleValueContainer()
    switch self { case .string(let s): try c.encode(s); case .number(let n): try c.encode(n); case .bool(let b): try c.encode(b)
    case .object(let o): try c.encode(o); case .array(let a): try c.encode(a); case .null: try c.encodeNil() }
  }
  public var string: String? { if case .string(let s) = self { s } else { nil } }
  public var int: Int? { if case .number(let n) = self { Int(exactly: n) } else { nil } }
  public var bool: Bool? { if case .bool(let b) = self { b } else { nil } }
  public subscript(_ k: String) -> JSONValue? { if case .object(let o) = self { o[k] } else { nil } }
}
public struct MaxEvent: Codable, Identifiable, Sendable {
  public let id: Int; public let kind: String; public let actor: String; public let projectId: String?
  public let payload: [String: JSONValue]; public let refs: [String]; public let clientId: String?; public let createdAt: String
  public init(id: Int, kind: String, actor: String, projectId: String?, payload: [String: JSONValue], refs: [String], clientId: String?, createdAt: String) {
    self.id = id; self.kind = kind; self.actor = actor; self.projectId = projectId; self.payload = payload; self.refs = refs; self.clientId = clientId; self.createdAt = createdAt
  }
}
public struct Runner: Codable, Sendable { public let id: String; public let lastSeen: String; public let caps: [String] }
