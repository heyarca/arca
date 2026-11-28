import Foundation

// Feasibility check only: the unmodified parser file compiles outside Xcode and returns a block tree.
// `@main` lets this file compile under any file name (top-level statements need a file named main.swift).
@main
struct MarkdownVerifierSpike {
    static func main() {
        let blocks = MarkdownBlockParser.parse("# Title\n\n- [x] done\n- [ ] todo\n\n| a | b |\n| --- | --- |\n| 1 | 2 |\n")
        print("blocks:", blocks.count)
        for block in blocks { print(String(describing: block).prefix(120)) }
    }
}
