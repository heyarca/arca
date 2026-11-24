import Foundation
import Testing
import CoreGraphics
import ArcaVoiceKit

@Suite struct SharedMeetingGoldenTests {
    @Test func matchesEngineGoldenBytes() throws {
        let root = try #require(Bundle.module.url(forResource: "NotesShare", withExtension: nil))
        let note = try JSONDecoder().decode(SharedMeetingNote.self, from: Data(contentsOf: root.appendingPathComponent("golden.json")))
        for format in MeetingNoteFormat.allCases {
            let expected = try Data(contentsOf: root.appendingPathComponent("golden.\(format.rawValue).txt"))
            #expect(Data(note.render(as: format).utf8) == expected)
        }
        #expect(note.render(as: .slack) == note.render(as: .plain))
        for symbol in ["#", "*", "-", "[", "]"] { #expect(!note.render(as: .slack).contains(symbol)) }
        let pdf = MeetingNotePDF.data(note)
        let provider = try #require(CGDataProvider(data: pdf as CFData))
        let doc = try #require(CGPDFDocument(provider))
        #expect(doc.numberOfPages >= 2)
    }
}
