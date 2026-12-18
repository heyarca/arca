# Talk latency and project handoff

The Codex MacBook run projected first audio within 2.5 seconds for 16 of 18 turns. The first-turn median was 2.109 s in Korean and 2.049 s in English. Korean turn three exceeded the budget at its median (2.507 s) and maximum (3.119 s). Actual first audio remains unmeasured.

## Claude subscription measurement

Claude TTFT and end-of-speech to first audio are unverified. On December 1, 2026, an isolated MacBook daemon and a copy of the pinned engine (tool-free marker 2) probed the native Claude CLI, `claude-max` and `claude-sub` separately with Codex disabled. All three advertised Haiku but reported `claudeSubscriptionRoute: customServer`. Opening Talk returned HTTP 503 for each. No model requests were made and there are no Korean or English latency samples.

A synthetic first-party subscription CLI opened through the same daemon and engine returned separate text events, then a terminal success. The project request returned only the work event. Daemon tests verify that subsequent conversation uses the same CLI process and that project summaries use a separate one.

## Codex Talk session timing

Each row contains one turn from each of three independently opened Talk sessions. The clock starts after the microphone would have transcribed the utterance. Preparing Talk is measured separately.

| Language | Talk turn | TTFT runs (s) | Median TTFT (s) | Projected first audio (s) |
|---|---:|---|---:|---:|
| KO | 1 | 1.149, 1.094, 1.453 | 1.149 | 2.109 |
| KO | 2 | 1.318, 1.202, 1.195 | 1.202 | 2.162 |
| KO | 3 | 1.547, 1.238, 2.159 | 1.547 | 2.507 |
| EN | 1 | 1.089, 1.033, 1.433 | 1.089 | 2.049 |
| EN | 2 | 1.200, 1.073, 1.232 | 1.200 | 2.160 |
| EN | 3 | 1.297, 1.042, 1.283 | 1.283 | 2.243 |

Each open sends one hidden “Reply OK.” on the native subscription. Six opens took 1.300, 1.659, 3.268, 1.373, 1.339 and 1.403 s. Every warm-up used 127 input tokens and 17–18 output tokens (zero reported cached tokens). The median was 1.388 s before listening. The four idle daemon processes together used 0.366% of one core over 30.074 s.

## Project handoff

A spoken-style file creation request returned `work` in 1.297 s. One visible T3 run completed on the original folder thread using its saved `gpt-5.6-sol` at `medium`. The harness verified that `talk-handoff.txt` contained `ready`. The tool-free helper then returned “The handoff file was created with ‘ready’ and verified successfully.”

The renderer announces acceptance only once the daemon has dispatched the original utterance into the selected project thread. The project keeps its provider, model, saved effort and workspace. While the run continues, later utterances can use the same private voice conversation. Completion triggers a one-sentence summary in the utterance language. A rejected dispatch gets a failure notice. Closing Talk discards outstanding voice notifications.

## Previous project-thread comparison

This initial comparison used the unmodified bundled engine. Cold was the first turn of a fresh thread within a running engine. Warm was the second turn on the same thread after the other-language question had finished. This includes native conversation reuse and one prior answer.

| Model | Effort | Prompt | Session | KO runs (s) | KO p50 | KO audio¹ | EN runs (s) | EN p50 | EN audio¹ |
|---|---|---|---|---|---:|---:|---|---:|---:|
| gpt-5.6-sol | medium | full | cold | 9.291, 10.284, 9.687 | 9.687 | 10.647 | 7.537, 11.526, 8.011 | 8.011 | 8.971 |
| gpt-5.6-sol | medium | full | warm | 5.617, 6.930, 5.393 | 5.617 | 6.577 | 4.234, 5.122, 4.215 | 4.234 | 5.194 |
| gpt-5.6-sol | medium | short | cold | 11.246, 11.142, 10.334 | 11.142 | 12.102 | 9.714, 10.474, 6.669 | 9.714 | 10.674 |
| gpt-5.6-sol | medium | short | warm | 7.738, 5.704, 5.984 | 5.984 | 6.944 | 3.821, 4.352, 3.390 | 3.821 | 4.781 |
| gpt-5.6-sol | low | full | cold | 8.420, 10.593, 7.816 | 8.420 | 9.380 | 9.134, 8.749, 7.852 | 8.749 | 9.709 |
| gpt-5.6-sol | low | full | warm | 6.399, 9.120, 4.584 | 6.399 | 7.359 | 3.610, 4.264, 4.197 | 4.197 | 5.157 |
| gpt-5.6-sol | low | short | cold | 7.641, 6.738, 10.044 | 7.641 | 8.601 | 6.929, 8.930, 7.976 | 7.976 | 8.936 |
| gpt-5.6-sol | low | short | warm | 5.099, 7.113, 5.587 | 5.587 | 6.547 | 3.590, 4.572, 4.604 | 4.572 | 5.532 |
| gpt-6-luna | low | full | cold | 3.912, 4.445, 4.758 | 4.445 | 5.405 | 4.100, 4.127, 3.443 | 4.100 | 5.060 |
| gpt-6-luna | low | full | warm | 3.913, 2.333, 2.393 | 2.393 | 3.353 | 1.992, 2.290, 1.797 | 1.992 | 2.952 |
| gpt-6-luna | low | short | cold | 3.744, 4.223, 4.460 | 4.223 | 5.183 | 5.114, 3.587, 4.559 | 4.559 | 5.519 |
| gpt-6-luna | low | short | warm | 2.736, 2.161, 2.643 | 2.643 | 3.603 | 2.906, 1.891, 1.778 | 1.891 | 2.851 |

