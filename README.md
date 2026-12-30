# Marstek Windows Widget

**English** · [Українська](README_UA.md)

A Windows desktop widget that shows the charge, load and state of a **Marstek Venus** home battery. It talks to the battery over your local network: no cloud and no account.

| Charging | On battery | Two batteries |
|---|---|---|
| ![Charging](docs/charging.png) | ![On battery](docs/outage.png) | ![Two batteries](docs/two-batteries.png) |

<sub>The screenshots show demo data.</sub>

**[Download the installer](https://github.com/has-well/marstek-windows-widget/releases/latest/download/MarstekWidget-Setup.exe)** · 64-bit Windows 10 or 11 · one 1.4 MB file, nothing else to install, no administrator rights needed · interface in English and Ukrainian

## Features

- Charge in percent and Wh, and how long the battery will last or when it will be full.
- Load, grid and solar power, with 12-hour charts.
- How much has been charged since grid power came back.
- Any number of batteries: totals of all of them and a card for each. Click a card to see its details.
- Charge check: compares the percentage with the energy that really passed through the battery and warns about jumps.
- Notifications: power lost or restored, low charge, mode changed.
- A window on the desktop, a tray icon with the percentage, and a card in the notification center (click the clock to open it).
- Battery mode switching (Auto, AI, UPS) where the firmware supports it.
- Smooth animations. They follow the "Animation effects" setting of Windows, and the menu can turn them on or off separately.
- CSV history, an event log, an error log and a diagnostic report.

## Installation

### Step 1. Prepare the battery

1. Add the battery to the **Marstek** app on your phone and connect it to your home network over Wi-Fi or Ethernet.
2. Update the firmware if the app offers it. For Venus A, D and E 3.0, **150 or newer** is recommended: on older versions, polling over the local network sometimes turns Local API off or resets settings.

### Step 2. Turn on Local API

It is off by default, and the widget cannot see the battery without it.

1. Open the **Marstek** app and select your battery.
2. Open the device settings and find **Open API**. Some versions call it **Local API**. The exact place in the menu depends on the app version.
3. Turn it on.
4. Leave the port at **30000**.

**Can't find it?** Update the app and the firmware. If that does not help, contact Marstek support and ask them to enable Local API.

> [!WARNING]
> Local API has no password: any device on your network can control the battery. Do not turn it on in a guest or shared network, and do not open port 30000 to the internet.

> [!NOTE]
> Marstek warns that turning on Open API may disable some built-in features to avoid conflicting commands.

### Step 3. Check the network

- The computer and the battery must be **on the same network of the same router**. The computer can be wired while the battery uses Wi-Fi.
- The battery must not be on a guest network, and Wi-Fi client isolation (AP isolation) must be off.
- It is a good idea to reserve a fixed IP address for the battery in the router settings (DHCP reservation).

### Step 4. Install the widget

1. Download [`MarstekWidget-Setup.exe`](https://github.com/has-well/marstek-windows-widget/releases/latest/download/MarstekWidget-Setup.exe) and run it.
2. If Windows shows a SmartScreen warning, click **More info → Run anyway**. It appears because the file is not digitally signed. The checksum is in [`SHA256.txt`](https://github.com/has-well/marstek-windows-widget/releases/latest/download/SHA256.txt), and you can also [build the program yourself](#building-from-source).
3. Click **Yes**. The widget finds the battery by itself and starts together with Windows.

**To update**, run the installer of the new version. It replaces the old one without questions and starts the widget again. Settings, history and your autostart choice are kept. If the same or a newer version is already installed, it asks first.

## Several batteries

There is no limit on the number of batteries.

### Before you start

1. In the **Marstek** app, turn on Open API (Local API) for **each** battery, as in [step 2](#step-2-turn-on-local-api). It is a separate setting of every battery.
2. Connect all batteries to the same network as the computer. Leave port 30000 on all of them: the widget uses only this port, and the batteries do not disturb each other, because their IP addresses are different.
3. It is better to reserve a fixed IP address for each battery in the router.

### Adding

- **First start:** the widget finds and adds all batteries that answer. There is nothing to choose.
- **Later:** choose `⋯` → **Batteries** → **Add a battery…**. The widget searches the network and adds all new batteries it finds.
- **If nothing is found:** the widget asks for an IP address. Enter it, for example `192.168.1.50`. Repeat for each battery.

### Using

- With two or more batteries, the widget shows the total charge, energy and load on top and a card for each battery below. With one battery it looks as before.
- Click a card to see the charts and details of that battery. Its card gets a blue border, and the items of the menu that control a battery belong to it.
- In `⋯` → **Batteries** you can also choose a battery, rename it, change its address or remove it from the widget. Removing does not change the battery itself, and its history stays in a file.

## The app shows one mode, the battery uses another

It happens: the app shows **UPS**, but the battery itself reports **Manual** and may not back up the power as expected. The widget shows the mode that the battery reports, at the bottom of the window.

- Look at the last line of the widget. If it says **Manual mode**, choose `⋯` → **Battery mode** → **UPS**, even if the app already shows UPS.
- Check it: unplug the battery from the grid for a minute with a load that does not mind losing power.
- On firmware 148 the battery may return to Manual by itself. Marstek [says](https://github.com/MarstekEnergy/aiomarstek/issues/2) that this is fixed in 149 and newer.

## Diagnostics

Everything is in `⋯` → **Diagnostics**:

- **Event log**: power outages, changes of the mode, jumps of the percentage. If the computer is plugged into the battery, the log also shows every interruption of its external power, even a short one.
- **Error log**: lost and refused requests and errors of the widget.
- **Create a report**: one text file with the model, firmware, request statistics, last readings, events and errors. It is made for the support of Marstek or an issue on GitHub. IP and MAC addresses and the names of batteries are removed from it, but look through it before you publish it.

## If the battery is not found

1. Check that Local API is still on: a firmware update may have turned it off.
2. Enter the address yourself: `⋯` → **Batteries** → **Battery address…**. You can see the battery's IP address in the router's device list.
3. Turn off the VPN on the computer for a moment.
4. Close other programs that poll the battery through Local API.

## Settings

Everything is in the `⋯` menu, which also opens with a right click on the widget:

| Item | What it does |
|---|---|
| Batteries | Choose, add, rename or remove a battery, or change its address |
| Battery mode | Auto, AI, UPS. The widget asks for confirmation before sending a command |
| Reserve for time estimates | Affects the estimate only. The real depth of discharge is set in the Marstek app |
| Polling interval | 1 min by default, 2 min on firmware below 150 |
| Card in the notification center | Shows or hides the card |
| Window position | On the desktop, normal, or always on top |
| Solar tile | Shows or hides solar power |
| Compact view | Hides the charts. A double click does the same |
| Animations | Turns the animations of the widget on or off |
| Language | English (default) or Ukrainian |

If several computers watch the same battery, set a longer interval on them, 5 to 10 minutes: frequent requests are not good for the battery.

## Supported models

| Model | Readings | Control |
|---|---|---|
| Venus A | tested on firmware 151 | from firmware 150, including UPS |
| Venus D, Venus E 3.0 | should work, not tested | from firmware 150, including UPS |
| Venus C, Venus E 2.0 | should work, not tested | from firmware 158, without UPS |

Switching to UPS has been tested on a real Venus A with firmware 151. The other commands follow the documentation but have not been tested on a real battery. Several batteries have been tested only with a simulator.

## System load

Measured on one Windows 11 PC with one battery, version 3.0.1:

- About 0.1% of one CPU core on average while you do not touch it.
- About 20 MB of its own memory.
- 1.4 MB on the disk, without additional files.
- Animations are short and run only when something changes. They are skipped while other windows cover the widget.
- The card in the notification center is updated silently, at most once a minute unless the percentage or state changes.
- Each reading adds one short line to the history file.

## Where the data is stored

The widget sends nothing to the internet. Settings, history and the logs are in `%APPDATA%\MarstekWidget`. `settings.json` contains the IP and MAC addresses of the batteries, so do not publish this file.

To uninstall, open **Settings → Apps → Installed apps → Marstek Widget**. The history folder stays, and you can delete it by hand.

## Building from source

Install [Rust](https://rustup.rs) and the **Desktop development with C++** workload of [Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/).

```bat
git clone https://github.com/has-well/marstek-windows-widget.git
cd marstek-windows-widget
build.cmd
```

The script runs the tests and creates `MarstekWidget-Setup.exe`. The installer and the program are the same file: when its name contains `Setup`, it installs itself.

The released file is built on Linux with [llvm-mingw](https://github.com/mstorsjo/llvm-mingw):

```sh
rustup target add x86_64-pc-windows-gnullvm
cargo build --release --package marstek-widget --target x86_64-pc-windows-gnullvm
```

| Folder | Contents |
|---|---|
| `crates/marstek-core` | Protocol, monitoring, calculations, storage and texts. Does not depend on Windows, so its tests run anywhere |
| `crates/marstek-widget` | Window, animations, tray icon, notification card, installation (Win32 and Direct2D) |

The tests use a simulated battery, not a real one. `cargo deny check` looks for vulnerable or unsuitable dependencies.

To publish a new version, change `version` in `Cargo.toml` and push a tag with the same number, for example `v3.0.2`. GitHub Actions runs the tests, builds the installer and creates the release.

Protocol description: [Marstek Device Open API (PDF)](https://static-eu.marstekcloud.com/ems/resource/agreement/MarstekDeviceOpenApi.pdf).

---

This is an unofficial project, not affiliated with Marstek. Use it at your own risk.
