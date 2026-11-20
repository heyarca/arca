import Testing
import Foundation
@testable import ArcaVoiceCore

/// The "Arca에게 말하기" shortcut's pure parts: what to say back, how it's
/// trimmed for speech, and the timeout path.
struct VoiceReplyTests {
    @Test func outwardAsksAreDetected() {
        for t in ["체리 대표님께 슬랙 보내줘", "메일 발송해", "카톡 전송해줘", "30만원 송금해", "결제 진행해", "인스타에 게시해", "운영에 배포해줘", "send the deck to Juno", "pay the invoice"] {
            #expect(VoiceReply.isOutward(t), "\(t)")
        }
        for t in ["research 폴더 정리해줘", "반지 어디까지 했지?", "postgres 확인해줘", "점심 뭐 먹지"] {
            #expect(!VoiceReply.isOutward(t), "\(t)")
        }
    }

    @Test func speakableStripsMarkdownAndKeepsTwoSentences() {
        let raw = "**반지**는 [펌웨어](https://x.y) 빌드까지 끝났어요. 다음은 `케이스` 시제품이에요! 세 번째 문장은 버려요.\n- 목록"
        #expect(VoiceReply.speakable(raw) == "반지는 펌웨어 빌드까지 끝났어요. 다음은 케이스 시제품이에요!")
    }

    @Test func speakableCutsLongTextAndHandlesEmpty() {
        let long = String(repeating: "가", count: 300)
        let s = VoiceReply.speakable(long)
        #expect(s.count <= 141 && s.hasSuffix("…"))
        #expect(VoiceReply.speakable("  ## \n ") == "")
    }

    @Test func replyWaitsWhilePendingThenAnswers() {
        #expect(VoiceReply.reply(after: []) == nil)
        #expect(VoiceReply.reply(after: [.init(text: "", pending: true)]) == nil)
        #expect(VoiceReply.reply(after: [.init(text: "**안녕**하세요. 무엇을 도와줄까요?")]) == "안녕하세요. 무엇을 도와줄까요?")
    }

    @Test func taskAndApprovalReplies() {
        #expect(VoiceReply.reply(after: [.init(text: "폴더 정리해볼게요", hasTask: true)]) == VoiceReply.taskAck)
        #expect(VoiceReply.reply(after: [.init(text: VoiceReply.approvalAck, hasTask: true)]) == VoiceReply.approvalAck)
    }

    @Test func cancelledWaitDoesNotPollAgain() async {
        let (polls, continuation) = AsyncStream<Void>.makeStream()
        let task = Task {
            var remaining = 1
            return await VoiceReply.waitFor(timeout: .seconds(1), every: .seconds(30)) {
                continuation.yield(())
                defer { remaining -= 1 }
                return remaining == 0 ? "polled after cancellation" : nil
            }
        }
        var iterator = polls.makeAsyncIterator()
        _ = await iterator.next()
        task.cancel()
        #expect(await task.value == nil)
        continuation.finish()
    }

    @Test func waitForTimesOutWithNil() async {
        let start = Date()
        let r: String? = await VoiceReply.waitFor(timeout: .milliseconds(200), every: .milliseconds(20)) { nil }
        #expect(r == nil)
        #expect(Date().timeIntervalSince(start) >= 0.19)
        var n = 0
        let hit: String? = await VoiceReply.waitFor(timeout: .seconds(5), every: .milliseconds(10)) { n += 1; return n == 3 ? "ok" : nil }
        #expect(hit == "ok")
    }
}
