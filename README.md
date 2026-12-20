# SplendidRS v2.0.3

A **Material 3 Expressive** Rust remake of **ASUS Splendid (`3.22.0005`)**, designed to match **LiteCleaner** and **nacodex-rust** identically (embedded Roboto fonts, exact Dark & Light palettes with `#4F8CFF` / `#1D4ED8` accent, vertical sliding Light/Dark/System theme toggle, morphing pills, chunky sliders, animated switches, floating pill toasts, **no system tray**), tailored for **ASUS ROG Strix GL553VD** with **AUO `B156HAN02.1` (`AUO76A8`)**.

## Deliverables

- **Standalone executable:** `dist\SplendidRS.exe` (6.92 MB / 7,255,552 bytes, embedded multi-size `.ico`, PerMonitorV2 DPI-aware manifest, no UAC prompt)
- **Installer:** `dist\setup.exe` (4.37 MB / 4,585,373 bytes, Inno Setup 6 modern wizard, Start Menu + optional Desktop shortcut, registers the `SplendidRS` scheduled task via a single elevated prompt, removes legacy `HKCU\...\Run\SplendidRS` and `SplendidRS Wake` task, and on uninstall—only after confirmation, before deleting files—stops the app, runs `--reset`, and removes the scheduled task)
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
  - All settings save **atomically** (sibling temp file + `sync_all()` + `MoveFileExW`) to `%APPDATA%\SplendidRS\config.json`, alongside a `%APPDATA%\SplendidRS\config.backup.json` copy of the last valid config. If `config.json` is unreadable or damaged, it is renamed to `config.bad.json` and the backup is loaded (falling back to defaults only if the backup also fails).
  - Config fields include `correction_enabled` and `auto_restore` (both defaulting to `true`, including for older configs) and `custom_icm_hwid` scoping custom `.icm` imports to the display they were imported for (legacy `"Srgb"` migrates to `Normal`, and legacy custom ICM configs without `custom_icm_hwid` apply only to `B156HAN02.1`).
  - While dragging a slider, the display updates live while `config.json` and `ramp_state.json` are written ~300 ms after the last change (and always flushed before closing).
  - **Reset to Linear Bypass** and **Quit & Restore Original** set `correction_enabled = false` and save; any mode/setting change, clicking the already-selected mode card while bypassed, or **Re-apply** sets it back to `true`. Launching with `correction_enabled = false` starts bypassed without touching the display.
  - Per-display true original and last-applied gamma ramps persist atomically in `%APPDATA%\SplendidRS\ramp_state.json`, so **Restore Original** never restores SplendidRS's own curve on reopen.
  - Closing the window exits cleanly **and keeps your gamma LUT active** (flushing any in-progress transition and pending saves first). If `restore_on_exit` is enabled or you click **Quit & Restore Original**, transitions cancel and the true original ramp is restored.
  - **Scheduled-task persistence (no tray, no resident process, no HKCU Run entry):** The installer creates a `SplendidRS` scheduled task (`S-1-5-32-545`, `LeastPrivilege`, allowed on battery, `IgnoreNew`, `PT2M`) running `"<app>\SplendidRS.exe" --restore` at logon (+10 s), on `Microsoft-Windows-Power-Troubleshooter` EventID 1 wake (+5 s, `<Subscription>` before `<Delay>`), and on session unlock (+2 s). `--restore` exits silently if `correction_enabled` or `auto_restore` is false, `restore_on_exit` is true, or the GUI is already open (checked via `OpenMutexW` without creating the mutex, before the first apply and after the 15 s wait); otherwise it applies immediately, waits 15 seconds, reloads `config.json`, re-checks the flags, GUI mutex, and that the selected display hasn't changed, and applies again using a single `DisplayBackend` instance. `--apply` remains available as an immediate manual command.
  - If task creation fails or UAC is declined during setup, the installer shows a clear message and finishes installing. In **Settings**, **"Restore colours after sign-in, sleep and unlock"** toggles `auto_restore` without admin rights; at launch the app queries the task silently (`CREATE_NO_WINDOW`) and warns if it is missing or points to another copy, and deletes any leftover legacy `HKCU\...\Run\SplendidRS` value.
  - Sleep/wake guard also runs every 30 seconds while the GUI is open and not bypassed (scheduled via `ctx.request_repaint_after`).
  - Only one GUI instance can run at a time (a second launch focuses the existing window and exits), while CLI commands (`--version`, `--info`, `--dump-icm`, `--reset`, `--apply`, `--restore`) continue to work with the GUI open.
  - *Note:* Windows clears the Magnification API (`MagSetFullscreenColorEffect`) saturation matrix when its owning process closes; gamma LUT, color temperature, Eye Care, and measured calibration stay active.
