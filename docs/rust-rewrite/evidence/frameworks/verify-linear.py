"""Inspect only Linear's ZIP directory. No payload is downloaded or run."""
import struct
from urllib.request import Request, urlopen

URL = "https://releases.linear.app/Linear-1.32.8-universal-mac.zip"
SIZE = 225256427  # bytes, from the official latest-mac.yml at the snapshot

def span(start, end):
    req = Request(URL, headers={"Range": f"bytes={start}-{end}"})
    with urlopen(req, timeout=15) as res:
        assert res.status == 206 and res.headers["Content-Range"] == f"bytes {start}-{end}/{SIZE}"
        return res.read(end - start + 1)

eocd = span(SIZE - 22, SIZE - 1)
assert eocd[:4] == b"PK\x05\x06"
length, offset = struct.unpack_from("<II", eocd, 12)
assert 0 < length < 1_048_576
members = span(offset, offset + length - 1)
i = 0
while i < len(members):
    assert members[i:i+4] == b"PK\x01\x02"
    name, extra, comment = struct.unpack_from("<HHH", members, i+28)
    path = members[i+46:i+46+name].decode()
    if path.endswith(("Frameworks/Electron Framework.framework/Versions/A/Electron Framework", "/Resources/app.asar")):
        print(path)
    i += 46 + name + extra + comment
