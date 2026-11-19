# 개인정보처리방침 변경안 (초안, 미게시) — heyarca.app/arca/privacy

- 대상 파일: `app/arca/privacy/page.tsx` (현재 시행 2026-11-11 버전)
- 상태: **미게시 초안. PR #49에서 앱의 받아쓰기 서비스는 바뀌지 않는다.** 앱이 사용자 녹음을 Mac Studio로 보내는 작업은 별도 승인 후 진행한다. 전환을 결정하면 시행 7일 전에 승인된 방침을 게시해야 한다 (방침 13조).
- 바뀌는 사실: 클라우드 받아쓰기 오디오가 OpenAI(미국)가 아니라 **회사가 직접 운영하는 Mac Studio(대한민국 서울)** 로 간다. 요약·채팅은 그대로 OpenAI(이번 PR에서 LLM은 옮기지 않음). 월 무료 한도(받아쓰기 300분, AI 대화 50회)가 생긴다.
- 확인 필요(Min/변호사): Cloudflare(미국)가 터널 구간에서 암호화된 오디오를 중계한다. 내용 저장은 안 하지만 처리 위탁 목록에 넣는 안으로 썼다.
- Mac Studio 실제 위치는 미검증. 아래 문구는 "대한민국(서울)"로 가정했다. 다르면 고친다.

---

## 1. 시행일 줄 (21행 / 313행)

```diff
- <p className="legal-meta">시행일: 2026년 11월 11일 · 이전 버전: 2026년 9월 10일</p>
+ <p className="legal-meta">시행일: 2026년 11월 __일 · 이전 버전: 2026년 11월 11일</p>
...
- <p className="legal-meta">Effective November 11, 2026 · Previous version: September 10, 2026</p>
+ <p className="legal-meta">Effective November __, 2026 · Previous version: November 11, 2026</p>
```

## 2. 처리 목적 (36행)

```diff
- <li>무료 사용량 관리, 비용과 남용 방지, 오류 분석, 서비스 개선, 고객 문의 대응</li>
+ <li>무료 사용량 관리(월 한도 계산), 비용과 남용 방지, 오류 분석, 서비스 개선, 고객 문의 대응</li>
```

## 3. 녹음과 받아쓰기 (52–60행)

```diff
  <h3>녹음과 받아쓰기</h3>
  <ul>
    <li>원본 녹음과 전체 받아쓰기는 기본적으로 이용자 기기에 저장됩니다.</li>
    <li>
-     클라우드 받아쓰기를 쓰면 녹음 오디오를 약 5분 단위로 나눠 회사 서버(Vercel)를 거쳐 OpenAI(미국)로
-     보냅니다. 회사 서버는 오디오와 받아쓴 글을 저장하지 않고 결과를 앱에 돌려줍니다. 서버에는 요청
-     시각, 오디오 길이, 성공 여부 같은 이용 기록만 남습니다.
+     클라우드 받아쓰기를 쓰면 녹음 오디오를 약 5분 단위로 나눠 회사 서버(Vercel)를 거쳐 회사가 직접
+     운영하는 받아쓰기 서버(Apple Mac Studio, 대한민국 서울)로 보냅니다. 전송 구간은 Cloudflare의 암호화된
+     터널을 지나며, Cloudflare는 내용을 저장하지 않습니다. 받아쓰기 서버는 오디오를 메모리와 임시 파일로만
+     처리하고, 받아쓰기가 끝나면 바로 지웁니다. 오디오와 받아쓴 글은 회사 서버와 받아쓰기 서버 어디에도
+     저장하지 않습니다. 서버에는 요청 시각, 오디오 길이, 성공 여부 같은 이용 기록만 남습니다.
+   </li>
+   <li>
+     무료 이용자는 서버 받아쓰기를 매월 300분까지 쓸 수 있습니다. 한도를 넘거나 받아쓰기 서버에 연결할 수
+     없으면 녹음은 기기에 그대로 남고, 기기 안의 음성 인식(Apple)으로 받아 적습니다.
    </li>
  </ul>
```

## 4. 요약, 채팅 (62–76행) — 한도 한 줄 추가

```diff
    <li>
      회의록 작성, 채팅, 코칭 답변에 필요한 글(...)을 회사 서버를 거쳐 OpenAI(미국)로 보냅니다. 회사 서버는 이 요청 내용을 저장하지
      않습니다.
    </li>
+   <li>
+     무료 이용자는 AI 대화를 매월 50회까지 쓸 수 있습니다. 이를 세기 위해 대화를 보낼 때마다 시각과 횟수만
+     기록하며, 대화 내용은 기록하지 않습니다.
+   </li>
```

## 5. 보관 기간 (181–184행)

```diff
    <li>
-     회사 서버를 거쳐 OpenAI로 보낸 오디오와 글은 회사가 저장하지 않습니다. OpenAI는 자사 API 정책에 따라
-     남용 감시 목적으로 일정 기간(통상 최대 30일) 보관한 뒤 삭제할 수 있습니다.
+     받아쓰기 오디오는 회사 받아쓰기 서버에서 처리가 끝나는 즉시 지우며 보관하지 않습니다.
+     회사 서버를 거쳐 OpenAI로 보낸 글(회의록·채팅 요청)은 회사가 저장하지 않습니다. OpenAI는 자사 API 정책에 따라
+     남용 감시 목적으로 일정 기간(통상 최대 30일) 보관한 뒤 삭제할 수 있습니다.
    </li>
```

