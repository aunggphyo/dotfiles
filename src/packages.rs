//! Desktop package lists and optional development-tool installation.
//! Edit these arrays to change what the desktop installer installs.

use crate::common::Result;
use std::process::Command;

pub const OFFICIAL: &[&str] = &[
    "reflector", // Arch mirror updates
    // Session, authentication, wallpaper, panels and overview
    "hyprland",
    "hyprland-qt-support",
    "hyprland-guiutils",
    "lua", // luac syntax checks in LuaConfigWatch.sh and quick settings
    "hypridle",
    "hyprlock",
    "hyprpolkitagent",
    "hyprsunset",
    "xdg-desktop-portal-hyprland",
    "xdg-desktop-portal-gtk",
    "awww",
    "waybar",
    "rofi",
    "quickshell",
    "qt6-5compat", // Qt5Compat.GraphicalEffects imported by the overview QML
    "swaync",
    // Build the bundled SwayNC playback timeline patch
    "git",
    "base-devel",
    "meson",
    "ninja",
    "vala",
    "blueprint-compiler",
    "sassc",
    "glib2-devel",      // GLib code/resource generation tools used by Meson
    "iso-codes",        // Country metadata for the VPN location selector
    "gtk4",             // Native Rust VPN control center
    "gtk4-layer-shell", // Wayland overlay surface, no reserved screen space
    // WebKit desktop application dependencies
    "webkit2gtk-4.1",
    "openssl",
    "appmenu-gtk-module",
    "libappindicator-gtk3",
    "librsvg",
    "xdotool",
    // Active terminal and file manager
    "ghostty",
    "zsh",
    "starship",
    "fastfetch",
    "lsd",
    "fzf",
    "zsh-completions",
    "zsh-autosuggestions",
    "zsh-syntax-highlighting",
    "thunar",
    "thunar-volman",
    "tumbler",
    "ffmpegthumbnailer",
    "thunar-archive-plugin",
    "xarchiver",
    "yazi",
    "nemo",   // First folder opener in yazi.toml
    "neovim", // Default text opener when EDITOR is unset
    "gvfs",
    "gvfs-mtp",
    // Network/audio/Bluetooth controls used by startup, tray and keybindings
    "networkmanager",
    // Outline VPN scripts and the shared VPN control popup
    "shadowsocks-rust", // sslocal TUN client used by the Outline helper
    "iproute2",         // policy routes and TUN configuration
    "nftables",         // temporary VPN leak protection and DNS routing
    "python",           // key parsing, route snapshots and pidfd cleanup
    "systemd",          // resolvectl, systemd-resolved integration
    "network-manager-applet",
    "bluez",
    "bluez-utils",
    "blueman",
    "pipewire",
    "pipewire-audio",
    "pipewire-alsa",
    "pipewire-pulse",
    "libpulse", // pactl/paplay used by audio controls and system sounds
    "sof-firmware",
    "wireplumber",
    "pamixer",
    "pavucontrol",
    "playerctl",
    "mpv",       // SUPER SHIFT M: RofiBeats.sh
    "mpv-mpris", // expose MPV playback to playerctl and SwayNC
    "yt-dlp",    // MPV playback of online music URLs
    "zathura",
    "zathura-pdf-mupdf", // PDF and EPUB support for Yazi's Zathura opener
    "telegram-desktop",
    "discord",
    "brightnessctl",
    "qalculate-gtk",
    "nwg-displays",
    "nwg-look",
    "nwg-dock-hyprland", // CTRL ALT D: Dock.sh
    // Clipboard, screenshots, menus, watcher scripts
    "wl-clipboard",
    "cliphist",
    "grim",
    "slurp",
    "swappy",
    "cava",
    "jq",
    "glib2", // GIO desktop entries for the Rust launcher
    "curl",
    "wget",
    "bc",
    "imagemagick",
    "socat",
    "inotify-tools",
    "libnotify",
    "xdg-utils",
    "xdg-user-dirs",
    "polkit",
    "qt5ct",
    "qt6ct",
    "kvantum",
    "kvantum-qt5", // qt5ct selects the Kvantum style too
    // Fonts and icons actually referenced by this desktop
    "adwaita-fonts",
    "ttf-nerd-fonts-symbols-mono",
    "ttf-jetbrains-mono-nerd",
    "ttf-fantasque-nerd",
    "ttf-fira-code",
    "noto-fonts",
    "noto-fonts-emoji",
    "papirus-icon-theme",
    // English/Burmese input
    "fcitx5",
    "fcitx5-gtk",
    "fcitx5-qt",
    "fcitx5-configtool",
    // Utilities directly used by retained menus
    "yad",
    "libnewt",
    "util-linux",
    "procps-ng",
    "psmisc",
    "gawk",
    "sed",
    "grep",
    "findutils",
    "coreutils",
    "diffutils",
    "file",
    "unzip",
    "rsync",
    "git",
    "openssh", // SUPER C: rofi-ssh-menu.sh
    "which",   // Waybar's swaync exec-if check
    "nano",
];

pub const AUR: &[&str] = &[
    "brave-bin",
    "zen-browser-bin",
    "viber",
    "anydesk-bin",
    "pokemon-colorscripts-git",
    // Required by the saved wallpaper/color generator, power menu, cursor theme
    "wallust",
    "wlogout",
    "bibata-cursor-theme",
];

