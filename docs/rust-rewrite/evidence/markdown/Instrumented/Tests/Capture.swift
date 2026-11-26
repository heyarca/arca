import Foundation
import XCTest

struct Input: Codable { let name: String; let source: String }
struct Case: Codable { let test: String; let route: String; let line: Int; let source: String }
indirect enum Shape: Codable {
    case heading(Int), paragraph, quote, code, literal, divider, html, table(Int, [String], Int)
    case list(Int?, [Item])
}
struct Item: Codable { let checked: Bool?; let blocks: [Shape] }
struct Row: Codable { let test: String; let routes: [String]; let lines: [Int]; let source: String; let blocks: [Shape]; let inline: String; let compact: String; let links: [String]; let imageURLs: [String] }
func shape(_ block: MarkdownBlockParser.Block) -> Shape {
    switch block {
    case .heading(let n, _): return .heading(n)
    case .paragraph: return .paragraph
    case .quote: return .quote
    case .code: return .code
    case .literal: return .literal
    case .divider: return .divider
    case .table(let table): return .table(table.header.count, table.alignments.map(String.init(describing:)), table.rows.count)
    case .bullets, .numbered, .structuredList:
        return .list(block.listRows.first?.number, block.listRows.map { row in
            Item(checked: row.checked, blocks: (row.text != nil ? [.paragraph] : []) + row.body.map(shape))
        })
    }
}
enum Capture {
    static var current = ""
    static var cases: [Case] = []
    static func record(_ source: String, _ route: String, _ line: Int) { cases.append(Case(test: current, route: route, line: line, source: source)) }
    static func block(_ source: String, line: Int = #line) -> [MarkdownBlockParser.Block] { record(source,"block",line); return MarkdownBlockParser.parse(source) }
    static func leading(_ source: String, line: Int = #line) -> (paragraph: String,remainder: String)? { record(source,"leading",line); return MarkdownBlockParser.leadingParagraph(source) }
    static func inline(_ source: String, line: Int = #line) -> AttributedString { record(source,"inline",line); return MarkdownInlineParser.parse(source) }
    static func compact(_ source: String, allowsLinks: Bool = true, line: Int = #line) -> AttributedString { record(source,"compact",line); return MarkdownInlineParser.compact(source, allowsLinks: allowsLinks) }
    static func task(_ source: String, line: Int = #line) -> (checked: Bool,text: String)? { record(source,"task",line); return MarkdownInlineParser.taskListItem(source) }
    static func flush() throws {
        let encoder = JSONEncoder(); encoder.outputFormatting = [.sortedKeys, .withoutEscapingSlashes]
        let poison = try JSONDecoder().decode([Input].self, from: Data(contentsOf: URL(fileURLWithPath: "adversarial.json")))
        for fixture in poison { Capture.current = "adversarial/" + fixture.name; Capture.record(fixture.source, "adversarial", 0) }
        var order: [String] = []; var cases: [String: [Case]] = [:]
        for input in Capture.cases {
            let key = input.test + "\u{0}" + input.source
            if cases[key] == nil { order.append(key) }
            cases[key, default: []].append(input)
        }
        let rows = order.map { key in
            let group = cases[key]!; let first = group[0]; let blocks = MarkdownBlockParser.parse(first.source)
            let inline = MarkdownInlineParser.parse(first.source); let compact = MarkdownInlineParser.compact(first.source)
            return Row(test: first.test, routes: Set(group.map(\.route)).sorted(), lines: Set(group.map(\.line)).sorted(), source: first.source, blocks: blocks.map(shape), inline: String(inline.characters), compact: String(compact.characters), links: compact.runs.compactMap { $0.link?.absoluteString }, imageURLs: compact.runs.compactMap { $0.imageURL?.absoluteString })
        }
        try encoder.encode(rows).write(to: URL(fileURLWithPath: "swift-fixtures.json"))
    }
}
