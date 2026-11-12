#!/usr/bin/env python3
"""Regenerate/test exact brand rasters; compile and render actual patched glyph.
Requires existing Pillow and Xcode, no simulator/download. iOS object is NOT an app.
"""
from pathlib import Path
import argparse, json, subprocess, re
from PIL import Image

ROOT = Path(__file__).resolve().parents[1]
BASE = '4ddd386d6cb8b115fe1d678c3bf5cd9b06f15456'
p = argparse.ArgumentParser()
p.add_argument('--out', type=Path, default=Path('/tmp/arca-icon-evidence'))
p.add_argument('--generate', action='store_true')
a = p.parse_args(); a.out.mkdir(parents=True, exist_ok=True)
root_view = (ROOT/'ArcaVoice/App/RootView.swift').read_text()
activity = (ROOT/'ArcaVoiceWidgets/RecordingLiveActivity.swift').read_text()
source = Image.open(ROOT/'docs/icon-fix/WidgetPet-source.png').convert('RGBA')
assert source.getpixel((0,0))[3] == 0
assert source.getpixel((source.width-1,source.height-1))[3] == 0
for scale in (1,2,3):
    n=24*scale; margin=2*scale
    resized=source.copy(); resized.thumbnail((n-2*margin,n-2*margin),Image.Resampling.LANCZOS)
    expected=Image.new('RGBA',(n,n)); expected.alpha_composite(resized,((n-resized.width)//2,(n-resized.height)//2))
    path=ROOT/f'ArcaVoice/Assets.xcassets/TabHome.imageset/TabHome-{scale}x.png'
    if a.generate: expected.save(path,optimize=True)
    actual=Image.open(path).convert('RGBA')
    assert actual.size==(n,n) and actual.tobytes() == expected.tobytes(), path
    assert actual.getchannel('A').getbbox()[0]>=margin
    assert actual.getpixel((0,0))[3]==0
    # Selected asset's bright eye pixels survive, not the eyeless PetBody sprite.
    assert sum(1 for r,g,b,alpha in actual.getdata() if r>210 and g>180 and b>140 and alpha>150)>2
catalog=json.loads((ROOT/'ArcaVoice/Assets.xcassets/TabHome.imageset/Contents.json').read_text())
assert catalog['properties']['template-rendering-intent'] == 'original'
widget_catalog=json.loads((ROOT/'ArcaVoiceWidgets/Assets.xcassets/WidgetPet.imageset/Contents.json').read_text())
assert widget_catalog['properties']['template-rendering-intent'] == 'original'
assert [(i['filename'],i['scale']) for i in catalog['images']]==[(f'TabHome-{s}x.png',f'{s}x') for s in (1,2,3)]
tabs = re.findall(r'Tab\(value: ArcaPhoneTab\.(\w+)\)', root_view)
assert tabs == ['chat', 'library', 'actions', 'profile'], tabs
assert 'image: "TabProfile"' in root_view
components = (ROOT/'ArcaVoice/DesignSystem/ArcaCraftComponents.swift').read_text()
assert 'ArcaPetFrame(size: 30' in components
assert '.renderingMode(.template)' in components
assert 'Image("WidgetPet")\n            .renderingMode(.original)' in activity
compact=activity.split('} compactTrailing: {',1)[1].split('} minimal: {',1)[0]
assert 'Pose.symbol(' not in compact and 'Text(context.state.startedAt, style: .timer)' in compact
assert activity.count('Button(intent: ArcaToggleRecordingIntent())') == 4
assert 'context.state.isPaused' in activity

def glyph(text):
    return text.split('private struct CompanionGlyph: View {',1)[1].split("/// The island's resting",1)[0]
current='struct CompanionGlyph: View {'+glyph(activity)
assert '.overlay(' not in current and 'scaleEffect(pose == nil ? 1 : 0.84)' in current
old=subprocess.check_output(['git','show',f'{BASE}:apps/arca/ArcaVoiceWidgets/RecordingLiveActivity.swift'],cwd=ROOT,text=True)
legacy='struct LegacyGlyph: View {'+glyph(old)
# Extraction preserves the actual old/new view bodies. Adapt only bundle lookup.
adapt=lambda t:t.replace('Image("WidgetPet")','Image(nsImage: NSImage(contentsOf: AssetImages.root.appending(path: "docs/icon-fix/WidgetPet-source.png"))!)')
pose=old.split('enum Pose {',1)[1].split('private extension RecordingActivityAttributes',1)[0]
pose='enum Pose {'+pose
# Caption localization is unrelated to the tested glyph; keep exact symbol switch.
pose='enum Pose {\n    static func symbol(_ pose: String?) -> String {'+pose.split('static func symbol(_ pose: String?) -> String {',1)[1]
mac='import SwiftUI\nimport AppKit\n@MainActor enum AssetImages { static var root = URL(fileURLWithPath:"/") }\n'+adapt(current)+adapt(legacy)+pose
(a.out/'generated-glyphs.swift').write_text(mac)
subprocess.run(['xcrun','swiftc','-parse-as-library','-swift-version','6',str(a.out/'generated-glyphs.swift'),str(ROOT/'scripts/render-icon-evidence.swift'),'-o',str(a.out/'render-icons')],check=True)
subprocess.run([str(a.out/'render-icons'),str(ROOT),str(a.out)],check=True)
# Real iOS ARM64 compilation of unchanged extracted production glyph body + labels.
def label(section):
    block = root_view.split(f'Tab(value: ArcaPhoneTab.{section})', 1)[1]
    return block.split('} label: {', 1)[1].split(' }', 1)[0]
ios='import SwiftUI\nfunc L(_ ko:String,_ en:String)->String { en }\n'+current
for section in ('chat', 'library', 'actions', 'profile'):
    ios += '\nstruct '+section.title()+'LabelProbe: View { var body: some View { '+label(section)+'\n} }\n'
(a.out/'ios-icon-components.swift').write_text(ios)
sdk=subprocess.check_output(['xcrun','--sdk','iphoneos','--show-sdk-path'],text=True).strip()
subprocess.run(['xcrun','swiftc','-swift-version','6','-parse-as-library','-target','arm64-apple-ios26.0','-sdk',sdk,'-c',str(a.out/'ios-icon-components.swift'),'-o',str(a.out/'ios-icon-components.o')],check=True)
for size in (18,22,34,44):
    for pose in ('idle','code','music','sleep','stretch'):
        image=Image.open(a.out/f'bounds-{size}-{pose}.png').convert('RGBA')
        alpha=image.getchannel('A'); bbox=alpha.point(lambda x:255 if x>8 else 0).getbbox()
        assert bbox and bbox[0]>=30 and bbox[1]>=30 and bbox[2]<=(10+size)*3 and bbox[3]<=(10+size)*3,(size,pose,bbox)
baseline=Image.open(a.out/'baseline-overflow-22-code.png').convert('RGBA').getchannel('A').point(lambda x:255 if x>8 else 0).getbbox()
assert baseline and (baseline[0]<30 or baseline[1]<30 or baseline[2]>96 or baseline[3]>96), ('baseline must reproduce known badge overflow',baseline)
report={'baseline_overflow_reproduced':True,'asset_scales':3,'bounds_snapshots':20,'native_render':'PASS','iOS_arm64_component_compile':'PASS','record_timer_stop_pause_source_guards':'PASS','full_iOS_app_build':'NOT VERIFIED; separate xcodebuild gate required','native_png':str(a.out/'before-after-native.png'),'iOS_object':str(a.out/'ios-icon-components.o')}
(a.out/'report.json').write_text(json.dumps(report,indent=2)+'\n')
print('PASS: 3 exact original-art RGBA tab rasters, white eyes, transparent padding')
print('PASS: 20 native glyph bounds snapshots, actual source before/after, iOS ARM64 object')
print(json.dumps(report,indent=2))
