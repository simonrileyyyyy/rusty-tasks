# Rusty Tasks

A fast, light task manager for Windows 11, written in Rust. It looks and works like Windows Task Manager, wears the look of [Rusty Files](https://github.com/gelenmedya/rustyfiles), and runs fine when Rusty Files replaces Explorer as the Windows shell.

- Opens in about a third of a second; one 6 MB `.exe`, nothing to install.
- About 95 MB of memory and well under 1% CPU while it updates every second.
- All data is gathered on a background thread; the window only redraws when something changed, so it never stutters.

## What it does

| Page | What you get |
|---|---|
| **Processes** | Apps, background processes and Windows processes, grouped per app with real icons and names. CPU, memory, disk and GPU per app, shaded by how busy they are. End task, set priority, open file location, search online. |
| **Performance** | Live 60-second graphs: CPU (overall or every logical processor), memory with its composition, every disk (active time, read/write), every network adapter, and the GPU (3D, Copy, Video Encode/Decode engines and dedicated memory). |
| **Startup apps** | Everything that starts with Windows (Run keys and Startup folders), enabled or disabled exactly the way Windows Task Manager does it (`StartupApproved`), so both apps agree. |
| **Details** | Every process with its PID, CPU, memory, disk, GPU and GPU memory. |
| **Settings** | Appearance, update speed (high, normal, low, paused), always on top, start page, Ctrl+Shift+Esc, restart as administrator. |

Keys: `Ctrl+F` search, `Delete` end the selected task, `F5` refresh now, `Esc` clear the search.

It won't end processes Windows can't live without (`csrss`, `wininit`, `lsass`, …) and asks before ending any other Windows process.

## Works with Rusty Files

Rusty Tasks is made to sit next to Rusty Files:

- **Same look.** The colours are Rusty Files' built-in theme over Mica, with the same shade of your Windows accent colour, the same selection pill, row height and corners.
- **Follows your Rusty Files appearance, live.** With *Settings → Appearance → Match Rusty Files* (the default when Rusty Files is installed) it reads `%APPDATA%\rustyfiles\settings.toml` and follows:
  - the theme: System, Light, Dark or **Black**;
  - a theme from *Rusty Files → Settings → Add-ons → Themes* (Charcoal, Deep Tide, Glacier, …): its `theme.toml` colours are used as Rusty Files uses them;
  - a custom accent colour;
  - the background material: Mica, Mica Alt, Acrylic/Glass, or Solid.

  Change any of them in Rusty Files and Rusty Tasks changes within a second.
- **The Dock's and Start's "Task Manager" open Rusty Tasks.** Rusty Files' Dock (right-click menu, or the icon from *Show Task Manager in the Dock*) and Start start `taskmgr.exe`. Turn on *Settings → Ctrl+Shift+Esc → Open Rusty Tasks with Ctrl+Shift+Esc instead* and all of those, plus Ctrl+Shift+Esc itself, open Rusty Tasks. Pressing it again brings the open window to the front instead of starting a second copy.
- **"Open file location" opens in Rusty Files** when it is installed.
- **No Explorer needed.** Nothing in Rusty Tasks starts or relies on `explorer.exe`, so it is safe when Rusty Files is your shell; icons are read straight from the programs' files, without loading Explorer add-ons.

## Install

Download `rustytasks.exe` from [Releases](../../releases), put it anywhere (for example `%LOCALAPPDATA%\Programs\RustyTasks`) and run it. To make Ctrl+Shift+Esc open it, use the button in its Settings; Windows asks for permission once.

**Undo the Ctrl+Shift+Esc change** with the button in Settings, or:

```
reg delete "HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options\taskmgr.exe" /v Debugger /f
```

Rusty Tasks keeps its settings in `%APPDATA%\RustyTasks\settings.txt`.

## Build

Windows 10/11 with the Rust MSVC toolchain and the Windows SDK:

```
cargo build --release
```

The `.exe` is `target\release\rustytasks.exe`. Its icon is drawn in code (`src/icon_art.rs`) and embedded at build time.

| File | What's in it |
|---|---|
| `src/collect.rs` | the background collector: processes (sysinfo) and Windows performance counters (CPU utility, disks, network, GPU engines and memory) |
| `src/app.rs` | the interface (egui) |
| `src/rf_theme.rs` | reading Rusty Files' appearance and themes |
| `src/startup.rs` | startup apps |
| `src/win.rs` | Win32: counters, ending tasks, priorities, icons, registry, Mica |

## Credits

The look follows [Rusty Files](https://github.com/gelenmedya/rustyfiles) by Özer Güzel, MIT licensed; see [NOTICE.md](NOTICE.md). Rusty Tasks is not made by or affiliated with the Rusty Files project.

MIT licensed; see [LICENSE](LICENSE).
