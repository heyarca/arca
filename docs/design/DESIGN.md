# Design

The desktop app is a port of the ARCA Mac app. This document describes the design system the desktop app actually implements: where each rule comes from in the Swift sources, the exact values, and the rules new features must follow to stay on system.

Last reviewed: 2026-11-30 against Swift HEAD `6f9717f7` (the `ArcaVoice` sources are identical to `b1e13eaa`, which the earlier parity studies cite) and the desktop tree in this worktree.

## Source of truth

- The historical Swift Mac app at `6f9717f7`: `apps/arca/ArcaVoice/`. The Mac shell is `Features/Home/CompanionHomeView.swift` (sidebar, welcome, routing), `App/ArcaSection.swift` (destinations), `App/ArcaVoiceApp.swift` (windows). Design primitives live in `DesignSystem/`: `ArcaTheme.swift` (color, spacing, radius), `ArcaFont.swift` (type), `ArcaCraftComponents.swift` (glass, header controls, cards, bubbles, composer shell), `ArcaPet.swift` and `SpiritFace.swift` (the mascot), `MacSettingsComponents.swift` (settings rows and fields).
- Screen references: Chat `Features/Chat/` (`MacChatPane.swift`, `MacChatList.swift`, `ChatSidebarView.swift`), Library `Features/Sessions/` (`CompanionLibraryView.swift`, `SessionListView.swift`, `SessionDetailView.swift`), Actions `Features/Tasks/MacActionsPane.swift`, Profile `Features/Profile/MacProfileView.swift` and `Features/Settings/`, Memory `Features/Brain/MacMemoryPane.swift`, Day `Features/DayLog/MacDayLogView.swift`, Condition `Features/Vitals/VitalsView.swift`.
- Use the desktop design tokens for current visual values. Where the desktop cannot back a Swift control with real data, it renders the Swift anatomy with an honest unknown (a dash, a disabled control with a tooltip) instead of inventing state.

## Product surfaces

Desktop screens, all mounted under one shell:

1. Shell and sidebar (always visible)
2. Chat: conversation list, empty welcome, thread, composer
3. Library: recordings list, meeting note and transcript, live recording stage
4. Actions: run list (Needs you / Running / Done), run detail with approval and timeline
5. Profile: identity header, card board (My card, Settings, Arca, Connected apps, People you met, Memory, Condition, Devices), pushed Settings
6. Day: time chart, screen checks, wrap-ups, Today so far
7. Memory: force graph, filters, selected-memory card
8. Condition: readiness ring, vitals tiles, focus measurement, sleep
9. Living Dossier family (new, desktop only): PeopleList, Dossier, DossierDrawer, ChatFactCard, plus the gesture layer (HighlightBar, EmojiReactionBar, GestureBadge)

Shells. Two host shells exist; only one ships:

- **Electron** (`apps/desktop/apps/electron/`) is the product shell: window 1440 x 900, minimum 900 x 648 (`apps/electron/src/main.ts:48-52`), matching the Swift `defaultSize(width: 1440, height: 900)` and `minWindowWidth 900` / `minHeight 648` (`App/ArcaVoiceApp.swift:139-143`, `Features/Home/CompanionHomeView.swift:92,142`).
- **Tauri** (`apps/desktop/apps/desktop/src-tauri/`) is frozen. Its configuration remains in the tree for reference; do not build new shell behavior there.

## Tokens

All tokens are defined once in `apps/desktop/apps/desktop/src/design/tokens.css` and consumed everywhere else. Swift values in this section cite `apps/mobile/ArcaVoice/DesignSystem/ArcaTheme.swift`.

### Color

Adaptive pairs; light value / dark value. The desktop implements three schemes: system (media query), and forced light or dark via `data-appearance` on the root (`design/appearance.tsx`).

