<div align="center">

<img src="docs/logo.svg" width="96" alt="Beacon logo">

# Beacon

**A fast, Spotlight-style launcher for Linux, written in Rust.**
Apps, files, settings, a calculator and system commands, all from one search bar.

![Linux](https://img.shields.io/badge/Linux-GTK3-4a86cf?logo=linux&logoColor=white)
![Rust](https://img.shields.io/badge/Rust-2021-b7410e?logo=rust&logoColor=white)
![License: MIT](https://img.shields.io/badge/License-MIT-22c55e)

<img src="docs/screenshots/files-dark.png" width="760" alt="Beacon searching files with a preview pane">

</div>

---

**[Download Beacon v2.0.0 for Linux (amd64 .deb)](https://github.com/Harivignesh-33/Beacon/releases/download/v2.0.0/beacon2_2.0.0_amd64.deb)** · [View releases](https://github.com/Harivignesh-33/Beacon/releases)

> ⭐ If Beacon makes your day a little easier, give the repo a star on GitHub.

## ✨ Features

- **⚡ Instant.** Results in well under a millisecond. The file index is memory-mapped, so it's ready the moment Beacon starts.
- **🧠 Learns from you.** Ranks results by how often and how recently you use them, and remembers what you pick for each query (type `f`, get Firefox).
- **🗂 Apps, files and settings.** One list, grouped, with a **Top Hit** and a live preview pane.
- **🧮 Calculator.** Percentages (`20% of 450`, `120 + 18%`), functions, constants, hex/bin/oct and `255 in roman`. No `eval`.
- **🖥 System commands.** Lock, sleep, restart, Wi-Fi, Bluetooth, mute, Do Not Disturb, dark mode, empty trash and more.
- **🌐 Web shortcuts.** `g`, `yt`, `gh`, `wiki`, `maps`, `so`, `ai` and others, plus a "Search the web" fallback.
- **⌨️ Keyboard-first.** <kbd>Alt</kbd>+<kbd>1</kbd>…<kbd>9</kbd> to launch, <kbd>Tab</kbd> to complete, <kbd>Ctrl</kbd>+<kbd>K</kbd> for actions.
- **🌗 Dark and light themes** that follow the system.

<div align="center">
<img src="docs/screenshots/calculator-dark.png" width="760" alt="Beacon calculator">
<br><br>
<img src="docs/screenshots/settings-light.png" width="760" alt="Beacon finding a settings panel, light theme">
</div>

## 🔍 Search modes

| Type | To |
|---|---|
| `firefox`, `disp`, `report` | Find apps, settings panels and files |
| `= 2^10 / 4` | Force calculator mode |
| `> htop` | Run a shell command |
| `~/Doc…` or `/etc/…` | Browse paths (<kbd>Tab</kbd> completes) |
| `' name` or `f name` | Search files only |
| `g rust gtk` | Web shortcut (Google; also `yt`, `gh`, `wiki`, `ai`, …) |
| `?` | Show help |

## ⌨️ Keyboard

| Key | Action |
|---|---|
| <kbd>Enter</kbd> | Open |
| <kbd>Ctrl</kbd> + <kbd>Enter</kbd> | Secondary action (show in Files, copy formatted, …) |
| <kbd>Alt</kbd> + <kbd>1</kbd>…<kbd>9</kbd> | Open result 1–9 |
| <kbd>Tab</kbd> | Complete |
| <kbd>Ctrl</kbd> + <kbd>K</kbd> | All actions for the selected result |
| <kbd>Esc</kbd> | Close |

## 🚀 Install

### Install the Debian package

Download [`beacon2_2.0.0_amd64.deb`](https://github.com/Harivignesh-33/Beacon/releases/download/v2.0.0/beacon2_2.0.0_amd64.deb), then run these commands from the download folder.

```sh
sudo apt install ./beacon2_2.0.0_amd64.deb
beacon2 --show
```

### Build from source

```sh
sudo apt install libgtk-3-dev          # plus Rust from https://rustup.rs
git clone https://github.com/Harivignesh-33/Beacon.git
cd Beacon
./install.sh
beacon2 --show
```

Then bind it to a shortcut, for example <kbd>Alt</kbd> + <kbd>Space</kbd>, in
**Settings → Keyboard → Custom Shortcuts**, using the command `beacon2 --toggle`.

## 🏗 Project layout

```
core/   matcher, calculator (Pratt parser), mmap'd file index, history (no GUI)
app/    GTK3 UI (gtk-rs), binary `beacon2`
```

## ⚙️ Configuration

`~/.config/beacon2/config.json`, also reachable by typing **Beacon Preferences**.
Theme, accent colour, indexed folders, web shortcuts, hidden apps and more.

## 📄 License

MIT. See [LICENSE](LICENSE).
