from pathlib import Path
import plistlib, shutil
root = Path('gpui-min/target')
bin_ = root/'aarch64-apple-darwin/release/arca-research-gpui'
bundle = root/'bundle/ArcaResearchGPUI.app'
(bundle/'Contents/MacOS').mkdir(parents=True,exist_ok=True)
shutil.copy2(bin_,bundle/'Contents/MacOS/arca-research-gpui')
(bundle/'Contents/Info.plist').write_bytes(plistlib.dumps({'CFBundleDisplayName':'ArcaResearchGPUI','CFBundleExecutable':'arca-research-gpui','CFBundleIdentifier':'com.arca.research.gpuimin','CFBundleName':'ArcaResearchGPUI','CFBundlePackageType':'APPL','CFBundleVersion':'1'}))
