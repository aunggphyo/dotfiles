#!/usr/bin/env python3
"""Opt-in graphical integration check: python3 tests/mpv/live.py.
Requires an existing graphical session, mpv, and ffmpeg. No packages are installed.
The player opens temporarily and enters fullscreen during the checks.
"""
import subprocess, socket, json, time, os, tempfile, shutil, struct
from pathlib import Path
root = str(Path(__file__).resolve().parents[2])
os.chdir(root)
workspace = tempfile.TemporaryDirectory(prefix='arch-mpv-test-')
fixture = workspace.name
for lang, line in [('en', 'Arch subtitle fixture'), ('fr', 'Sous-titre Arch')]:
    Path(fixture, lang + '.srt').write_text('1\n00:00:00,000 --> 00:00:19,000\n' + line + '\n')

Path(fixture, 'chapters.txt').write_text(''';FFMETADATA1
[CHAPTER]
TIMEBASE=1/1000
START=0
END=8000
title=Opening
[CHAPTER]
TIMEBASE=1/1000
START=8000
END=16000
title=Middle
[CHAPTER]
TIMEBASE=1/1000
START=16000
END=20000
title=Credits
''')

def ffmpeg(*args):
    subprocess.run(['ffmpeg', '-v', 'error', '-y', *args], check=True)
