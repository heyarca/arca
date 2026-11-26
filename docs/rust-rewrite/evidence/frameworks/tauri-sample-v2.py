import ctypes, datetime, pathlib, re, subprocess, time
app = next(pathlib.Path('tauri-min').glob('target/*/release/bundle/macos/*.app')).resolve()
exe = str(app / 'Contents' / 'MacOS' / 'app')
work = pathlib.Path.cwd()
lib = ctypes.CDLL('/usr/lib/libproc.dylib', use_errno=True)
lib.proc_pidinfo.argtypes = [ctypes.c_int, ctypes.c_int, ctypes.c_uint64, ctypes.c_void_p, ctypes.c_int]
lib.proc_pidinfo.restype = ctypes.c_int

def run(cmd):
    p = subprocess.run(cmd,text=True,stdout=subprocess.PIPE,stderr=subprocess.STDOUT)
    print('Command',cmd,'exit',p.returncode, '\n'+p.stdout,flush=True)
    return p

def coalition(pid):
    vec = (ctypes.c_uint64 * 32)()
    ctypes.set_errno(0)
    n = lib.proc_pidinfo(pid, 20, 0, vec, ctypes.sizeof(vec))
    return tuple(vec[:n//8]) if n >= 16 and n % 8 == 0 else f'not available: ret={n} errno={ctypes.get_errno()}'

def snap(name):
    print('Snapshot',name,datetime.datetime.now(datetime.timezone.utc).isoformat(),flush=True)
    out = subprocess.check_output(['/bin/ps','-axww','-o','pid=,ppid=,rss=,comm='],text=True)
    procs = {}
    for line in out.splitlines():
        split = line.strip().split(None,3)
        if len(split)!=4: continue
        pid, ppid, rss, command = split
        if command == exe or 'com.apple.WebKit' in command:
            procs[int(pid)] = (int(ppid),int(rss),command,coalition(int(pid)))
            print(pid,procs[int(pid)],flush=True)
    return procs

run(['/usr/bin/du','-sk',str(app)])
run(['/usr/bin/file',exe])
zip_path=work/'ArcaResearch.zip'
run(['/usr/bin/ditto','-c','-k','--keepParent',str(app),str(zip_path)])
run(['/usr/bin/stat','-f','%z',str(zip_path)])
prev = snap('before')
assert not any(data[2] == exe for data in prev.values())
start = time.monotonic()
run(['/usr/bin/open','-n','-a',str(app)])
time.sleep(60) # Fixed idle-settling interval in the measurement, not a completion wait.
try:
    post = snap('after idle')
    host = next(pid for pid, data in post.items() if data[2] == exe)
    by_lifetime = sorted(set(post)-set(prev))
    host_coal = post[host][3]
    by_coalition = [pid for pid,data in post.items() if isinstance(host_coal,tuple) and host_coal[0] and isinstance(data[3],tuple) and data[3][0]==host_coal[0]]
    selected = by_coalition if len(by_coalition) > 1 else by_lifetime
    print('Settling time s:',time.monotonic()-start,'Candidates from new PIDs:',by_lifetime,'by resource coalition:',by_coalition,'selected:',selected,'RSS KiB:',sum(post[pid][1] for pid in selected),flush=True)
    run(['/usr/bin/footprint','--noCategories','--format','bytes',*map(str,selected)])
finally:
    for pid,data in snap('pre cleanup').items():
        if data[2] == exe: run(['/bin/kill','-TERM',str(pid)])

time.sleep(5) # Allow the owned test app's XPC services to exit.
done = snap('after test app exit')
print('Selected helpers still alive:', sorted(set(selected)&set(done)), flush=True)
