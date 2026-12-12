# Arch top validation and benchmark

Measured on Arch Linux with kernel 7.3.8, Hyprland 0.57.2, a 12-thread Intel Core i5-1335U, 23.1 GiB RAM, Intel integrated graphics, an NVMe drive, Wi-Fi, and a laptop battery. Compared a release build of `arch top` with btop 1.4.8.

Both monitors used a 120 × 36 PTY and a 1,000 ms refresh interval. Arch used its default grouped view. btop used its default panels with the process tree enabled. The two programs ran one at a time, with test order alternating and the same CPU-bound `yes` process running throughout. Each of three trials per monitor warmed up for about two seconds, then measured for 12 seconds.

| Measurement | arch top | btop |
| --- | ---: | ---: |
| CPU time as a share of one core | 0.333% | 0.583% |
| Resident memory | 26.71 MiB | 7.62 MiB |
| Startup to the first populated process screen | 79.42 ms | 66.03 ms |
| Filter keystroke to visible terminal update | 3.43 ms | 4.52 ms |

CPU and RSS came from `/proc/PID/stat`. The table reports median trials and includes all monitor threads. Startup and input timestamps include PTY transfer and decoding by pyte. Input latency is the median of twelve keystrokes per monitor in an already-open filter. RSS includes shared library mappings. These are short, single-machine measurements. Differences in rendering, process grouping, and driver access make broader comparisons workload dependent.

[Raw results](arch-top-measurements.json) · [Benchmark chart](arch-top.html)

## Functional validation

- Exercised the dashboard at 120 × 36, 80 × 24, 52 × 20, 32 × 11, and 12 × 5, with an additional live resize to 70 × 22. Verified that the footer stayed at the bottom and that the process table retained usable space.
- Checked CPU utilization, frequency and temperature, RAM and swap, Intel GPU frequency and missing sensor labels, NVMe filesystems, temperature and throughput, Wi-Fi rates and totals, and battery charge, power profile, power draw, estimate, and health.
- Tested filtering, sorting, group expansion, scrolling, raw view, setup, persistence, and cancellation. Verified SIGTERM only against a disposable process.
- Opened a disposable Ghostty window while the monitor was running, moved it to another Hyprland workspace, and used the process table to focus it across workspaces.
- Checked terminal mode and alternate-screen restoration after normal exit and signals. Also checked that a disconnected PTY exits and that noninteractive launches fail before changing terminal modes.
- The host did not expose Intel engine utilization to the unprivileged monitor. AMD, NVIDIA, other disk transports, and battery-free hardware were unavailable for live testing. The old Hyprland dispatcher fallback was also unavailable for live testing.
