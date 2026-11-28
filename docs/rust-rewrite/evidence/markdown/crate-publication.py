import json
from urllib.request import urlopen

versions = {"markdown": "1.0.0", "comrak": "1.2.0", "pulldown-cmark": "0.13.6"}
for name, wanted in versions.items():
    url = f"https://index.crates.io/{name[:2]}/{name[2:4]}/{name}"
    with urlopen(url) as response:
        rows = (json.loads(line) for line in response)
        pinned = next(row for row in rows if row["vers"] == wanted)
    print(name, pinned["vers"], pinned["pubtime"], "yanked:", pinned["yanked"])
