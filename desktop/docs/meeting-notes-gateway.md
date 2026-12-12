# Use the AI Gateway for meeting notes

In **Settings > AI providers**, make sure the Codex or Claude connection that uses your gateway is ready. Then open **Settings > Recording & notes > Meeting notes model**, pick the named gateway model, and confirm **Allow usage billing**. Model selection does not send a recording or start generation. The setting belongs to the current Arca owner on this Mac; choosing a model in ordinary chat does not grant permission for meeting notes.

For a failed meeting, open the recording and click **Try again**. If you already have a transcript but no notes, use **Generate notes**. To update an existing local note, use **Note actions > Summarize again**. A saved transcript is reused. Automatic processing never spends through this gateway, even if automatic notes are enabled. To revoke permission, reset the meeting model to the default.

Arca offers a gateway model only when the engine reports that exact available model on a supported provider whose endpoint is the gateway address in **Recording & notes**. If it is missing, check the chat connection and its effective endpoint in Settings. Arca does not guess an endpoint, treat a provider name as proof of a subscription, or silently substitute another model when the selection becomes unavailable.

## A gateway on another computer

By default meeting notes use the gateway on this Mac, `http://127.0.0.1:8787`. To use a gateway that runs on another computer, enter its address in **Settings > Recording & notes > AI Gateway address**, for example `http://studio.local:8787` or a Tailscale address. Enter the gateway's access token as well. Arca keeps the token in the macOS Keychain under this profile and that address, and sends it only in the `x-ai-gateway-token` header to that address; Settings never shows it again.

On the gateway computer, ai-gateway refuses a non-loopback bind unless `AI_GATEWAY_ALLOW_NON_LOCAL_BIND=true` and a non-empty `AI_GATEWAY_GATEWAY_TOKEN` are set. Bind it to the address the other Mac can reach, and prefer a private network such as Tailscale over an open LAN: the address field accepts `http://`, so the transcript and token are not encrypted unless the address uses `https://` or the network encrypts it.

The chat connection on this Mac must point at the same gateway address. Changing the address clears the meeting-notes billing permission and the saved token, so the next manual note asks for permission again. **Use this Mac's gateway** returns to `http://127.0.0.1:8787`.

Use a model that accepts standard chat completions, such as an advertised `gpt-6-astra` route. Codex-only Responses-Lite models such as `gpt-5.6-luna` are not offered for meeting notes.

A manual gateway request sends text, not the audio, to the configured gateway. Re-summarizing can include the previous note for revision-checked edits. The gateway may forward the text to an upstream provider and charge per use. Requests use the gateway’s credential pool, disable tools and automatic request retries, and request no model fallback. Arca does not forward your chat tokens or an API key. The only credential it sends is the gateway access token you entered for that address. **Ask Arca about this**, diagrams, and briefings retain their own model policies.