¹ Projected audio adds 0.96 s to the median TTFT, as in the new measurements. The earlier full matrix, including explicit provider preparation, is archived in the [original run report](https://github.com/heyarca/arca-archived/blob/056589d082e06fe12a916dc5f93b8e937eaf4af2/desktop/docs/talk-ttft.md).

## Replication appendix

### 1. Access and snapshot

2026-12-01 KST. Apple Silicon MacBook, 14 logical cores, native Codex ChatGPT login. A separate daemon started the copied upstream T3 engine at pin `8bbdd3366783449884645243a5b77666cb00844b` on a free loopback port with an empty temporary profile. The engine had no Talk patch. Project execution uses T3; spoken conversation uses the packaged release helper and the pinned official Codex subscription client. The harness daemon used the debug Cargo profile. The earlier Claude CLI check returned `api_key_helper` without a subscription. Haiku was excluded.

### 2. Signals and sensitivity

TTFT starts at the message POST and ends at the first nonblank, speakable-content SSE text delta. The harness requires a terminal success. Schema framing, reasoning and routing fields do not count. The projection uses the upper end of PR #138's synthetic endpoint-to-transcript measurement and its measured first-text-to-audio constant. Sentence buffering, playback device and microphone can change the actual result. Preparing the voice session happens before listening. Including that delay answers a different question about opening Talk.

### 3. Inputs and provider queries

The harness repeats “오늘 오후에 뭐 하면 좋을까?” or “What should I focus on this afternoon?” three times per session, reverses language order on repetition two, and runs all turns serially. The project test requests “Create a new file called talk-handoff.txt containing the word ready in the current project.” It checks the file contents, thread identity, project identity and this projection in the isolated engine database:

```sql
SELECT json_extract(payload_json,'$.modelSelection.model'),
       json_extract(payload_json,'$.modelSelection.options[0].value'), status
FROM orchestration_v2_projection_runs;
```

### 4. Derivation

```text
median_ttft = sorted(three_ttfts_for_the_language_and_turn)[1]
projected_audio = 0.90 + median_ttft + 0.06
sample_meets_budget = (individual_ttft <= 1.54)
idle_cpu_percent = 100 * sum(process_cpu_time_deltas) / elapsed_monotonic_seconds
```

### 5. Rebuild

On Studio, from `desktop/`:

```sh
cargo build --locked -p arca-harnessd
cargo build --release --locked --manifest-path apps/talk-model/Cargo.toml
```

Place the matching executables together in `$BENCH_RESOURCES/harnessd/`, and a separate copy of the bundled engine in `$BENCH_RESOURCES/engine/`. Use an empty scratch directory on the MacBook, its existing native Codex executable and its normal subscription login:

```sh
python3 scripts/talk-ttft.py --resources "$BENCH_RESOURCES" --state-root "$BENCH_STATE" --codex "$NATIVE_CODEX" > samples.jsonl
```

### 6. Drift and limits

The two prompts are repeated within a session. Provider load, network and account limits vary. The bench emulates renderer dispatch through the same HTTP routes and checks the completed file edit. Renderer tests cover speech callbacks, barge-in, rejection and following conversation. No microphone, speaker or packaged Electron UI participated. Idle CPU covers the isolated daemon and all surviving descendants, including the separate resource monitor, over 30 seconds after a 10-second settling period. It excludes microphone capture and the renderer. Talk tries the native Codex candidates, then a catalog-listed Haiku on a verified Claude subscription. The UI reports that Talk is unavailable if no eligible session opens.
