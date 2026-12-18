import Foundation

private typealias Record = [String: Any]
private typealias Block = MarkdownBlockParser.Block

private let intentNames: [(InlinePresentationIntent, String)] = [
    (.emphasized, "emphasized"), (.stronglyEmphasized, "stronglyEmphasized"),
    (.code, "code"), (.strikethrough, "strikethrough"),
    (.softBreak, "softBreak"), (.lineBreak, "lineBreak"),
    (.inlineHTML, "inlineHTML"), (.blockHTML, "blockHTML"),
]

private func attributed(_ value: AttributedString) -> Record {
    ["text": String(value.characters), "runs": value.runs.map { run -> Record in
        var attributes: Record = ["text": String(value.characters[run.range])]
        if let intent = run.inlinePresentationIntent {
            attributes["intentRawValue"] = intent.rawValue
            attributes["intents"] = intentNames.compactMap { intent.contains($0.0) ? $0.1 : nil }
        }
        attributes["link"] = run.link?.absoluteString
        attributes["imageURL"] = run.imageURL?.absoluteString
        return attributes
    }]
}

private func inline(_ source: String) -> Record {
    attributed(MarkdownInlineParser.parse(source))
}

private func list(_ kind: String, start: Int?, block: Block, items: [[Block]]) -> Record {
    var record: Record = ["kind": kind, "items": zip(block.listRows, items).map { row, blocks -> Record in
        var item: Record = ["blocks": blocks.map(snapshot)]
        item["number"] = row.number
        item["checked"] = row.checked
        item["text"] = row.text
        if let text = row.text { item["inline"] = inline(text) }
        return item
    }]
    record["start"] = start
    return record
}

private func snapshot(_ block: Block) -> Record {
    switch block {
    case .heading(let level, let text):
        return ["kind": "heading", "level": level, "text": text, "inline": inline(text)]
    case .paragraph(let text):
        return ["kind": "paragraph", "text": text, "inline": inline(text)]
    case .quote(let text):
        return ["kind": "quote", "text": text, "inline": inline(text)]
    case .literal(let text):
        return ["kind": "literal", "text": text]
    case .code(let language, let code):
        var record: Record = ["kind": "code", "code": code]
        record["language"] = language
        return record
    case .divider:
        return ["kind": "divider"]
    case .bullets(let items):
        return list("bullets", start: nil, block: block, items: items.map { [.paragraph($0)] })
    case .numbered(let start, let items):
        return list("numbered", start: start, block: block, items: items.map { [.paragraph($0)] })
    case .structuredList(let start, let items):
        return list("structuredList", start: start, block: block, items: items)
    case .table(let table):
        return ["kind": "table", "header": table.header, "rows": table.rows,
                "alignments": table.alignments.map { String(describing: $0) },
                "headerInline": table.header.map(inline), "rowsInline": table.rows.map { $0.map(inline) }]
    }
}

private func goldenJSON(id: String, source: String) throws -> Data {
    let search = try MarkdownSearchIndex<String>.project([.init(id: id, source: source)])
    var record: Record = [
        "id": id,
        "blocks": MarkdownBlockParser.parse(source).map(snapshot),
        "inline": inline(source),
        "compact": attributed(MarkdownInlineParser.compact(source)),
        "compactWithoutLinks": attributed(MarkdownInlineParser.compact(source, allowsLinks: false)),
        "searchText": search[id]!.text,
    ]
    if let lead = MarkdownBlockParser.leadingParagraph(source) {
        record["leadingParagraph"] = ["paragraph": lead.paragraph, "remainder": lead.remainder]
    }
    if let task = MarkdownInlineParser.taskListItem(source) {
        record["taskListItem"] = ["checked": task.checked, "text": task.text]
    }
    var data = try JSONSerialization.data(withJSONObject: record, options: [.sortedKeys, .prettyPrinted, .withoutEscapingSlashes])
    data.append(0x0A)
    return data
}

private struct ManifestEntry: Decodable { let id: String }

private func fail(_ message: String) -> Never {
    FileHandle.standardError.write(Data((message + "\n").utf8))
    exit(1)
}

private func run() throws {
    let args = CommandLine.arguments
    guard args.count == 3, args[1] == "--dump" || args[1] == "--check" else {
        fail("Usage (from desktop/): markdown-golden --dump|--check <baseline-directory>")
    }
    let dumping = args[1] == "--dump"
    let directory = URL(fileURLWithPath: args[2], isDirectory: true)
    let fixtures = URL(fileURLWithPath: "fixtures/markdown", isDirectory: true)
    let inputDirectory = fixtures.appendingPathComponent("inputs", isDirectory: true)
    let files = FileManager.default
    let manifest = try JSONDecoder().decode([ManifestEntry].self,
        from: Data(contentsOf: fixtures.appendingPathComponent("manifest.json")))
    let ids = manifest.map(\.id).sorted()
    let inputs = try files.contentsOfDirectory(atPath: inputDirectory.path).filter { $0.hasSuffix(".md") }.sorted()
    guard !ids.isEmpty, ids.map({ $0 + ".md" }) == inputs else {
        fail("The input files do not match fixtures/markdown/manifest.json")
    }

    if dumping { try files.createDirectory(at: directory, withIntermediateDirectories: true) }
    let existing = Set(try files.contentsOfDirectory(atPath: directory.path).filter { $0.hasSuffix(".json") })
    let expected = Set(ids.map { $0 + ".json" })
    var differences = existing.subtracting(expected).sorted().map { "Unexpected baseline: \($0)" }
    for id in ids {
        let input = inputDirectory.appendingPathComponent(id + ".md")
        let source = try String(contentsOf: input, encoding: .utf8)
        let data = try goldenJSON(id: id, source: source)
        let filename = id + ".json"
        let output = directory.appendingPathComponent(filename)
        if dumping {
            try data.write(to: output, options: .atomic)
        } else if !existing.contains(filename) {
            differences.append("Missing baseline: \(filename)")
        } else if try Data(contentsOf: output) != data {
            differences.append("Changed baseline: \(filename)")
        }
    }
    guard differences.isEmpty else { fail(differences.joined(separator: "\n")) }
    print("\(dumping ? "Wrote" : "Verified") \(ids.count) Swift Markdown baselines")
}

do {
    try run()
} catch {
    fail(error.localizedDescription)
}
