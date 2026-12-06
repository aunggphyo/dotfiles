#!/usr/bin/env python3
"""Rofi application mode: XDG categories, alphabetical groups and app names."""
import html
import os
import subprocess
import unicodedata
from gi.repository import Gio

# First match wins for applications advertising several XDG categories.
CATEGORIES = (
    ('Developer Tools', {'Development'}),
    ('Games', {'Game'}),
    ('Graphics', {'Graphics'}),
    ('Internet', {'Network', 'WebBrowser', 'Email'}),
    ('Multimedia', {'AudioVideo', 'Audio', 'Video'}),
    ('Office', {'Office'}),
    ('System', {'System', 'Settings'}),
    ('Utilities', {'Utility', 'Accessibility'}),
)


def clean(value):
    return ''.join(c for c in value if c not in '\x00\x1f\r\n')


def sort_key(value):
    return unicodedata.normalize('NFKD', value).casefold()


def applications():
    groups = {}
    seen = set()
    for app in Gio.AppInfo.get_all():
        if not app.should_show() or not app.get_id() or app.get_id() in seen:
            continue
        seen.add(app.get_id())
        categories = set((app.get_categories() or '').split(';'))
        group = next((name for name, tags in CATEGORIES if tags & categories), 'Other')
        groups.setdefault(group, []).append(app)
    return groups


def main():
    groups = applications()
    if os.environ.get('ROFI_RETV', '0') == '1':
        selected = os.environ.get('ROFI_INFO', '')
        app = next((app for apps in groups.values() for app in apps
                    if app.get_id() == selected), None)
        if app is not None:
            # Detach all stdio so the launched app cannot keep Rofi's pipe open.
            subprocess.Popen(['gio', 'launch', app.get_filename()],
                             stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                             stderr=subprocess.DEVNULL, start_new_session=True)
        return
    print('\0prompt\x1fApplications')
    print('\0markup-rows\x1ftrue')
    print('\0no-custom\x1ftrue')
    for group in sorted(groups, key=sort_key):
        print(f'<span size="small" foreground="#aaaab4">{group}</span>'
              '\0nonselectable\x1ftrue\x1furgent\x1ftrue')
        for app in sorted(groups[group], key=lambda a: (sort_key(a.get_display_name()), a.get_id())):
            name = html.escape(clean(app.get_display_name()))
            icon = app.get_icon()
            icon_name = clean(icon.to_string()) if icon else 'application-x-executable'
            print(f'{name}\0icon\x1f{icon_name}\x1finfo\x1f{clean(app.get_id())}'
                  f'\x1fmeta\x1f{group}')


if __name__ == '__main__':
    main()
