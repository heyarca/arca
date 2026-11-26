import Foundation

@main
struct MarkdownProbe {
    static func main() {
        for s in ["line\r\nline", "# H\r\n\r\n- a\r\n", "uno\r\n---\r\n", "```swift\r\na\r\n```\r\n", "| A |\r\n| --- |\r\n| B |\r\n"] {
            print(s.debugDescription, String(reflecting: MarkdownBlockParser.parse(s)))
        }
        for s in ["https://example.test", "www.example.test", "hi@example.test", "<https://example.test>", "<hi@example.test>", "[x](HTTP://example.test)", "[x](arca://notes)", "[x](/notes)", "~~removed~~", "[x][ref]\n\n[ref]: https://example.test", "<b>literal</b> <!-- comment -->", "![alt *nested*](https://example.test/x.jpg)", "a &amp; b"] {
            let a = MarkdownInlineParser.parse(s)
            print(s.debugDescription, "→", String(a.characters).debugDescription, "links:", a.runs.compactMap(\.link), "intents:", a.runs.compactMap(\.inlinePresentationIntent))
        }
    }
}
