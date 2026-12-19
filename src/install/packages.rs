//! Desktop and development packages installed by pacman and the AUR helper.
//! Edit these arrays to change what the desktop installer installs.

#[rustfmt::skip]
pub const OFFICIAL: &[&str] = &[
    /*** Arch package management ***/
    "reflector",      // Arch mirror updates
    "pacman-contrib", // checkupdates and paccache

    /*** Wayland session and desktop portals ***/
    "hyprland",                    // Wayland compositor for the desktop session
    "hyprland-qt-support",         // Qt integration for Hyprland utilities
    "hyprland-guiutils",           // Hyprland graphical prompts and dialogs
    "uwsm",                        // Launch and manage Wayland sessions with systemd
    "systemd",                     // Manage desktop services and sessions with systemctl and loginctl
    "hypridle",                    // Run idle, display timeout, and lock actions
    "xdg-desktop-portal-hyprland", // Hyprland screen sharing and screenshot portals
    "xdg-desktop-portal-gtk",      // GTK file picker and desktop portal fallback

    /*** Authentication and lock screen ***/
    "sddm",             // Graphical login screen and session selection
    "hyprlock",         // Lock the Hyprland session
    "gnome-keyring",    // Secret Service provider and SDDM PAM unlock module
    "libsecret",        // Secret Service client library and secret-tool
    "polkit",           // Authorize privileged desktop actions
    "hyprpolkitagent",  // Show Hyprland authentication prompts for privileged actions
    "polkit-kde-agent", // Fallback graphical Polkit authentication agent
    "fprintd",          // Enroll and verify fingerprints through D-Bus

    /*** Launchers, menus, and panels ***/
    "waybar",            // Status bar for Hyprland workspaces and tray controls
    "quickshell",        // QML shell for Spotlight, search, desktop overview, and calendar
    "rofi",              // Quick Settings, clipboard history, and window switching
    "nwg-dock-hyprland", // arch dock: optional desktop dock
    "yad",               // GTK dialogs and forms for desktop scripts
    "libnewt",           // NetworkManager nmtui and UWSM's session selection menu

    /*** Notifications ***/
    "libnotify", // Send desktop notifications with notify-send

    /*** Wallpaper, displays, and power ***/
    "awww",                  // Wayland wallpaper daemon with transitions
    "hyprsunset",            // Adjust screen color temperature for night light
    "ddcutil",               // Adjust compatible external monitors over DDC/CI
    "power-profiles-daemon", // Switch between power saver, balanced, and performance profiles
    "nwg-displays",          // Arrange Hyprland monitors from Quick Settings

    /*** Rust build and GTK4 notification libraries ***/
    "git",              // Clone upstream sources and track changes
    "base-devel",       // Compiler and linker tools for Rust builds
    "glib2-devel",      // GLib development headers for Rust bindings
    "gtk4",             // Native Rust notification daemon UI
    "gtk4-layer-shell", // Wayland overlay surface, no reserved screen space
    "vte4",             // Native GTK4 SSH terminal

    /*** Desktop integration and libraries ***/
    "webkit2gtk-4.1",     // Embedded web rendering for GTK desktop apps
    "openssl",            // TLS and cryptography for desktop apps and tools
    "appmenu-gtk-module", // Export GTK app menus for global menu integration
    "libappindicator",    // Publish GTK app indicators in the system tray
    "librsvg",            // Render SVG icons used by desktop apps
    "glib2",              // GIO desktop entries for the Rust launcher
    "xdg-utils",          // Open files and URLs using desktop defaults
    "xdg-user-dirs",      // Manage standard folders such as Downloads and Pictures
    "xdotool",            // Automate keyboard, pointer, and windows in X11 sessions

    /*** Qt and GTK appearance ***/
    "nwg-look",            // GTK Settings in Hyprland Quick Settings
    "qt5-quickcontrols2",  // UI controls for Qt 5 QML apps
    "qt5-wayland",         // Run Qt 5 apps on Wayland
    "qt5ct",               // Configure Qt 5 themes, icons, and fonts
    "qt6-5compat",         // Qt5Compat.GraphicalEffects imported by the overview QML
    "qt6-virtualkeyboard", // On-screen keyboard for Qt 6 apps and SDDM themes
    "qt6-wayland",         // Run Qt 6 apps on Wayland
    "qt6ct",               // Configure Qt 6 themes, icons, and fonts
    "kvantum",             // Apply custom SVG-based themes to Qt apps
    "kvantum-qt5",         // qt5ct selects the Kvantum style too

    /*** Terminal and shell ***/
    "kitty",                   // Default terminal emulator
    "xdg-terminal-exec",       // Resolve the default terminal for desktop launchers
    "zsh",                     // Interactive shell configured by the dotfiles
    "starship",                // Render the customized shell prompt
    "btop",                    // Monitor CPU, memory, disks, network, and processes
    "lsd",                     // List files with icons and colors
    "fzf",                     // Fuzzy-select files, history, and command output
    "zsh-completions",         // Completion definitions for more Zsh commands
    "zsh-autosuggestions",     // Suggest Zsh commands from history
    "zsh-syntax-highlighting", // Highlight Zsh commands as they are typed
    "less",                    // Page through text, command output, and Git diffs

    /*** File management and archives ***/
    "thunar",                // Default graphical file manager
    "xfce4-settings",        // XFCE preferred-application helper used by exo-open
    "thunar-volman",         // Handle removable media in Thunar
    "tumbler",               // Generate file thumbnails for Thunar
    "ffmpegthumbnailer",     // Generate thumbnails for video files
    "thunar-archive-plugin", // Expose archive actions in Thunar's context menu
    "xarchiver",             // Open and create archives from Thunar
    "7zip",                  // 7z support for Xarchiver
    "gvfs",                  // Mount and browse remote and removable locations in Thunar
    "gvfs-mtp",              // Browse MTP devices such as Android phones in Thunar
    "file",                  // Identify file types from their contents
    "unzip",                 // Extract ZIP archives
    "rsync",                 // Copy and synchronize directories and files

    /*** Editors and command-line utilities ***/
    "neovim",        // Default text opener when EDITOR is unset
    "nano",          // Simple terminal editor available to desktop scripts
    "git",           // Version control for dotfile maintenance
    "lua",           // luac syntax checks in arch luaconfigwatch and quick settings
    "python",        // UWSM, nwg-displays, Reflector, and other Python applications
    "util-linux",    // System utilities such as flock and lsblk
    "procps-ng",     // Inspect and signal processes with ps, pgrep, and pkill
    "psmisc",        // Find and signal processes with pidof, fuser, and killall
    "gawk",          // Parse and transform structured text in shell scripts
    "sed",           // Edit and transform text in shell scripts
    "grep",          // Search text patterns in shell scripts
    "findutils",     // Find files and batch commands with find and xargs
    "coreutils",     // Supply basic shell commands for files, paths, and text
    "diffutils",     // Compare files with diff and cmp
    "which",         // Shell tool discovery

    /*** Networking and firewall ***/
    "networkmanager",         // Manage Wi-Fi, Ethernet, and network connections
    "network-manager-applet", // Select and manage networks from the tray
    "iproute2",               // Inspect interfaces, addresses, and routes with ip
    "ufw",                    // Manage host firewall rules
    "openssh",                // SSH Manager and command-line SSH sessions
    "curl",                   // Fetch HTTP data and installer downloads
    "wget",                   // Download files from script URLs

    /*** Bluetooth ***/
    "bluez",       // Provide the Bluetooth service
    "bluez-utils", // Manage Bluetooth devices with bluetoothctl
    "blueman",     // Manage Bluetooth devices from a graphical tray app

    /*** Audio and media playback ***/
    "pipewire",            // Route audio, video, and screen capture streams
    "pipewire-audio",      // Provide PipeWire audio devices and plugins
    "pipewire-alsa",       // Route ALSA application audio through PipeWire
    "pipewire-pulse",      // Provide PulseAudio compatibility over PipeWire
    "gst-plugin-pipewire", // Expose PipeWire streams to GStreamer applications
    "libpulse",            // pactl/paplay used by audio controls and system sounds
    "sof-firmware",        // Load Sound Open Firmware for supported audio hardware
    "wireplumber",         // Manage PipeWire devices and routing policy
    "rtkit",               // Allow PipeWire to request realtime scheduling
    "pamixer",             // Audio backend called by arch volume
    "pavucontrol",         // Adjust audio streams and devices from a GUI
    "playerctl",           // Installed Waybar dependency; arch uses MPRIS directly
    "cava",                // Generate the spectrum data used by the Waybar audio visualizer
    "mpv",                 // Default desktop audio and video player
    "mpv-mpris",           // expose MPV playback to playerctl and Nox notifications
    "yt-dlp",              // MPV playback of online music URLs

    /*** Documents, messaging, and calculator ***/
    "zathura",           // View documents with keyboard-driven navigation
    "zathura-pdf-mupdf", // PDF and EPUB support for Zathura
    "telegram-desktop",  // Telegram desktop messaging client
    "discord",           // Discord chat and voice client
    "qalculate-gtk",     // Graphical calculator with the qalc command used by the calculator menu

    /*** Graphics and hardware diagnostics ***/
    "intel-media-driver", // Provide VA-API video acceleration on supported Intel GPUs
    "libva-intel-driver", // Provide VA-API video acceleration on older Intel GPUs
    "vulkan-intel",       // Provide Vulkan graphics support for Intel GPUs
    "smartmontools",      // Inspect drive health with smartctl
    "usbutils",           // Inspect USB devices with lsusb

    /*** Printing ***/
    "cups",                  // Manage printers and print jobs
    "cups-pk-helper",        // Authorize printer configuration changes through Polkit
    "system-config-printer", // Configure and manage printers from a GUI

    /*** Clipboard and screenshots ***/
    "wl-clipboard", // Read and write the Wayland clipboard from scripts
    "cliphist",     // Record and retrieve Wayland clipboard history
    "grim",         // Capture Wayland screenshots
    "slurp",        // Select a screen region for a screenshot
    "swappy",       // Annotate and edit screenshots
    "imagemagick",  // Resize and compose wallpaper and screenshot images
    "libspng",      // PNG decoding and encoding library

    /*** Fonts and icons ***/
    "adwaita-fonts",               // GNOME's default interface font family
    "adobe-source-code-pro-fonts", // Source Code Pro monospace font
    "otf-font-awesome",            // Font Awesome symbols for icon glyphs
    "ttf-nerd-fonts-symbols-mono", // Monospace Nerd Font symbols for icon fallback
    "ttf-jetbrains-mono",          // Standard JetBrains Mono coding font
    "ttf-jetbrains-mono-nerd",     // JetBrains Mono with Nerd Font icons for the bar and launcher
    "ttf-fantasque-nerd",          // Fantasque Sans Mono with Nerd Font icons
    "ttf-fira-code",               // Fira Code monospace font with programming ligatures
    "noto-fonts",                  // General Unicode font coverage
    "noto-fonts-cjk",              // Chinese, Japanese, and Korean font coverage
    "noto-fonts-emoji",            // Color emoji font coverage
    "papirus-icon-theme",          // Papirus desktop application and file icons

    /*** Development tools ***/
    "docker",         // Run and manage application containers
    "docker-compose", // Run multi-container apps from a Compose file
    "docker-buildx",  // Build container images with BuildKit
    "nvm",            // Install and switch between Node.js versions
    "bun",            // Run JavaScript and TypeScript and manage their packages
    "zed",            // Graphical code editor

    /*** Input methods ***/
    "fcitx5",            // Input method framework for English and Burmese input
    "fcitx5-gtk",        // Fcitx5 integration for GTK applications
    "fcitx5-qt",         // Fcitx5 integration for Qt applications
    "fcitx5-configtool", // Graphical settings for Fcitx5 input methods
    "fcitx5-m17n",       // Load m17n input methods in Fcitx5
    "m17n-db",           // Language and input method data for m17n
];

