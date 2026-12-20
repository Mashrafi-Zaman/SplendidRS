# SplendidRS v2.0.1

A **Material 3 Expressive** Rust remake of **ASUS Splendid (`3.22.0005`)**, designed to match **LiteCleaner** and **nacodex-rust** identically (embedded Roboto fonts, exact Dark & Light palettes with `#4F8CFF` / `#1D4ED8` accent, vertical sliding Light/Dark/System theme toggle, morphing pills, chunky sliders, animated switches, floating pill toasts, **no system tray**), tailored for **ASUS ROG Strix GL553VD** with **AUO `B156HAN02.1` (`AUO76A8`)**.

## Deliverables

- **Standalone executable:** `dist\SplendidRS.exe` (6.88 MB / 7,216,128 bytes, embedded multi-size `.ico`, PerMonitorV2 DPI-aware manifest, no UAC prompt)
- **Installer:** `dist\setup.exe` (4.36 MB / 4,571,099 bytes, Inno Setup 6 modern wizard, Start Menu + optional Desktop shortcut, clean uninstall including removing `HKCU\...\Run\SplendidRS`)
- **Embedded measured profiles (`assets\profiles\`):** 7 real X-Rite i1Pro 2 `B156HAN02.1` profiles from Notebookcheck plus a computed **7-Unit Average**:
  - `e590_b156han02_1.icm` — ThinkPad E590 *(Default, nearest to 7-unit average)*
  - `e15_gen2_b156han02_1.icm` — ThinkPad E15 Gen 2
  - `ideapad5_b156han02_1.icm` — IdeaPad 5 15IIL05
  - `gf63_9sc_b156han02_1.icm` — MSI GF63 Thin 9SC (`AUO21ED`)
  - `l15_b156han02_1.icm` — ThinkPad L15
  - `gf63_8rc_b156han02_1.icm` — MSI GF63 8RC (`AUO21ED`)
  - `t15_gen2_b156han02_1.icm` — ThinkPad T15 Gen 2
- **Exported panel-key ICM:** `GL553VD_8086_AF0676A8.icm`

## Features & Behavior

- **Exact Material 3 Expressive UI** matching `LiteCleaner` and `nacodex-rust`:
  - Roboto Regular / Medium / Bold + Consolas monospace
  - Dark & Light palettes + animated vertical **Light / Dark / System** pill switcher (reads Windows `AppsUseLightTheme` and syncs native DWM titlebar)
  - Left navigation rail: **Display**, **Panel & ICM**, **Settings**
  - Morphing mode cards, `m3_segmented_pill`, `m3_switch`, `m3_chunky_slider`, floating `ToastManager` pills
- **No system tray & full persistence:**
  - All settings save immediately to `%APPDATA%\SplendidRS\config.json` (including `custom_icm_hwid` scoping custom `.icm` imports to the display they were imported for; legacy configs with `"Srgb"` migrate to `Normal`, and legacy custom ICM configs without `custom_icm_hwid` apply only to `B156HAN02.1`).
  - Per-display true original and last-applied gamma ramps persist in `%APPDATA%\SplendidRS\ramp_state.json`, so **Restore Original** never restores SplendidRS's own curve on reopen.
  - Closing the window exits cleanly **and keeps your gamma LUT active** (flushing any in-progress transition first). If `restore_on_exit` is enabled or you click **Quit & Restore Original**, transitions cancel and the true original ramp is restored.
  - Sleep/wake guard runs every 30 seconds while the app is open and not bypassed (scheduled via `ctx.request_repaint_after`). Reapplying after wake while the app is closed is intentionally not performed (no background service or scheduled task).
  - Optional **"Apply saved profile on Windows login"** switch runs `SplendidRS.exe --apply` silently at sign-in and exits immediately. Uninstalling removes this `HKCU\...\Run` entry.
  - *Note:* Windows clears the Magnification API (`MagSetFullscreenColorEffect`) saturation matrix when its owning process closes; gamma LUT, color temperature, Eye Care, and measured calibration stay active.
- **Per-display panel resolution:** Both the GUI and CLI (`--info`, `--apply`, `--reset`, `--dump-icm`) resolve the `PanelInfo` for the selected `device_name`. Built-in `B156HAN02.1` profiles only apply when the selected display matches `B156HAN02.1`; other or unidentified displays receive a neutral baseline. Switching displays restores the previous display's original ramp.
- **4 Core Splendid Modes + 5 GL553VD GameVisual Presets:**
  - **Normal** — Built-in real X-Rite i1Pro 2 `vcgt` curve (`e590` default, nearest to 7-unit average), 7-Unit Average, 6 other units, or custom `.icm` import (no synthetic white-point or S-curve layered on top).
  - **Eye Care** — 5-level blue-light filter (`5800K` to `3950K` via Planckian CCT curve; actual blue-channel reduction displayed on badge).
  - **Vivid** — Intensity slider + optional true Rec.709 saturation matrix (correct row-vector `in * M` layout preserving white/gray neutrality while open).
  - **Manual** — Warm/Cool color temp (`3800K–9500K`, fixed green constant above `6600K`) + expandable Gamma, Contrast, Brightness (`brightness * (1.0 - s_val)` so white never clips), Saturation, R/G/B gains.
  - **GameVisual Extra** — `Scenery`, `Racing`, `Cinema`, `RTS / RPG`, `FPS` (redundant `sRGB` button removed; saved `"Srgb"` migrates to `Normal`). `Scenery`, `Racing`, and `RTS / RPG` preserve pure black (`0 -> 0`); `FPS` keeps its intentional `0.045` black lift without clipping highlights before input `255`.
- **Accurate A/B Preview:** When correction is active on the display hosting the window, **After** is the raw source and **Before** applies the inverse active ramp (and inverse active matrix when active) clamped to `0..1`. When bypassed, apply failed, or on another display, it falls back to simulated preview.
- **ICM Export & Install:** Export, **Install in Windows**, and `--dump-icm` always use **Normal** calibration and are labelled `"Normal"`. Installing registers the profile in Windows without assigning it; assign it manually in Color Management (`colorcpl.exe`).

## Build From Source

```powershell
$env:RUSTC = "$env:USERPROFILE\.rustup\toolchains\stable-x86_64-pc-windows-gnu\bin\rustc.exe"
$env:RUSTFLAGS = '-C link-self-contained=yes'
& "$env:USERPROFILE\.rustup\toolchains\stable-x86_64-pc-windows-gnu\bin\cargo.exe" build --release --offline
Copy-Item 'target\release\SplendidRS.exe' 'dist\SplendidRS.exe' -Force
& "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe" 'installer.iss'
```