## 6. 처리 위탁과 국외 이전 (206–209행, 247–250행)

```diff
    <li>
-     <b>OpenAI, L.L.C.</b> (미국, privacy.openai.com): 녹음 오디오, 받아쓰기, 메시지, 이미지, 기억, 건강
-     요약 수치. 받아쓰기, 회의록 작성, 대화 답변 생성. 요청 시마다 전송, OpenAI 정책에 따른 기간 보관.
+     <b>OpenAI, L.L.C.</b> (미국, privacy.openai.com): 받아쓴 글, 메시지, 이미지, 기억, 건강 요약 수치.
+     회의록 작성, 대화 답변 생성. 요청 시마다 전송, OpenAI 정책에 따른 기간 보관. (녹음 오디오는 보내지
+     않습니다. 이용자가 본인 OpenAI 키를 넣은 경우와 실시간 음성 대화는 예외입니다.)
+   </li>
+   <li>
+     <b>Cloudflare, Inc.</b> (미국, cloudflare.com/privacypolicy): 받아쓰기 오디오가 회사 받아쓰기 서버로 가는
+     구간의 암호화된 전송 중계. 저장하지 않음.
    </li>
...
  <p>
    국외 이전을 원하지 않으시면 해당 기능을 쓰지 않거나 이용을 중단하고 삭제를 요청하실 수 있습니다. 다만
-   받아쓰기, 회의록, 대화 기능은 OpenAI 없이 제공되지 않습니다. PostHog로의 대화 내용 전송은 요청 시
-   중단하고 삭제합니다.
+   회의록과 대화 기능은 OpenAI 없이 제공되지 않습니다. 받아쓰기는 회사 서버나 기기 안에서 처리되며 국외로
+   보내지 않습니다. PostHog로의 대화 내용 전송은 요청 시 중단하고 삭제합니다.
  </p>
```

> 참고(사실관계): 회사 받아쓰기 서버는 회사가 직접 소유·운영하는 장비라 "처리 위탁"이 아니라 회사의 직접 처리다. 그래서 위탁 목록에는 넣지 않고 2조 본문에 위치와 처리 방식을 적었다.

## 7. 변경 이력 (297–305행 뒤에 추가)

```diff
+ <p>
+   2026년 11월 __일 변경 내용: 클라우드 받아쓰기 오디오를 OpenAI(미국) 대신 회사가 직접 운영하는 받아쓰기
+   서버(대한민국)에서 처리하도록 바꿨습니다. 이에 따라 OpenAI로 가는 항목에서 녹음 오디오를 뺐고, 전송
+   구간을 중계하는 Cloudflare를 위탁 업체에 추가했습니다. 무료 이용자의 월 사용 한도(서버 받아쓰기 300분,
+   AI 대화 50회)와 이를 세기 위한 이용 기록을 적었습니다.
+ </p>
```

## 8. English section (332–343, 412–413, 431, 445행)

```diff
  <b>Recordings and transcripts.</b> Original audio and full transcripts are stored on your device. With
- cloud transcription, audio is sent in roughly 5-minute chunks through our server (Vercel) to OpenAI
- (US). Our server does not store the audio or the transcript text; it keeps only a usage record (time,
- audio length, success).
+ cloud transcription, audio is sent in roughly 5-minute chunks through our server (Vercel) to a
+ transcription server we run ourselves (an Apple Mac Studio in Seoul, Korea), over an encrypted Cloudflare
+ tunnel. The transcription server processes audio in memory and a temporary file and deletes it as soon as
+ the transcript is returned. Neither server stores the audio or the transcript text; we keep only a usage
+ record (time, audio length, success). Free users get 300 minutes of server transcription per month; past
+ that, or if the server is unreachable, the recording stays on your device and is transcribed on-device.
...
+ Free users get 50 AI chats per month. We count them with a timestamp per chat, never the content.
...
- Audio and text sent through our server to OpenAI is not stored by us. OpenAI may retain API data for
- abuse monitoring under its own policy (typically up to 30 days).
+ Transcription audio is deleted from our transcription server as soon as it is processed. Text sent
+ through our server to OpenAI is not stored by us. OpenAI may retain API data for abuse monitoring under
+ its own policy (typically up to 30 days).
...
- <li>OpenAI, L.L.C. (US): audio, transcripts, messages, images, memories, health summaries; transcription, notes and replies.</li>
+ <li>OpenAI, L.L.C. (US): transcripts, messages, images, memories, health summaries; notes and replies (no recording audio).</li>
+ <li>Cloudflare, Inc. (US): encrypted relay of transcription audio to our own server; not stored.</li>
...
- delete your data. Transcription, notes and chat do not work without OpenAI.
+ delete your data. Notes and chat do not work without OpenAI. Transcription stays in Korea (our server) or on your device.
```

## 9. App Store 개인정보 라벨

"Audio Data → 제3자와 공유" 항목이 OpenAI 기준으로 체크돼 있다면, Studio 전환 후에는 "회사가 수집(처리 후 즉시 삭제), 제3자 공유 없음"으로 바뀐다. 라벨 실제 상태는 이번 작업에서 확인하지 않았다(미검증).
