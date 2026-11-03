#!/usr/bin/env python3
"""Pinned, unsigned iOS archive retry. Called by the existing MacBook pending-fixes cron.
No agents, simulator/platform installs, signing, upload, source edits or shared-tree writes.
"""
import argparse
import datetime as dt
import fcntl
import hashlib
import json
import os
from pathlib import Path
import shlex
import shutil
import subprocess
import tarfile
import tempfile
from unittest.mock import patch

COMMIT = "2e5c976b4345087c85855902b86463d375dd6af2"
STATE = Path.home() / ".hermes/profiles/arca/build-retries/ios-icons-20261103"
HOST = "minsungpark@100.75.0.125"
REMOTE = "/tmp/arca-ios-icons-2e5c976-build"
SSH = ["/usr/bin/ssh", "-o", "BatchMode=yes", "-o", "ConnectTimeout=8", "-o", "ServerAliveInterval=30", "-o", "ServerAliveCountMax=3", HOST]


def stamp():
    return dt.datetime.now().astimezone().isoformat(timespec="seconds")


def next_tick(now=None):
    now = now or dt.datetime.now().astimezone()
    return (now.replace(second=0, microsecond=0) + dt.timedelta(minutes=10-now.minute % 10)).isoformat()


def save(status, **fields):
    record = {"status": status, "updated_at": stamp(), "next_retry_at": None if status in {"succeeded", "archive_failed", "verification_failed"} else next_tick(),
              "source_commit": COMMIT, "host": HOST, "remote_root": REMOTE, **fields}
    tmp = STATE / "status.tmp"
    tmp.write_text(json.dumps(record, indent=2) + "\n")
    tmp.replace(STATE / "status.json")
    with (STATE / "events.jsonl").open("a") as out:
        out.write(json.dumps(record) + "\n")
    return record


def run(args, **kwargs):
    return subprocess.run(args, check=True, timeout=kwargs.pop("timeout", 45), **kwargs)


# Remote Python stays in a task-exclusive directory. Existing builders always win.
REMOTE_BUILD = r'''
import fcntl,json,os,pathlib,plistlib,re,shutil,subprocess,sys
root=pathlib.Path('/tmp/arca-ios-icons-2e5c976-build')
root.mkdir(exist_ok=True)
lock=open(root/'archive.lock','a')
try: fcntl.flock(lock,fcntl.LOCK_EX|fcntl.LOCK_NB)
except BlockingIOError: print('BUSY: task archive already running'); sys.exit(75)
os.chdir(root)
if shutil.disk_usage(root).free < 8*1024**3:
    print('WAIT: less than 8GiB free on build Mac'); sys.exit(75)
p=subprocess.run(['pgrep','-x','xcodebuild'],capture_output=True,text=True)
if p.returncode==0: print('BUSY: another Xcode build is active'); sys.exit(75)
pressure=subprocess.run(['memory_pressure'],capture_output=True,text=True,check=True).stdout
m=re.search(r'System-wide memory free percentage: (\d+)%',pressure)
if not m or int(m.group(1))<25: print('WAIT: memory-pressure free percentage below 25 or unreadable'); sys.exit(75)
cmd=['xcodebuild','-project','apps/arca/ARCA.xcodeproj','-scheme','ARCA','-configuration','Release',
     '-destination','generic/platform=iOS','-archivePath',str(root/'ARCA.xcarchive'),
     '-derivedDataPath',str(root/'DerivedData'),'-onlyUsePackageVersionsFromResolvedFile',
     '-skipPackageUpdates','-jobs','2','CODE_SIGNING_ALLOWED=NO','COMPILER_INDEX_STORE_ENABLE=NO','archive']
with open(root/'archive.log','w') as out:
    out.write('SOURCE_COMMIT=2e5c976b4345087c85855902b86463d375dd6af2\n'+repr(cmd)+'\n'); out.flush()
    rc=subprocess.run(cmd,stdout=out,stderr=subprocess.STDOUT).returncode
if rc: print('ARCHIVE_FAILED',rc); sys.exit(rc)
archive=root/'ARCA.xcarchive'
main=archive/'Products/Applications/ARCA.app'
expected=[(main,'iPhoneOS','IOS'),(main/'PlugIns/ArcaVoiceWidgets.appex','iPhoneOS','IOS'),
          (main/'PlugIns/ArcaVoiceShare.appex','iPhoneOS','IOS'),(main/'Watch/ARCA.app','WatchOS','WATCHOS')]
manifest=[]
for bundle,platform,macho_platform in expected:
    info=plistlib.load(open(bundle/'Info.plist','rb'))
    assert platform in info['CFBundleSupportedPlatforms'],(bundle,info)
    binary=bundle/info['CFBundleExecutable']
    output=subprocess.check_output(['xcrun','vtool','-show-build',str(binary)],text=True)
    assert re.search(r'platform\s+'+macho_platform+r'\b',output),output
    fileout=subprocess.check_output(['file',str(binary)],text=True)
    assert 'arm64' in fileout,fileout
    manifest.append({'bundle':str(bundle.relative_to(archive)),'platform':platform,'binary':binary.name,'file':fileout.strip(),'vtool':output})
result={'source_commit':'2e5c976b4345087c85855902b86463d375dd6af2','archive':str(archive),
        'signed':False,'uploaded':False,'verified_bundles':manifest}
(root/'manifest.json').write_text(json.dumps(result,indent=2)+'\n')
print(json.dumps(result))
'''


