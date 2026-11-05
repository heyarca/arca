#!/usr/bin/env python3
"""Render platform icons from the same jelly body and eye geometry as ArcaPet.

Requires Pillow. iOS/watch artwork stays opaque and unmasked; macOS gets its
own transparent, inset rounded tile rather than reusing the iOS master.
"""
from pathlib import Path
import json
import math
import re
from PIL import Image, ImageDraw, ImageFilter

ROOT = Path(__file__).resolve().parents[1]
ASSETS = ROOT / 'ArcaVoice/Assets.xcassets'
OUTPUT = ASSETS / 'AppIcon.appiconset'
SCALE = 2
N = 1024 * SCALE

# Read the live renderer's selected appearance so static assets cannot keep old eyes.
renderer = (ROOT / 'ArcaVoice/DesignSystem/ArcaPet.swift').read_text()
EYE_SPREAD = float(re.search(r'static var eyeSpread: Double = ([-\d.]+)', renderer)[1])
EYE_SCALE = float(re.search(r'static var eyeScale: Double = ([\d.]+)', renderer)[1])


def character(glyph_width=0.46):
    pet = Image.open(ASSETS / 'PetBody.imageset/PetBody.png').convert('RGBA')
    pet = pet.resize((640 * SCALE, 640 * SCALE), Image.Resampling.LANCZOS)
    eyes = Image.new('RGBA', pet.size)
    draw = ImageDraw.Draw(eyes)
    # Same socket centers, baby-face spacing and warm capsule eyes as ArcaPet.
    width = (0.169 + 0.212) / 2 * 640
    height = (0.106 + 0.120) / 2 * 640
    for x, y, w, h, side in [(0.133, 0.566, 0.169, 0.106, -1),
                              (0.482, 0.574, 0.212, 0.120, 1)]:
        cx = (x + w / 2) * 640 + side * width * EYE_SPREAD
        cy = (y + h / 2) * 640 + height * 0.18
        ew, eh = width * glyph_width * EYE_SCALE, width * glyph_width * EYE_SCALE * 1.5
        box = tuple(v * SCALE for v in (cx-ew/2, cy-eh/2, cx+ew/2, cy+eh/2))
        draw.rounded_rectangle(box, radius=ew/2*SCALE, fill=(255, 248, 230, 255))
    glow = eyes.filter(ImageFilter.GaussianBlur(5 * SCALE))
    pet = Image.alpha_composite(pet, glow)
    pet = Image.alpha_composite(pet, eyes)
    return pet.crop(pet.getbbox())


def master(mac=False):
    # Quiet warm-black tile; the orange animal is the recognizable silhouette.
    bg = Image.new('RGBA', (N, N))
    pixels = []
    for y in range(1024):
        for x in range(1024):
            g = math.exp(-(((x-510)/420)**2 + ((y-640)/370)**2)*2)
            pixels.append((int(17+24*g), int(15+7*g), int(14+1*g), 255))
    small = Image.new('RGBA', (1024, 1024)); small.putdata(pixels)
    bg = small.resize((N, N), Image.Resampling.BICUBIC)
    pet = character()
    maxsize = (740 if mac else 820) * SCALE
    ratio = maxsize / max(pet.size)
    pet = pet.resize(tuple(round(v * ratio) for v in pet.size), Image.Resampling.LANCZOS)
    x, y = (N-pet.width)//2, (N-pet.height)//2 - 12*SCALE
    shadow = Image.new('RGBA', (N, N))
    ImageDraw.Draw(shadow).ellipse((x+65*SCALE, y+pet.height-28*SCALE,
                                   x+pet.width-40*SCALE, y+pet.height+22*SCALE), fill=(0,0,0,185))
    bg = Image.alpha_composite(bg, shadow.filter(ImageFilter.GaussianBlur(22*SCALE)))
    bg.alpha_composite(pet, (x, y))
    if mac:
        mask = Image.new('L', (N,N))
        ImageDraw.Draw(mask).rounded_rectangle((88*SCALE,88*SCALE,936*SCALE,936*SCALE), radius=188*SCALE, fill=255)
        bg.putalpha(mask)
    return bg.resize((1024,1024), Image.Resampling.LANCZOS)


def main():
    # Watch uses its own light renderer. Fail before emitting assets if it drifts.
    watch = (ROOT / 'ArcaVoiceWatch/FaceRecordView.swift').read_text()
    assert float(re.search(r'let eyeSpread: CGFloat = ([-\d.]+)', watch)[1]) == EYE_SPREAD
    assert float(re.search(r'let eyeScale: CGFloat = ([\d.]+)', watch)[1]) == EYE_SCALE
    ios, mac = master(), master(mac=True)
    character(glyph_width=0.58).save(ROOT / 'docs/icon-fix/WidgetPet-source.png')
    # Live Activity art must stay small (48pt @1-3x) or ActivityKit draws a gray box.
    __import__('subprocess').run([str(ROOT / 'scripts/make-widget-pet.sh')], check=True)
    ios.convert('RGB').save(OUTPUT / 'icon-1024.png')
    for size in (16,32,64,128,256,512,1024):
        mac.resize((size,size), Image.Resampling.LANCZOS).save(OUTPUT/f'icon-mac-{size}.png')
    ios.convert('RGB').save(ROOT/'ArcaVoiceWatch/Assets.xcassets/AppIcon.appiconset/icon-1024.png')
    contents = json.loads((OUTPUT/'Contents.json').read_text())
    for entry in contents['images']:
        if entry.get('idiom')=='mac' and entry['size']=='512x512' and entry['scale']=='2x':
            entry['filename']='icon-mac-1024.png'
    (OUTPUT/'Contents.json').write_text(json.dumps(contents,indent=2)+'\n')
    # Contact sheet for checking the actual small rasters, never enlarged artwork alone.
    sheet=Image.new('RGB',(1440,900),(232,229,225))
    for i,(name,im) in enumerate([('iPhone / TestFlight',ios),('Mac',mac)]):
        image=im.resize((600,600),Image.Resampling.LANCZOS)
        sheet.paste(image,(60+i*720,70),image)
        ImageDraw.Draw(sheet).text((60+i*720,30),name,fill=(30,25,20),font_size=26)
    for i,size in enumerate((16,32,64,128)):
        im=mac.resize((size,size),Image.Resampling.LANCZOS)
        sheet.paste(im,(80+i*150,740),im)
        ImageDraw.Draw(sheet).text((80+i*150,700),str(size),fill=(30,25,20),font_size=20)
    sheet.save('/tmp/arca-character-icons.png')


if __name__=='__main__': main()
