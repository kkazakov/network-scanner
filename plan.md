# network-scanner — implementation plan

Rust desktop LAN scanner for Linux, shaped like Angry IP Scanner: range bar on top, sortable result table, status bar. IPv4 ranges only, no other scan modes. Goal of this stage: running via `cargo run`. Installation/packaging is out of scope.

## 1. Stack

| Concern | Choice | Note |
|---|---|---|
| GUI | GTK 4 + libadwaita (gtk-rs) | crates `gtk4` 0.11, `libadwaita` 0.9, `glib`/`gio` 0.22. Native, no GPU requirement. |
| Async | `tokio` 1.x on one dedicated scan thread | UI stays on the GTK main loop. |
| ICMP | `socket2` 0.6: unprivileged `SOCK_DGRAM`/`IPPROTO_ICMP` | Works unprivileged here: `net.ipv4.ping_group_range = 0 2147483647`. If the kernel refuses, ping is disabled and the status bar warns. |
| Reverse DNS | `hickory-resolver` 0.26, system config | async PTR with timeout. |
| Interfaces | `if-addrs` 0.16 | prefix length for pre-fill. |
| Settings | `serde` + `toml` | `~/.config/network-scanner/config.toml`. |
| MAC vendor | IEEE MA-L CSV committed as `assets/oui.csv`, `include_str!` | Snapshot; refresh instructions in README. |

Checked on this machine: rustc 1.99, GTK 4.24.2, libadwaita 1.10.0. Nothing to install.

## 2. Architecture

- **UI thread** (GTK main loop): owns the result store and all widgets.
- **Scan thread**: a `tokio` runtime owning one scan run; spawned on Start, exits on finish or Stop.
- **Channel**: `tokio::sync::mpsc<ScanEvent>` drained by a `glib::spawn_future_local` task on the UI thread. Every store and model mutation happens there.
- **Cancel**: `CancellationToken`. Stop trips it; in-flight probes are dropped.

`ScanEvent`: `Started{generation,total}`, `HostAlive{ip,ping_ms}`, `HostPorts{ip,ports}`, `HostName{ip,name}`, `HostMac{ip,mac,vendor}`, `Progress{done,alive,open}`, `Finished{completed,done,total,alive,open}`, `Warning(msg)`.

```
src/
  main.rs              adw::Application bootstrap
  app.rs               window wiring: range bar, table, status bar
  range.rs             IPv4 range + mask parse/normalise
  netinfo.rs           local network detection for pre-fill
  settings.rs          Settings struct, load/save
  model.rs             Row, RowStatus, sort keys
  store.rs             result store: upsert, missing bookkeeping
  scan/mod.rs          orchestrator: generation, concurrency, cancel
  scan/ping.rs         ICMP echo
  scan/ports.rs        TCP connect probes
  scan/dns.rs          PTR lookup
  scan/arp.rs          /proc/net/arp parse
  scan/oui.rs          OUI map
  ui/results.rs        ColumnView, cell factories, sorter
  ui/settings.rs       preferences window
assets/oui.csv
```

## 3. Range bar

Fields: **From**, **To**, **Mask**, then **Start/Stop** and **Settings**.

- Mask is a dropdown of `/8` … `/32`, each labelled with its dotted mask, e.g. `255.255.255.0 (/24)`.
- Mask selection: `net = from & mask`, `bcast = net | !mask`; From = `net`, To = `bcast`. Network and broadcast addresses are included, as in ipscan.
- From/To commit: invalid input is highlighted and the previous value kept. A reversed pair (From > To) is rejected with the second field marked, never silently reordered; Start refuses until it is fixed. The mask is left untouched.
- Pre-fill at launch: source address the kernel picks for the default route (UDP socket connected to `192.0.2.1:9`, no packets sent), then that interface's prefix from `if-addrs`. Fallback with no route: first non-loopback IPv4 with prefix ≤ 30. On this machine that resolves to `192.168.88.0`–`192.168.88.255` / `255.255.255.0` (wlan0), not docker0 or tailscale0.
- Range is not persisted; it is re-detected each launch.
- While scanning, From/To/Mask and Settings are insensitive; the button reads **Stop**.

## 4. Scan

