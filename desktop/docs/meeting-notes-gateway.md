# Use the local AI Gateway for meeting notes

In **Settings > AI providers**, make sure the Codex or Claude connection that uses your local gateway is ready. Then open **Settings > Recording & notes > Meeting notes model**, pick the named gateway model, and confirm **Allow usage billing**. Model selection does not send a recording or start generation. The setting belongs to the current Arca owner on this Mac; choosing a model in ordinary chat does not grant permission for meeting notes.

For a failed meeting, open the recording and click **Try again**. If you already have a transcript but no notes, use **Generate notes**. To update an existing local note, use **Note actions > Summarize again**. A saved transcript is reused. Automatic processing never spends through this gateway, even if automatic notes are enabled. To revoke permission, reset the meeting model to the default.

Arca offers a gateway model only when the engine reports that exact available model on a supported provider using `http://127.0.0.1:8787`. If it is missing, check the chat connection and its effective endpoint in Settings. Arca does not guess an endpoint, treat a provider name as proof of a subscription, or silently substitute another model when the selection becomes unavailable.

Use a model that accepts standard chat completions, such as an advertised `gpt-6-astra` route. Codex-only Responses-Lite models such as `gpt-5.6-luna` are not offered for meeting notes.

A manual gateway request sends text, not the audio, to the local gateway. Re-summarizing can include the previous note for revision-checked edits. The gateway may forward the text to an upstream provider and charge per use. Requests use the gateway’s credential pool, disable tools and automatic request retries, and request no model fallback. Arca does not forward your chat tokens or an API key. A gateway that requires an additional client credential is not supported by this route. **Ask Arca about this**, diagrams, and briefings retain their own model policies.
