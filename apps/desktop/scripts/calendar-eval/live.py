"""Subscription-only replay of the frozen synthetic cases. Run from apps/desktop."""
import argparse
import http.client
import json
import math
from pathlib import Path
import subprocess
import time

BASE = Path(__file__).resolve().parent
MODEL = "gpt-6-luna"


def ask(prompt, seconds, port, token):
    # The local gateway authenticates the subscription. Never send a provider
    # key, follow a redirect, allow model fallback, or use the system proxy.
    connection = http.client.HTTPConnection("127.0.0.1", port, timeout=seconds)
    body = dict(model=MODEL, input=[dict(role="user", content=[
        dict(type="input_text", text=prompt)])], instructions="Respond to the user's text.",
        tools=[], tool_choice="none", parallel_tool_calls=False, store=False, stream=False)
    try:
        connection.request("POST", "/v1/responses", json.dumps(body), {
            "Content-Type": "application/json",
            "x-ai-gateway-token": token,
            "x-ai-gateway-subscription-only": "1",
            "x-ai-gateway-no-fallback": "1",
        })
        response = connection.getresponse()
        if response.status != 200:
            return "http_" + str(response.status), ""
        if any(response.getheader("x-ai-gateway-" + k) for k in ("fallback", "route", "model")):
            return "unexpected_route", ""
        data = json.loads(response.read(65536))
        if data.get("model") != MODEL or data.get("status") != "completed":
            return "unexpected_response", ""
        items = [item for item in data["output"] if item["type"] != "reasoning"]
        if len(items) == 1 and items[0]["type"] == "message" and items[0]["role"] == "assistant":
            parts = items[0]["content"]
            if len(parts) == 1 and parts[0]["type"] == "output_text":
                return "model", parts[0]["text"]
        return "unexpected_item", ""
    except TimeoutError:
        return "timeout", ""
    except (OSError, http.client.HTTPException, ValueError, KeyError, TypeError):
        return "gateway_error", ""
    finally:
        connection.close()


def percentile(rows, fraction):
    numbers = sorted(r["ms"] for r in rows)
    return numbers[math.ceil(fraction * len(numbers)) - 1] if numbers else None


def run():
    parser = argparse.ArgumentParser()
    parser.add_argument("split", choices=["tune", "sealed", "sealed-v2"])
    parser.add_argument("output", type=Path)
    parser.add_argument("--sample", type=int)
    parser.add_argument("--port", required=True, type=int, help="Local subscription gateway port")
    parser.add_argument("--gateway-token-file", required=True, type=Path)
    args = parser.parse_args()
    if args.split.startswith("sealed") and args.sample is not None:
        parser.error("run the complete sealed half only")
    token = args.gateway_token_file.read_text().strip()
    if not token:
        parser.error("missing gateway access token")
    lines = (BASE / (args.split + ".tsv")).read_text().splitlines()
    rows = []
    with args.output.open("x") as out, subprocess.Popen(
        ["target/debug/examples/calendar_intent"], text=True, stdin=subprocess.PIPE, stdout=subprocess.PIPE
    ) as adapter:
        def query(**data):
            print(json.dumps(data, ensure_ascii=False), file=adapter.stdin, flush=True)
            return json.loads(adapter.stdout.readline())
        for index, line in enumerate(lines[:args.sample], 1):
            label, text = line.split("\t")
            want = None if label == "-" else [int(label.split(":")[0]), int(label.split(":")[-1])]
            start = time.monotonic()
            plan = query(text=text)
            via = "shortcut" if "days" in plan else "filter"
            if "prompt" in plan:
                via, reply = ask(plan["prompt"], plan["limit_ms"] / 1000, args.port, token)
                if via == "model":
                    answer = query(text=text, reply=reply)
                    if answer.get("invalid"):
                        via = "invalid"
                    plan.update(answer)
                if time.monotonic() - start > plan["limit_ms"] / 1000:
                    via = "timeout"
                    plan.pop("days", None)
            row = dict(index=index, want=want, got=plan.get("days"), via=via,
                       ms=round((time.monotonic() - start) * 1000, 2))
            rows.append(row)
            print(json.dumps(row), file=out, flush=True)
            print(index, via, row["ms"], flush=True)
        adapter.stdin.close()
    reads = [r for r in rows if r["want"]]
    negatives = [r for r in rows if not r["want"]]
    model = [r for r in rows if r["via"] not in ("filter", "shortcut")]
    print(json.dumps(dict(model=MODEL, split=args.split, n=len(rows), positives=len(reads),
        exact=sum(r["got"] == r["want"] for r in reads), misses=sum(not r["got"] for r in reads),
        wrong_ranges=sum(bool(r["got"]) and r["got"] != r["want"] for r in reads),
        negatives=len(negatives), false_reads=sum(bool(r["got"]) for r in negatives),
        ordinary_waited=sum(r["via"] not in ("filter", "shortcut") for r in negatives),
        ordinary_p50_ms=percentile(negatives,.5), ordinary_p95_ms=percentile(negatives,.95),
        positive_p50_ms=percentile(reads,.5), positive_p95_ms=percentile(reads,.95),
        routes={v:sum(r["via"]==v for r in rows) for v in sorted({r["via"] for r in rows})},
        p50_ms=percentile(rows,.5), p95_ms=percentile(rows,.95),
        model_p50_ms=percentile(model,.5), model_p95_ms=percentile(model,.95))))


if __name__ == "__main__":
    run()
