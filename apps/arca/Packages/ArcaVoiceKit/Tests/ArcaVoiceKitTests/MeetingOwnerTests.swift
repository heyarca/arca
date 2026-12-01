import Testing
import ArcaVoiceCore

/// Which meeting action items become the owner's to-dos. A wrong "yes" files
/// someone else's task under the owner and may let ARCA act on it; a wrong
/// "no" drops a task the owner took on.
@Suite struct MeetingOwnerTests {
    private func mine(_ assignee: String?, _ owner: String) -> Bool {
        MeetingOwner.isMine(assignee, ownerName: owner)
    }

    @Test func blankAndSelfWordsStayTheOwners() {
        #expect(mine(nil, "박민성"))
        #expect(mine("  ", "박민성"))
        #expect(mine("나", "박민성"))
        #expect(mine("Me", ""))
    }

    @Test func theOwnersNameInEveryUsualFormIsMine() {
        #expect(mine("박민성", "박민성"))
        #expect(mine(" 박민성 ", "박민성"))
        #expect(mine("민성", "박민성"))          // given name of a 3-syllable owner
        #expect(mine("박민성", "민성"))          // onboarding typed the given name only
        #expect(mine("이태민", "태민"))
        #expect(mine("Dana Lee", "Dana Lee"))
        #expect(mine("lee dana", "Dana Lee"))
        #expect(mine("Dana", "Dana Lee"))
    }

    /// The model writes honorifics, titles and shared tasks the way people talk.
    @Test func honorificsTitlesAndSharedTasksAreStillMine() {
        #expect(mine("민성님", "박민성"))
        #expect(mine("민성 님", "박민성"))
        #expect(mine("민성 대표", "박민성"))
        #expect(mine("서연 팀장님", "이서연"))
        #expect(mine("민성, 지현", "박민성"))
        #expect(mine("도윤 / 민성", "박민성"))
        #expect(mine("Dana & Tom", "Dana"))
    }

    /// Containment made a single syllable, a surname, or another person whose
    /// name contains the owner's count as the owner.
    @Test func fragmentsAndOtherPeopleAreNotMine() {
        #expect(!mine("민", "박민성"))
        #expect(!mine("박", "박민성"))
        #expect(!mine("성", "박민성"))
        #expect(!mine("이서", "이서연"))
        #expect(!mine("Lee", "Dana Lee"))
        #expect(!mine("Park", "Minsung Park"))
        #expect(!mine("박민성호", "박민성"))
        #expect(!mine("민성희", "박민성"))
        #expect(!mine("김민성", "박민성"))
        #expect(!mine("Minsung Kim", "Minsung Park"))
        #expect(!mine("Danae", "Dana"))
    }

    @Test func otherNamesAndSpeakerLabelsAreNotMine() {
        #expect(!mine("지현", "박민성"))
        #expect(!mine("Speaker 1", "박민성"))
        #expect(!mine("화자 2", "박민성"))
        #expect(!mine("팀", "박민성"))
    }

    @Test func separatorsOnlyIsNotTheOwners() {
        #expect(!mine(",", "박민성"))
        #expect(!mine(" / ", "박민성"))
        #expect(!mine("&", "Dana Lee"))
    }

    /// Decomposed Hangul (NFD) and full-width separators are the same names.
    @Test func unicodeFormsAndFullWidthSeparatorsStillMatch() {
        let nfdGiven = "민성".decomposedStringWithCanonicalMapping
        let nfdOwner = "박민성".decomposedStringWithCanonicalMapping
        #expect(nfdGiven.unicodeScalars.count != "민성".unicodeScalars.count)
        #expect(mine(nfdGiven, "박민성"))
        #expect(mine("민성", nfdOwner))
        #expect(mine("민성，지현", "박민성"))
        #expect(mine("지현、민성", "박민성"))
        #expect(!mine("민，지현", "박민성"))
    }
}
