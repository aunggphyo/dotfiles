# Outline VPN on Arch Linux

Run `sudo ~/scripts/vpn-up.sh` to connect and `sudo ~/scripts/vpn-down.sh` to disconnect. The scripts manage host IPv4 TCP and UDP through Shadowsocks. The transport to the Outline server can use IPv4 or IPv6. A temporary nftables firewall blocks ordinary IPv6 egress and off-tunnel DNS. No systemd service or NetworkManager profile is installed.

**Automatic disconnect restores ordinary internet access.** A detached Bash monitor checks the uplink and tunnel every ten seconds. It disconnects on a change to the selected family's uplink routes, a change in nameservers while router DNS redirection is active, loss of the TUN attachment, or three consecutive failed HTTPS checks. Each check has an eight-second timeout. Applications can use the physical connection again after restoration. Reconnect explicitly after roaming or recovering from an outage.

## Waybar controls

Click the VPN shield to open VPN Control. The Outline tab shows its current state and one action button. The ExpressVPN tab contains the existing dashboard, power control and locations. Selecting a tab only changes the view.

| Outline state | Button action |
| --- | --- |
| Disconnected | Start connecting. The desktop polkit agent handles authentication. |
| Connecting | Cancel the current startup and let the up script roll back partial changes. |
| Connected | Run the down script. |
| Cleaning up | Wait for the operation to finish. Additional clicks have no effect. |
| Error | Read the tooltip. Clicking retries setup or runs recovery if session state remains. |

Waybar runs the existing desktop binary as the login user. ExpressVPN uses `--vpn`; Outline uses `--outline`. Only the fixed scripts under `/usr/local/lib/outline-vpn/` run through `pkexec`. Install both scripts together when updating them. The credentials remain under `/etc/outline/`. The integration uses the existing polkit policy and desktop authentication agent.

The Outline worker holds an operation lock across authentication and cleanup. During startup it keeps a control pipe open to the up script. Cancellation or loss of that pipe before commit triggers the script’s rollback. After the HTTPS and DNS checks pass, the script publishes the daemon PID, its start time, and the interface index in `/run/outline-vpn.ready`. A restarted Waybar checks these against the live process and TUN interface before showing Connected. The Bash watchdog continues to handle later network failures.

To inspect the displayed Outline state without changing either connection, run:

```bash
~/.local/bin/dotfiles-desktop --outline status
```

## How the scripts were built

1. **Check what the installed binary does.** We inspected `sslocal --version` and `sslocal --help`, then ran version 1.25.0 in an isolated Linux network namespace with dummy credentials. It created `tun0`, assigned `10.255.0.1/24`, and held the TUN file descriptor open. Linux installed a route for that subnet. Internet traffic still used the original default route, so the script needed to install its own routing policy.
2. **Give the encrypted connection a path out.** Before changing routes, the up script resolves the host in the access key and asks the kernel how to reach that IP. It records the uplink, gateway, and source address. In routing table 51888, a host route sends the encrypted Shadowsocks connection over that uplink. The IPv4 default in the same table sends application traffic to `tun0`. The more specific host route prevents the client from sending its own connection back into the tunnel.
3. **Verify the data path before reporting success.** The script checks the TUN address and the daemon’s open descriptor, then binds an HTTPS request to `tun0` and reads the observed exit IPv4. It also checks system name resolution. With systemd-resolved active, it requests an uncached DNS answer.
4. **Make each change reversible.** The up and down scripts share a lock. Before each route or rule addition, the up script records its exact deletion command under `/run/outline-vpn/`. Disconnect and startup rollback replay those records in reverse order. Cleanup identifies processes by PID and start time, checks the session token on the firewall table, and lets the kernel remove the temporary TUN when the daemon closes it. NetworkManager keeps ownership of the physical defaults throughout.

## What fixed startup on this machine

| Message or symptom | Cause | Fix |
| --- | --- | --- |
| `./outline-vpn.sh` gave “no such file or directory”; `./vpn-up.sh` asked for sudo | The repository has separate connect and disconnect scripts. Both need privileges to manage the host network. | From the repository root, run `sudo ./vpn-up.sh` or `sudo ./vpn-down.sh`. |
| `Missing dependency: sslocal` even though `sslocal --version` worked | The interactive shell found the Cargo installation in `~/.cargo/bin`. The root script searches system binary directories. | Copy the verified binary once with `sudo install -o root -g root -m 0755 "$HOME/.cargo/bin/sslocal" /usr/local/bin/sslocal`. |
| `Incompatible IPv4 policy routing` | An existing priority-50 rule looked up specific routes in the main table with `suppress_prefixlength 1`. The first script reserved priority 50. | The script now chooses priority 49 for this rule layout. The existing priority-50 and priority-70 rules stay in place. Check with `ip -4 rule show`. |
| `Cannot read, decode or resolve the configured Outline key` | The private file was in the repository and `/etc/outline/` was missing. The key also had a `type=tcp` URL parameter the parser originally rejected. | Install the private file using the commands below. The parser accepts `type=tcp` and gives distinct messages for a missing file, an invalid key, and a hostname lookup failure. Keep the example file filled with placeholders. |
| `System DNS server is outside the tunnel` | NetworkManager supplied the Wi-Fi router, `192.168.100.1`, as the system resolver. Its LAN route would send port-53 traffic outside the VPN. | The session firewall redirects TCP and UDP queries addressed to that configured LAN resolver to `1.1.1.1` and checks that the outgoing interface is `tun0`. The script leaves `/etc/resolv.conf` in NetworkManager’s hands. |

