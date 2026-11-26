import re
from pathlib import Path
root=Path.cwd()
source=(root/'Original/Tests/MarkdownParsingTests.swift').read_text()
tracked=source
for old,new in {'MarkdownBlockParser.parse':'Capture.block', 'MarkdownBlockParser.leadingParagraph':'Capture.leading', 'MarkdownInlineParser.parse':'Capture.inline', 'MarkdownInlineParser.compact':'Capture.compact', 'MarkdownInlineParser.taskListItem':'Capture.task', 'SearchRow(id:':'CaptureSearchRow(line: #line, id:'}.items():
    tracked=tracked.replace(old,new)
# Instance method resolves the test's private SearchRow while recording the source supplied to search.
helper='\n    private func CaptureSearchRow(line: Int, id: Int, title: String, summary: String?) -> SearchRow {\n        if let summary { Capture.record(summary, "search", line) }; return SearchRow(id: id, title: title, summary: summary)\n    }\n'
tracked=tracked.replace('        index.filter(rows, query:', '        for row in rows { if let summary = row.summary { Capture.record(summary, "search", #line) } }; return index.filter(rows, query:')
tracked=re.sub(r'(    func (test\w+)\(\)(?: throws)? \{)', lambda m: f'{m[1]} Capture.current = "{m[2]}";', tracked)
tracked=tracked.rstrip().removesuffix('}') + helper + '\n    func testZZZWriteCapturedFixtures() throws { try Capture.flush() }\n}\n'
(root/'Instrumented/Tests/MarkdownParsingTests.swift').write_text(tracked)
beat=['## Synthetic response','', '확인한 내용. 명확한 안내와 중요한 표현을 확인합니다.', '', '1. [x] Reviewed','   - Follow up on 초안','2. [ ] Pending','', '| Item | Count |','| --- | ---: |','| 초안 | 2 |','| revised | 10 |','', '```ts','const draft = { value: 42 };','console.log(draft.value);','```','','> Quoted note with [safe](https://example.test) and **강조**.','']
(root/'long.md').write_text('\n'.join(beat*100)+'\n')