| Token | Light | Dark | Swift ref (`ArcaTheme.swift`) |
| --- | --- | --- | --- |
| `--bg` | `#FFFFFF` | `#101113` | 15 |
| `--surface` | `#F1F2F5` | `#25272D` | 16 |
| `--surface2` | `#FFFFFF` | `#1B1D21` | 17 |
| `--surface3` | `#E8E9ED` | `#353536` | 18 |
| `--line` | ink 7% | `#F4F5F7` 7% | 20 |
| `--line2` | ink 18% | `#656668` 18% | 24 |
| `--ink` | `#101113` | `#F4F5F7` | 25 |
| `--dim` | `#4A4E57` | `#B7BAC3` | 26 |
| `--mute` | `#5F636C` | `#8D8E92` | 27 |
| `--faint` | `#5F636C` | `#9195A1` | 28 |
| `--link` | `#2A5FC4` | `#82A8F8` | 29 |
| `--userBubble` / `--userInk` | `#FDB487` / `#101113` (both schemes) | | 30-31 |
| `--control` | `#FFFFFF` | `#131414` | 32 |
| `--primaryButton` / `--primaryGlyph` | ink / bg | | 35-36 |
| `--o1` | `#B8400C` | `#FF914E` | 39 |
| `--ember` | `#FF6000` (both schemes) | | 41 |
| `--emberDeep` | same as `--ember` | | 42 |
| `--rec` | `#FF4A1C` | | 42 |
| `--live` | `#23A55A` | `#4CD98A` | 43 |
| `--progressTrack` | `#DADCE2` | `#3C3E45` | 45 |

`#FF6000` is the Arca key color. Fills, icons and large type use it as is, with ink (`#101113`, 6.2:1) on top, never white (3:1). The one exception is the Record capsule, which is `--rec` red with white text. Small orange text on a light surface uses `--o1`; small text in the user's chosen accent uses `--accentText`, which `accentTextFor` derives from the swatch at 4.5:1 for each appearance.

Speaker palette `--speaker-0` through `--speaker-7` (`#FF6000`, `#3B6FD8`, `#2A9D6F`, `#8A5CD0`, `#D6457A`, `#1C93A8`, `#B7791F`, `#5B6B8C`) colors transcript speaker avatars, matching the Swift speaker style in `Features/Sessions/SessionSpeakerStyle.swift`.

Roles: `ink` for primary text and symbols, `dim` for secondary, `mute` for metadata and placeholders (Swift ships `placeholder = mute` on purpose, `ArcaTheme.swift:38`), `o1` for destructive and error text accents, `ember` for record and brand warmth, `link` for links and focus rings. Dark glass fills come from `--control`, never from `--surface2`.

### Typography

Bundled fonts (`design/fonts.css`, files in `src/assets/fonts/`): Plus Jakarta Sans Regular 400, Medium 500, SemiBold 600, Bold 700. Hangul: Pretendard Regular/Medium/SemiBold. Stack: `"Plus Jakarta Sans", "Pretendard", system-ui, sans-serif` (`--font`). Swift bundles only Plus Jakarta Sans and lets macOS pick a Hangul fallback (`DesignSystem/ArcaFont.swift:5-35`); the desktop's Pretendard is a deliberate, documented substitute required by `apps/desktop/AGENTS.md`.

The type scale is written as literals, not utility classes: Swift sizes are points with explicit line heights (`size/line-height`) and tracking. The recurring sizes:

| Use | Value | Swift example |
| --- | --- | --- |
| Sidebar and pane titles | 22/28 bold, tracking -0.35 (sidebar list header -0.35) | `Features/Chat/ChatSidebarView.swift:103-104` |
| Page titles (note title, person page) | 26/32 bold, tracking -0.624 | `Features/Home/CompanionHomeView.swift:720` |
| Header pill and primary buttons | 17/22 medium, tracking -0.17 | `DesignSystem/ArcaCraftComponents.swift:68,131` |
| Identity pill | 16.5/22 medium, tracking -0.165 | `Features/Chat/MacChatPane.swift:38` |
| Body and bubbles | 16/20, tracking -0.16 | `ArcaCraftComponents.swift:167` |
| Composer placeholder | 16/20 | `MacChatPane.swift:232` |
| Row and list text | 15/20, tracking -0.15 (medium or regular) | `ArcaCraftComponents.swift:359` |
| Card headings | 16/20 semibold, tracking -0.16 | `Features/Profile/MacProfileView.swift:150` |
| Meta, timestamps, counts | 12/16, 13/16, 13/18 (mute or dim) | throughout |
| Chat date separator | 12/18 mute | `Features/Chat/MacChatPane.swift:93` |

