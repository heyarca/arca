# iPhone as the Mac's remote (phone/mac-remote)

The iPhone app (`apps/mobile`, `com.thezone.arca.voice`) becomes the Mac Arca in your pocket. When a Mac is
linked, Chat is the Mac's main chat and its threads; the phone's own chat stays, clearly labeled, for when
there is no Mac. Same App Store app and TestFlight slot.

## Shell (matches the Mac sidebar)

- Bottom tab bar, exactly four tabs, same names and glyphs as the Mac nav (`apps/desktop/apps/desktop/src/App.tsx`):
  채팅 (the Arca character, `ArcaCurrentCharacter` = `apps/desktop/.../assets/character/arca-character.png`),
  메모리 (`MacSidebarMemory`), 액션 (lightbulb, Mac `insights` icon), 연결 (people, Mac `people` icon).
- 월드 leaves the tab bar. It is a row under the nav in the chat drawer (☰), like World under the Mac nav.
- Settings is no longer a tab. The drawer's bottom row is the profile row (avatar, name, gear) and opens
  Settings: Arca account, Mac link, voice, connected apps, sync, day log, profile edit, all settings.
- One character everywhere: the tab bar, chat header, drawer and empty state use the Mac's character art.
  The old PetBody mascot no longer appears in the phone shell.
- Connect tab = the Connect card and people the phone already had (Mac Connect: card + people).

## Chat tab

- Linked (a Mac host is online over the phone link): Chat shows a Mac thread inline (no sheet). First launch
  opens the Mac main chat (`메인 관제` titles, same rule as `threadSections.ts`); later launches reopen the
  thread left open.
- The drawer lists the Mac's threads as cards in the Mac order: waiting on you → working → pinned (pin
  order) → newest; main/system chats on top. Each card: project monogram (Mac palette + monogram rules from
  `threadCards.ts`), project name, bold title, status pill (대기 / 작업 중 / 시작 중 / 실패 / 계획 / 완료) or
  age, +/− diff when the Mac sends one, provider mark (Claude / OpenAI). A 새 대화 button creates a Mac thread.
- A separate 이 iPhone section opens the phone's own chat. It always shows the 이 iPhone chip, so it never
  passes for the Mac chat.
- Pending approvals render in the thread as cards with the options the Mac offered; tapping one answers it
  on the Mac. Questions keep working as today.

## Offline (Mac not reachable)

- The header says 맥 연결 안 됨 with the last time it was seen; the drawer shows the last known cards greyed.
- The open Mac thread shows its last cached messages (read-only history) — never a different chat.
- Anything sent to a Mac thread while offline goes to the outbox and shows under the composer as
  "맥이 켜지면 이어서 할게요" with the count. When the Mac comes back, the outbox flushes in order (a queued
  message without a thread creates one first), each acknowledged by the Mac before it leaves the outbox.
  The message id is the outbox id, so a retry after a lost ack is deduplicated by the engine
  (`send-{messageId}` command id).
- Recording, transcription, notes, to-dos and the 이 iPhone chat work with no Mac.

## Relay protocol additions (phone ⇄ Worker ⇄ Mac)

All opt-in with `details: true`; older phones/Macs ignore unknown keys.

| Phone → Mac | Mac → Phone | Mac route |
| --- | --- | --- |
| `list` (details) | `threads` rows gain `status`, `tier`, `pinned`, `main`, `provider`, `model`, `branch`, `diff`, `waitingSince`; rows come in card order, hidden rows dropped | `GET /v3/chat/threads` |
| `open` (details) | `snapshot` gains `pendingApprovals` | `GET /v3/chat/threads/{id}` |
| `send {approvalCards:true}` | new `accepted` frame once the Mac stored the message, then `reply`/`done`. With `approvalCards` the run keeps approvals pending for the phone instead of declining them | `POST …/messages` (`phoneApproves`) |
| `approve {thread, approval, decision, child?}` | `approved` or `error` | `POST …/approvals/{request}` |
| `create {title?}` | `created {threadId, title}` | `POST /v3/chat/threads` |
| `approvals` | `approvals {approvals:[…threadId, threadTitle]}` across waiting threads (≤12 threads) | list + detail |

Worker (`apps/desktop/relay/worker.mjs`) forwards the new types with the same id checks; `decision` is a short
token, `approval` an event id. Deploy the Worker with the Mac daemon before shipping the phone build.

## Tests

- Rust (`arca-relay-link`): card status/tier/order and filtering, approve/create/approvals/accepted frames
  against a fake chat router.
- Swift unit (`PhoneMacLinkTests`): outbox enqueue/persist/flush order/ack/failure, card decoding,
  status pill and monogram/color parity with the desktop functions.
- Existing: desktop vitest baseline (3 known failures), relay `npm test`, `cargo test -p arca-relay-link
  -p arca-harnessd`, existing Swift unit targets.

## Not in scope

Petting reactions on phone, project logo files (monogram only), thread rename/pin/archive from the phone,
attachments from the phone into Mac threads.
