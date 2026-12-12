#!/usr/bin/env python3
"""Validate the shared registry, generated font, deployed references and font geometry."""
import hashlib
import json
from pathlib import Path
import re
import subprocess
import tempfile
import xml.etree.ElementTree as ET
import cairo
from fontTools.ttLib import TTFont
from fontTools.pens.cairoPen import CairoPen

root=Path(__file__).resolve().parents[2]
source=root/'assets/icons/lucide'
m=json.loads((source/'manifest.json').read_text())
font=TTFont(root/'.config/arch/fonts/archlucide.ttf')
assert font.getBestCmap()=={point:name for name,point in m['codepoints'].items()}
assert font['name'].getDebugName(1)=='Arch Lucide'
assert all(point>=0x100000 for point in font.getBestCmap())
assert all(width==600 for width,_ in font['hmtx'].metrics.values())
for table in ['semantic','nativeAliases','legacyGlyphs','greeter']:
    assert set(m[table].values())<=set(m['codepoints']),table
assert set(m['sourceHashes'])=={p.name for p in source.glob('*.svg')}
for filename,sha in m['sourceHashes'].items():
    p=source/filename;assert hashlib.sha256(p.read_bytes()).hexdigest()==sha
    xml=ET.fromstring(p.read_text())
    assert xml.attrib['viewBox']=='0 0 24 24'
    assert xml.attrib['stroke-width']=='2' and xml.attrib['stroke-linecap']=='round' and xml.attrib['stroke-linejoin']=='round'
    assert xml.attrib['fill']=='none'
    alias=root/'assets/icons/hicolor/scalable/actions'/('arch-lucide-'+p.stem+'-symbolic.svg')
    assert alias.is_file() and not alias.is_symlink()
    assert 'Generated from lucide/'+p.name in alias.read_text()
for p in (root/'.config').rglob('*.css'):
    for name in re.findall(r'arch-lucide-([a-z0-9-]+)-symbolic.svg',p.read_text()):
        assert name in m['codepoints'],(p,name)
# Compare TrueType curves/holes with independently rendered official SVG strokes.
# Font bearings center a full-em icon on the existing 600-unit mono cell.
output=Path('/tmp/arch-icons-font-validation');output.mkdir(exist_ok=True)
glyphs=font.getGlyphSet();errors={}
with tempfile.TemporaryDirectory(prefix='arch-font-reference-') as temporary:
    for name in m['codepoints']:
        path=Path(temporary)/(name+'.svg')
        path.write_text((source/(name+'.svg')).read_text().replace('currentColor','#ffffff'))
        png=Path(temporary)/(name+'.png')
        subprocess.run(['rsvg-convert','-w','192','-h','192','-b','black','-o',str(png),str(path)],check=True)
        reference=cairo.ImageSurface.create_from_png(str(png))
        symbolic=Path(temporary)/(name+'-symbolic.svg')
        symbolic.write_text((root/'assets/icons/hicolor/scalable/actions'/('arch-lucide-'+name+'-symbolic.svg')).read_text().replace('#2e3436','#ffffff'))
        symbolic_png=Path(temporary)/(name+'-symbolic.png')
        subprocess.run(['rsvg-convert','-w','192','-h','192','-b','black','-o',str(symbolic_png),str(symbolic)],check=True)
        symbolic_image=cairo.ImageSurface.create_from_png(str(symbolic_png));symbolic_image.flush()
        reference.flush();pixels=symbolic_image.get_data();expected=reference.get_data()
        delta=ink=0
        for yy in range(192):
            for xx in range(192):
                offset=yy*reference.get_stride()+xx*4
                delta+=abs(pixels[offset]-expected[offset]);ink+=expected[offset]
        assert delta/max(ink,1)<.035,(name,'GTK symbolic contour mismatch')
        actual=cairo.ImageSurface(cairo.FORMAT_RGB24,192,192)
        ctx=cairo.Context(actual);ctx.set_source_rgb(0,0,0);ctx.paint()
        ctx.set_source_rgb(1,1,1);ctx.scale(192/1000,-192/1000);ctx.translate(200,-800)
        glyphs[name].draw(CairoPen(glyphs,ctx));ctx.fill()
        actual.flush();reference.flush();a=actual.get_data();b=reference.get_data()
        error=ink=0
        for y in range(192):
            for x in range(192):
                av=a[y*actual.get_stride()+x*4];bv=b[y*reference.get_stride()+x*4]
                error+=abs(av-bv);ink+=bv
        errors[name]=error/max(1,ink)
        assert errors[name]<.035,(name,errors[name])
        actual.write_to_png(str(output/(name+'.png')))
print('PASS:',len(m['codepoints']),'canonical SVGs, font glyphs, symbolic aliases and color-independent shapes')
print('Worst SVG/font pixel error per ink:',round(max(errors.values()),4))
print('Preserved: ASCII/text glyphs are absent from the icon-only font')
