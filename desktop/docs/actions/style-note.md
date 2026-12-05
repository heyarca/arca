# Actions: style note

References read first: the Swift Today screen (`TodayStyle.swift`: pale grey page, black ink, one small orange accent, 54pt pill button, springs), the notch/Companion "Needs you" rail (`TodoColumn.swift`, `CompanionTodoRail.swift`: group label with a count, one big card per item with a status chip, "handled for you" at the bottom) and the iPhone Actions page. Tokens come from `design/tokens.css`, so light and dark follow the system.

1. Type: Satoshi for Latin, Pretendard for Korean, from the app's own font stack. Row titles 17px/600, meta 13px, group labels 13px/600 muted with a tabular count. No serif.
2. Color: surfaces from `--surface`; the single accent `--accent` (Arca orange) appears only on the check circle, the overdue label and the recap badge.
3. Rows: Toss-style big targets. 64px minimum, 22px radius, check circle 28px with a 44px hit area, whole row opens the source.
4. Groups: Overdue, Today, This week, Later, then Snoozed. Overdue is the only group named in orange.
5. Check-off: the circle fills with a spring overshoot, the tick draws itself, a ring pulses once, the title strikes through, and the row waits 4 seconds with Undo before it is written.
6. Motion: springs and morphs, no hard cuts; row collapse animates height; numbers count up. `prefers-reduced-motion` and `data-motion="reduced"` turn everything into plain fades and show final numbers.
7. Layout: one screen, two halves (To-dos, Insights). Side by side from 860px wide, stacked below that; the divider drags and answers the arrow keys; the ratio is remembered.
8. Insights are calm: week-over-week changes, who you owe and who owes you, focus by project, streak. Real data only; the shared `Sample` shows only where a source has nothing at all.
9. Recaps: a full-window story on warm black (`#171310`), Arca orange and cream paper cards alternating; giant tabular numbers, one idea per card, the Arca pet reacting on the last cards.
10. Copy: short 해요체 Korean, no emoji, "Arca" never "ARCA"; the one-line summary is written by the local engine, cached, and has a plain template fallback so nothing waits on a model.
