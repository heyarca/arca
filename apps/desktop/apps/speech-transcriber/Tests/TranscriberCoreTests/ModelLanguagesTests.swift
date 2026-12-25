import Testing
import TranscriberCore

@Test func theModelMustKnowEveryLanguageOfThePerson() {
    #expect(ModelLanguages.cover(["ko-KR", "en-US", "ja-JP", "zh-Hant-TW", "pt-BR"]))
    for unknown in ["ru-RU", "tr", "uk-UA", "yue-Hant-HK", "id-ID", "sv"] {
        #expect(!ModelLanguages.cover(["ko-KR", unknown]), "\(unknown)")
    }
}

@Test func aChosenLanguageIsOneTheModelKnows() {
    #expect(ModelLanguages.knows("ko"))
    #expect(!ModelLanguages.knows("ru"))
    #expect(!ModelLanguages.knows("auto"))
}

@Test func theLanguageOfAReplyComesFromItsWords() {
    #expect(ModelLanguages.spoken(in: "네, 그렇게 하죠.") == "ko")
    #expect(ModelLanguages.spoken(in: "이번 주에 deploy 하고 PR 리뷰까지 끝낼게요.") == "ko")
    #expect(ModelLanguages.spoken(in: "Please add that to my list for Friday.") == "en")
    #expect(ModelLanguages.spoken(in: "はい、来週でお願いします。") == "ja")
    #expect(ModelLanguages.spoken(in: "好的，我们下周再讨论这个问题。") == "zh")
    #expect(ModelLanguages.spoken(in: "").isEmpty)
    #expect(ModelLanguages.spoken(in: "12").isEmpty)
}
