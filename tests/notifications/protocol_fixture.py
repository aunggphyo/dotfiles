#!/usr/bin/env python3
"""Opt-in isolated session-bus/Hyprland fixtures; no real apps are activated."""
import json, os
from pathlib import Path
import re, socket, subprocess, sys, tempfile, threading

REPO = Path(__file__).resolve().parents[2]
if '--inside' not in sys.argv:
    env = {**os.environ, 'GTK_A11Y':'none', 'NO_AT_BRIDGE':'1', 'GTK_USE_PORTAL':'0', 'GIO_USE_VFS':'local'}
    raise SystemExit(subprocess.call(['dbus-run-session','--',sys.executable,__file__,'--inside'],env=env))

from gi.repository import Gio, GLib
with tempfile.TemporaryDirectory(prefix='arch-notification-fixture-') as temporary:
    root=Path(temporary); runtime=root/'run'; runtime.mkdir(mode=0o700)
    sockets=runtime/'hypr/fixture'; sockets.mkdir(parents=True)
    applications=root/'data/applications'; applications.mkdir(parents=True)
    config=root/'config'; (config/'arch').mkdir(parents=True)
    (config/'arch/icons').symlink_to(REPO/'assets/icons')
    (config/'arch/notifications').symlink_to(REPO/'.config/arch/notifications')
    (config/'hypr').symlink_to(REPO/'.config/hypr')
    exe=root/'arch-notification-fixture-app'
    exe.write_text('#!/bin/sh\nexec '+sys.executable+' '+str(root/'launch.py')+'\n'); exe.chmod(0o755)
    (root/'launch.py').write_text('import socket\ns=socket.socket(socket.AF_UNIX);s.connect('+repr(str(sockets/'.launch.sock'))+');s.sendall(b"launch");s.close()\n')
    for name,dbus in [('NotificationFixture',True),('LaunchFixture',False)]:
        (applications/f'org.example.{name}.desktop').write_text(f'[Desktop Entry]\nType=Application\nName=Notification Fixture\nExec={exe}\nStartupWMClass=org.example.{name}\nDBusActivatable={str(dbus).lower()}\n')
    opener=root/'fixture-opener'
    opener.write_text('#!/bin/sh\nprintf "%s\\n" "$1" >> '+str(root/'opened-uri')+'\n');opener.chmod(0o755)
    (applications/'org.example.FileOpener.desktop').write_text(f'[Desktop Entry]\nType=Application\nName=Fixture file opener\nExec={opener} %u\nMimeType=image/png;inode/directory;text/plain;\n')
    (applications/'mimeinfo.cache').write_text('[MIME Cache]\nimage/png=org.example.FileOpener.desktop;\ninode/directory=org.example.FileOpener.desktop;\ntext/plain=org.example.FileOpener.desktop;\n')
    (config/'mimeapps.list').write_text('[Default Applications]\nimage/png=org.example.FileOpener.desktop;\ninode/directory=org.example.FileOpener.desktop;\ntext/plain=org.example.FileOpener.desktop;\n')
    sounds=root/'.local/share/sounds/freedesktop/stereo';sounds.mkdir(parents=True)
    (sounds/'screen-capture.oga').write_bytes(b'fixture sound, fake player only')
    fakebin=root/'bin';fakebin.mkdir()
    (fakebin/'paplay').write_text('#!/bin/sh\nprintf played >> '+str(root/'sound-played')+'\n');(fakebin/'paplay').chmod(0o755)
    lock=threading.Lock();state={'case':'','clients':[],'calls':[],'activations':0,'launches':0};listeners=[]
    def client(address='0xabc',cls='org.example.NotificationFixture',history=0):
        return {'address':address,'class':cls,'initialClass':cls,'pid':999999,'mapped':True,'hidden':False,'floating':False,'focusHistoryID':history,'size':[640,480],'workspace':{'id':2,'name':'2'}}
    def open_window(launch=False):
        with lock:
            state['clients']=[client(cls='org.example.LaunchFixture' if launch else 'org.example.NotificationFixture')]
            if launch:state['launches']+=1
        for conn in list(listeners):
            try:conn.sendall(b'openwindow>>abc,7,org.example.NotificationFixture,Fixture\n')
            except OSError: pass
        return False
    def server(path, handler):
        listener=socket.socket(socket.AF_UNIX);listener.bind(str(path));listener.listen()
        def accept():
            while True:
                try:conn,_=listener.accept()
                except OSError:return
                threading.Thread(target=handler,args=(conn,),daemon=True).start()
        threading.Thread(target=accept,daemon=True).start()
        return listener
    def commands(conn):
        with conn:
            data=b''
            while True:
                part=conn.recv(65536)
                if not part:break
                data+=part
            command=data.decode()
            with lock:
                state['calls'].append(command)
                if command=='j/clients':reply=json.dumps(state['clients'])
                elif command=='j/monitors':reply=json.dumps([{'focused':True,'scale':1.5,'width':1200.,'height':1920.,'transform':1,'x':-1280.,'y':100.,'reserved':[10.,40.,20.,5.],'activeWorkspace':{'id':7}}])
                elif command.startswith('/eval '):reply='ok'
                elif command.startswith('j/'):reply='{}'
                else:reply='ok'
            conn.sendall(reply.encode())
    def events(conn):listeners.append(conn)
    def launched(conn):
        with conn:conn.recv(32)
        GLib.idle_add(open_window,True)
    servers=[server(sockets/'.socket.sock',commands),server(sockets/'.socket2.sock',events),server(sockets/'.launch.sock',launched)]
    bus=Gio.bus_get_sync(Gio.BusType.SESSION,None)
    def name(name,acquire=True):
        bus.call_sync('org.freedesktop.DBus','/org/freedesktop/DBus','org.freedesktop.DBus','RequestName' if acquire else 'ReleaseName',GLib.Variant('(su)',(name,0)) if acquire else GLib.Variant('(s)',(name,)),None,Gio.DBusCallFlags.NONE,1000,None)
    for n in ['org.arch.NotificationTest','org.kde.StatusNotifierWatcher']:name(n)
    application_owned=False
    xml='''<node><interface name="org.arch.NotificationTest">
      <method name="Configure"><arg type="s" direction="in"/></method><method name="State"><arg type="s" direction="out"/></method>
    </interface><interface name="org.kde.StatusNotifierWatcher"><property name="RegisteredStatusNotifierItems" type="as" access="read"/></interface>
    <interface name="org.kde.StatusNotifierItem"><property name="Id" type="s" access="read"/><method name="Activate"><arg type="i" direction="in"/><arg type="i" direction="in"/></method></interface>
    <interface name="org.freedesktop.Application"><method name="Activate"><arg type="a{sv}" direction="in"/></method></interface></node>'''
    node=Gio.DBusNodeInfo.new_for_xml(xml)
    def method(conn,sender,path,iface,method,args,invocation):
        global application_owned
        if method=='Configure':
            case=args.unpack()[0]
            with lock:
                state.update(case=case,clients=[],calls=[],activations=0,launches=0)
                if case=='current':
                    c=client();c['workspace']={'id':7,'name':'7'};state['clients']=[c]
                if case=='other':state['clients']=[client()]
                if case=='multiple':state['clients']=[client('0x111',history=3),client('0x222',history=1),client('0x333',cls='org.example.Unrelated',history=0)]
            if application_owned:name('org.example.NotificationFixture',False);application_owned=False
            if case=='dbus':name('org.example.NotificationFixture');application_owned=True
            invocation.return_value(None)
        elif method=='State':
            with lock:result=json.dumps(state)
            invocation.return_value(GLib.Variant('(s)',(result,)))
        elif method=='Activate':
            with lock:state['activations']+=1;case=state['case']
            invocation.return_value(None)
            if case!='unsupported':GLib.timeout_add(60 if case=='rapid' else 1,open_window)
    def property(conn,sender,path,iface,key):
        if key=='Id':return GLib.Variant('s','org.example.NotificationFixture')
        if key=='RegisteredStatusNotifierItems':
            with lock:items=['org.arch.NotificationTest/StatusNotifierItem'] if state['case'] in ['tray','rapid','unsupported'] else []
            return GLib.Variant('as',items)
    registrations=[]
    for iface,path in [('org.arch.NotificationTest','/test'),('org.kde.StatusNotifierWatcher','/StatusNotifierWatcher'),('org.kde.StatusNotifierItem','/StatusNotifierItem'),('org.freedesktop.Application','/org/example/NotificationFixture')]:
        registrations.append(bus.register_object(path,node.lookup_interface(iface),method,property,None))
    loop=GLib.MainLoop()
    test_env={**os.environ,'HOME':str(root),'XDG_RUNTIME_DIR':str(runtime),'HYPRLAND_INSTANCE_SIGNATURE':'fixture','XDG_CONFIG_HOME':str(config),'XDG_DATA_HOME':str(root/'data'),'XDG_DATA_DIRS':str(root/'data'),'PATH':str(fakebin)+':'+os.environ['PATH'],'ARCH_NOTIFICATION_FIXTURE':'1','ARCH_NOTIFICATION_FIXTURE_ROOT':str(root),'GTK_A11Y':'none','GIO_USE_VFS':'local'}
    test_env['RUSTUP_HOME']=os.environ.get('RUSTUP_HOME',str(Path.home()/'.rustup'))
    test_env['CARGO_HOME']=os.environ.get('CARGO_HOME',str(Path.home()/'.cargo'))
    if os.environ.get('WAYLAND_DISPLAY','').startswith('/'):
        test_env['WAYLAND_DISPLAY']=os.environ['WAYLAND_DISPLAY']
    else:test_env['WAYLAND_DISPLAY']=str(Path(os.environ.get('XDG_RUNTIME_DIR','/run/user/1000'))/os.environ.get('WAYLAND_DISPLAY','wayland-1'))
    result=[]
    def run():
        r=subprocess.run(['cargo','test','--bin','arch','notification_protocol_fixture','--','--ignored','--nocapture','--test-threads=1'],cwd=REPO,env=test_env)
        result.append(r.returncode);GLib.idle_add(loop.quit)
    threading.Thread(target=run,daemon=True).start()
    loop.run()
    for s in servers:s.close()
    raise SystemExit(result[0])