- **Per-display panel resolution & hot-plug detection:** Both the GUI and CLI (`--info`, `--apply`, `--reset`, `--dump-icm`, `--restore`) resolve the `PanelInfo` for the selected `device_name`. Built-in `B156HAN02.1` profiles only apply when the selected display matches `B156HAN02.1`; other or unidentified displays receive a neutral baseline. Switching displays restores the previous display's original ramp. While open, the GUI checks the display list roughly every 3 seconds and when opening **Settings**; on change, it re-detects EDID panels, captures newly connected displays' original ramps without re-evaluating already tracked originals, and temporarily falls back to the primary display if the saved display is unplugged (preserving `selected_display` in `config.json`).
- **4 Core Splendid Modes + 5 GL553VD GameVisual Presets:**
  - **Normal** — Built-in real X-Rite i1Pro 2 `vcgt` curve (`e590` default, nearest to 7-unit average), 7-Unit Average, 6 other units, or custom `.icm` import (no synthetic white-point or S-curve layered on top).
  - **Eye Care** — 5-level blue-light filter (`5800K` to `3950K` via Planckian CCT curve; actual blue-channel reduction displayed on badge).
  - **Vivid** — Intensity slider + optional true Rec.709 saturation matrix (correct row-vector `in * M` layout preserving white/gray neutrality while open).
  - **Manual** — Warm/Cool color temp (`3800K–9500K`, fixed green constant above `6600K`) + expandable Gamma, Contrast, Brightness (`brightness * (1.0 - s_val)` so white never clips), Saturation, R/G/B gains.
  - **GameVisual Extra** — `Scenery`, `Racing`, `Cinema`, `RTS / RPG`, `FPS` (redundant `sRGB` button removed; saved `"Srgb"` migrates to `Normal`). `Scenery`, `Racing`, and `RTS / RPG` preserve pure black (`0 -> 0`); `FPS` keeps its intentional `0.045` black lift without clipping highlights before input `255`.
- **Accurate A/B Preview:** When correction is active on the display hosting the window, **After** is the raw source and **Before** applies the inverse active ramp (and inverse active matrix when Magnification is active) clamped to `0..1`. During a mode transition, the previous preview image and label are held until the transition settles so the label never flashes. In simulated mode (when bypassed, apply failed, or on another display), it uses the identity matrix if Magnification is already active, or the simulated color matrix when Magnification is unavailable/inactive and `use_color_matrix` is enabled.
- **ICM Export & Install:** Export, **Install in Windows**, and `--dump-icm` always use **Normal** calibration and are labelled `"Normal"`. Installing registers the profile in Windows without assigning it; assign it manually in Color Management (`colorcpl.exe`).

## Build From Source

```powershell
$env:RUSTC = "$env:USERPROFILE\.rustup\toolchains\stable-x86_64-pc-windows-gnu\bin\rustc.exe"
$env:RUSTFLAGS = '-C link-self-contained=yes'
& "$env:USERPROFILE\.rustup\toolchains\stable-x86_64-pc-windows-gnu\bin\cargo.exe" build --release --offline
Copy-Item 'target\release\SplendidRS.exe' 'dist\SplendidRS.exe' -Force
& "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe" 'installer.iss'
```
