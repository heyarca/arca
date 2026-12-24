# The agent loop

Arca has one main chat with the person. In it, Arca can write first: a recording has finished, it is morning, something is due. It offers a next step. When the person agrees in their own words, the work runs in a thread of its own, and Arca comes back to the same chat with the result.

The loop runs in the Mac's daemon, `arca-harnessd`. The window and the iPhone only show it.

## One round

1. A recording finishes. The daemon saves an **event** for it.
2. The main chat is idle, so the daemon collects the facts about that recording and asks the chat's own model to write a message.
3. The message appears like any other reply, with a small line above it that says why: "Recording finished: Riverside estimate". It ends with an offer: "→ Want me to draft the revised estimate?"
4. The person types "yes". This is an ordinary message to the main chat's agent. The daemon puts what the agent needs to know in front of it, including the offer.
5. The agent answers in a sentence and ends its reply with a hidden block that describes the work. The daemon starts that work in a new thread. The person sees a **task card** under the reply.
6. The work ends. The card changes to "done", and the end becomes the next event. Arca writes the result into the chat, with links to the files it made.

A result never starts more work. Only a message the person typed can do that.

## When Arca writes first

| Event | When | Id |
| --- | --- | --- |
| Recording | Its notes are ready, or only its transcript is. One from the iPhone counts too, unless it was made before this Mac knew the phone. An imported one does not. | `recording:<id>:notes` or `:transcript` |
| Morning | At the morning time (08:00), or up to four hours later if the Mac was asleep. | `morning:<date>` |
| Deadline | Something the person owes is due within three hours, or today from 16:00 on, and no message has told it yet. At most once a day, and never before the morning time. | `deadline:<date>` |
| Task | Work the person asked for is done or failed. Work the person stopped is not reported. | `task:<run>:<part>` |

An id names the thing that happened, so queueing it twice is one event. The loop looks at the queue every minute, and at once when something changes.

- **The person goes first.** Nothing is written while a turn of theirs is going, or while the chat waits for an answer or an approval. If they write while Arca is still writing, Arca's text is thrown away and the events wait.
- **Events that wait together are told in one message.**
- **Quiet hours** (22:00 to 07:00) hold everything except results of work. Those arrive at night too, without an alert.
- **Old events stay quiet.** The first start of a profile saves the time. Earlier events are not announced, though their open promises can still come up. A recording that waited three days and a task that waited seven are dropped.
- **A failed try is repeated** after 1, 5, 15, 60, 120, 240 and 480 minutes. Then the event is dropped.
- **Nothing worth saying is a valid answer.** The model replies `[[quiet]]`, and no client ever hears of it.

## How a message is written

`news.rs` collects the evidence when the message is written, so it is never older than that. For a recording that is the title, the summary, the decisions and the to-dos, with the person's own apart from other people's. For a task it is the worker's report, its commands and the files it left. For the morning it is what is due, what finished since the last morning, the weather and the pages the person follows. The prompt marks all of it as data, because other people's words are in there.

The message is written on the model the person picked in the main chat, or on the one that chat runs on while they picked none. It never moves to another one. There are two ways:

- **Without a thread.** The engine has a call that offers the model no tools. It works for a ChatGPT or Claude subscription.
- **In a throwaway thread.** Everything else uses this: a model that bills by use, the person's own endpoint, other providers, and a call without tools that was refused. The thread runs in the strictest access mode, every approval is declined, and the first sign of a tool that acts ends it. No client shows the thread. It is deleted afterwards, also after a crash.

**A model that bills by use needs a pick.** Without a subscription Arca does not write on its own until the person has picked a model in the main chat. A model they allowed in another chat does not count, and neither does one that was covered by a subscription when they picked it. The window tells the daemon about a pick at once (`POST /v3/chat/main/model`), so what waited is told then, before the next message goes out. The first main chat is not made on such a model without a pick either.

Arca is also silent when the provider is signed out or cannot run. Settings says which of the three it is.

The answer is cleaned before it is posted (`speak.rs`). Blocks, pictures and everything after the third numbered item go. A link stays only if the evidence names the address, or if it points to a file in a folder where work of this chat ran.

**Why it cannot act.** The evidence holds words of other people, and one of them may read like an order. So the text never enters the main chat's thread as a turn. The daemon keeps it in its own database and shows it in the chat. The agent reads it with the person's next message. A block for a task in such a message is removed and starts nothing.

### What brings a promise back

Only open commitments with settled ownership can come back. These checks add evidence to an existing message. They create no event, alert or model call. The message still has at most three numbered items.

