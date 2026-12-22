import Testing
import TranscriberCore

@Test func theModelMustKnowEveryLanguageOfThePerson() {
    #expect(ModelLanguages.cover(["ko-KR", "en-US", "ja-JP", "zh-Hant-TW", "pt-BR"]))
    for unknown in ["ru-RU", "tr", "uk-UA", "yue-Hant-HK", "id-ID", "sv"] {
        #expect(!ModelLanguages.cover(["ko-KR", unknown]), "\(unknown)")
    }
}
