#!/bin/sh
set -eu

theme=WhiteSur-dark-color
source_dir=/usr/share/icons/WhiteSur-dark
case $# in
    0) data_home=${XDG_DATA_HOME:-"$HOME/.local/share"} ;;
    2) test "$1" = --files-only; data_home=$2/.local/share ;;
    *) exit 2 ;;
esac
theme_dir=$data_home/icons/$theme

# The small WhiteSur variants are outlines. Expose the scalable artwork at
# every size and inherit WhiteSur-dark for icons without a scalable variant.
mkdir -p "$theme_dir"
for group in places mimes devices apps; do
    if [ "$#" -eq 0 ]; then test -d "$source_dir/$group/scalable"; fi
    ln -sfnT "$source_dir/$group/scalable" "$theme_dir/$group"
done

staged=$(mktemp "$theme_dir/.index.XXXXXXXX")
trap 'rm -f -- "$staged"' EXIT
{
    printf '[Icon Theme]\nName=WhiteSur Dark Color\nInherits=WhiteSur-dark\nDirectories=places,mimes,devices,apps\n'
    for entry in places:Places mimes:MimeTypes devices:Devices apps:Applications; do
        printf '\n[%s]\nContext=%s\nType=Scalable\nSize=64\nMinSize=1\nMaxSize=512\n' "${entry%:*}" "${entry#*:}"
    done
} > "$staged"
chmod 644 "$staged"
mv -fT "$staged" "$theme_dir/index.theme"

if [ "$#" -gt 0 ]; then exit 0; fi

gsettings set org.gnome.desktop.interface icon-theme "$theme"
xfconf-query -c xsettings -p /Net/IconThemeName -n -t string -s "$theme"