ffmpeg('-f', 'lavfi', '-i', 'color=c=0x344555:s=960x540:r=10:d=20', '-f', 'lavfi', '-i', 'sine=frequency=440:duration=20', '-f', 'lavfi', '-i', 'sine=frequency=660:duration=20', '-i', fixture + '/en.srt', '-i', fixture + '/fr.srt', '-i', fixture + '/chapters.txt', '-map_chapters', '5', '-map', '0:v', '-map', '1:a', '-map', '2:a', '-map', '3:s', '-map', '4:s', '-c:v', 'libx264', '-preset', 'ultrafast', '-c:a', 'aac', '-c:s', 'srt', fixture + '/short.mkv')
ffmpeg('-f', 'lavfi', '-i', 'color=c=0x344555:s=32x32:r=1:d=7201', '-c:v', 'libx264', '-preset', 'ultrafast', fixture + '/long.mkv')
ffmpeg('-f', 'lavfi', '-i', 'sine=frequency=440:duration=10', fixture + '/audio.wav')
config = os.environ.get('ARCH_MPV_TEST_CONFIG_DIR', root + '/.config/mpv')
proc = subprocess.Popen(['mpv', '--config-dir=' + config, '--idle=yes', '--pause=yes', '--input-terminal=no', '--input-cursor=no', '--geometry=1280x720', '--input-ipc-server=' + fixture + '/ipc.sock', '--log-file=' + fixture + '/mpv.log', '--title=Arch-OSC-Validation', '--ao=null', '--keep-open=yes', fixture + '/short.mkv'], stdout=open(fixture + '/stdout.log', 'w'), stderr=subprocess.STDOUT)
try:
    for _ in range(80):
        try:
            s = socket.socket(socket.AF_UNIX)
            s.connect(fixture + '/ipc.sock')
            break
        except OSError:
            time.sleep(0.05)
    f = s.makefile()
    serial = 0

    def cmd(*args, unavailable=None):
        global serial
        serial += 1
        s.sendall((json.dumps({'command': list(args), 'request_id': serial}) + '\n').encode())
        while True:
            r = json.loads(f.readline())
            if r.get('request_id') == serial:
                if r['error'] == 'property unavailable' and unavailable is not None:
                    return unavailable
                assert r['error'] == 'success', (args, r)
                return r.get('data')

    def get(p, default=None):
        return cmd('get_property', p, unavailable=default)

    def setp(p, v):
        cmd('set_property', p, v)
        time.sleep(0.06)
    # Wait for the compositor's initial configure/scale events to settle.
    previous = None
    stable = 0
    for _ in range(40):
        dimensions = get('osd-dimensions', {'w': 0, 'h': 0})
        current = (dimensions['w'], dimensions['h'], get('display-hidpi-scale', 1))
        stable = stable + 1 if current == previous and current[0] > 0 and current[1] > 0 else 0
        if stable >= 4:
            break
        previous = current
        time.sleep(0.1)
    assert stable >= 4, 'Player viewport did not settle'

    def layout():
        d = get('osd-dimensions')
        sc = get('display-hidpi-scale', 1)
        sc *= max(.85, min(1.6, min(d['w'] / (1920 * sc), d['h'] / (1080 * sc)) ** .75))
        sc = min(sc, d['w'] / 272, d['h'] / 240)
        w, h = (d['w'] / sc, d['h'] / sc)
        pw = max(min(256, w - 16), min(520, w * 0.78))
        return (sc, w, h, (w - pw) / 2, h - 86, pw)

    def move(x, y):
        sc, *_ = layout()
        cmd('mouse', round(x * sc), round(y * sc))
        time.sleep(0.06)

    def click(x, y):
        move(x, y)
        cmd('keypress', 'MBTN_LEFT')
        time.sleep(0.32)
    sc, w, h, x, y, pw = layout()
    print('layout', sc, w, h, x, y, pw, flush=True)
    assert get('osc') is False
    def frame(label):
        path = Path(fixture, label + '.png')
        cmd('screenshot-to-file', str(path), 'window')
        png = path.read_bytes()
        width, height = struct.unpack('>II', png[16:24])
        pixels = subprocess.check_output(['ffmpeg','-v','error','-threads','1','-i',str(path),
            '-pix_fmt','rgb24','-f','rawvideo','-threads','1','pipe:1'])
        return width, height, pixels

    def key(name):
        cmd('keypress', name)
        time.sleep(0.12)

    def assert_card(initial, after, logical_w, logical_h):
        width, height, pixels = after
        assert initial[:2] == (width, height)
        # Only the top-center card may change in the top half of a paused,
        # static video. This rejects native top-left text and mid-video bars.
        changed = [i // 3 for i in range(0, width * (height // 2) * 3, 3)
            if pixels[i:i+3] != initial[2][i:i+3]]
        assert changed, 'Keyboard volume must draw the custom card'
        scale_x = width / logical_w
        scale_y = height / logical_h
        assert all(abs(i % width - width / 2) <= 131 * scale_x
            and 22 * scale_y <= i // width <= 66 * scale_y for i in changed), 'Duplicate or misplaced volume OSD'

    initial = frame('feedback-startup')
    iw, ih, startup_pixels = initial
    reference = startup_pixels[3*(iw*(ih//8)+iw//4):][:3]
    # Ignore subpixel video dithering and the outside window edge. A startup
    # card would visibly darken a large region around the center of this strip.
    assert all(max(abs(startup_pixels[i+k]-reference[k]) for k in range(3)) <= 8
        for y0 in range(ih//40, ih//8)
        for i in range(3*(y0*iw+iw//4), 3*(y0*iw+3*iw//4), 3)), 'Unexpected startup OSD'
    key('0')
    assert get('volume') == 102
    volume_frame = frame('feedback-volume')
    width, height = volume_frame[:2]
    assert_card(initial, volume_frame, w, h)
    if screenshot := os.environ.get('ARCH_MPV_FEEDBACK_SCREENSHOT'):
        shutil.copyfile(Path(fixture, 'feedback-volume.png'), screenshot)
    move(10, 10)
    key('WHEEL_UP')
    assert get('volume') == 104
    key('m')
    assert get('mute') is True and get('volume') == 104
    key('m')
    assert get('mute') is False
    for _ in range(8):
        cmd('keypress', '0')
    time.sleep(0.12)
    assert get('volume') == 120
    time.sleep(1.55)
    assert frame('feedback-hidden')[2][:width*(height//2)*3] == initial[2][:width*(height//2)*3]
    key('Shift+RIGHT')
    assert abs(get('time-pos') - 1) < 0.15
    key('Shift+LEFT')
    assert get('time-pos') < 0.15
    key('PGUP')
    assert get('chapter') == 1
    key('PGDWN')
    assert get('chapter') == 0
    key(']')
    assert abs(get('speed') - 1.1) < 0.001
    key('BS')
    assert get('speed') == 1
    for action, prop in [('2','contrast'), ('4','brightness'), ('6','gamma'), ('8','saturation'),
        ('Ctrl++','audio-delay'), ('x','sub-delay')]:
        key(action)
        assert get(prop) > 0, prop
        setp(prop, 0)
    setp('hue', 17)
    assert get('hue') == 17
    setp('hue', 0)
    key('SHARP')
    assert get('aid') == 2
    key('j')
    assert get('sid') == 2
    setp('aid', 1)
    setp('sid', 1)
    key('SPACE')
    assert not get('pause')
    key('p')
    assert get('pause')
    print('PASS custom OSD: startup, keyboard and wheel, gain, mute, auto-hide, no default bar or text, seek, chapter, speed, color, delay, tracks and pause', flush=True)
    for vol in [0, 99, 100]:
        setp('volume', vol)
        click(w / 2, y + 23)
        assert get('pause') is False, (get('osd-dimensions'), get('display-hidpi-scale', 1), get('mouse-pos'))
        click(w / 2, y + 23)
        assert get('pause') is True
    setp('volume', 65)
    click(x + 26, y + 23)
    assert get('mute') is True and get('volume') == 65
    click(x + 26, y + 23)
    assert get('mute') is False and get('volume') == 65
    move(x + 26, y + 23)
    cmd('keypress', 'WHEEL_UP')
    time.sleep(0.1)
    assert get('volume') == 70
    tl = x + 77.6
    tr = x + pw - 77.6
    click(tl + (tr - tl) * 0.371, y + 53)
    assert abs(get('time-pos') - get('duration') * 0.371) < 0.15, get('time-pos')
    move(tl + (tr - tl) * 0.123, y + 53)
    cmd('keydown', 'MBTN_LEFT')
    move(tl + (tr - tl) * 0.789, y + 53)
    cmd('keyup', 'MBTN_LEFT')
    time.sleep(0.2)
    assert abs(get('time-pos') - get('duration') * 0.789) < 0.15
    setp('pause', True)
    setp('sub-visibility', False)
    cmd('screenshot-to-file', os.environ.get('ARCH_MPV_TEST_SCREENSHOT', fixture + '/window.png'), 'window')
    click(x + pw - 23, y + 23)
    assert get('fullscreen') is True
    time.sleep(0.3)
    sc, w, h, x, y, pw = layout()
    assert pw == 520
    baseline = frame('fullscreen-baseline')
    key('0')
    assert_card(baseline, frame('fullscreen-feedback'), w, h)
    click(x + pw - 89, y + 23)
    my = y - 128 - 10
    mx = min(max(x + pw - 89 - 320 + 22, 8), w - 328)
    click(mx + 30, my + 36 + 2 * 28 + 13)
    assert get('sid') == 2, get('sid')
    click(x + pw - 45, y + 23)
    my = y - 184 - 10
    mx = min(max(x + pw - 45 - 320 + 22, 8), w - 328)
    click(mx + 30, my + 36 + 28 + 13)
    my = y - 128 - 10
    click(mx + 30, my + 36 + 2 * 28 + 13)
    assert get('aid') == 2, get('aid')
    for i in range(79):
        cmd('loadfile', fixture + '/short.mkv', 'append')
    click(x + pw - 67, y + 23)
    move(x + pw - 190, y - 80)
    for i in range(10):
        cmd('keypress', 'WHEEL_DOWN')
    time.sleep(0.1)
    count = min(80, int((y - 20 - 44) // 28))
    my = max(8, y - (44 + count * 28) - 10)
    mx = min(max(x + pw - 67 - 320 + 22, 8), w - 328)
    click(mx + 30, my + 49)
    assert get('playlist-pos') == 10, get('playlist-pos')
    cmd('loadfile', fixture + '/long.mkv', 'replace')
    time.sleep(0.4)
    setp('pause', True)
    cmd('seek', 4567.123, 'absolute+exact')
    time.sleep(0.25)
    assert get('duration') >= 7200 and abs(get('time-pos') - 4567.123) < 1
    cmd('loadfile', fixture + '/audio.wav', 'replace')
    time.sleep(0.3)
    assert not any((t['type'] == 'video' for t in get('track-list')))
    click(x + pw - 23, y + 23)
    assert get('fullscreen') is False
    # Resize only this temporary player; preserve compositor and other windows.
    if shutil.which('hyprctl') and os.environ.get('HYPRLAND_INSTANCE_SIGNATURE'):
        cmd('loadfile', fixture + '/short.mkv', 'replace')
        time.sleep(0.4)
        clients = json.loads(subprocess.check_output(['hyprctl', '-j', 'clients']))
        client = next(c for c in clients if c['pid'] == proc.pid)
        for width, height in [(320, 400), (640, 360), (1000, 600), (1440, 900)]:
            subprocess.run(['hyprctl', 'eval',
                f"hl.dispatch(hl.dsp.window.resize({{window='address:{client['address']}', x={width}, y={height}, exact=true}}))"],
                check=True, stdout=subprocess.DEVNULL)
            time.sleep(0.25)
            sc, w, h, x, y, pw = layout()
            assert abs((x + pw / 2) - w / 2) < 0.001
            assert (pw < 320) if width == 320 else (pw == 520)
            for vol in [0, 99, 100]:
                setp('volume', vol)
                click(w / 2, y + 23)
                assert get('pause') is False
                click(w / 2, y + 23)
                assert get('pause') is True
            if pw < 320:
                click(x + pw - 23, y + 23)
                assert any(b['section'] == 'arch-menu-keys' and b['priority'] >= 0
                    for b in get('input-bindings'))
                cmd('keypress', 'ESC')
                time.sleep(0.1)
            time.sleep(1.55)
            baseline = frame(f'resize-{width}-baseline')
            key('0')
            assert_card(baseline, frame(f'resize-{width}-feedback'), w, h)
            print('PASS resized player:', width, height, 'panel width:', round(pw, 2), flush=True)
    cmd('seek', 0, 'absolute+exact')
    setp('pause', False)
    move(0, 0)
    time.sleep(2.3)
    assert all(b['priority'] < 0 for b in get('input-bindings') if b['section'] == 'arch-input')
    move(10, 10)
    time.sleep(0.2)
    assert any(b['priority'] >= 0 for b in get('input-bindings') if b['section'] == 'arch-input')
    setp('pause', True)
    print('PASS live mpv: 0/99/100 volume, pause, mute preservation, wheel, continuous click/drag seeks, subtitles, audio tracks, scrolling playlist, long media, audio-only, windowed/fullscreen', flush=True)
finally:
    if proc.poll() is None:
        try:
            cmd('quit')
        except Exception:
            proc.terminate()
    proc.wait(timeout=5)
    log = Path(fixture, 'mpv.log').read_text()
    assert 'Lua error' not in log and 'stack traceback' not in log, 'mpv Lua error; inspect ' + fixture
    workspace.cleanup()
