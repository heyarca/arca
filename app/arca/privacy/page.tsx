import type { Metadata } from "next";
import "../arca.css";
import "../legal/legal.css";

export const metadata: Metadata = {
  title: "개인정보처리방침 | ARCA",
  description:
    "ARCA가 처리하는 개인정보 항목, 처리 목적, 보관 위치와 기간, 처리 위탁과 국외 이전, 이용자의 권리와 삭제 방법을 안내합니다.",
};

const MAIL = "me@thezonebio.com";

export default function PrivacyPage() {
  return (
    <div className="arca-root legal-root">
      <div className="legal-card">
        <a className="legal-back" href="/arca">
          ← ARCA
        </a>
        <h1>개인정보처리방침</h1>
        <p className="legal-meta">시행일: 2026년 11월 11일 · 이전 버전: 2026년 9월 10일</p>

        <p>
          더존바이오(THE ZONE BIO, 대표 박민성, 사업자등록번호 787-31-01774, 이하 &ldquo;회사&rdquo;)는 ARCA
          iPhone·Mac·Apple Watch 앱, heyarca.app/arca 웹, ARCA for Teams(이하 &ldquo;ARCA&rdquo;)를 운영합니다.
          이 문서는 ARCA가 어떤 정보를 기기 밖으로 보내는지, 무엇을 서버에 저장하는지, 누가 처리하는지, 어떻게
          지울 수 있는지를 실제 동작 기준으로 설명합니다. 문의: <a href={`mailto:${MAIL}`}>{MAIL}</a>
        </p>

        <h2>1. 처리 목적</h2>
        <ul>
          <li>계정 생성, 로그인, 기기 연결</li>
          <li>녹음 받아쓰기, 회의록 작성, 채팅과 음성 대화 답변 생성</li>
          <li>이용자가 다음에 다시 쓸 수 있도록 회의와 대화에서 뽑은 내용을 기억으로 저장</li>
          <li>이용자가 연결한 Slack, Gmail, 캘린더 등에서 요청한 작업 수행</li>
          <li>무료 사용량 관리, 비용과 남용 방지, 오류 분석, 서비스 개선, 고객 문의 대응</li>
          <li>법령상 의무 이행</li>
        </ul>

        <h2>2. 처리하는 개인정보와 보관 위치</h2>

        <h3>계정과 기기</h3>
        <ul>
          <li>
            Google 로그인: 이메일 주소, Google 계정 식별자, 이름과 프로필 사진(Google이 제공하는 경우). 이메일
            로그인 링크를 쓰는 경우 이메일 주소. 서버(Supabase, 서울 리전)에 저장합니다.
          </li>
          <li>기기 정보: 앱이 만든 기기별 무작위 ID, 계정과 기기의 연결 기록.</li>
          <li>오류 보고: 앱 버전, OS 버전, 기기 모델, 설치 ID, 오류 종류. 회사의 내부 Slack 채널로도 전달합니다.</li>
        </ul>

        <h3>녹음과 받아쓰기</h3>
        <ul>
          <li>원본 녹음과 전체 받아쓰기는 기본적으로 이용자 기기에 저장됩니다.</li>
          <li>
            클라우드 받아쓰기를 쓰면 녹음 오디오를 약 5분 단위로 나눠 회사 서버(Vercel)를 거쳐 OpenAI(미국)로
            보냅니다. 회사 서버는 오디오와 받아쓴 글을 저장하지 않고 결과를 앱에 돌려줍니다. 서버에는 요청
            시각, 오디오 길이, 성공 여부 같은 이용 기록만 남습니다.
          </li>
        </ul>

        <h3>요약, 채팅, 음성 대화</h3>
        <ul>
          <li>
            회의록 작성, 채팅, 코칭 답변에 필요한 글(받아쓴 내용, 보낸 메시지, 첨부한 이미지, 저장된 기억, 아래의
            건강 요약 수치)을 회사 서버를 거쳐 OpenAI(미국)로 보냅니다. 회사 서버는 이 요청 내용을 저장하지
            않습니다.
          </li>
          <li>
            실시간 음성 대화는 회사 서버가 발급한 임시 키로 앱이 OpenAI에 직접 연결해 음성을 주고받습니다.
          </li>
          <li>
            이용자가 앱에 본인의 OpenAI 또는 Anthropic API 키를 직접 넣은 경우, 해당 요청은 그 회사로 바로
            전송되며 이용자와 그 회사의 약관이 적용됩니다.
          </li>
        </ul>

        <h3>서버에 저장되는 기억(ARCA Brain)</h3>
        <ul>
          <li>
            회의 녹음과 대화에서 뽑아낸 사실, 요약, 주제별 정리 문서, 할 일과 약속(원문 인용 포함)을 계정 단위로
            서버(Supabase, 서울 리전)에 글로 저장합니다. 오디오는 저장하지 않습니다.
          </li>
          <li>
            회의나 대화에 나온 사람에 대한 정보(이름, 회사, 직함, 연락처, 만난 날짜와 장소, 메모)도 저장될 수
            있습니다. 이 정보에는 이용자가 아닌 제3자의 개인정보가 포함될 수 있으므로, 녹음과 기록 전에 상대방의
            동의를 받아 주시기 바랍니다.
          </li>
        </ul>

        <h3>ARCA for Teams</h3>
        <ul>
          <li>
            데스크톱 앱으로 회의를 기록하면 받아쓰기 원문 전체, 요약, 할 일을 서버에 저장하며, 같은 조직의
            구성원이 볼 수 있습니다.
          </li>
          <li>팀 보드에 올린 할 일과 진행 기록, 구성원의 이름·역할·회사 정보를 저장합니다.</li>
        </ul>

        <h3>연결한 서비스</h3>
        <ul>
          <li>
            Slack: Slack 사용자 ID, 워크스페이스 정보, 암호화한 접근 토큰을 저장합니다. 메시지 본문은 회사가
            별도로 허용한 워크스페이스(현재 1곳)에 한해 서버에 저장하며, 그 외 워크스페이스는 요청할 때 실시간으로
            검색만 하고 메시지를 저장하지 않습니다.
          </li>
          <li>
            Gmail, Google Calendar 등: 이용자가 직접 연결한 경우에만 Composio(미국)를 통해 요청한 작업에 필요한
            범위에서 읽고 실행합니다. 메일과 일정 내용은 회사 서버에 저장하지 않습니다. 연결 인증 정보는
            Composio가 보관합니다. 메일 보내기처럼 바깥으로 나가는 작업은 이용자 승인 후 실행합니다.
          </li>
          <li>
            Google 사용자 데이터는 Google API Services User Data Policy(Limited Use 요구사항 포함)에 따라
            처리합니다.
          </li>
        </ul>

        <h3>Apple 건강</h3>
        <ul>
          <li>
            이용자가 허용한 경우 앱이 기기에서 수면, 심박, HRV 등을 읽습니다. 건강 데이터는 회사 서버에 저장하지
            않습니다.
          </li>
          <li>
            채팅이나 코칭을 요청하면 수면 시간, 평균 HRV, 안정 심박 같은 요약 수치가 답변 생성을 위해 OpenAI로
            전송됩니다.
          </li>
        </ul>

        <h3>이용 기록</h3>
        <ul>
          <li>
            요청 종류, 시각, 모델명, 토큰 수, 오디오 길이, 성공 여부, 기기 ID와 계정 ID를 저장합니다. 이 기록에는
            대화나 받아쓰기 내용이 들어가지 않습니다.
          </li>
          <li>
            앱 다운로드 기록: 이메일(알 수 있는 경우), IP 주소의 해시값, 국가·지역·도시, 브라우저 정보, 유입 경로.
          </li>
          <li>웹 로그인 유지를 위한 쿠키, 호스팅 업체(Vercel)의 접속 로그(IP 주소, 요청 경로, 브라우저 정보).</li>
        </ul>

        <h3>앱 사용 통계(PostHog)</h3>
        <ul>
          <li>
            어떤 화면을 열었는지, 어떤 버튼을 눌렀는지, 오류 정보, 기기 ID, 그리고 로그인한 경우 이메일과 이름을
            PostHog(미국)로 보냅니다. iPhone에서는 화면 기록(세션 리플레이)을 보내며, 입력칸·이미지·회의록·채팅
            화면은 가린 상태로 보냅니다.
          </li>
          <li>
            <b>베타 기간에는 서비스 품질 개선을 위해 대화 내용도 PostHog로 보냅니다.</b> 채팅 메시지 원문, 회의
            요약과 할 일, 회의 받아쓰기 원문(최대 20만 자), 직접 추가한 할 일 제목이 해당합니다. 이 기능은
            기본으로 켜져 있고, 앱 안에서 끄는 설정은 아직 없습니다. 원하지 않으시면{" "}
            <a href={`mailto:${MAIL}`}>{MAIL}</a>로 알려 주세요. PostHog에 쌓인 해당 기록을 삭제합니다.
          </li>
          <li>광고나 맞춤형 광고 추적에 쓰지 않고, 다른 회사에 팔지 않습니다.</li>
        </ul>

        <h3>운영자 본인 기기 동기화</h3>
        <p>
          회사 대표가 쓰는 개인 빌드에는 할 일, 회의 기록과 받아쓰기, 채팅, 건강 요약을 본인 기기끼리 맞추기 위해
          회사가 관리하는 GitHub 비공개 저장소를 쓰는 기능이 켜져 있습니다. TestFlight와 App Store로 배포되는
          일반 이용자 앱에는 이 저장소가 설정되어 있지 않아, 일반 이용자의 데이터는 이 경로로 전송되지 않습니다.
          다만 대표가 이용자와 함께한 회의를 녹음한 경우, 그 기록은 이 저장소에 보관될 수 있습니다.
        </p>

        <h2>3. 운영자의 접근</h2>
        <p>
          서버에 저장된 기억, 회의록, Slack 메시지 등은 데이터베이스 접근 권한을 받은 회사 운영 인력이 볼 수
          있습니다. 회사는 서비스 운영과 장애 대응, 이용자 문의 처리, 비용과 남용 방지, 법령상 요구 대응에
          필요한 경우에만 접근합니다. PostHog로 보낸 대화 내용은 서비스 품질 개선을 위해 운영 인력이 읽을 수
          있습니다.
        </p>

        <h2>4. 보유 기간과 파기</h2>
        <ul>
          <li>계정 정보, 기억, 회의록, 저장된 Slack 메시지, 이용 기록: 계정 삭제를 요청할 때까지 보관합니다.</li>
          <li>
            앱에서 기억을 지우면 기기에 있는 사본이 지워집니다. 서버에 저장된 기억은 아직 앱에서 직접 지울 수
            없으므로, 삭제 요청을 주시면 회사가 지웁니다.
          </li>
          <li>
            회사 서버를 거쳐 OpenAI로 보낸 오디오와 글은 회사가 저장하지 않습니다. OpenAI는 자사 API 정책에 따라
            남용 감시 목적으로 일정 기간(통상 최대 30일) 보관한 뒤 삭제할 수 있습니다.
          </li>
          <li>PostHog 통계와 대화 기록: 삭제 요청 시 삭제합니다.</li>
          <li>기기에 저장된 녹음과 기록: 앱에서 지우거나 앱을 삭제하면 사라집니다.</li>
          <li>
            삭제 요청을 받으면 지체 없이, 늦어도 10일 이내에 파기합니다. 전자 파일은 복구할 수 없는 방법으로
            지웁니다. 법령에 따라 보관해야 하는 정보는 그 기간 동안 분리해 보관한 뒤 파기합니다.
          </li>
        </ul>

        <h2>5. 제3자 제공</h2>
        <p>
          회사는 이용자의 개인정보를 다른 회사에 팔거나 제공하지 않습니다. 법령에 근거가 있거나 수사기관이
          적법한 절차로 요구하는 경우에는 예외로 합니다. ARCA for Teams에서 기록한 회의록은 같은 조직 구성원에게
          보입니다.
        </p>

        <h2>6. 처리 위탁과 국외 이전</h2>
        <p>
          회사는 서비스 제공을 위해 아래 업체에 개인정보 처리를 맡깁니다. 대부분 해외 법인이므로 국외 이전에
          해당합니다. 이전은 서비스 이용 중 필요할 때마다 암호화된 네트워크(TLS)로 이루어집니다.
        </p>
        <ul>
          <li>
            <b>OpenAI, L.L.C.</b> (미국, privacy.openai.com): 녹음 오디오, 받아쓰기, 메시지, 이미지, 기억, 건강
            요약 수치. 받아쓰기, 회의록 작성, 대화 답변 생성. 요청 시마다 전송, OpenAI 정책에 따른 기간 보관.
          </li>
          <li>
            <b>Supabase, Inc.</b> (미국 법인, 데이터 저장 위치 대한민국 서울): 계정, 기억, 회의록, 사람 정보,
            Slack 저장 메시지, 이용 기록. 데이터베이스 운영. 계정 삭제 시까지.
          </li>
          <li>
            <b>Vercel Inc.</b> (미국 법인, 서버 실행 위치 대한민국 서울, privacy@vercel.com): 서버를 거치는 모든
            요청과 접속 로그. 서비스 호스팅. 요청 처리 중, 로그는 Vercel 정책에 따른 기간.
          </li>
          <li>
            <b>PostHog, Inc.</b> (미국, posthog.com/privacy): 앱 사용 기록, 화면 기록, 기기 ID, 이메일, 이름,
            베타 기간의 대화 내용. 사용 분석과 품질 개선. 삭제 요청 시까지.
          </li>
          <li>
            <b>Composio</b> (미국, composio.dev/privacy): 연결한 서비스의 인증 정보, 요청한 작업 내용. 외부 서비스
            연결 중개. 연결 해제 시까지.
          </li>
          <li>
            <b>Google LLC</b> (미국): 로그인 정보, 이용자가 연결한 Gmail·캘린더 작업. 로그인과 연결 기능.
          </li>
          <li>
            <b>Slack Technologies, LLC</b> (미국): 이용자가 연결한 Slack 데이터 조회, 회사 내부 채널로의 오류 보고
            전달.
          </li>
          <li>
            <b>Resend</b> (미국): 이메일 주소. 로그인 링크와 알림 메일 발송.
          </li>
          <li>
            <b>Gravatar(Automattic Inc.)</b> (미국): 이메일 주소의 해시값. 프로필 작성 시 공개 프로필 후보 조회.
          </li>
          <li>
            <b>ElevenLabs</b> (미국): ARCA 하드웨어 시제품의 음성 답변 문장. 음성 합성. 하드웨어를 쓰는 경우에만.
          </li>
          <li>
            <b>GitHub, Inc.</b> (미국): 위 &ldquo;운영자 본인 기기 동기화&rdquo;에 적은 데이터. 대표 본인 기기 간
            동기화에만.
          </li>
        </ul>
        <p>
          국외 이전을 원하지 않으시면 해당 기능을 쓰지 않거나 이용을 중단하고 삭제를 요청하실 수 있습니다. 다만
          받아쓰기, 회의록, 대화 기능은 OpenAI 없이 제공되지 않습니다. PostHog로의 대화 내용 전송은 요청 시
          중단하고 삭제합니다.
        </p>

        <h2>7. 이용자의 권리와 행사 방법</h2>
        <ul>
          <li>이용자는 언제든 자신의 개인정보 열람, 정정, 삭제, 처리 정지, 내보내기를 요청할 수 있습니다.</li>
          <li>
            가입한 이메일 주소로 <a href={`mailto:${MAIL}`}>{MAIL}</a>에 요청해 주세요. 본인 확인 후 지체 없이,
            늦어도 10일 이내에 처리하고 결과를 알려 드립니다.
          </li>
          <li>앱 안에서는 기기에 저장된 기억과 기록을 직접 지울 수 있습니다. 서버 사본은 요청으로 지웁니다.</li>
          <li>대리인을 통해서도 요청할 수 있으며, 이 경우 위임 사실을 확인할 수 있는 자료가 필요합니다.</li>
        </ul>

        <h2>8. 안전성 확보 조치</h2>
        <ul>
          <li>모든 전송 구간은 TLS로 암호화합니다. 저장 데이터는 호스팅 업체의 저장 암호화를 적용합니다.</li>
          <li>Slack 토큰과 앱 비밀값은 별도 키로 암호화해 저장하고, 로그인 링크 토큰은 해시값만 저장합니다.</li>
          <li>서버 데이터는 계정 단위로 나눠 조회하며, 데이터베이스 접근 권한은 최소 인원에게만 줍니다.</li>
          <li>API 키와 접근 토큰은 AI 모델에 전달하지 않습니다.</li>
        </ul>

        <h2>9. 자동 수집 장치</h2>
        <p>
          웹에서는 로그인 유지를 위해 쿠키를 씁니다. 브라우저 설정에서 쿠키를 거부할 수 있으나, 이 경우 웹
          로그인이 되지 않습니다. 앱에서는 위 PostHog 통계를 수집합니다.
        </p>

        <h2>10. 아동</h2>
        <p>ARCA는 만 14세 미만 아동을 대상으로 하지 않으며, 만 14세 미만 아동의 정보를 알고 수집하지 않습니다.</p>

        <h2>11. 개인정보 보호책임자</h2>
        <ul>
          <li>성명: 박민성 (대표)</li>
          <li>
            이메일: <a href={`mailto:${MAIL}`}>{MAIL}</a>
          </li>
          <li>주소: 인천광역시 연수구 인천타워대로 323, A동 31층 더블유엔 73호</li>
        </ul>

        <h2>12. 권익 침해 구제</h2>
        <p>
          개인정보 침해에 대한 상담이나 신고는 아래 기관에도 할 수 있습니다. 개인정보침해신고센터(국번 없이 118,
          privacy.kisa.or.kr), 개인정보분쟁조정위원회(1833-6972, kopico.go.kr), 대검찰청(국번 없이 1301),
          경찰청(국번 없이 182).
        </p>

        <h2>13. 방침 변경</h2>
        <p>
          방침을 바꾸면 시행 7일 전까지 이 페이지에 알립니다. 이용자 권리에 중요한 변경은 30일 전까지 알립니다.
        </p>
        <p>
          2026년 11월 11일 변경 내용: 이전 방침(2026년 9월 10일 시행)에는 &ldquo;회의 음성, 전사본, 노트는 기기에서
          처리되며 서버로 업로드되지 않는다&rdquo;는 등 실제 동작과 다른 내용이 있었습니다. 실제로는 클라우드
          받아쓰기를 위해 오디오가 OpenAI로 전송되고, 회의에서 뽑은 요약과 사실이 서버에 저장되며, 베타 기간에는
          대화 내용이 PostHog로 전송됩니다. 이번 개정에서 이를 바로잡고, 처리 위탁과 국외 이전, 운영자 접근,
          보유 기간, 보호책임자 정보를 추가했습니다. 응답 생성에 Anthropic을 쓴다는 내용은 현재 사실이 아니어서
          뺐습니다.
        </p>

        <hr className="legal-divider" />

        <h1>Privacy Policy</h1>
        <p className="legal-meta">Effective November 11, 2026 · Previous version: September 10, 2026</p>

        <p>
          THE ZONE BIO (더존바이오, representative Minsung Park, Korean business registration 787-31-01774)
          operates ARCA: the iPhone, Mac and Apple Watch apps, the heyarca.app/arca web app, and ARCA for Teams.
          This policy describes what actually leaves your device, what we store, who processes it, and how to
          delete it. Contact: <a href={`mailto:${MAIL}`}>{MAIL}</a>. If the Korean and English versions differ,
          the Korean version prevails.
        </p>

        <h2>What we process and where</h2>
        <ul>
          <li>
            <b>Account and device.</b> With Google sign-in: email, Google account ID, and name and profile photo if
            Google provides them. With an email link: your email. Also a random per-device ID and which devices are
            linked to your account. Stored in our database (Supabase, Seoul region). Crash reports (app and OS
            version, device model, install ID, error type) are also forwarded to our internal Slack channel.
          </li>
          <li>
            <b>Recordings and transcripts.</b> Original audio and full transcripts are stored on your device. With
            cloud transcription, audio is sent in roughly 5-minute chunks through our server (Vercel) to OpenAI
            (US). Our server does not store the audio or the transcript text; it keeps only a usage record (time,
            audio length, success).
          </li>
          <li>
            <b>Summaries, chat and voice.</b> Text needed for meeting notes, chat and coaching (transcripts, your
            messages, attached images, stored memories, and the health summary below) is sent through our server
            to OpenAI. Our server does not store these requests. Live voice chat connects your app directly to
            OpenAI with a short-lived key our server issues. If you enter your own OpenAI or Anthropic API key, those
            requests go straight to that company under your own terms with them.
          </li>
          <li>
            <b>Memories stored on our server (ARCA Brain).</b> Facts, summaries, topic pages, tasks and commitments
            (including quoted source text) extracted from your meetings and chats are stored as text per account in
            Supabase (Seoul). Audio is not stored. Information about people mentioned (name, company, title,
            contact details, when and where you met, notes) may also be stored. This can include other people&apos;s
            personal information, so please get their consent before recording.
          </li>
          <li>
            <b>ARCA for Teams.</b> Meetings recorded in the desktop app are stored with the full transcript, summary
            and action items, and are visible to members of the same organization. Team board tasks and member
            name, role and company are stored.
          </li>
          <li>
            <b>Slack.</b> We store your Slack user ID, workspace details and an encrypted access token. Message text
            is stored only for workspaces we have explicitly allowed (currently one). Other workspaces are searched
            live on request and their messages are not stored.
          </li>
          <li>
            <b>Gmail, Google Calendar and other connectors.</b> Only if you connect them, through Composio (US), and
            only as needed for the action you ask for. Mail and calendar content is not stored on our server;
            Composio holds the connection credentials. Outbound actions such as sending mail run only after you
            approve them. Google user data is handled per the Google API Services User Data Policy, including the
            Limited Use requirements.
          </li>
          <li>
            <b>Apple Health.</b> If you allow it, the app reads sleep, heart rate, HRV and similar data on your
            device. It is not stored on our server. When you chat or ask for coaching, summary numbers such as sleep
            duration, average HRV and resting heart rate are sent to OpenAI to generate the answer.
          </li>
          <li>
            <b>Usage records.</b> Request type, time, model, token counts, audio length, success, device ID and
            account ID. No conversation or transcript content. Download records: email if known, a hash of your IP
            address, country/region/city, browser and referrer. A login cookie on the web, and our host&apos;s
            (Vercel) access logs.
          </li>
          <li>
            <b>App analytics (PostHog, US).</b> Screens viewed, buttons tapped, errors, device ID, and your email and
            name if signed in. On iPhone, a session replay with text fields, images, meeting notes and chat screens
            masked. <b>During the beta we also send conversation content to PostHog to improve quality:</b> chat
            messages, meeting summaries and action items, full meeting transcripts (up to 200,000 characters), and
            to-do titles you add. This is on by default and there is no in-app switch yet. Email us to opt out and we
            will delete those records from PostHog. Never used for advertising or ad tracking, never sold.
          </li>
          <li>
            <b>Founder&apos;s own device sync.</b> The founder&apos;s personal build syncs tasks, meeting records and
            transcripts, chats and health summaries between his own devices through a private GitHub repository the
            company controls. This is not configured in apps distributed through TestFlight or the App Store, so
            other users&apos; data does not travel this path. A meeting the founder records with you may be stored
            there.
          </li>
        </ul>

        <h2>Operator access</h2>
        <p>
          Data stored on our server, including memories, meeting notes and stored Slack messages, can be accessed by
          authorized company staff with database access. We access it only for running the service and fixing
          incidents, answering your support requests, preventing abuse and runaway costs, and meeting legal
          requirements. Conversation content sent to PostHog during the beta may be read by staff to improve quality.
        </p>

        <h2>Retention and deletion</h2>
        <ul>
          <li>Account data, memories, meeting notes, stored Slack messages and usage records: kept until you ask us to delete your account.</li>
          <li>
            Deleting a memory in the app removes the copy on your device. Server-side memories cannot be deleted
            from the app yet; ask us and we delete them.
          </li>
          <li>
            Audio and text sent through our server to OpenAI is not stored by us. OpenAI may retain API data for
            abuse monitoring under its own policy (typically up to 30 days).
          </li>
          <li>PostHog data: deleted on request. Data on your device: removed when you delete it or the app.</li>
          <li>We act on deletion requests without delay and within 10 days, unless a law requires us to keep something.</li>
        </ul>

        <h2>Sharing</h2>
        <p>
          We do not sell or hand your personal information to other companies, except where required by law or a
          lawful request from authorities. ARCA for Teams meeting notes are visible to your organization.
        </p>

        <h2>Processors and international transfers</h2>
        <p>
          These processors handle data on our behalf, mostly outside Korea. Transfers happen over TLS whenever you
          use the related feature.
        </p>
        <ul>
          <li>OpenAI, L.L.C. (US): audio, transcripts, messages, images, memories, health summaries; transcription, notes and replies.</li>
          <li>Supabase, Inc. (US company, data stored in Seoul): our database.</li>
          <li>Vercel Inc. (US company, functions run in Seoul): hosting and access logs.</li>
          <li>PostHog, Inc. (US): app analytics and, during the beta, conversation content.</li>
          <li>Composio (US): connector authentication and the actions you request.</li>
          <li>Google LLC (US): sign-in and the Gmail/Calendar actions you connect.</li>
          <li>Slack Technologies, LLC (US): your connected Slack data; our internal crash-report channel.</li>
          <li>Resend (US): email address, for sign-in links and notification mail.</li>
          <li>Gravatar / Automattic Inc. (US): a hash of your email, to look up a public profile during onboarding.</li>
          <li>ElevenLabs (US): reply text for voice output, only on the ARCA hardware prototype.</li>
          <li>GitHub, Inc. (US): only the founder&apos;s own device sync described above.</li>
        </ul>
        <p>
          If you do not want a transfer, you can stop using the related feature or stop using ARCA and ask us to
          delete your data. Transcription, notes and chat do not work without OpenAI.
        </p>

        <h2>Your rights</h2>
        <p>
          You can ask to access, correct, delete, export or stop processing your data at any time by emailing{" "}
          <a href={`mailto:${MAIL}`}>{MAIL}</a> from your account email. We answer within 10 days.
        </p>

        <h2>Security</h2>
        <p>
          TLS in transit and encryption at rest by our hosting providers. Slack tokens and app secrets are encrypted
          with a separate key; sign-in link tokens are stored only as hashes. Data is scoped per account, database
          access is limited to a minimum of staff, and credentials are never shown to the AI model.
        </p>

        <h2>Children</h2>
        <p>ARCA is not directed to children under 14 (Korea) or 13 (elsewhere).</p>

        <h2>Privacy officer</h2>
        <p>
          Minsung Park (representative), <a href={`mailto:${MAIL}`}>{MAIL}</a>, 323 Incheon Tower-daero, Building A
          31F, WN #73, Yeonsu-gu, Incheon, Korea.
        </p>

        <h2>Changes</h2>
        <p>
          We post changes here at least 7 days before they take effect, and 30 days before for changes that
          materially affect your rights. This November 11, 2026 revision corrects the previous version, which said
          meeting audio, transcripts and notes stay on your device and that usage metering never includes content.
          In fact audio is sent to OpenAI for cloud transcription, summaries and facts from meetings are stored on
          our server, and during the beta conversation content is sent to PostHog. We also removed Anthropic as a
          processor, since our servers no longer use it.
        </p>
      </div>
    </div>
  );
}