def tick():
    STATE.mkdir(parents=True, exist_ok=True)
    lock = (STATE / "retry.lock").open("a")
    try:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except BlockingIOError:
        return
    status_path = STATE / "status.json"
    if status_path.exists() and json.loads(status_path.read_text()).get("status") in {"succeeded", "archive_failed", "verification_failed"}:
        return
    archive_completed = False
    try:
        # The worktree's .git points into Documents, inaccessible to OS cron.
        # Preparation verified branch ancestry and git get-tar-commit-id interactively.
        snapshot = STATE / "source.tar"
        metadata = json.loads((STATE / "source.json").read_text())
        assert metadata["source_commit"] == COMMIT
        assert hashlib.sha256(snapshot.read_bytes()).hexdigest() == metadata["sha256"]
        # Consult Tailscale before SSH; the initial interactive retry already timed out.
        tail = run(["/usr/local/bin/tailscale", "status", "--json"], capture_output=True, text=True)
        peers = json.loads(tail.stdout).get("Peer", {}).values()
        if not any("100.75.0.125" in p.get("TailscaleIPs", []) and p.get("Online") for p in peers):
            save("waiting_macbook_offline")
            return
        connection = subprocess.run(SSH + ["true"], capture_output=True, text=True, timeout=25)
        if connection.returncode:
            save("waiting_ssh_unreachable", exit_code=connection.returncode, error=connection.stderr.strip())
            return
        preflight = subprocess.run(SSH + ["if pgrep -x xcodebuild >/dev/null; then exit 75; fi; /usr/bin/python3 -c 'import shutil,sys; sys.exit(0 if shutil.disk_usage(\"/tmp\").free >= 8*1024**3 else 75)'"], capture_output=True, text=True, timeout=30)
        if preflight.returncode:
            save("waiting_remote", exit_code=preflight.returncode, error=preflight.stderr.strip())
            return
        save("preparing_remote")
        # Exact committed source, no secrets, rsync --delete, checkout, or push.
        with snapshot.open("rb") as source:
            run(SSH + ["mkdir -p " + shlex.quote(REMOTE) + "; cd " + shlex.quote(REMOTE) + " && tar -xf -"], stdin=source, timeout=180)
        # Retry cannot overlap: the local lock is held through the entire SSH archive.
        save("archiving")
        with (STATE / "remote-run.log").open("a") as log:
            result = subprocess.run(SSH + ["/usr/bin/python3 -"], input=REMOTE_BUILD, text=True,
                                    stdout=log, stderr=subprocess.STDOUT, timeout=2700)
        for name in ["archive.log", "manifest.json"]:
            subprocess.run(["/usr/bin/scp", "-q", "-o", "BatchMode=yes", "-o", "ConnectTimeout=8",
                            HOST + ":" + REMOTE + "/" + name, str(STATE / name)], timeout=180, check=False)
        if result.returncode:
            save("waiting_remote" if result.returncode in {75, 255} else "archive_failed", exit_code=result.returncode)
            return
        archive_completed = True
        manifest = json.loads((STATE / "manifest.json").read_text())
        assert manifest["source_commit"] == COMMIT and len(manifest["verified_bundles"]) == 4
        # Read back the exact artifact on the build host before success.
        run(SSH + ["test -s " + REMOTE + "/ARCA.xcarchive/Products/Applications/ARCA.app/ARCA"])
        artifact = None
        size = int(run(SSH + ["du -sk " + REMOTE + "/ARCA.xcarchive"], capture_output=True, text=True).stdout.split()[0]) * 1024
        if shutil.disk_usage(STATE).free > size + 1024**3:
            path = STATE / "ARCA.xcarchive.tar.gz"
            with path.open("wb") as out:
                run(SSH + ["cd " + REMOTE + " && tar -czf - ARCA.xcarchive"], stdout=out, timeout=600)
            with tarfile.open(path) as bundle:
                assert "ARCA.xcarchive/Products/Applications/ARCA.app/ARCA" in bundle.getnames()
            digest = hashlib.sha256()
            with path.open("rb") as source_file:
                for block in iter(lambda: source_file.read(1024**2), b""): digest.update(block)
            artifact = {"path": str(path), "sha256": digest.hexdigest()}
        save("succeeded", archive=manifest["archive"], archive_bytes=size, local_artifact=artifact,
             signed=False, uploaded=False, verified_bundles=manifest["verified_bundles"])
    except Exception as exc:
        save("verification_failed" if archive_completed else "retry_error", error=str(exc))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--tick", action="store_true")
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args()
    if args.self_test:
        assert next_tick(dt.datetime.fromisoformat("2026-11-03T20:00:00+09:00")) == "2026-11-03T20:10:00+09:00"
        assert next_tick(dt.datetime.fromisoformat("2026-11-03T20:59:59+09:00")) == "2026-11-03T21:00:00+09:00"
        compile(REMOTE_BUILD, "remote-build", "exec")
        live_state = STATE
        with tempfile.TemporaryDirectory(prefix="arca-retry-test-") as test_root:
            STATE = Path(test_root)
            (STATE / "source.tar").write_bytes(b"test-only invalid snapshot")
            (STATE / "source.json").write_text(json.dumps({"source_commit": COMMIT, "sha256": "wrong"}))
            with patch("subprocess.run", side_effect=AssertionError("network/process forbidden in tamper test")):
                tick()
            assert json.loads((STATE / "status.json").read_text())["status"] == "retry_error"
            digest = hashlib.sha256((STATE / "source.tar").read_bytes()).hexdigest()
            (STATE / "source.json").write_text(json.dumps({"source_commit": COMMIT, "sha256": digest}))
            with patch("subprocess.run", return_value=subprocess.CompletedProcess([], 0, '{"Peer":{}}', '')):
                tick()
            assert json.loads((STATE / "status.json").read_text())["status"] == "waiting_macbook_offline"
            before = (STATE / "status.json").read_bytes()
            with (STATE / "retry.lock").open("a") as test_lock:
                fcntl.flock(test_lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
                tick()
                assert before == (STATE / "status.json").read_bytes()
        STATE = live_state
        print("PASS: tick boundaries, remote syntax, tamper guard, mocked offline path, overlap lock (workflow tests only; not an iOS build)")
    elif args.tick:
        tick()
    else:
        parser.print_help()
