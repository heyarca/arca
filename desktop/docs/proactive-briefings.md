# Proactive briefings

Arca prepares a useful message from approved personal records and current public sources, then delivers it into chat without a new user prompt. The feature runs in the private Electron desktop daemon. It does not replace the server-side agent-jobs design or add a cloud scheduler.

## Generation and delivery

The daemon collects a bounded evidence snapshot, asks the existing subscription-backed tool-free model path to select and compose useful items, and validates the result before publication. Rejected drafts never enter chat. A source supplies its own URL, quoted evidence and capture time; the model cannot invent a link or authorize an external action.

A profile-local SQLite database owns settings, audit records, job identity and published assistant messages. Publishing a message and recording its successful job happen in one transaction. A restart can repeat a model request, but the same job cannot publish a second message. Clearing visible history retains the delivery ledger so it cannot replay old briefings.

The dedicated Briefings conversation appears in the existing chat list. It is read-only. Source details remain available with each message. The user can choose "Ask about this" to start an ordinary editable chat with quoted context; that action does not send a prompt or execute work automatically. Briefing generation never writes to the T3 engine database or starts a full-access project run.

## Scheduling and controls

Settings belong to the current desktop profile and are changed through the product interface. Changes are revision-checked and audited. No environment variable enables or disables product behavior.

Scheduling starts paused. Enabling it requires explicit consent to send the selected local context and fetched public-source excerpts to the connected model provider. The user controls language, timezone, morning time, quiet hours, deadline nudges, interests, display name, notifications and approved sources.

The initial morning time is 08:00; quiet hours run from 22:00 to 07:00. The interface supplies the local IANA timezone during setup; the daemon otherwise uses UTC while paused. These are editable product defaults. Weather is off and the approved-source list is empty until the user configures them.

The scheduler runs while Arca is running, including when its window is closed on macOS. Quitting Arca stops it. Startup and resume can deliver one current-day morning briefing within a four-hour catch-up window; earlier missed days are not replayed. Quiet hours apply to automatic work and delivery. Deadline nudges consider open commitments due within the next day, coalesce related candidates, and allow no more than one nudge per local day in addition to the morning briefing. The daemon rechecks relevant commitments before publication.

If nothing useful is supported by verified evidence, Arca records a suppressed run and sends no filler. Provider or source failures remain visible in settings history. Retries are bounded. Disabling the feature or changing its settings invalidates in-flight publication from the previous revision.

## Sources and privacy

Local evidence comes from the owner-bound Brain store. External sources are optional: explicit-location weather from fixed public endpoints and user-approved HTTPS feeds or pages. There is no IP-derived location, automatic source discovery, unrestricted web search or crawling.

External responses are untrusted data. Fetches reject credentials and non-public network destinations, pin validated DNS addresses to the connection, and bound redirects, content types and response sizes. Weather evidence expires after 90 minutes and web evidence after 180 minutes. Missing or stale sources cannot support current claims.

Briefings use natural, concise English or conversational Korean. They should explain what matters now and why, with concrete evidence and useful links. They must not infer personal circumstances from examples, invent availability or prices, or produce generic encouragement when there is no useful information.

Notifications contain a generic localized notice and an opaque conversation identifier, not the briefing text. Both the briefing preference and the app-wide notification setting apply. Focused chat refreshes without an additional system notification. This implementation does not add phone push or a cloud deployment.

## Verification

Tests use an injected clock, generator and source-fetch boundary with synthetic data. They cover timezone and quiet-hour boundaries, sleep and restart catch-up, durable deduplication, changed or completed commitments, settings changes during generation, source refusal and freshness, citation rejection, owner isolation, and the HTTP-to-renderer path.

A passing unit test or renderer build does not establish successful live model generation. The pull request must state which native Electron paths were exercised and which provider, network or packaged behaviors remain unverified. The local implementation cannot deliver while the app is fully quit.