fn run(program: &str, args: &[&str]) -> Result<()> {
    let status = Command::new(program).args(args).status()?;
    if !status.success() {
        return Err(format!("{program} failed ({status})").into());
    }
    Ok(())
}

pub fn development(apply: bool) -> Result<()> {
    println!("Development tools: docker docker-compose docker-buildx, NVM 0.41.0, Bun, Zed");
    println!("Docker: enable and start docker.service; add your user to the docker group.");
    if !apply {
        println!("Preview only. Add --apply to install.");
        return Ok(());
    }
    let uid = Command::new("id").arg("-u").output()?;
    if !uid.status.success() {
        return Err("Could not determine the current user ID.".into());
    }
    if String::from_utf8(uid.stdout)?.trim() == "0" {
        return Err("Run as your normal user; sudo is used for pacman.".into());
    }
    let user = Command::new("id").arg("-un").output()?;
    if !user.status.success() {
        return Err("Could not determine the current username.".into());
    }
    let user = String::from_utf8(user.stdout)?;
    let user = user.trim();
    if user.is_empty() {
        return Err("Current username is empty.".into());
    }
    run(
        "sudo",
        &[
            "pacman",
            "-Syu",
            "--needed",
            "docker",
            "docker-compose",
            "docker-buildx",
        ],
    )?;
    run("sudo", &["systemctl", "enable", "--now", "docker.service"])?;
    run("sudo", &["usermod", "-aG", "docker", "--", user])?;
    println!("Docker is running. Log out and back in to use Docker without sudo.");
    run(
        "bash",
        &[
            "-c",
            "curl -o- https://raw.githubusercontent.com/nvm-sh/nvm/v0.41.0/install.sh | bash",
        ],
    )?;
    run("bash", &["-c", "curl -fsSL https://bun.sh/install | bash"])?;
    run("sh", &["-c", "curl -f https://zed.dev/install.sh | sh"])?;
    println!("Setup complete. Restart your shell to load NVM and Bun.");
    Ok(())
}

// # Versions at capture time; informational, not an installation lockfile.
// hyprland 0.57.2-2
// hyprland-qt-support 0.1.0-14
// hypridle 0.1.8-2
// hyprlock 0.9.7-4
// hyprpolkitagent 0.2.0-4
// hyprsunset 0.4.0-3
// xdg-desktop-portal-hyprland 1.5.0-2
// xdg-desktop-portal-gtk 1.15.3-2
// awww 0.12.1-1
// waybar 0.16.0-3
// rofi 2.1.2-1
// quickshell 0.3.2-1
// swaync 0.12.7-1
// base-devel 1-2
// meson 1.12.1-2
// ninja 1.13.2-3
// vala 0.56.19-2
// blueprint-compiler 0.22.2-1
// sassc 3.6.2-5
// zsh 5.9.2-1
// thunar 4.20.10-1
// gvfs 1.62.0-3
// networkmanager 1.58.1-3
// network-manager-applet 1.36.0-2
// bluez 5.88-1
// bluez-utils 5.88-1
// blueman 2.4.6-2
// pipewire 1:1.6.12-1
// pipewire-pulse 1:1.6.12-1
// wireplumber 0.5.19-1
// pamixer 1.6-4
// pavucontrol 1:6.2-2
// playerctl 2.4.1-5
// brightnessctl 0.5.1-3
// wl-clipboard 1:2.3.0-1
// cliphist 1:0.7.0-2
// grim 1.5.0-2
// slurp 1.5.0-2
// swappy 1.8.0-1
// cava 1.0.0-2
// jq 1.8.2-1
// curl 8.23.0-2
// wget 1.25.0-6
// bc 1.08.2-1
// imagemagick 7.1.2.36-2
// socat 1.8.1.3-2
// libnotify 0.8.9-1
// xdg-utils 1.2.1-2
// xdg-user-dirs 0.20-1
// polkit 128-1
// qt5ct 1.9-2
// qt6ct 0.11-10
// kvantum 1.1.9-1
// adwaita-fonts 51.0-2
// ttf-jetbrains-mono-nerd 3.5.1-2
// ttf-fantasque-nerd 3.5.1-2
// ttf-fira-code 6.2-4
// noto-fonts 1:2026.12.01-1
// noto-fonts-emoji 1:20260924-1
// fcitx5 5.1.25-1
// fcitx5-gtk 5.1.8-1
// fcitx5-qt 5.1.17-1
// fcitx5-configtool 5.1.18-1
// yad 15.0-2
// libnewt 0.52.25-2
// util-linux 2.42.4-1
// procps-ng 4.0.7-1
// psmisc 23.7-2
// gawk 5.4.1-1
// sed 4.10-2
// grep 3.12-2
// findutils 4.11.0-1
// coreutils 9.12-3
// diffutils 3.12-2
// file 5.48-1
// unzip 6.0-23
// rsync 3.5.2-3
// git 2.56.1-1
// nano 9.3-1
// wallust 3.5.2-1
// wlogout 1.2.2-0
//
// # Not currently installed (required on the target):
// # ghostty
// # inotify-tools
// # ttf-nerd-fonts-symbols-mono
// # papirus-icon-theme
// # bibata-cursor-theme