Rule: never introduce a new size. Compose from these; tracking is negative or zero (Swift never uses positive tracking). Weight maps to the four bundled weights only.

### Spacing and radii

Spacing scale (Swift `ArcaSpacing`, `ArcaTheme.swift`): 4, 8, 12, 16, 20, 24, 32; gutter 16. Tokens `--space-xs` through `--space-xxxl`.

Radii (`ArcaRadius`, `ArcaTheme.swift:132-139`, tokens `--radius-*`): sm 10, md 14, lg 26, xl 30, bubble 22, joined 6. Fixed component radii that are not tokens: sidebar card 18, chat row selection 12, header round control 21.5, header pill 21, segments 22 with 18 inner, composer 26, drawer 18 (overlay), window content 26 with a 1pt ink stroke at 10% light / 14% dark (`CompanionHomeView.swift:154-156`).

### Elevation and glass

The glass recipe (`DesignSystem/ArcaCraftComponents.swift:3-33`), used by the sidebar card, composer, header pills, round buttons, and segmented controls:

- Fill: `control` at 90% opacity light, 92% dark, over a blur material (desktop blur approximations: 16 to 24px with mild saturation).
- Stroke: 1pt vertical gradient, light `#101113` at 5% falling to 13%; dark `#6A6B6E` at 75% to `#5E5E60` at 55%.
- Shadows, always paired: small radius 2, y 1, black 5% light / 20% dark; then ambient radius 14, y 4, 6% light / 24% dark for non-floating, or floating radius 24, y 8, 8% light / 32% dark for floating surfaces (the composer floats).
- Panels that are not glass (selected-memory card, context menus, popovers) use surface fills with the same shadow pairing. `--panel-shadow` (`tokens.css`) is the single-shadow fallback for legacy surfaces; new work uses the pairing.

### Motion

- Springs: sidebar navigation and inspector drawer use a 0.25s spring (`CompanionHomeView.swift:105,463,484`); row and list selection uses 0.18s (`CompanionHomeView.swift:585`); chat scroll-to-latest uses 0.2s ease-out (`MacChatPane.swift:107`).
- Continuous motion (pet breathing and blinking) runs only under `prefers-reduced-motion: no-preference` (`styles/pet.css`). Every new animation carries the same gate, and reduced motion keeps the state change visible without movement (dossier fresh-row flash collapses to a static tint).
- Hover lifts are 3px or less; the welcome pet raises 3px on hover.

### Iconography

Swift uses SF Symbols on macOS. The desktop ships owned template SVGs with the same geometry in `apps/desktop/apps/desktop/src/assets/swift/` and renders them through `components/SwiftGlyph.tsx` with CSS recoloring (`filter` in light, `invert` in dark, set by `--icon-filter`): `TabLibrary`, `TabTasks`, `TabProfile`, `MacSidebarDay`, `MacSidebarMemory`, `MacSidebarCondition`, `MacRecordMic`, `MacInspector`, `MacCompose`, plus action glyphs (mail, calendar, checklist, done, alert) and the brand glyphs `MacChatMail` and `MacActionsCalendar` used as Profile masks. An SF Symbol string must never be assumed to render on the web; add an owned SVG instead. Glyph sizes follow Swift: 20 in the rail's 26 slot, 18 in 44-high rows, 13 in transcript meta, 11 bold for row chevrons colored `#A3A7B0` light / `#6B6E76` dark (`ArcaCraftComponents.swift:387-395`).

### Breakpoints

Swift measures the shell, and panes measure themselves:

- Shell compact below 1053: rail narrows to 76, rows collapse to 44 x 44 icons, chat header drops Browser and inspector, account and device details move into menus (`CompanionHomeView.swift:94,125`, `MacChatPane.swift:50,64`).
- Needs-you inspector docks at 1428 as a 374 column; below that it overlays from the right (`CompanionHomeView.swift:93,98`).
- Chat detail min 300; transcript and composer cap at 680 (`CompanionHomeView.swift:793,790`).
- Library note columns: two 394 columns at pane 848 or more, stacked below (`Features/Sessions/SessionDetailView.swift:245-275`).
- Actions list 300, widening to 374 at pane 1000 (`Features/Tasks/MacActionsPane.swift:99`). The desktop implements this as a container query, which is the faithful proxy for pane width.
- Profile board: three columns 394 / 394 / 342 at pane 1186, adaptive 342 to 394 grid below (`MacProfileView.swift:55-68`). The desktop keys the wide layout at viewport 1418, which equals the 232 rail plus the 1186 pane; if the rail geometry ever changes, re-derive this number instead of guessing.