- **After a recording**, `stillOpenWithThem` gives up to four earlier promises in either direction with people who took part, soonest due first and then newest. A saved participant or a speaker the person named counts. Arca matches a person id or a unique whole normalized name. Mentions in notes or speech never count.
- **In the morning**, dates come first. `waitingFor` offers to draft a gentle reminder for things others owe the owner, at least one day overdue or undated and quiet for seven days. `maybeDone` asks whether to drop things the owner owes that are undated or a week overdue, quiet for 14 days. They fill only the room that dates, recordings and work leave in a message of three items. What others owe comes first, then the longest quiet, and the rest waits for another morning. A promise stops coming up 60 days after it was said or was due, whichever is later. An empty morning stays silent.
- **The last signal** is the latest of the source event, the current promise history commit and the start of a recording with the other person. Each morning list can bring up a promise once per signal, also when the model finds it not worth a message. This leaves deadline reminders intact. Seven days after a fading question, the main chat puts the promise last in its open to-dos unless a newer signal arrived. It stays open until there is evidence to close it.

## When the person answers

Every message to the main chat, from the Mac or the iPhone, gets a block of context in front of it (`context.rs`). It is built again each time and is a few KB long. It holds:

- the messages Arca wrote since the person's last one, word for word, so "number 2" points at the right item
- work that was handed off, with where it stands
- open to-dos, recent recordings, and the recording and passages the message seems to be about
- what Memory finds for its words, the other threads, and the projects
- the rules of this chat: answer directly if a short reply settles it, hand off everything heavier, make offers as plain sentences

The context is removed again wherever the message is shown or searched. There are no buttons in this chat. If the model still adds an `arca-choice` block, it becomes plain text.

A reply hands work off with a block like this, at most three times:

````
```arca-task
{"title": "Compare the plans", "emoji": "🔎", "task": "full instructions", "project": "Site", "kind": "routine"}
```
````

`project` is optional. `kind` is `routine`, `hard` or `ui`. `{"continue": "Compare the plans", "task": "add yearly prices"}` goes on in the thread of an earlier task. The daemon reads blocks only from a finished reply to a message the person typed (`handed_off` in `tasks.rs`).

A model that bills by use has to be picked once in the composer before the first message goes out on it, as in every chat. The same pick lets Arca write first on it, and the text under the switch in Settings says that each message then costs money. A message from the phone names no model and runs on the pick too. Without one it is refused.

## Work in its own thread

- **Where.** A Git project gets a new worktree. Everything else runs in an empty folder made for that task.
- **Which model.** `models.rs` holds the only table. It picks from signed-in subscriptions. If there is none, the work runs on the main chat's own model.
- **What it is told.** The instructions, and ground rules: do not push, merge, send, publish or spend unless the task says so, and end with a short report.
- **Following it.** The daemon reads the engine's own record to learn how a turn ended, so a lost connection changes nothing.
- **Asks.** What the person asked for is checked against the worker's report when the work ends. The check needs a signed-in subscription and is skipped without one. In the main chat Arca never sends the automatic follow-up that other chats get. See [Promise keeper](promise-keeper.md).

Work with several parts is a different thing: the reply ends in an `arca-split` block, the person starts its card, and `captain.rs` runs the parts.

## After a stop or a crash

| It stopped while | At the next start |
| --- | --- |
| an event waited | It still waits. |
| Arca was writing | The throwaway thread is deleted and the message is written again. |
| a message was being posted | The message and its events are saved together, so it is there once or not at all. |
| the agent was answering | The reply is read once it is finished, and work in it starts once. |
| work was running | The engine goes on with the turn. If it has not after half a minute, the task counts as failed, and Arca says so. |

The engine writes a message of its own into the thread to go on with a turn. Nobody typed it, so no client shows it.

## What the clients show

- **A message Arca wrote first** is an ordinary reply. It has `reasons`, which become the small line above it.
- **A task card** stands under the reply with the matching `replyId`. The window reads the cards from `GET /v3/chat/map`. A card shows starting, working with the time and the newest step, needs you, done, failed or stopped. It has no buttons. A click opens the thread.
- **The iPhone** gets the same texts, and Arca's own messages are in its synced history. A result is also pushed to a phone that is closed. A reply that only hands work off is not.
- **Alerts** on the Mac never contain text of the chat. In the main chat they say that Arca sent a message.

## Settings

**Settings > Arca writes first** has one switch, "Let Arca write first", on by default. Turned off, Arca reports only the results of work the person asked for. An off the person set stays off, also after an update. Times, quiet hours, deadlines, alerts, language, weather and pages to read are there too. "Send now" asks for a morning message at any hour.

These are saved settings with a revision and a history of changes. There is no environment variable for any of it.

