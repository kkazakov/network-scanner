# network-scanner

A Linux LAN scanner with a GTK 4 / libadwaita desktop UI: scan an IPv4 range
and list live hosts with their open ports, reverse-DNS names, ICMP round trips,
MAC addresses and vendors.

Inspired by [Angry IP Scanner](https://angryip.org/)
([source code](https://github.com/angryip/ipscan)), an independent Rust
implementation with a GTK interface.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshot-dark.png">
  <img src="docs/screenshot.png" alt="Network Scanner window with sample scan results">
</picture>

*Sample results from the documentation range (`192.0.2.0/24`).*

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/settings-dark.png">
  <img src="docs/settings.png" alt="Settings window with ports, connect timeout and theme">
</picture>

## Features

- IPv4 range scanning; the local network's range is pre-filled at launch.
- Mask dropdown (`/8` … `/32`) that rewrites the From/To range.
- ICMP echo (unprivileged ping sockets) and parallel TCP connect probes.
- Reverse-DNS hostnames, MAC addresses from the kernel neighbour table, and
  vendor names from the bundled IEEE OUI registry.
- Six sortable columns: IP, ports, name, ping, MAC address, MAC vendor.
- Re-scanning marks new hosts blue, changed values per cell, keeps vanished
  hosts red for three completed scans, then removes them.
- Manual device names, keyed by MAC address and stored in
  `~/.config/network-scanner/config.toml`; a manual name renders bright, a
  discovered hostname renders dim.
- Row selection with copy IP, copy hostname, copy MAC address, set name,
  clear name and open-in-browser actions.
- Settings for ports, connect timeout and theme, stored in
  `~/.config/network-scanner/config.toml`.

## Requirements

- Linux with GTK 4.12+ and libadwaita 1.4+ at runtime (Arch, Debian 13+,
  Ubuntu 24.04+).
- Unprivileged ICMP: `net.ipv4.ping_group_range` must include your user.
  Without it the Ping column stays empty, a warning is shown, and hosts are
  still detected through open ports.

## Install

Download the package for your distribution from
[Releases](https://github.com/kkazakov/network-scanner/releases):

| Package | Distribution |
|---|---|
| `network-scanner_0.2.0_amd64.deb` | Debian 13+, Ubuntu 24.04+ |
| `network-scanner-0.2.0-1-x86_64.pkg.tar.zst` | Arch Linux |
| `network-scanner-0.2.0-x86_64.AppImage` | any Linux with GTK 4.12+ and libadwaita 1.4+ |

```sh
sudo dpkg -i network-scanner_0.2.0_amd64.deb
sudo pacman -U network-scanner-0.2.0-1-x86_64.pkg.tar.zst
chmod +x network-scanner-0.2.0-x86_64.AppImage
./network-scanner-0.2.0-x86_64.AppImage
```

## Build from source

```sh
cargo build --release --locked
sudo install -Dm755 target/release/network-scanner /usr/local/bin/network-scanner
```

Packaging lives in `packaging/`; `scripts/release.sh` builds every release
artifact into `dist/`.

## Usage

1. Enter the first and last IPv4 address, and pick a mask if you want the
   range snapped to a subnet.
2. Press **Start**. The same button stops a running scan.
3. Click a column header to sort; click it again to reverse.
4. Select a row and right-click for:
   - **Copy IP** (Ctrl+C while no text field has focus)
   - **Copy hostname**: copies the reverse-DNS name, never a manual name.
   - **Copy MAC address**
   - **Set name**: opens a dialog; the name is stored against the device's
     MAC address and shown in the Name column.
   - **Clear name**: removes the manual name, shown only when one is set.
   - **Open in browser** (Ctrl+1): port 80, otherwise 443, otherwise 8080,
     otherwise plain `http://<ip>`.

Results persist across scans:

- Hosts seen for the first time are blue.
- Changed ports, hostname, MAC or vendor are blue in their cell. A hostname
  appearing where there was none is not counted as a change, and a row with a
  manual name never highlights.
- Hosts that stop responding turn red and are removed after three completed
  scans without a response. A stopped scan never ages results.
- Rows for addresses outside the scanned range are left untouched.

## Limitations

- IPv4 only.
- MAC addresses exist only for hosts on the local network segment.
- Large ranges take a long time; each host probes every configured port with
  the connect timeout.
- The AppImage links against the system GTK/libadwaita; install them first.
- The OUI database covers MA-L assignments and is a point-in-time snapshot
  committed with the source.

## Development

```sh
cargo fmt
cargo test --lib
cargo check --all-targets
```

For a headless UI check, run `gtk4-broadwayd :5 --port=8185`, start the app
with `GDK_BACKEND=broadway BROADWAY_DISPLAY=:5 ./target/debug/network-scanner`
and open <http://127.0.0.1:8185/>.

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).
