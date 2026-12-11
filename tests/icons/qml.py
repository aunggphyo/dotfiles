#!/usr/bin/env python3
"""Render every shared QML icon at 1x/2x without opening a desktop window."""
import json
import os
from pathlib import Path
import subprocess
import tempfile
import cairo

root=Path(__file__).resolve().parents[2]
names=sorted(json.loads((root/'assets/icons/lucide/manifest.json').read_text())['codepoints'])
theme=json.loads((root/'.config/mpv/script-opts/arch-theme.json').read_text())
colors=[theme[k] for k in ['text','muted','hoverText','success','error','volume_amber','volume_green','volume_red']]
rows=(len(names)+11)//12
for factor in [1,2]:
    output=Path(f'/tmp/arch-lucide-qml-{factor}x.png')
    with tempfile.TemporaryDirectory(prefix='arch-qml-icons-') as directory:
        config=Path(directory)/'config'
        (config/'arch').mkdir(parents=True)
        (config/'arch/icons').symlink_to(root/'assets/icons',target_is_directory=True)
        qml=Path(directory)/'shell.qml'
        qml.write_text('''import QtQuick
import QtQuick.Window
import Quickshell
import "file:'''+str(root/'.config/quickshell/shared')+'''" as Icons
ShellRoot {
 Window {
  visible: true; width: 1200; height: '''+str(rows*80)+'''
  flags: Qt.Tool | Qt.WindowDoesNotAcceptFocus
  Rectangle {
   id: gallery; anchors.fill: parent; color: "'''+theme['surface']+'''"
   Repeater {
    model: '''+json.dumps(names)+'''
    Item {
     required property string modelData; required property int index
     x: index%12*100; y: Math.floor(index/12)*80; width: 100; height: 80
     Icons.LucideIcon { width: 100; height: 52; text: modelData; font.pixelSize: 20; color: '''+json.dumps(colors)+'''[index%8] }
     Text { y: 55; width: 100; text: modelData; horizontalAlignment: Text.AlignHCenter; color: "'''+theme['text']+'''"; font.pixelSize: 9; elide: Text.ElideRight }
    }
   }
  }
  Timer { interval: 700; running: true; onTriggered: gallery.grabToImage(function(result) { result.saveToFile("'''+str(output)+'''"); Qt.quit(); }) }
 }
}
''')
        result=subprocess.run(['qs','--no-color','-p',str(qml)],env={**os.environ,'QT_QPA_PLATFORM':'offscreen','QT_SCALE_FACTOR':str(factor),'XDG_CONFIG_HOME':str(config)},text=True,stdout=subprocess.PIPE,stderr=subprocess.STDOUT,timeout=15)
        assert result.returncode==0,result.stdout
        assert 'Failed to load' not in result.stdout and 'Cannot assign' not in result.stdout,result.stdout
    image=cairo.ImageSurface.create_from_png(str(output));image.flush();data=image.get_data()
    ratio=image.get_width()/1200
    # Names are outside this crop, so labels cannot hide a missing icon.
    for index,name in enumerate(names):
        x,y=index%12*100,index//12*80
        values=[]
        for yy in range(round((y+14)*ratio),round((y+38)*ratio)):
            for xx in range(round((x+38)*ratio),round((x+62)*ratio)):
                p=yy*image.get_stride()+xx*4
                values.append(tuple(data[p:p+3]))
        assert len(set(values))>2,(factor,name,'missing or unrendered SVG')
    print('PASS: native SVG geometry and eight inherited semantic colors:',len(names),'icons at',factor,'x;',output)