If the repository already contains your configured private `outline.env`, install it from the repository root. The second command replaces the active credentials in `/etc/outline/outline.env`.

```bash
sudo install -d -o root -g root -m 0700 /etc/outline
sudo install -o root -g root -m 0600 outline.env /etc/outline/outline.env
sudo ./vpn-up.sh
```

## How the fixes were verified

The integration tests used real `sslocal` and `ssserver` processes in separate network namespaces, with local HTTPS and DNS endpoints. They exercised IPv4 and IPv6 uplinks, multiple default routes, duplicate startup, repeated disconnect, server failure, and a gateway change during a session.

For the router-DNS regression, the simulated router and tunneled resolver returned different answers to the same query. TCP and UDP both returned the router’s answer before connection, the tunneled answer while connected, and the router’s answer after disconnect. The UDP test reused the same socket across all three stages. This checked that the temporary DNS translation stopped applying immediately on disconnect. For a live deployment, compare the reported public exit with the server operator’s expected address using the verification commands below.

## Install

From the repository root on Arch, install the dependencies and check the binary available to root.

```bash
sudo pacman -Syu --needed shadowsocks-rust iproute2 nftables jq python curl systemd util-linux coreutils gawk grep diffutils
sslocal --version
sslocal --help
```

The installed binary must list `tun` under `--protocol`, plus `--tun-interface-name`, `--tun-interface-address` and `--outbound-fwmark`. On machines with a different package version or a build missing TUN, build the tested upstream version as an ordinary user and install the resulting binary into the scripts' root-owned search path.

```bash
sudo pacman -S --needed rust base-devel
cargo install --locked --version 1.25.0 --features local-tun shadowsocks-rust
sudo install -o root -g root -m 0755 ~/.cargo/bin/sslocal /usr/local/bin/sslocal
/usr/local/bin/sslocal --version
```