Per scan run, with generation counter `gen` incremented at Start and a snapshot of the settings taken at Start:

1. Hosts are produced lazily from `from..=to`; a semaphore allows 128 hosts in flight.
2. Per host, in parallel: ICMP echo (up to 2 attempts, 1 s each) and one TCP connect per configured port with the configured timeout. A refused connection is closed; a timeout is filtered; success is open and the socket is dropped.
3. **Alive** = echo reply received **or** at least one port open.
4. Events for an alive host: `HostAlive` at the first sign of life (the row appears at once), `HostPorts` when all port probes finish, `HostMac` from the neighbour table, then `HostName` after the PTR lookup (2 s timeout, detached so it does not hold a scan slot).
5. Dead hosts emit only progress. Progress is throttled (about every 100 ms).
6. On a completed scan the store runs the missing evaluation (§6). On Stop it does not.

Ping and timeout values not exposed in settings (attempt count, ICMP timeout, DNS timeout, concurrency) are constants in `scan/mod.rs`.

## 5. Result columns

| Column | Content | Source | Sort key |
|---|---|---|---|
| IP | dotted quad | scan range | numeric |
| Ports open | ascending, comma separated (`22, 80, 443`) | TCP connect success | open-port count, then lowest port |
| Hostname | PTR name, trailing dot stripped | `hickory-resolver` reverse lookup | case-insensitive text |
| Ping | RTT, e.g. `1.4 ms`; empty when no reply | ICMP echo reply | numeric |
| MAC address | `aa:bb:cc:dd:ee:ff` | `/proc/net/arp`, entries with flag `0x2` | text |
| MAC vendor | organisation name | first 3 octets in `assets/oui.csv` | text |

Empty values sort as the smallest value. Secondary key is always IP ascending.

Changed ports, hostname, MAC address or vendor are drawn in the same blue as a new host, per cell, until the next scan starts. Ping is not highlighted because it changes on every scan, and a hostname that appears where there was none is not a change.

## 6. Row lifecycle (new / missing)

```mermaid
stateDiagram-v2
    [*] --> Alive: first scan started from an empty list
    [*] --> New: found by a scan that started with a non-empty list
    New --> Alive: next scan starts
    Alive --> Alive: seen in scan
    Alive --> Missing: absent in a completed scan
    New --> Missing: absent in a completed scan
    Missing --> Alive: seen again
    Missing --> [*]: absent in the 3rd consecutive completed scan
```

- **Blue** (`New`): the IP was not in the results when the current scan started, and the list was not empty at that moment. Cleared to normal when the next scan starts. A scan from an empty list never marks blue.
- **Red** (`Missing`): evaluated only when a scan completes. `missed = gen − last_seen_gen`; `missed` 1 or 2 → red; `missed ≥ 3` → row removed. A stopped scan never marks or removes.
- **Blue cells** (`changed`): a field that differs from the previous scan is marked blue on that cell only, until the next scan starts. First sight of a host is not a field change; the row-level blue covers new hosts.
- A red row keeps its last known data; colour is the only indicator. When the host is seen again all fields are replaced by what the new scan observed.
- Rows whose IP is outside the range being scanned are left untouched, not counted as missing.

## 7. Table, selection and shortcuts

`gtk::ColumnView` over a `gio::ListStore` of boxed row objects, with a `gtk::CustomSorter` reading the active sort column and direction. Header click sorts ascending; a second click on the same column toggles to descending. Default: IP ascending. Rows are inserted at their sorted position while scanning; cells update in place.

Rows are selectable (single selection, no autoselect). Right-clicking the table opens a menu for the selected row:

- **Copy IP**, also Ctrl+C while no text field has focus.
- **Copy hostname**, disabled when the selected host has no name.
- **Copy MAC address**, disabled when the selected host has no MAC.
- **Open in browser**, also Ctrl+1: port 80 over HTTP, else 443 over HTTPS, else 8080 over HTTP, else plain `http://<ip>` so a port can be typed. The URL choice is unit-tested.

Right-click does not change the selection; select the row first.

## 8. Settings

`adw::PreferencesWindow` with two groups:

- **Scanning**
  - **Ports**: text entry, comma or space separated. Parsed to `Vec<u16>`, validated to 1–65535, deduplicated, sorted.
  - **Connect timeout (ms)**: spin button, 50–60000.
