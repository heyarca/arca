import ctypes, datetime, pathlib, re, subprocess, time
app = pathlib.Path('gpui-min/target/bundle/ArcaResearchGPUI.app').resolve()
exe = str(app / 'Contents' / 'MacOS' / 'arca-research-gpui')
work = pathlib.Path.cwd()
lib = ctypes.CDLL('/usr/lib/libproc.dylib', use_errno=True)
lib.proc_pidinfo.argtypes = [ctypes.c_int, ctypes.c_int, ctypes.c_uint64, ctypes.c_void_p, ctypes.c_int]
lib.proc_pidinfo.restype = ctypes.c_int

def run(cmd):
    p = subprocess.run(cmd,text=True,stdout=subprocess.PIPE,stderr=subprocess.STDOUT)
    print('Command',cmd,'exit',p.returncode, '\n'+p.stdout,flush=True)
    return p

def coalition(pid):
    vec = (ctypes.c_uint64 * 2)()
    ctypes.set_errno(0)
    n = lib.proc_pidinfo(pid, 20, 0, vec, ctypes.sizeof(vec))
    return tuple(vec) if n == ctypes.sizeof(vec) else f'not available: ret={n} errno={ctypes.get_errno()}'

def snap(name):
    print('Snapshot',name,datetime.datetime.now(datetime.timezone.utc).isoformat(),flush=True)
    out = subprocess.check_output(['/bin/ps','-axww','-o','pid=,ppid=,rss=,comm='],text=True)
    procs = {}
    for line in out.splitlines():
        split = line.strip().split(None,3)
        if len(split)!=4: continue
        pid, ppid, rss, command = split
        if command == exe:
            procs[int(pid)] = (int(ppid),int(rss),command,coalition(int(pid)))
            print(pid,procs[int(pid)],flush=True)
    return procs

run(['/usr/bin/du','-sk',str(app)])
run(['/usr/bin/file',exe])
zip_path=work/'ArcaResearchGPUI.zip'
run(['/usr/bin/ditto','-c','-k','--keepParent',str(app),str(zip_path)])
run(['/usr/bin/stat','-f','%z',str(zip_path)])
prev = snap('before')
assert not prev
start = time.monotonic()
run(['/usr/bin/open','-n','-a',str(app)])
time.sleep(60) # Fixed idle-settling interval.
try:
    post = snap('after idle')
    assert len(post) == 1
    print('Settling time s:',time.monotonic()-start,'RSS KiB:',sum(data[1] for data in post.values()),flush=True)
    run(['/usr/bin/footprint','--noCategories','--format','bytes',*map(str,post)])
finally:
    for pid in snap('pre cleanup'): run(['/bin/kill','-TERM',str(pid)])
