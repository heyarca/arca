Frozen before tuning. The clock is Monday 2027-01-04 09:30 Asia/Seoul. Each row is a label, tab, then synthetic text. Labels are inclusive local day offsets (0 = today, 0:6 = this week), or - for no read. The next meeting uses 0:13. Split by language and class with seed 260104, then balanced each class 50/50. The original sealed.tsv was evaluated in the first round and is now development data. The independent sealed-v2.tsv has 60 questions and 100 ordinary messages, half of each in each language. Do not tune on sealed-v2.tsv.

From apps/desktop, use an existing local AI Gateway with a ChatGPT subscription login and support for x-ai-gateway-subscription-only and x-ai-gateway-no-fallback. Supply its loopback port and gateway access file. Never supply a provider API key. No calendar or chat is needed. CI uses the daemon's scripted engine instead.

    cargo build --locked -p arca-harnessd --example calendar_intent
    python3 scripts/calendar-eval/live.py tune /tmp/calendar-tune.jsonl --port "$PORT" --gateway-token-file "$GATEWAY_TOKEN_FILE"
    python3 scripts/calendar-eval/live.py sealed-v2 /tmp/calendar-sealed-v2.jsonl --port "$PORT" --gateway-token-file "$GATEWAY_TOKEN_FILE"

Run the sealed half once, after freezing the implementation. Each output path must be new. The example uses the same local filter, shortcut, prompt, strict JSON parser, time limit and date conversion as the daemon. Only a candidate reaches the subscription gateway in a stateless request with tools disabled. The gateway round trip counts toward the four-second limit. This measures intent routing, not the packaged engine RPC, event retrieval or final reply.

Exact recall = exact inclusive ranges / positives. A returned range with either endpoint wrong is a wrong range. A positive with no range is a miss, including timeouts. False read rate = negatives returning any range / negatives. Times are nearest-rank percentiles in milliseconds across all inputs and separately across attempted model calls. JSONL records only row numbers, expected and actual offsets, outcome and elapsed time.