### Dark and light behavior

Every color is an adaptive pair; no component hardcodes scheme-specific fills except the glass stroke gradients. Forced appearance writes `data-appearance` on the root and persists the choice in localStorage (`design/appearance.tsx`); "system" removes the attribute. Selection color is peach on ink (`::selection` uses `--userBubble` on `--userInk`), matching the Swift text selection tint.

## Layout specs, per screen

Values are the measured Swift constants; the desktop CSS mirrors them.

**Shell.** Grid 232 + flexible workspace, 76 under 1053. Rail: floating radius-18 glass card, inset 8 left and vertically, 1px shell padding, padding 50 top (titlebar clearance) / 8 horizontal / 8 bottom (10 compact). Nav rows 40 high (44 compact), gap 2, icon slot 26, insets 9 / 12, 15/20 medium. "On this Mac" label 12/16 semibold mute with 16 / 12 / 6 padding; compact replaces it with a 24 x 1 ink-10% divider. Record capsule 44 high, 18px mic, white 15/20 semibold, Cmd-N badge 11/14 semibold on white 24% radius 6. "This Mac" row: 6px `--live` dot, 12/16. Account chip: 28px initial circle (32 compact), 15/20 name, chevron. Sources: `CompanionHomeView.swift:510-624`, `styles/swift-shell.css`.

**Chat.** List column 300 with 6 top padding and a hard 1pt divider; header 22/28 bold with insets 20 / 14 / 14; search capsule 38 high; new-chat row 40 high radius 14 surface with a 22px compose slot and 12 / 8 outer insets; conversation rows min 34, title 14/21 (semibold when selected), relative time 12/16, selection fill `surface` radius 12 inset 8 (`ChatSidebarView.swift:44-292`). Empty welcome: 176 pet in a 240 x 196 button over the exact 260 x 260 `#FF8A3D` halo (10 radial stops, end radius 130, `ArcaCraftComponents.swift:371-384`), greeting 26/32 bold -0.624, remark 15/20 mute (3 lines max), starter chips 40 high on surface, gaps 18 / 6, content max 560, hour boundaries 05:00, 11:00, 17:00, 22:00 (`CompanionHomeView.swift:698-762`). Thread: transcript max 680 with 24 / 4 / 16 padding, 12 gap, 12/18 mute date label on first message, new day, or 30-minute gaps; user bubble max 304 peach with fixed dark ink, assistant max 394 surface, 16/20 -0.16 text, 11 / 14 padding, radius 22 with 6pt joined corners only on adjoining text parts (`ArcaCraftComponents.swift:159-181`); no author rows on the Mac. Composer: max 680, shell radius 26 floating glass, min 52, padding 14 / 7 / 8, gap 11, plus button 20 in a 24 box, field 16/20 -0.16 up to 4 lines, send 36 circle with an 18pt arrow (`MacChatPane.swift:183-252`). Header: 58 identity over a 66 x 33 pill with -6 overlap, wings 150 (176 wide with the inspector trigger, 90 compact), controls 43 round glass, New 74 x 42 (`MacChatPane.swift:14-76`).

**Library.** List column 300, insets 12 / 14 / 12, gap 14; header 44; Recordings / Wiki segments radius 22 glass with 4 inset and 36-high segments; day groups: 12/16 semibold mute headings with counts, rows 2 apart inside a radius-24 surface card with 6 / 7 inset, row 12 / 10 padding, selected row surface2 radius 18 with the ink-5% stroke and small shadow; row tile 32 x 32 radius 10 with `o1` on ember 14%, title 15/20 semibold, meta 12/16 medium with a 13px source glyph; live capture is the first Today row with a 7pt ember dot and "Recording now" 15/20 semibold (`SessionListView.swift:239-475`). Note page: centered 42-high title pill in 150 wings; wrapping title 26/32 bold; date and source line 13/16 mute; reading column max 800; two 394 columns at 848 (Summary and Decisions left, Action items right) stacking below; card headings 16/20 semibold with 20pt icon slots; transcript card on surface with 22pt speaker avatars, 13/16 speakers, 12/16 times, 15/20 text (`SessionDetailView.swift:200-275,1034-1093`).

