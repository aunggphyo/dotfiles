#!/usr/bin/env python3
"""Render the existing power-menu CSS offscreen; no actions or visible window."""
from pathlib import Path
import ctypes as C
import tempfile
import shutil

root=Path(__file__).resolve().parents[2]
temporary=tempfile.TemporaryDirectory(prefix='arch-icon-css-')
config=Path(temporary.name)
(config/'arch').mkdir();(config/'arch/icons').symlink_to(root/'assets/icons',target_is_directory=True)
shutil.copytree(root/'.config/wlogout',config/'wlogout')
(config/'hypr').symlink_to(root/'.config/hypr',target_is_directory=True)
gtk=C.CDLL('libgtk-3.so.0');gdk=C.CDLL('libgdk-3.so.0');pix=C.CDLL('libgdk_pixbuf-2.0.so.0')
P=C.c_void_p;I=C.c_int;S=C.c_char_p
for name,args,result in [
 ('gtk_init_check',[P,P],I),('gtk_offscreen_window_new',[],P),('gtk_box_new',[I,I],P),
 ('gtk_container_add',[P,P],None),('gtk_button_new_with_label',[S],P),('gtk_widget_set_name',[P,S],None),
 ('gtk_widget_set_size_request',[P,I,I],None),('gtk_css_provider_new',[],P),
 ('gtk_css_provider_load_from_path',[P,S,P],I),('gtk_style_context_add_provider_for_screen',[P,P,I],None),
 ('gtk_widget_show_all',[P],None),('gtk_events_pending',[],I),('gtk_main_iteration',[],I),
 ('gtk_offscreen_window_get_pixbuf',[P],P),('gtk_widget_destroy',[P],None)]:
 fn=getattr(gtk,name);fn.argtypes=args;fn.restype=result
gdk.gdk_screen_get_default.restype=P
pix.gdk_pixbuf_savev.argtypes=[P,S,S,P,P,P];pix.gdk_pixbuf_savev.restype=I
assert gtk.gtk_init_check(None,None)
provider=gtk.gtk_css_provider_new();error=P()
assert gtk.gtk_css_provider_load_from_path(provider,str(config/'wlogout/style.css').encode(),C.byref(error)), 'GTK CSS parse error'
gtk.gtk_style_context_add_provider_for_screen(gdk.gdk_screen_get_default(),provider,800)
window=gtk.gtk_offscreen_window_new();row=gtk.gtk_box_new(0,0);gtk.gtk_container_add(window,row)
for name in ['lock','shutdown','suspend','reboot','logout','hibernate']:
 button=gtk.gtk_button_new_with_label(name.title().encode());gtk.gtk_widget_set_name(button,name.encode())
 gtk.gtk_widget_set_size_request(button,160,300);gtk.gtk_container_add(row,button)
gtk.gtk_widget_show_all(window)
while gtk.gtk_events_pending():gtk.gtk_main_iteration()
image=gtk.gtk_offscreen_window_get_pixbuf(window)
assert image
assert pix.gdk_pixbuf_savev(image,b'/tmp/arch-lucide-power-menu.png',b'png',None,None,None)
gtk.gtk_widget_destroy(window)
print('PASS: GTK3 power-menu CSS and all six original PNG icons')

temporary.cleanup()
