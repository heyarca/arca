import Testing
import TranscriberCore

private func spoken(_ words: [TimedWord]) -> String { words.map(\.text).joined() }

@Test func everyWordKeepsItsOwnTime() {
    let timed = [TimedWord("네,", 0.4, 0.6), TimedWord("네,", 0.7, 0.9), TimedWord("시작하죠.", 1.0, 1.6)]
    let words = TimedText.complete("네, 네, 시작하죠.", timed: timed, duration: 2)
    #expect(words == [TimedWord(" 네,", 0.4, 0.6), TimedWord(" 네,", 0.7, 0.9), TimedWord(" 시작하죠.", 1.0, 1.6)])
}

@Test func punctuationWithoutATimeStaysInTheText() {
    let timed = [TimedWord("Friday", 1, 1.4), TimedWord("works.", 3, 3.4)]
    let words = TimedText.complete("- Friday — works. …", timed: timed, duration: 4)
    #expect(spoken(words) == " - Friday — works. …")
    #expect(words.map(\.start) == [0, 1, 3])
    #expect(words.allSatisfy { $0.end > $0.start })
}

@Test func aPassageWithoutTimesSharesTheGapAroundIt() {
    let timed = [TimedWord("하나", 0, 0.4), TimedWord("넷", 2, 2.4)]
    let words = TimedText.complete("하나 둘 셋셋셋 넷", timed: timed, duration: 3)
    #expect(spoken(words) == " 하나 둘 셋셋셋 넷")
    #expect(words.map { ($0.start * 100).rounded() } == [0, 40, 80, 200])
    #expect(words.map { ($0.end * 100).rounded() } == [40, 80, 200, 240])
}

@Test func wordsAreKeptWhenThereIsNoRoomOrNoTimeAtAll() {
    let tight = [TimedWord("하나", 0, 0.4), TimedWord("넷", 0.41, 0.8)]
    #expect(TimedText.complete("하나 둘 셋 넷", timed: tight, duration: 1)
        == [TimedWord(" 하나 둘 셋", 0, 0.4), TimedWord(" 넷", 0.41, 0.8)])
    let none = TimedText.complete("one two", timed: [], duration: 6)
    #expect(none == [TimedWord(" one", 0, 3), TimedWord(" two", 3, 6)])
    #expect(TimedText.complete("  ", timed: [], duration: 6).isEmpty)
}

@Test func timesOfNormalizedWordsGoToTheOriginalSpelling() {
    let timed = [TimedWord("10%", 0, 0.5), TimedWord("올랐어요.", 0.5, 0.5)]
    let words = TimedText.complete("１０％ 올랐어요.", timed: timed, duration: 1)
    #expect(spoken(words) == " １０％ 올랐어요.")
    // A word is never empty in time: the daemon would drop it.
    #expect(words[1].start == 0.5 && words[1].end > 0.5)
}

@Test func aShortWordDoesNotClaimSpeechThatIsMissing() {
    let timed = [TimedWord("될", 1, 1.4), TimedWord("텐데요.", 1.4, 16), TimedWord("다음", 16.5, 17)]
    let words = TimedText.complete("될 텐데요. 다음", timed: timed, duration: 18)
    #expect(words.map(\.start) == [1, 1.4, 16.5])
    #expect(words[1].end == 3.4)
}

@Test func unspacedSpeechIsCutAfterEachSentence() {
    #expect(TimedText.sentences(in: "はい。「来週です。」分かりました?お願いします。")
        == ["はい。", "「来週です。」", "分かりました?", "お願いします。"])
    #expect(TimedText.sentences(in: "가야겠네요.Exactly.这是客户最关心的问题。")
        == ["가야겠네요.", "Exactly.", "这是客户最关心的问题。"])
    #expect(TimedText.sentences(in: "“Wait.”Next") == ["“Wait.”", "Next"])
    for whole in ["3.5", "Node.js", ".NET은", "example.com", "확인했습니다.", "U.S.A.", "12,000원", "음...네", "네"] {
        #expect(TimedText.sentences(in: whole) == [whole])
    }
}

@Test func sentencesUseTheirOwnTimesOrShareTheWords() {
    let word = TimedWord("はい。分かりました。", 10, 20)
    let parts = TimedText.sentences(in: word.text)
    #expect(TimedText.split(word, into: parts, times: [(10.2, 10.6), (15, 19)])
        == [TimedWord("はい。", 10.2, 10.6), TimedWord("分かりました。", 15, 19)])
    // Three of ten characters, then seven.
    #expect(TimedText.split(word, into: parts, times: []) == [TimedWord("はい。", 10, 13), TimedWord("分かりました。", 13, 20)])
}