**Actions.** Split 300 / 374 at pane 1000 with the same list insets as Library; title 22/28 bold as a menu; segments match the Library pills; run cards max 342, min 126, radius 26, padding 16 / 20 / 16, caption 15/20 medium mute on a fixed 20 line with an 18pt glyph, 20 gap to a 50-high inset pill; selected card offsets 1.5 / 1.5 with a 1.5 ink-85% border; empty lists are one 15/20 mute line at 20 padding; hand-off composer 52 high radius 26 floating, max 342; detail header 65 high with a 43 back and a centered 42 glass pill; run body column max 434 (`MacActionsPane.swift:21-465`).

**Profile.** Header: 150 wings around the 58 avatar and 66 x 33 pill; Edit 74 x 42. Board at pane 1186: fixed columns 394 / 394 / 342, gap 12, outer 16 / 8 / 16; below, an adaptive 342 to 394 grid keeps the reading order My card, Settings, Arca, Connected apps, then the third stack. Cards: radius 26 surface, padding 21 / 18 / 18, gap 12; list rows 44 high, 15/20, inset separators, 11pt bold chevron in a 16 box; My card inset surface2 radius 20 with 14 padding and a 48 avatar; growth pet 64 with a 6-high XP capsule in progressTrack under ember; connected rows 44 high with 18pt dim brand glyphs; devices rows 32 high with 6pt presence dots; action cards (People you met, Memory, Condition) are the 342 x 126 pattern with an inset pill (`MacProfileView.swift:34-299`). Pushed Settings: back 43 round in a 90 x 43 leading slot, column max 760, gap 18, cards radius 26, fields min 44 radius 10, pickers as radius-22 capsules (`Features/Profile/MacProfileNavigation.swift:5-46`, `DesignSystem/MacSettingsComponents.swift:5-145`).

**Day.** Header wings 150 around a 42 date pill with 43 glass chevrons (next disabled on today); scroll gap 10; status line padding-bottom 6; columns 394 / 394 gap 12 (393.5 alternate), stack when narrow; time chart bar 18 high with at most 8 app rows 32 high (15/20 name and minutes, 13/16 time); screen checks: newest 6 tiles 112 x 70 in 3 columns; wrap-up rows min 50 with 15/20 titles and 13/16 meta; Today so far is an action card with the 50-high pill (`Features/DayLog/MacDayLogView.swift`).

**Memory.** Centered Memory pill; search expands to a 43-high capsule capped at 394; Connect the dots is a glass pill that pulses while connecting; filter pills 40 high with counts and a horizontal scroll fallback; canvas max 1160 x 640; selected-memory card 394 wide, top offset 8, max height 440, radius 26 surface (`MacMemoryPane.swift:29-140`).

**Condition.** Centered column max 680, padding 20, gap 16; adaptive surface cards radius 26; 132 x 132 readiness ring with a 12 stroke; stat tiles in a 3-up row; measurement segments 1 / 3 / 5 minutes; absent metrics keep the dash and the absent-state copy, never zero (`VitalsView.swift:47-250`).

## Extending the system (new features)

The Dossier family and the gesture layer have no Swift screens to copy. They extend the system by composition; the rules below keep them on system.

