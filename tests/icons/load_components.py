#!/usr/bin/env python3
"""Opt-in Wayland load checks. Launcher/SSH stay preloaded and closed.
The calendar and battery test popups may appear for one second; no actions run.
"""
import os
from pathlib import Path
import subprocess
import time
import tempfile
root=Path(__file__).resolve().parents[2]
temporary=tempfile.TemporaryDirectory(prefix='arch-icon-load-')
config=Path(temporary.name)
(config/'arch').mkdir()
(config/'arch/icons').symlink_to(root/'assets/icons',target_is_directory=True)
for name in ['waybar','quickshell']:(config/name).symlink_to(root/'.config'/name,target_is_directory=True)
env={**os.environ,'QT_QPA_PLATFORM':'wayland','XDG_CONFIG_HOME':str(config),
     'ARCH_SSH_PRELOAD':'1','ARCH_LAUNCHER_PRELOAD':'1',
     'PULSE_COOKIE':os.environ.get('PULSE_COOKIE',str(Path.home()/'.config/pulse/cookie')),
     'CALENDAR_EXECUTABLE':str(root/'target/debug/arch'),
     'BATTERY_MENU_EXECUTABLE':str(root/'target/debug/arch')}
for component in ['quickshell/app_launcher','quickshell/ssh_manager','quickshell/battery_menu','waybar/calendar']:
    name = Path(component).name
    log=Path('/tmp')/('arch-lucide-load-'+name+'.log')
    with log.open('w') as output:
        p=subprocess.Popen(['qs','--no-color','-p',str(root/'.config'/component/'shell.qml')],env=env,stdout=output,stderr=subprocess.STDOUT)
        try:
            time.sleep(1)
        finally:
            if p.poll() is None:p.terminate()
            p.wait(timeout=5)
    text=log.read_text()
    assert 'Configuration Loaded' in text and 'Failed to load configuration' not in text,(component,text[-1500:])
    assert 'Cannot open:' not in text,(component,text[-1500:])
    print('PASS QML component load:',component)

temporary.cleanup()
