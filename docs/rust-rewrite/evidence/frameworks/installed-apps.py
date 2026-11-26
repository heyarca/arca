import pathlib, re, subprocess, datetime, plistlib
home = pathlib.Path.home()
paths = [pathlib.Path('/Applications')/f'{n}.app' for n in ['Slack','Notion','Cursor','Claude','ChatGPT']] + [home/'Applications/ARCA.app',home/'openpickle/target/macos/OpenPickle.app']
def run(cmd):
    p = subprocess.run(cmd,text=True,capture_output=True)
    return p.returncode, p.stdout, p.stderr
print('Sample UTC:', datetime.datetime.now(datetime.timezone.utc).isoformat(), flush=True)
_, psout, _ = run(['/bin/ps','-axww','-o','pid=,ppid=,rss=,comm='])
ps = []
for row in psout.splitlines():
    fields = row.strip().split(None,3)
    if len(fields)==4:
        pid, ppid, rss, exe = fields
        ps.append((int(pid),int(ppid),int(rss),exe))
for path in paths:
    print('\nBUNDLE',path,flush=True)
    if not path.is_dir():
        print('Missing'); continue
    info = plistlib.loads((path/'Contents/Info.plist').read_bytes())
    print('Version',info.get('CFBundleShortVersionString'), 'Build',info.get('CFBundleVersion'))
    print('du -sk:',run(['/usr/bin/du','-sk',str(path)]))
    rc, files, err = run(['/usr/bin/find',str(path),'-type','f','-print0'])
    print('find regular files:',rc, files.count('\0'),err)
    pids = {pid for pid, _, _, exe in ps if exe.startswith(str(path) + '/')}
    while True:
        expanded = pids | {pid for pid, ppid, _, _ in ps if ppid in pids}
        if expanded == pids: break
        pids = expanded
    for row in ps:
        if row[0] in pids: print('ps selected:',row)
    print('RSS KiB:',sum(rss for pid, _, rss, _ in ps if pid in pids) if pids else 'Not running')
    if pids: print('footprint:',run(['/usr/bin/footprint','--noCategories','--format','bytes',*map(str,sorted(pids))]))
