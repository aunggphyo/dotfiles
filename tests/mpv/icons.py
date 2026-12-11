#!/usr/bin/env python3
"""Opt-in visual comparison: SVG strokes (librsvg) vs actual ASS fills (libass).
Build-time tools only: Lua, ffmpeg, rsvg-convert, and Python Cairo, already on this desktop.
Writes a labelled reference/ASS contact sheet and checks every icon at reference sizes.
"""
import json
import os
from pathlib import Path
import subprocess
import tempfile
import cairo

root = Path(__file__).resolve().parents[2]
config = root / '.config/mpv'
names = ['volume', 'volume-1', 'volume-2', 'volume-x', 'rewind', 'play', 'pause',
         'fast-forward', 'captions', 'list-video', 'settings', 'maximize', 'minimize', 'ellipsis', 'check']
output = Path(os.environ.get('ARCH_ICON_VALIDATION_DIR', '/tmp/arch-icon-validation'))
output.mkdir(parents=True, exist_ok=True)

def run(*args):
    return subprocess.run(args, check=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE)

# A Lua-generated fixture calls the same bounded registry cache as the OSC.
with tempfile.TemporaryDirectory(prefix='arch-icons-') as directory:
    directory = Path(directory)
    for size in [16, 18, 20, 24, 192]:
        cell = max(32, size)
        width, height = cell * 5, cell * 3
        lua = 'local registry=dofile(' + json.dumps(str(config / 'arch-icons.lua')) + ')\n'
        lua += 'local names={' + ','.join(json.dumps(n) for n in names) + '}\n'
        lua += f'''for i,name in ipairs(names) do
    local x=((i-1)%5+0.5)*{cell}
    local y=(math.floor((i-1)/5)+0.5)*{cell}
    io.write(registry.path(name,x,y,{size}),'\\n')
end
'''
        fixture = directory / 'paths.lua'
        fixture.write_text(lua)
        paths = run('lua', str(fixture)).stdout.decode().splitlines()
        ass = f'''[Script Info]
ScriptType: v4.00+
PlayResX: {width}
PlayResY: {height}
[V4+ Styles]
Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding
Style: Default,Sans,12,&H00FFFFFF,&H00FFFFFF,&H00000000,&H00000000,0,0,0,0,100,100,0,0,1,0,0,7,0,0,0,1
[Events]
Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text
'''
        for path in paths:
            ass += 'Dialogue: 0,0:00:00.00,0:00:01.00,Default,,0,0,0,,{\\an7\\pos(0,0)\\p1}' + path + '\n'
        subtitle = directory / 'icons.ass'
        subtitle.write_text(ass)
        rendered = output / f'ass-{size}.png'
        run('ffmpeg', '-v', 'error', '-y', '-f', 'lavfi', '-i',
            f'color=c=black:s={width}x{height}:d=0.1', '-vf', 'ass=' + str(subtitle),
            '-frames:v', '1', str(rendered))
        actual = cairo.ImageSurface.create_from_png(str(rendered))
        reference = cairo.ImageSurface(cairo.FORMAT_RGB24, width, height)
        painter = cairo.Context(reference)
        painter.set_source_rgb(0, 0, 0)
        painter.paint()
        for i, name in enumerate(names):
            svg = directory / (name + '.svg')
            svg.write_text((root / 'assets/icons/lucide' / (name + '.svg')).read_text().replace('currentColor', '#ffffff'))
            png = directory / (name + '.png')
            run('rsvg-convert', '-w', str(size), '-h', str(size), '-o', str(png), str(svg))
            image = cairo.ImageSurface.create_from_png(str(png))
            x, y = i % 5 * cell + (cell - size) / 2, i // 5 * cell + (cell - size) / 2
            painter.set_source_surface(image, x, y)
            painter.paint()
        reference.write_to_png(str(output / f'svg-{size}.png'))
        actual.flush(); reference.flush()
        a, b = actual.get_data(), reference.get_data()
        for i, name in enumerate(names):
            x, y = i % 5 * cell, i // 5 * cell
            difference = ink = 0
            for yy in range(y, y + cell):
                for xx in range(x, x + cell):
                    av = a[yy * actual.get_stride() + xx * 4]
                    bv = b[yy * reference.get_stride() + xx * 4]
                    difference += abs(av - bv)
                    ink += bv
            error = difference / max(1, ink)
            # Independent rasterizers have different subpixel antialiasing.
            assert error < (0.20 if size < 32 else 0.06), (name, size, error)
            print(f'{name:14} {size:3}px error/ink={error:.3f}')

# Labelled pairs: exact upstream SVG on the left, generated ASS on the right.
svg = cairo.ImageSurface.create_from_png(str(output / 'svg-192.png'))
ass = cairo.ImageSurface.create_from_png(str(output / 'ass-192.png'))
sheet = cairo.ImageSurface(cairo.FORMAT_RGB24, 1200, 600)
ctx = cairo.Context(sheet)
ctx.set_source_rgb(.08, .08, .09); ctx.paint()
for i, name in enumerate(names):
    x, y = i % 5 * 240, i // 5 * 200
    ctx.set_source_rgb(.82, .82, .84)
    ctx.select_font_face('Sans'); ctx.set_font_size(14)
    ctx.move_to(x+10, y+22); ctx.show_text(name)
    ctx.set_font_size(10)
    for column, (label, image) in enumerate([('SVG', svg), ('ASS', ass)]):
        ctx.move_to(x+12+column*116, y+45); ctx.show_text(label)
        ctx.save()
        ctx.rectangle(x+8+column*116, y+58, 108, 108); ctx.clip()
        ctx.translate(x+8+column*116, y+58); ctx.scale(108/192, 108/192)
        ctx.set_source_surface(image, -(i%5)*192, -(i//5)*192); ctx.paint()
        ctx.restore()
sheet.write_to_png(str(output / 'comparison.png'))
print('PASS: all 15 icons, all four OSC sizes and 8× magnification; contact sheet:', output / 'comparison.png')
