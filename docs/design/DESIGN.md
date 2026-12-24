# Design

How the Mac app looks and why. It began as a port of the Swift app and has since gone its own way; the iPhone and Apple Watch apps keep their own system in `apps/mobile/ArcaVoice/DesignSystem/`.

Last reviewed: 2026-12-23.

## Principles

1. **The person's words come first.** A page opens with the note or the conversation. What a page can do sits around it in grey or behind one button.
2. **Space before lines, lines before cards.** Set things apart with space. If that is not enough, use a hairline. Draw a card only around something the person can answer, open or approve.
3. **One orange button per page**, for what the page is for. Everything else is an outline or plain text.
4. **One dot says that something is there for the person.** Orange: something new or waiting. Grey and breathing: work in progress. Red: a failure, or a recording that is running. Done has no mark.
5. **No decoration.** An icon stands on its own, never in a tinted tile. No badges with counts, no glows, no picture beside a row that already has a title.
6. **Say a thing once.** What the sidebar shows is not repeated in the page, and a detail that is almost always the same (the date's year, the plan a turn runs on, the folder of a plain chat) shows only when it is different.

## Surfaces

The Electron window is 1440 x 900 and never smaller than 900 x 648 ([main.ts](../../apps/desktop/apps/electron/src/main.ts)). The Tauri host is frozen.

1. **Sidebar**: the two places (Notetaker and Agent), the threads, Record, and the account row.
2. **Notetaker**: the recordings and the one being read, or the Wiki on the same page's toggle.
3. **Agent**: the main chat, the other chats, and Quests in a column that opens from the header's corner.
4. **Settings**: a page over the workspace, beside the sidebar. It has a close button and Escape closes it.

The Mac also shows Arca in the notch ([ArcaNotch](../../apps/desktop/apps/notch/Sources/ArcaNotch/)). It uses the same dots and words.

## Color

Tokens live in [tokens.css](../../apps/desktop/apps/desktop/src/design/tokens.css). A component never writes a color for one scheme only. The scheme follows the system, or `data-appearance` on the root when the person picked one.

| Token | Light | Dark | Use |
| --- | --- | --- | --- |
| `--bg` | `#ffffff` | `#101113` | The page |
| `--surface` | `#f1f2f5` | `#25272d` | Arca's bubbles, a hovered row, a quoted command |
| `--surface2` | `#ffffff` | `#1b1d21` | The composer, menus and popovers |
| `--surface3` | `#e8e9ed` | `#353536` | The selected row or tab, a button that cannot be pressed yet |
| `--line`, `--line2` | ink at 7% and 18% | 7% and 18% | Hairlines between areas; outlines of cards and buttons |
| `--ink` | `#101113` | `#f4f5f7` | Text |
| `--dim` | `#4a4e57` | `#b7bac3` | Secondary text and resting icons |
| `--mute` | `#5f636c` | `#9d9ea3` | Times, labels, placeholders, quiet buttons |
| `--accent` | `#ff6000` | `#ff6000` | The one primary button (`--primaryButton`), the focus ring |
| `--ember` | `#ff6000` | `#ff6000` | The dot that is for the person |
| `--o1` | `#b8400c` | `#ff914e` | Overdue, words about a problem, the name of an action that deletes |
| `--rec` | `#ff4a1c` | `#ff4a1c` | The mark of a recording or a failure. Never text: it is 3.4:1 on white |
| `--link` | `#2a5fc4` | `#82a8f8` | Links |

`#FF6000` is the Arca key color. Fills, icons and large type use it as is, with ink (`#101113`, 6.2:1) on top, never white (3:1). Small orange text on a light surface uses `--o1`; small text in the person's chosen accent uses `--accentText`, which `accentTextFor` derives from the swatch at 4.5:1 for each appearance.

There is no color for success. Green appears only where it is not Arca's own: added lines in a diff viewer, strings in code, a passed check on a pull request, and a color the person picked.

The person can pick the color of their own bubbles and of the character. A chat color also becomes `--accent`, so text on it uses `--onAccent`, never a fixed color.

## Type

Satoshi for Latin and Pretendard for Hangul, both bundled ([fonts.css](../../apps/desktop/apps/desktop/src/design/fonts.css)). Weights: 400 for reading, 500 for rows and buttons, 600 for headings, 700 for a page's title.

| Use | Size |
| --- | --- |
| Title of a recording, a person or the welcome | 26/32, 700 |
| Title of a list | 18/25, 600 |
| Messages and the composer | 16/20 |
| Notes, headings inside a page or card, the name in the chat header | 15 to 16, headings 600 |
| Sidebar rows, menus, Quests | 14/20, 500 |
| Times, labels, meta, notices | 13/18 or 12/16, `--mute` |

Tracking is zero or slightly negative. Numbers that change or line up use `tabular-nums`. Korean text breaks between words (`word-break: keep-all`).

## Space and shape

- Steps: 4, 8, 12, 16, 20, 24, 32.
- Radii: 8 for a row, tab or small icon button; 10 for a text field; 14 (`--radius-md`) for a card, menu or dialog; 22 for a bubble and the composer, 6 on the corner that points at its speaker; full for a button with words.
- Reading columns are 680 wide. Messages, cards and the composer share that column.
- The top row of every area is 48 high with its controls centered on it, so the brand, a list's title and a page's buttons stand on one line.
- Shadows only under what floats: menus, popovers, and a panel that covers the page in a narrow window.

## Parts

**Rows.** Title in ink, one line of meta in grey, and at most one dot at the end. Hover is a light fill; the open row is `--surface3`. Actions on a row wait in its menu or appear on hover.

**Tabs.** Words side by side, the chosen one on `--surface3`. No box around them.

**Switches.** 30 by 18, orange when on. Only for what stays on or off.

**Buttons.** 34 high with an outline in `--line2`. One that cannot be pressed is grey without an outline. One that deletes has its name in `--o1`.

**Icon buttons.** 28 square, no border and no fill at rest, with a label and a tooltip that names the shortcut.

**Cards.** One outline in `--line2`, radius 14, no fill. The heading is 15/20. The primary answer comes first and is the only filled button.

**Dialogs.** A question that needs a few details or a yes: 400 wide, the label above each field, Cancel and then the primary button at the end. What deletes stands apart at the start. Agent Sessions and the questions about a meeting are larger and use the same shell (`.dialog` in [base.css](../../apps/desktop/apps/desktop/src/design/base.css)).

**Notices.** A plain grey line above the composer. It becomes an outlined card only when it has a button to press.

**Menus.** Title, an optional grey line that explains it, and the shortcut at the end. A tool that is on shows a check there.

**Empty and loading.** One sentence that says what will appear here. Never a sample, and never "nothing" when the read failed or is still going: a chat that loads already shows whose it is.

## Screens

**Sidebar.** 272 wide, 200 to 420 by dragging, one shade off the page with a hairline. It has no card, no headings with counts, and no row for the main chat: that is the Agent entry, which carries the dot when Arca wrote something. Done and set-aside threads fold into History. ⌘B hides it. In a window of 1100 or less it stays at 200, so the page keeps its room.

**Notetaker.** A list of 300 (240 to 560 by dragging) beside the page. A row is the title, the time and the length. A recording reads from the top: title, people, Notes or Transcript, to-dos, summary, what was agreed, topics, the person's own notes, and sharing. What leaves this Mac and what wrote the note are in the fold at the end.

**Wiki.** The same list and the same reading column as a recording. A person, a project, a company and a day are one kind of page: the title, a table of names and facts, then parts with a row for each thing. A row says what it is, then in grey where it stands, and opens the recording, chat or page it came from. Orange marks only what is overdue. Whoever uses Arca is not listed among the people.

**Chat.** The main chat is headed by the character and its name, any other chat by its title and the way back. Messages scroll under the header. What Arca says first is an ordinary bubble with the reason in grey beside the time. It offers in words and the person answers in words. Work it hands off is a card under that reply: emoji, title, state, and it opens the thread. Under the person's own message stands Arca's reaction, one drawn glyph that fits the words, in a small outlined pill. Steps, copying and forking are grey and stay out of the way until the pointer or the keyboard is on the message.

**Composer.** One outline, the text, and one row of tools: add, the model, send. Plan, the terminal and files are behind the plus; Plan shows as a chip while it is on. How a turn is paid for shows only when it is not a subscription. Send is grey until there is something to send.

**Quests.** Closed until the person opens it, then a 272 column with a hairline: today's promises with a circle to check them off, what Arca took on, and what is left of each AI plan. In a window under 1100 it lies over the chat.

**Settings.** The sections on the left in four groups set apart by space, words only. The open one on the right, in a column of 640 under its name. A setting is a row: what it does, a grey line if that needs explaining, and its control at the end. What stays on or off is a switch; picking from a list is a checkbox. Parts of a page are set apart by a hairline, and what few people need is folded under Advanced.

## Motion

Short and small: 0.15 to 0.3 seconds, a few pixels. New messages rise into place, a running dot breathes, the character blinks and can be petted. Nothing moves to get attention. Every animation sits behind `prefers-reduced-motion: no-preference` or has a still version, and the app's own Reduce motion setting does the same.

The seasonal edge on the composer is off until the person turns it on in Settings or in My Arca.

## Accessibility

- Text is ink, dim, mute, `--o1` or a link on a page or surface color. All of those pairs reach 4.5:1 in both schemes, on a selected row too. Check it again when a token changes.
- A dot never carries meaning alone: the row or card says the state in words or in its label.
- Every control is reachable by keyboard and shows the focus ring. Text fields show a soft halo; the composer's edge darkens.
- Return never sends or picks while a Korean input method is composing. A new field that submits on Return copies the guards in [Composer.tsx](../../apps/desktop/apps/desktop/src/components/Composer.tsx).

## Where things are

- Tokens and base styles: [design/](../../apps/desktop/apps/desktop/src/design/)
- One stylesheet per area: [styles/](../../apps/desktop/apps/desktop/src/styles/)
- Icons, drawn on a 24 grid with a 1.65 stroke: [Icon.tsx](../../apps/desktop/apps/desktop/src/components/Icon.tsx)
- The character: [ArcaPet.tsx](../../apps/desktop/apps/desktop/src/components/ArcaPet.tsx)
- Pages with synthetic data for screenshots: [e2e/](../../apps/desktop/apps/desktop/e2e/), for example `chat-polish.html` for everything that can stand in a chat