- **Appearance**
  - **Theme**: Follow system, Light or Dark. Applied immediately through `adw::StyleManager`; saved with the other settings on close.

Defaults: ports `22, 80, 443, 8080, 554`; timeout `2000`; theme follows the system. Saved on close to `~/.config/network-scanner/config.toml`:

```toml
ports = [22, 80, 443, 8080, 554]
connect_timeout_ms = 2000
theme = "system"
```

## 9. Status bar

State text (Ready / Scanning / Stopped / Finished in N s), progress bar over done/total, counts (IPs in range, alive, with open ports), and warnings such as "ICMP unavailable: ping disabled".

## 10. Milestones

Each ends with a running app.

| # | Deliverable | Check |
|---|---|---|
| M1 | Cargo project, window, range bar, empty table, status bar; range/mask logic; pre-fill | Window opens with the LAN range pre-filled; mask `/25` rewrites From/To; unit tests for range/mask |
| M2 | Scan engine: ping, ports, alive, progress, Start/Stop | Rows appear with IP/Ports/Ping; `127.0.0.1`–`127.0.0.1` shows local open ports; Stop halts within about the connect timeout |
| M3 | Hostname, MAC, vendor | LAN scan fills all six columns |
| M4 | Sorting, colours, new/missing lifecycle | Sort by each column; re-scan after a device leaves and returns shows blue, red, then removal on the third absence |
| M5 | Settings dialog and persistence | Ports/timeout change behaviour on the next Start and survive a restart |
| M6 | Polish, README (run, OUI refresh) | Full pass over the checklist below |
| M7 | Row selection, context menu and shortcuts, per-field change markers, theme switch | Select a row, copy IP/MAC from the menu and Ctrl+C, URL choice unit-tested; changed port shown blue; theme toggles light/dark |

## 11. Verification

Unit tests, all on pure logic: range/mask normalisation, port-list parsing, `/proc/net/arp` parsing, OUI parsing and lookup, browser URL priority, theme serialisation, and the store lifecycle driven by synthetic scan generations (new, missing 1, missing 2, removal on 3, recovery, stopped scan, empty-list start, per-field change flags, first hostname arrival, hostname rename).

Manual checklist: pre-fill; mask dropdown; Start/Stop; sort each column both ways; blue on re-scan with a new host; changed port marked blue; red and removal after 3 scans; row selection and context menu (copy IP/hostname/MAC, Ctrl+C, Ctrl+1); light/dark theme; settings persistence.

## 12. Known limits

- MAC address is available only for on-link IPv4 hosts that have a complete entry in the kernel neighbour table. IPv6 is not supported.
- Without ICMP permission (restricted `ping_group_range`, not root) the Ping column stays empty and a warning shows; hosts are still detected through open ports.
- Hostname depends on the system resolver; a slow resolver delays only that cell.
- Large ranges (roughly /16 and bigger) run for a long time and can exhaust ephemeral ports through many connect attempts. Concurrency is a constant for now.
- OUI data covers MA-L assignments only, as a point-in-time snapshot.

## 13. Decisions taken

Override any of these before M1.

1. GTK 4 + libadwaita rather than egui, iced or Tauri.
2. Blue lasts until the next scan starts; never shown for a scan started from an empty list.
3. Only completed scans advance the missing counter; a stopped scan never marks red or removes.
4. Rows outside the scanned range are untouched.
5. Red rows keep last-known data.
6. Alive = ICMP reply or any open port.
7. Mask snaps From to the network address.
8. Range is re-detected each launch; only settings are persisted.
9. Changed values are highlighted per cell for hostname, ports, MAC and vendor; Ping is excluded because it changes every scan.
10. The context menu acts on the selected row; right-click does not change the selection.
11. Theme defaults to Follow system; unlike the other settings it is applied immediately, but still saved on close.
12. Mask is a fixed dropdown of `/8` … `/32`; typed masks (`/24`, `255.255.255.0`) are gone.
13. A hostname appearing where there was none is not flagged; renames and losing an existing name are.
14. Columns are IP, Ports open, Hostname, Ping, MAC address, MAC vendor; the sort keys are unchanged.
