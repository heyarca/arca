#!/usr/bin/env python3
"""ARCA iOS autoship — Mac mini driver (no agents). Run from cron every 30 min.

Watches the TestFlight source branch. When its apps/arca tree changes since the
last upload, ships it: git archive -> MacBook -> build.sh (archive + upload) ->
ASC: wait VALID, add to the public group, submit beta review. The internal group
has hasAccessToAllBuilds=true, so Min's phone gets every build without a click.
Silent unless two attempts in a row fail (then one Telegram line to Min).
State: ~/.hermes/profiles/arca/autoship/state.json
"""
import datetime as dt, fcntl, json, os, subprocess, sys, time, urllib.parse, urllib.request
from pathlib import Path

HOME = Path.home()
BASE = HOME / '.hermes/profiles/arca/autoship'
STATE = BASE / 'state.json'
LOG = BASE / 'autoship.log'
MIRROR = BASE / 'arca.git'
REPO = 'https://github.com/METHEZONE/arca.git'
BRANCH = os.environ.get('ARCA_AUTOSHIP_BRANCH', 'METHEZONE/mac-sync')
HOST = 'macbook'
REMOTE = '/tmp/arca-autoship'
APP_ID = '6789075592'
PUBLIC_GROUP = '7cd425fd-4a0b-48b2-9a1a-e85be88c1f77'
CHAT_ID = '7837806733'
SSH = ['/usr/bin/ssh', '-o', 'BatchMode=yes', '-o', 'ConnectTimeout=8', '-o', 'ServerAliveInterval=30', HOST]
GIT = ['/usr/bin/git', '-c', 'credential.helper=', '-c', 'credential.helper=!/opt/homebrew/bin/gh auth git-credential']
WHATS_NEW = '최신 ARCA 빌드예요. 써보고 이상한 점 있으면 알려주세요.'

sys.path.insert(0, str(HOME / '.hermes/profiles/arca/scripts'))


def now():
    return dt.datetime.now().astimezone()


def log(msg):
    with LOG.open('a') as f:
        f.write(f'{now().isoformat(timespec="seconds")} {msg}\n')


def load():
    return json.loads(STATE.read_text()) if STATE.exists() else {'fail_count': 0}


def save(s):
    s['updated_at'] = now().isoformat(timespec='seconds')
    tmp = STATE.with_suffix('.tmp'); tmp.write_text(json.dumps(s, indent=2, ensure_ascii=False) + '\n'); tmp.replace(STATE)


def telegram(text):
    tok = None
    for line in (HOME / '.hermes/profiles/arca/.env').read_text().splitlines():
        if line.startswith('TELEGRAM_BOT_TOKEN='):
            tok = line.split('=', 1)[1].strip().strip('"\'')
    if not tok:
        log('telegram: no token'); return
    data = urllib.parse.urlencode({'chat_id': CHAT_ID, 'text': text[:800]}).encode()
    try:
        urllib.request.urlopen(f'https://api.telegram.org/bot{tok}/sendMessage', data, timeout=20).read()
        log('telegram sent')
    except Exception as e:
        log(f'telegram failed {type(e).__name__}')


def fail(s, why):
    s['fail_count'] = s.get('fail_count', 0) + 1
    s['last_error'] = why
    log(f'FAIL #{s["fail_count"]}: {why}')
    if s['fail_count'] == 2 or (s['fail_count'] > 2 and s['fail_count'] % 12 == 0):
        telegram(f'ARCA 아이폰 자동 배포가 {s["fail_count"]}번 연속 실패했어. 이유: {why[:300]}')
    save(s)


def git(*args, **kw):
    return subprocess.run(GIT + list(args), capture_output=True, text=True, timeout=kw.pop('timeout', 180), **kw)


def asc_distribute(s):
    """Finish a pending upload: VALID -> public group + beta review. Returns True when done."""
    import asc
    p = s['pending']
    since = dt.datetime.fromisoformat(p['uploaded_at']) - dt.timedelta(minutes=90)
    code, j = asc.call('GET', f'/v1/builds?filter[app]={APP_ID}&sort=-uploadedDate&limit=5'
                              '&fields[builds]=version,uploadedDate,processingState')
    if code != 200:
        log(f'asc builds {code}'); return False
    cand = [b for b in j['data'] if dt.datetime.fromisoformat(b['attributes']['uploadedDate']) >= since
            and b['attributes']['version'] not in s.get('distributed_versions', [])]
    if not cand:
        if now() - dt.datetime.fromisoformat(p['uploaded_at']) > dt.timedelta(hours=3):
            fail(s, 'upload succeeded but no new build appeared in App Store Connect after 3h'); s.pop('pending'); save(s)
        return False
    b = cand[0]; bid = b['id']; ver = b['attributes']['version']; state = b['attributes']['processingState']
    p.update(build_id=bid, version=ver, processing=state)
    if state == 'PROCESSING':
        save(s); return False
    if state != 'VALID':
        fail(s, f'build {ver} processing {state}'); s.pop('pending'); save(s); return False
    asc.call('PATCH', f'/v1/builds/{bid}', {'data': {'type': 'builds', 'id': bid,
             'attributes': {'usesNonExemptEncryption': False}}})
    code, loc = asc.call('GET', f'/v1/builds/{bid}/betaBuildLocalizations')
    for l in (loc or {}).get('data', []):
        asc.call('PATCH', f'/v1/betaBuildLocalizations/{l["id"]}', {'data': {'type': 'betaBuildLocalizations',
                 'id': l['id'], 'attributes': {'whatsNew': p.get('whats_new') or WHATS_NEW}}})
    if not (loc or {}).get('data'):
        asc.call('POST', '/v1/betaBuildLocalizations', {'data': {'type': 'betaBuildLocalizations',
                 'attributes': {'locale': 'ko', 'whatsNew': p.get('whats_new') or WHATS_NEW},
                 'relationships': {'build': {'data': {'type': 'builds', 'id': bid}}}}})
    g, _ = asc.call('POST', f'/v1/betaGroups/{PUBLIC_GROUP}/relationships/builds',
                    {'data': [{'type': 'builds', 'id': bid}]})
    r, rj = asc.call('POST', '/v1/betaAppReviewSubmissions',
                     {'data': {'type': 'betaAppReviewSubmissions',
                               'relationships': {'build': {'data': {'type': 'builds', 'id': bid}}}}})
    log(f'distributed build {ver} ({bid}) public-group={g} review={r}')
    s.setdefault('distributed_versions', []).append(ver)
    s['distributed_versions'] = s['distributed_versions'][-20:]
    s['last_distributed'] = {'version': ver, 'build_id': bid, 'sha': p['sha'],
                             'public_group_http': g, 'beta_review_http': r, 'at': now().isoformat(timespec='seconds')}
    s.pop('pending'); s['fail_count'] = 0; s.pop('last_error', None); save(s)
    return True


