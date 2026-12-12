# Arch system monitor

Run `arch top` from a terminal or open **Arch System Monitor** in the application launcher. The graph button in Quick Settings uses the same terminal chooser. The CLI and launcher use the executable installed at `~/.local/bin/arch`.

```sh
arch top
arch top --cpu --memory
arch top --gpu
arch top --network
arch top --disk
arch top --processes --compact
arch top --refresh 500
arch top --help
```

Section flags can be combined and override the configured list for the session. The default refresh is 1,000 ms. Accepted values range from 250 to 60,000 ms. Disk, GPU, temperature, and battery readings refresh at most every two seconds. Hyprland window updates arrive through its event socket.

## Controls

| Key | Action |
| --- | --- |
| ↑ / ↓, PgUp / PgDn, Home / End | Navigate the application table |
| Enter | Expand or collapse the selected application |
| /, Esc | Edit or leave the filter. Press Esc again to clear it. |
| n / p / c / m / t, r | Sort by name, PID, CPU, memory, or threads. Reverse with r. |
| g, i | Switch between grouped and raw views, or show process details |
| f | Focus a window on its workspace. Repeat to cycle through associated windows. |
| Tab, ] | Cycle network interfaces or GPUs |
| ← / →, [ / } | Scroll the CPU cores or disk mounts |
| F2 | Open settings. Use arrows and Space to edit, and s to save. |
| F9 | Open the SIGTERM confirmation. Press y to confirm or Esc to cancel. |
| q | Quit |

Click a column header to sort, click a process to select it, or click its disclosure arrow to expand it. Scrolling over the disk table scrolls mounts. Scrolling over the process table moves the selection.

## Preferences

F2 saves to `$XDG_CONFIG_HOME/arch/top.json`, or `~/.config/arch/top.json`. The file is optional. An empty interface selects an available default route, with a fallback when that interface goes down. The `arch` theme reads the active Waybar palette through the same theme resolver as the other Arch desktop tools. The `terminal` theme uses the terminal palette.

```json
{
  "refresh": 1000,
  "compact": false,
  "sections": ["cpu", "memory", "gpu", "disk", "network", "processes", "power"],
  "sort": "cpu",
  "descending": true,
  "grouped": true,
  "interface": "",
  "theme": "arch"
}
```

## How to read the measurements

- RAM used is total minus Linux's available memory. Cache is shown separately. CPU frequency is sampled from the first logical CPU. The status line shows one, five, and fifteen minute load averages where space permits.
- Each group's CPU percentage sums CPU time across members. One fully busy logical CPU is 100%. Memory sums resident set sizes, so pages shared between processes can appear in more than one member's RSS. Thread and task counts cover the visible Linux PID namespace and stay constant when you apply a filter. Kernel permissions can limit visibility.
- Application groups use systemd app scopes, process ancestry, and Hyprland window PIDs checked against process start times. Workspace IDs appear for windows that Hyprland can attribute to a visible process. Details show whether each window is tiled or floating. Without Hyprland, process grouping still uses scopes and ancestry, and window focus is unavailable.
- The storage table reports local block filesystems and ZFS mounts. Bind mounts and Btrfs subvolumes that share capacity appear once. Drive I/O is summed across the underlying block devices, including disks behind supported mapper devices. A drive's temperature appears only if its driver exports a readable sensor.
- GPU capabilities depend on the driver. AMD uses DRM and hwmon readings. NVIDIA uses the installed NVML library when available and otherwise uses exposed sysfs sensors. Intel can show frequency and the busiest engine's utilization when readable engine counters or i915 PMU events are available. Integrated GPUs may have no dedicated VRAM. Unavailable readings appear as `N/A`.
- Battery time depends on usable energy and power readings, and stays hidden if the system cannot support an estimate. Desktops with no battery can still show the active power profile when available.
- Termination requires PID file descriptors and permission to signal the selected processes. The monitor verifies the process start time before sending SIGTERM. PID 1 and the monitor itself are protected.

See [the benchmark and validation notes](performance/arch-top.md) for measurements on the development machine.