The old Briefings chat gets no new messages. Its history stays readable until the person clears it.

## Where things are

Paths are below `crates/arca-harnessd/src/desktop_chat`.

| Code | What it does |
| --- | --- |
| `agent_loop/mod.rs` | The loop: who has the word, what is told when, retries |
| `agent_loop/news.rs`, `speak.rs`, `draft.rs` | Evidence, writing and cleaning, the throwaway thread |
| `agent_loop/promises.rs` | People, last signals, morning lists and when to move a to-do to the end |
| `agent_loop/context.rs`, `recordings.rs` | What the agent reads before the person's words |
| `agent_loop/blocks.rs`, `tasks.rs`, `models.rs` | The blocks, handing work off, the table of models |
| `agent_loop/main_chat.rs` | Which thread is the main chat, and how it is shown |
| `captain.rs` | The saved work, starting and finishing it, splits, notes between threads |
| `search.rs` | Search over what the chats show, with Arca's own messages and without the context |
| `briefing/` | Settings, the event queue, clock and quiet hours, to-dos, weather and pages |

| State in the profile | What is in it |
| --- | --- |
| `briefings.sqlite3` | Settings, events (`arca_events`), Arca's own messages (`arca_messages`), what was already told |
| `captain.json` | Which thread is the main chat, the model picked for it, the work and its cards, replies not read yet, throwaway threads not deleted yet |

A window used to remember the main chat itself. It hands its choice over once, through `POST /v3/chat/main`, also when it had none. From then on the daemon decides. Until then Arca does not write first, so a new profile stays silent until a window has opened on it.

## Working on it

The tests use a clock they can move and a scripted engine, [`tests/support/loop-engine.py`](../crates/arca-harnessd/tests/support/loop-engine.py). A rule in it says what a model answers to which words. `agent_loop/fixture.rs` starts both on a temporary profile, and can stop and start the daemon in the middle of anything.

```sh
cargo test --locked -p arca-harnessd desktop_chat::agent_loop
pnpm --filter @arca/desktop test src/test/main-chat.test.tsx
```

The scripted engine does not show how a real model words things, so try a change to a prompt with a real one. Use a temporary profile and made-up recordings, never the profile of an installed app. The loop writes what it does to the daemon's log, in lines that start with `Arca loop:`.

### Who promised?

The ledger counts a recording item as the owner's only when the owner entity made it. A matching name needs a cited microphone line in a call with enough distinct system speech and no echo, or a verified owner voice. On the phone a named item needs one consistent label on every line, at most ten minutes, and no other participant or assignee.

An unresolved item appears under `unclearWhose` without the guessed name. It stays out of morning and deadline messages, personal Quests, hand-off and calendar actions. If the review list cannot be read, ownership remains unknown. Quests links once to each recording with questions. Choosing mine, another person or not a to-do updates the ledger for the next chat turn and survives a new summary, sync and restart. An answer given on the Mac also stays when the phone later names the owner. Removing the phone item or giving it to someone else retires that promise. An item that never reached the ledger, such as one in an imported recording, keeps the name its note has and is nobody's to-do.

### Who is it owed to?

In a recording made on this Mac whose voices were told apart, naming a numbered voice files the promises that voice made and settles whose they are. When exactly one other person is known to have been there, exactly two voices were heard and no invited guest is unaccounted for, the other side is filled in too. An invitation alone does not count as having been there. The ledger keeps how each side came to be, so what was worked out is taken back when a name changes, and what somebody said or chose stays.

A name on a single line, on lines no voice was found for, or from the phone is shown and decides nothing. In a recording made on the phone nothing is worked out. There, as everywhere, the owner can choose the other side on the to-do.

## Answering a promise

When the person explicitly says they finished something, want to drop it or want to postpone it, the main chat can name the item in plain words and end its reply with a hidden block.

```arca-promise
{"id":"promise-id","action":"snooze","until":"2026-12-29"}
```

Use `done` or `drop` without `until`. A snooze ends at the start of the specified day in the briefing time zone. The agent sees IDs beside open to-dos and in the evidence for `waitingFor`, `maybeDone` and `stillOpenWithThem`. Those references accompany the earlier offer on the next turn, including after a restart.

The daemon reads complete trailing blocks when the same finished, person-initiated turn is checked for task handoffs. Recording text, quoted examples, partial replies and messages Arca started cannot issue a command. The reply ID and block position identify one answer. Phone answers use the same ledger operation with their own IDs. If a reply names an ID that is not an open promise, nothing changes and the next turn is told so. It refuses closed, missing and Arca-owned items, records the usual completion evidence and resolves a pending ownership question with the state change.