def main():
    BASE.mkdir(parents=True, exist_ok=True)
    lock = open(BASE / 'driver.lock', 'a')
    try:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except BlockingIOError:
        return
    s = load()
    force = '--force' in sys.argv
    if s.get('pending'):
        asc_distribute(s)
        return
    r = git('ls-remote', REPO, f'refs/heads/{BRANCH}', timeout=60)
    if r.returncode or not r.stdout.strip():
        log(f'ls-remote failed rc={r.returncode} {r.stderr.strip()[:200]}')
        return  # network blip is not a build failure
    sha = r.stdout.split()[0]
    if not MIRROR.exists():
        git('clone', '--bare', '--filter=blob:none', REPO, str(MIRROR), timeout=900)
    f = git('-C', str(MIRROR), 'fetch', '-q', 'origin', f'+refs/heads/{BRANCH}:refs/heads/{BRANCH}', timeout=600)
    if f.returncode:
        log(f'fetch failed {f.stderr.strip()[:200]}'); return
    # App content only: scripts/ and docs/ changes don't ship a new build.
    ls = git('-C', str(MIRROR), 'ls-tree', f'{sha}:apps/arca').stdout.splitlines()
    import hashlib
    tree = hashlib.sha1('\n'.join(l for l in ls if l.split('\t')[-1] not in ('scripts', 'docs')).encode()).hexdigest() if ls else ''
    if not force and tree and tree == s.get('last_uploaded_tree'):
        s['last_seen_sha'] = sha; s['last_checked_at'] = now().isoformat(timespec='seconds'); save(s)
        return
    if subprocess.run(SSH + ['true'], capture_output=True, timeout=30).returncode:
        log('macbook offline; waiting'); return
    src = f'{REMOTE}/src-{sha[:12]}'
    arch = subprocess.Popen(GIT + ['-C', str(MIRROR), 'archive', sha, 'apps/arca'], stdout=subprocess.PIPE)
    put = subprocess.run(SSH + [f'rm -rf {src} && mkdir -p {src} && tar -x -C {src}'], stdin=arch.stdout,
                         capture_output=True, timeout=600)
    arch.wait()
    if put.returncode or arch.returncode:
        fail(s, f'copy source to MacBook failed: {put.stderr.decode()[:200]}'); return
    subprocess.run(['/usr/bin/scp', '-q', '-o', 'BatchMode=yes', str(Path(__file__).with_name('build.sh')),
                    f'{HOST}:{REMOTE}/build.sh'], timeout=60)
    log(f'building {sha[:12]} tree {tree[:12]}')
    started = now()
    b = subprocess.run(SSH + [f'/bin/bash {REMOTE}/build.sh {sha[:12]} {src}'], capture_output=True, text=True,
                       timeout=3600)
    out = (b.stdout + b.stderr).strip()
    log(f'build rc={b.returncode}: {out[-300:]}')
    if b.returncode == 75:
        return
    if b.returncode != 0:
        fail(s, out[-300:] or f'build.sh rc={b.returncode}'); return
    msg = git('-C', str(MIRROR), 'log', '-1', '--format=%B', sha).stdout
    wn = next((l.split(':', 1)[1].strip() for l in msg.splitlines() if l.lower().startswith('testflight:')), None)
    s.update(last_uploaded_sha=sha, last_uploaded_tree=tree, last_seen_sha=sha,
             pending={'sha': sha, 'uploaded_at': started.isoformat(timespec='seconds'), 'whats_new': wn},
             fail_count=0)
    s.pop('last_error', None); save(s)
    for _ in range(40):  # usually VALID in 5-20 min; else the next tick finishes it
        time.sleep(60)
        if asc_distribute(s):
            break


if __name__ == '__main__':
    try:
        main()
    except Exception as e:
        s = load(); fail(s, f'{type(e).__name__}: {e}')