#[rustfmt::skip]
pub const AUR: &[&str] = &[
    /*** Browsing, messaging, and remote access ***/
    "google-chrome",   // Google Chrome stable web browser
    "zen-browser-bin", // Zen desktop web browser
    "viber",           // Viber desktop messaging and calls
    "anydesk-bin",     // AnyDesk remote desktop access client

    /*** Appearance and terminal customization ***/
    "whitesur-icon-theme",      // WhiteSur icons used by the desktop theme
    "gtk-engine-murrine",       // GTK 2 theme engine
    "ttf-victor-mono",          // Victor Mono coding font
    "wallust",                  // Generate desktop color palettes from wallpapers
    "bibata-cursor-theme",      // Bibata mouse pointer theme

    /*** Fingerprint authentication ***/
    "libfprint-2-tod1-goodix-v2", // Driver for supported Goodix fingerprint readers

    /*** Session controls ***/
    "wlogout", // Display the graphical logout and power menu
];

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
// base-devel 1-2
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
// wl-clipboard 1:2.3.0-1
// cliphist 1:0.7.0-2
// grim 1.5.0-2
// slurp 1.5.0-2
// swappy 1.8.0-1
// cava 1.0.0-2
// curl 8.23.0-2
// wget 1.25.0-6
// imagemagick 7.1.2.36-2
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
// # ttf-nerd-fonts-symbols-mono
// # papirus-icon-theme
// # bibata-cursor-theme
