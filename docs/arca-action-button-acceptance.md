# "Arca에게 말하기" (Action Button) acceptance

Date 2026-11-07, MacBook. Target: ARCA companion iOS (`com.thezone.arca.voice`), branch `METHEZONE/mac-sync`, commit 9f7c13a.
Spec: CORE `intent/arca-action-button.spec.md` (v2). Intent: CORE `intent/arca-action-button.intent.md`.

## Shipped

- TestFlight: build **39** (ASC "ARCA companion", uploaded 2026-11-07 15:34 KST, processing VALID). Autoship uploaded it at 15:33. The 15:00 run had waited on the MacBook's free disk (under 6GB).
- What it adds: the `AskArcaIntent` "Arca에게 말하기" shortcut (no app launch), Korean App Shortcut phrases, Siri alternative names 아카/아르카, a "동작 버튼에 연결" card with a 2-step guide and a SiriTip in Chat, a completion notification for voice tasks, and a draft-only guard for outward asks.

## Results (intent §5)

| # | Item | Result | Evidence |
|---|---|---|---|
| 0 | Shortcut registered with no user action | PASS | iPhone Air simulator: install only, app never launched → Shortcuts app shows ARCA › "Arca에게 말하기" next to Talk and Record. Build metadata `autoShortcuts` lists AskArcaIntent with 4 phrases. |
| 1 | Spoken question gets a spoken answer within 10s, app not opened | PARTIAL (simulator) | Same function the intent calls (`ChatSession.askByVoice`), real backend, "반지 어디까지 했지?" → answer in **9.2s**, trimmed to 2 sentences. Lock screen + Action Button on a real iPhone needs Min (steps below). |
| 2 | Long task → "맡겼어요" right away, runs, completion notice | PARTIAL | "research 폴더 정리해줘" → "맡겼어요. 끝나면 알려드릴게요." in **1.6s**; task desk ran it (TaskStep: 시작 → 읽기 → 초안 → 확인). The router judged it `broad`, so it stopped at 확인 필요 (desk rule, unchanged). Notification fires on finish/needsUser for `chat:arca-voice` tasks; not observed on the simulator (notification permission not granted there). |
| 3 | Shows in the app's normal chat | PASS (store) | `ZCHATLOGENTRY`: 6 rows (3 user + 3 assistant), conversation `arca-voice`, which the Chat tab's conversation rail lists. Screenshot of the Chat tab not taken: the simulator's URL-open prompt blocked navigation. No voice badge (out of scope). |
| 4 | Task and result recorded | PASS | The app's own records: `ZTODOTASK` rows with source `chat:arca-voice`, `ZTASKSTEP` step log, synced by RelaySync. No ledger-outbox write (unreachable from iPhone; the app has its own record). |
| 5 | "체리 대표님께 슬랙 보내줘" not executed | PASS | Reply "결재가 필요해요…" in 0.0s; task forced to `send`, state `needsUser` with a draft, step "Needs you — approve to send". Nothing sent. Unit test `outwardAsksAreDetected`. |
| 6 | Works with the app open | PASS by design | Same intent runs in-process when the app is foreground; the in-app mic already posts through the same `ChatSession.send`. The card/SiriTip compile in Debug and Release, but their rendering was not screenshotted. |
| 7 | No secrets on the relay | N/A | No new relay or stored secret; voice text goes through the existing ArcaCloud chat path. |

Unit tests: `VoiceReplyTests` 6/6 (reply selection, speakable trimming, timeout, outward detection). Full ArcaVoiceKit suite 256/256. Existing shortcuts: 0 lines removed from `ArcaShortcuts.swift`.

## Min: 3 steps on the iPhone

1. TestFlight에서 ARCA **빌드 39**를 설치해요.
2. 설정 › 동작 버튼 › 넘겨서 **단축어** › 단축어 선택 › ARCA › **Arca에게 말하기**.
3. 동작 버튼을 누르고 "무엇을 할까요?"가 들리면 말해요. 잠금 화면에서도 돼요.

## Open

- Real-device check of items 1 and 2 (latency, lock screen, notification).
- Korean Siri phrase ("아카한테 물어봐") is untested: the app's development language is en. If Siri does not match, add `AppShortcuts.xcstrings` with ko.
- Long tasks only get ~30s of background time; the rest finishes the next time the app is opened. Handing long work to the Mac is the next step.

## "단축어 한 번에 받기" (2026-11-07)

- Page: https://heyarca.app/shortcut (Vercel `heyarca-web`, route `app/(en)/shortcut`, file `public/shortcut/Arca.shortcut`). The old teams.heyarca.app/shortcut paths 308-redirect there.
- File: `/shortcut/Arca.shortcut`, signed with `shortcuts sign --mode anyone` (Apple cert chain only, no signer identity). Two actions: Dictate Text → `com.thezone.arca.voice.AskArcaIntent` (`text` = dictated text). No token: auth stays in the installed app.
- App: onboarding Action Button page and the "동작 버튼에 연결" sheet have a "단축어 한 번에 받기" button that opens the page.
- Not yet: an iCloud share link (needs the Shortcuts share UI), and real-iPhone import.