- **New screens** mount in the workspace grid, use `--bg`, take the standard header geometry (14 / 16 / 8 padding, 42-high pills, 43 round controls, 150 wings where a centered title needs flanking space), and compose from the shared card and row patterns. The person page (Dossier) uses the note-page hierarchy: 26/32 bold name, sections with 13/18 mute titles, facts as surface cards radius 18 with 15/20 values.
- **Drawer pattern** (`DossierDrawer`): a right-side panel over the current view, 374 wide (Swift inspector width, `CompanionHomeView.swift:92`), capped by the viewport; slides in with a 0.25s ease (Swift uses a 0.25s spring), shadow radius 18 offset x -6 at black 50% when it overlays; closes on Escape, the 43-round close control, or Back; a dim backdrop is opt-in, off by default, so the underlying note or conversation stays readable and interactive. The same drawer hosts the dossier from chat, notes, and transcripts via `PersonToken`.
- **Badges.** Two kinds exist. Keycap badges (Cmd-",", Cmd-N) are 11/14 semibold on ink 7% or white 24% with radius 6; they describe keyboard access. Status badges (needs confirmation, edited, AI-derived, promise polarity) are outline capsules on `surface2` with `--line2` borders and 10/14 to 11/16 text; color comes from the token roles (`o1` attention, `live` done, `dim` neutral) and never alone carries meaning: every badge has text or an accessible label. AI provenance is always a visible badge next to the citation, plus a title with the full explanation.
- **Provenance styling** (source citations): a `--link` dotted-underline capsule button opens a hover, focus, and click popover (`surface2`, radius 14, min 260 max 340, panel shadow) quoting the source verbatim with its date and channel; contradicting evidence is flagged in `o1`. Provenance is mandatory on facts, promises, and tasks: if there is no evidence, there is no fact row.
- **Gestures** (HighlightBar, EmojiReactionBar, GestureBadge): floating toolbars are glass capsules (control fill, line2 border, radius 999, panel shadow) anchored to the selection or the message row, with 36-high 15/20 actions and emoji glyphs at 15px; they reveal on hover or keyboard focus, never on scroll. ARCA status emoji (received, remembered, started, done, awaiting approval) render as 12/18 badges with text labels; color is never the only signal.
- **Live updates**: rows committed by Arca animate in with a tint flash and a 6px ember dot that fades, gated on reduced motion; no full-page reloads.

## Accessibility

- **Reduced motion**: continuous animation only under `no-preference`; state changes remain visible statically (`styles/pet.css`, `styles/dossier.css`, `styles/gestures.css`).
- **Focus**: visible focus is a 2px `--link` outline with offset (`base.css`, `gestures.css`); every interactive element is reachable by keyboard, including the selection bar and reaction row (focus-within reveals them).
- **Contrast**: text uses ink, dim, or mute on bg or surface; muted-on-surface pairs meet the same values Swift ships. Two known items inherit Swift's own choices and are tracked upstream, not re-painted locally: white on the ember Record capsule, and the white 24% Cmd-N badge. New text must not add to that list.
- **Korean IME**: the composer distinguishes composition from submission (`components/Composer.tsx` composition guards, keycode 229, and a post-composition commit frame); Return during composition never sends. The Hangul face is Pretendard, bundled so text metrics do not depend on system fonts. Any new text field that submits on Return must copy the same guards.
- **Reduced transparency**: glass surfaces keep a solid `control` base color under the blur, so content remains legible if the platform drops backdrop filtering.

## File map

- Tokens and fonts: `apps/desktop/apps/desktop/src/design/` (`tokens.css`, `fonts.css`, `base.css`, `content.css`, `appearance.tsx`)
- Per-surface styles: `apps/desktop/apps/desktop/src/styles/` (`swift-shell.css`, `swift-chat.css`, `swift-library.css`, `swift-profile.css`, `swift-actions.css`, `swift-local.css`, `dossier.css`, `gestures.css`, `pet.css`)
- Shared components: `apps/desktop/apps/desktop/src/components/` (`ArcaPet`, `SwiftGlyph`, `Composer`, `MarkdownContent`, `Icon`, runs/)
- Screens: `apps/desktop/apps/desktop/src/screens/` (Chat, Library, MeetingDetail, Profile, Account, RelayAttach, Browser, actions/, local/, Dossier and PeopleList on the dossier branch)
- Owned Swift artwork: `apps/desktop/apps/desktop/src/assets/swift/` (see its README for the asset-to-symbol mapping)

## Parity audit

A per-screen audit with exact fixes against this system was produced from the same Swift snapshot as this document and shipped with the parity evidence bundle (the `desktop-swift-ui/20261130-144511` evidence set: `swift-shell-chat.md`, `swift-library-profile-actions.md`, `full-parity-gaps.md`, `visual-comparison.md`, `root-review.md`, and `design-parity-audit.md`). New desktop work must either match the cited Swift values or extend the system through the rules in "Extending the system".
