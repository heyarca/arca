# Meeting notes gateway address

Settings → Recording & notes, rendered in Chromium from `e2e/meeting-gateway.tsx` with synthetic providers and settings. No daemon, account, gateway or token was used.

| Capture | What it shows |
| --- | --- |
| `meeting-gateway-default-*` | No address saved: meeting notes use the gateway on this Mac, `http://127.0.0.1:8787`. |
| `meeting-gateway-remote-*` | A gateway on another computer with a saved access token. The token is never shown again; only its state is. |
| `meeting-gateway-failed-*` | A save the daemon refused: the typed address stays and the error is shown. |

To rebuild from `desktop/apps/desktop`: `vite --config e2e/memory-write.vite.config.ts`, then `node e2e/meeting-gateway-shots.mjs <out>`.
