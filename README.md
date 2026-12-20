# SplendidRS v2.0.0

A **Material 3 Expressive** Rust remake of **ASUS Splendid (`3.22.0005`)**, designed to match **LiteCleaner** and **nacodex-rust** identically (embedded Roboto fonts, exact Dark & Light palettes with `#4F8CFF` / `#1D4ED8` accent, vertical sliding Light/Dark/System theme toggle, morphing pills, chunky sliders, animated switches, floating pill toasts, **no system tray**), tailored for **ASUS ROG Strix GL553VD** with **AUO `B156HAN02.1` (`AUO76A8`)**.

## Deliverables

- **Standalone executable:** `dist\SplendidRS.exe` (6.45 MB, embedded multi-size `.ico`, PerMonitorV2 DPI-aware manifest, no UAC prompt)
- **Installer:** `dist\setup.exe` (4.24 MB, Inno Setup 6 modern wizard, Start Menu + optional Desktop shortcut, clean uninstall)
- **Embedded measured profile:** `assets\B156HAN02_1.icm` (`X-Rite i1Pro 2`, Notebookcheck ThinkPad E590 review)
- **Exported panel-key ICM:** `GL553VD_8086_AF0676A8.icm`

## Features

- **Exact Material 3 Expressive UI** matching `LiteCleaner` and `nacodex-rust`:
  - Roboto Regular / Medium / Bold + Consolas monospace
  - Dark & Light palettes + animated vertical **Light / Dark / System** pill switcher (reads Windows `AppsUseLightTheme`)
  - Left navigation rail: **Display**, **Panel & ICM**, **Settings**
  - Morphing mode cards, `m3_segmented_pill`, `m3_switch`, `m3_chunky_slider`, floating `ToastManager` pills
- **No system tray & full persistence:**
  - All settings (theme, mode, Eye Care level, Vivid intensity, Manual sliders, calibration toggle, custom ICM path, display target, startup/behavior toggles) save immediately to `%APPDATA%\SplendidRS\config.json`
  - Closing the window exits cleanly **while keeping your gamma LUT calibration active in Windows** (optional toggle if you prefer restoring on exit)
  - Optional **"Apply saved profile on Windows login"** toggle runs `SplendidRS.exe --apply` silently at sign-in and exits immediately
  - *Note:* Windows automatically clears the Magnification API (`MagSetFullscreenColorEffect`) saturation matrix when its owning process closes; gamma LUT, color temperature, Eye Care, and X-Rite calibration remain active.
- **4 Core Splendid Modes + 6 GL553VD GameVisual Presets:**
  - **Normal** — Built-in real X-Rite i1Pro 2 `vcgt` curve (`R 100.0% · G 98.4% · B 94.8%`) or custom `.icm` import
  - **Eye Care** — 5-level blue-light filter (`-10%` to `-40%` blue, `5800K` → `3950K`)
  - **Vivid** — Intensity slider + optional true saturation matrix (while open)
  - **Manual** — Warm ↔ Cool color temp (`3800K–9500K`) + expandable Gamma, Contrast, Brightness, Saturation, R/G/B gains
  - **GameVisual Extra** — `Scenery`, `Racing`, `Cinema`, `RTS / RPG`, `FPS`, `sRGB`

## Build From Source

```powershell
$env:RUSTC = "$env:USERPROFILE\.rustup\toolchains\stable-x86_64-pc-windows-gnu\bin\rustc.exe"
$env:RUSTFLAGS = '-C link-self-contained=yes'
& "$env:USERPROFILE\.rustup\toolchains\stable-x86_64-pc-windows-gnu\bin\cargo.exe" build --release --offline
Copy-Item 'target\release\SplendidRS.exe' 'dist\SplendidRS.exe' -Force
& "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe" 'installer.iss'
```