Arch provides the package in Extra. Upstream documents the optional TUN feature. [Arch package](https://archlinux.org/packages/extra/x86_64/shadowsocks-rust/) · [Upstream 1.25.0 features](https://docs.rs/crate/shadowsocks-rust/1.25.0/source/Cargo.toml.orig)

Install the two scripts together. The up script shares locking and recovery functions with the down script. The symlinks provide the requested home-directory commands while the installed implementations are root-owned. Run the symlink commands only if those names are free.

```bash
sudo install -d -o root -g root -m 0755 /usr/local/lib/outline-vpn
sudo install -o root -g root -m 0755 vpn-up.sh vpn-down.sh /usr/local/lib/outline-vpn/
mkdir -p ~/scripts
ln -s /usr/local/lib/outline-vpn/vpn-up.sh ~/scripts/vpn-up.sh
ln -s /usr/local/lib/outline-vpn/vpn-down.sh ~/scripts/vpn-down.sh

sudo install -d -o root -g root -m 0700 /etc/outline
sudo install -o root -g root -m 0600 outline.env.example /etc/outline/outline.env.example
sudo cp --no-clobber /etc/outline/outline.env.example /etc/outline/outline.env
sudo chown root:root /etc/outline/outline.env
sudo chmod 0600 /etc/outline/outline.env
sudoedit /etc/outline/outline.env
```

Paste the static `ss://` key and its hostname or IP into the single-quoted assignments. Use the host from the key, without a port. The parser accepts SIP002 and legacy Base64 keys with Outline AEAD ciphers. It rejects dynamic keys, plugin parameters and transport prefixes. If the operator has confirmed the server's public exit IPv4, set `OUTLINE_EXPECTED_EXIT_IPV4` to require an exact match at connect time. The server can exit through a different IP from its listening address.

The installed 1.25.0 supports `--server-url`, which takes the credential as a literal process argument. These scripts use its secure `-c` alternative. The root-only JSON file in `/run` contains the decoded credential and pinned numeric endpoint. It is removed once `sslocal` attaches. The daemon receives `-U --protocol tun --tun-interface-name tun0 --tun-interface-address 10.255.0.1/24` and a socket mark. Its output is suppressed.

## Connect and verify

Record the current defaults and DNS settings for comparison. Then connect.

```bash
ip -4 route show default
ip -6 route show default
resolvectl status                    # when resolved is active
sudo ~/scripts/vpn-up.sh
ip -br addr show tun0
ip route show
ip -6 route show
ip -4 rule show
ip -4 route show table 51888
ip -4 route get 1.1.1.1
resolvectl status                    # look for DNS servers and ~. on tun0
curl -4 --noproxy '*' https://ipinfo.io/json
```

Expect `10.255.0.1/24` on `tun0`, and `dev tun0` for the route to `1.1.1.1`. A TUN link commonly reports operational state `UNKNOWN`. The startup check inspects the daemon's open TUN descriptor and makes a certificate-verified HTTPS request through that interface. Compare its reported exit and ipinfo's `ip` field with the operator's expected public exit. The HTTPS check uses Cloudflare at `1.1.1.1` and the system name lookup checks `example.org`.

The ordinary main-table defaults remain visible. A rule at priority 50 (or earlier when an existing main-table rule suppresses the default route) selects a session table with its own IPv4 default, the physical host route to the pinned peer, and directly attached RFC1918 networks on that uplink. The kernel selects the original gateway and device for the peer before setup, including when several defaults have different metrics. For an IPv6 peer, inspect `ip -6 rule show` and `ip -6 route show table 51888`. The firewall permits marked Shadowsocks traffic to that exact endpoint plus DHCP and IPv6 neighbor discovery for link maintenance. Physical LAN access is limited to the captured IPv4 subnets. Existing container forwarding and other VPN paths can be restricted during a session. Shadowsocks relays TCP and UDP, so ping is unsuitable as a tunnel health check.

With systemd-resolved, only the temporary TUN link receives DNS servers `1.1.1.1` and `1.0.0.1`, DNS default-route eligibility and the root routing domain `~.`. The firewall blocks off-tunnel DNS, DNS-over-TLS/QUIC on port 853, mDNS and LLMNR even if resolved selects a more specific physical-link domain. Those local names may become unavailable. For an IPv4 nameserver on the attached private LAN (such as the Wi-Fi router supplied by DHCP), nftables redirects host TCP and UDP queries on port 53 to `1.1.1.1` through the tunnel. Removing the session firewall restores the original destination, including for reused UDP sockets. Private names known only to the router may be unavailable while connected. Other non-stub nameservers must route through the tunnel. The scripts leave `/etc/resolv.conf` untouched. The initial lookup of an endpoint hostname uses the pre-VPN resolver. Configure a numeric endpoint in the key and host field if you need to avoid that bootstrap query. [systemd-resolved routing documentation](https://www.freedesktop.org/software/systemd/man/latest/systemd-resolved.service.html)

## Disconnect and verify

```bash
sudo ~/scripts/vpn-down.sh
ip -br link
ip -4 route show default
ip -6 route show default
ip -4 rule show
ip -6 rule show
sudo nft list tables
resolvectl status                    # when resolved is active
curl -4 --noproxy '*' https://ipinfo.io/json
```

Check that the session rule, `tun0`, its DNS settings, and `inet outline_vpn` are gone. Routes and DNS should reflect the current NetworkManager connection, including legitimate DHCP updates during the session. Repeating down is safe. Recovery information and process identities live under root-only `/run/outline-vpn/`. The empty sibling lock file survives disconnect so concurrent invocations always lock the same inode.

## Troubleshooting

| Symptom | Check or recovery |
| --- | --- |
| Missing TUN or unsupported option | Check `ls -l /dev/net/tun` and the root-installed binary's help. On a host with the kernel module available, run `sudo modprobe tun`. |
| Key rejected | Check root ownership, directory mode 700 and file mode 600 with `sudo stat`. Use one single-quoted assignment per line and a supported static key. Avoid posting the key or running the scripts with shell tracing. |
| Setup reports a collision | Inspect `ip -d link show`, both families' rules, and `sudo nft list tables`. Setup reserves tun0, table 51888 and inet outline_vpn. It refuses an incompatible higher-priority rule or overlap with the TUN subnet. |
| HTTPS validation fails | Verify the endpoint and port, server password, TLS trust store and clock. The Outline server must allow outbound HTTPS to the probe. Probe failure rolls back. A working tunnel also disconnects if the probe service itself stays unavailable. |
| DNS fails | Use `resolvectl status` and `readlink -f /etc/resolv.conf`. For resolved, use its stub configuration. Queries to a configured IPv4 LAN resolver use Cloudflare through the tunnel. Confirm the Outline server supports UDP and permits the selected DNS service. |
| Session disappears after roaming | Inspect `journalctl -t outline-vpn`, wait for NetworkManager to finish reconnecting, then run up again to resolve the peer and capture its new path. |
| Interrupted setup or teardown | Run down again. It uses exact recorded rule/route selectors, pidfds and a firewall ownership token. A cleanup error retains recovery state. Keep that directory in place and inspect the reported object before retrying. |
