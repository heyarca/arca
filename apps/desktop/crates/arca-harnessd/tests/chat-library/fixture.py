import base64
import json
import sqlite3
import subprocess
import sys
import tempfile
import urllib.error
import urllib.request
import uuid
from contextlib import contextmanager
from pathlib import Path


@contextmanager
def daemon(profile, owner, token):
    proc = subprocess.Popen(
        [sys.argv[1], "--desktop-chat", str(profile), "/bin/false", owner],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
    )
    try:
        proc.stdin.write(token.encode())
        proc.stdin.close()
        port = int(proc.stdout.readline().decode().split()[1])

        def http(path, body=None, key=token):
            req = urllib.request.Request(
                f"http://127.0.0.1:{port}" + path,
                data=json.dumps(body).encode() if body is not None else None,
                headers={
                    "Authorization": "Bearer " + key,
                    "Content-Type": "application/json",
                },
            )
            with urllib.request.urlopen(req, timeout=8) as response:
                return json.load(response)

        http.origin = f"http://127.0.0.1:{port}"
        yield http
    finally:
        proc.terminate()
        proc.wait(timeout=8)


with tempfile.TemporaryDirectory() as tmp:
    profile = Path(tmp) / "one"
    profile.mkdir()
    native = profile / "engine/userdata"
    native.mkdir(parents=True)
    tid = "a" * 64
    con = sqlite3.connect(native / "statev2.sqlite")
    con.executescript(
        "CREATE TABLE orchestration_v2_projection_messages(message_id,thread_id,run_id,role,created_at,payload_json,streaming);CREATE TABLE orchestration_v2_projection_threads(thread_id,archived_at,deleted_at,payload_json);CREATE TABLE orchestration_v2_projection_runs(run_id,status);"
    )
    con.execute(
        "insert into orchestration_v2_projection_threads values(?,null,null,?)",
        (tid, "{}"),
    )
    long = "가🌱" * 17000
    con.execute(
        "insert into orchestration_v2_projection_messages values(?,?,null,?,?,?,0)",
        (
            "one",
            tid,
            "assistant",
            "2026-12-03T01:02:03.000Z",
            json.dumps({"text": long}),
        ),
    )
    con.commit()
    con.close()
    path = "/v3/chats/sync"
    token = "a" * 64
    phone = "b" * 64
    text = ("fixture🔵" * 5100).encode()
    pid = str(uuid.uuid4())

    def upload(at):
        chunk = text[at : at + 24576]
        return dict(
            thread=phone,
            id=pid,
            role="user",
            at="2026-12-03T01:03:00.000Z",
            offset=at,
            bytes=base64.b64encode(chunk).decode(),
            last=at + len(chunk) == len(text),
        )

    with daemon(profile, "owner-a", token) as req:
        try:
            req(path, {}, "b" * 64)
        except urllib.error.HTTPError as e:
            assert e.code == 401
        else:
            raise AssertionError("foreign bearer")
        req(path, {"part": upload(0)})
    with daemon(profile, "owner-a", token) as req:
        for start in range(0, len(text), 24576):
            for _ in range(2):
                req(path, {"part": upload(start)})

        def pull():
            cursor = {}
            acc = {}
            pages = 0
            while True:
                page = req(path, cursor)
                if not page:
                    return acc, pages
                r = page["part"]
                buf = acc.setdefault(r["id"], bytearray())
                assert len(buf) == r["offset"]
                buf.extend(base64.b64decode(r["bytes"]))
                cursor = {"cursor": page["cursor"]}
                pages += 1

        rows, pages = pull()
        assert rows == {"m:one": long.encode(), "p:" + pid: text} and pages > 4
        assert pull() == (rows, pages)
        transcript = req("/v3/chat/threads/" + phone)
        assert [m["markdown"].encode() for m in transcript["messages"]] == [text]
    with daemon(profile, "owner-a", token) as req:
        assert len(req("/v3/chat/threads/" + phone)["messages"]) == 1
    other = Path(tmp) / "two"
    other.mkdir()
    with daemon(other, "owner-b", "b" * 64) as req:
        assert req(path, {}) == {}
    print(
        "PASS authenticated HTTP: wrong bearer denied, isolated profile empty, offline native + phone writes, interrupted upload, replay,",
        pages,
        "download chunks, identical UTF-8, desktop detail after restart",
    )

    swift = sys.argv[2]
    store = str(Path(tmp) / "iphone.store")
    # A different signed-in fixture profile with the same synthetic native message.
    fresh = Path(tmp) / "swift-host"
    (fresh / "engine/userdata").mkdir(parents=True)
    import shutil

    shutil.copy(native / "statev2.sqlite", fresh / "engine/userdata/statev2.sqlite")
    subprocess.run([swift, store, "offline"], check=True)
    with daemon(fresh, "owner-a", token) as req:
        subprocess.run([swift, store, "sync", req.origin], check=True)
    subprocess.run([swift, store, "append"], check=True)
    with daemon(fresh, "owner-a", token) as req:
        for _ in range(2):
            subprocess.run([swift, store, "sync", req.origin], check=True)
    subprocess.run([swift, store, "check"], check=True)
    print(
        "PASS SwiftData client: cold offline write, reconnect, Mac-origin follow-up, client and daemon restart, identical 3 persisted messages after replay"
    )
