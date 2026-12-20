# SplendidRS

A native Windows remake of **ASUS Splendid** built in Rust (`eframe` / `egui`) with a **Material 3 Expressive** interface — tailored for the **ASUS ROG Strix GL553VD** with an **AUO `B156HAN02.1` (`AUO76A8`)** panel, and safe to use alongside external monitors.

No system tray icon, no resident background process, and no startup app entry.

## Download & Install

Grab the latest release from [GitHub Releases](https://github.com/Mashrafi-Zaman/SplendidRS/releases/latest):

| File | Description |
| :--- | :--- |
| **`setup.exe`** | Recommended Windows 10/11 (x64) installer (4.37 MB). Adds Start Menu / optional Desktop shortcuts and registers the `SplendidRS` scheduled task for automatic colour restore after sign-in, sleep/wake, and session unlock. |
| **`SplendidRS.exe`** | Standalone portable executable (6.92 MB). Run directly with no installation required (automatic restore after sign-in, sleep/wake, and unlock requires `setup.exe`). |

When running `setup.exe`, click **Yes** on the administrator (UAC) prompt to enable automatic restore. If you decline it, SplendidRS still installs and runs normally without the scheduled task.

## Features

### Display Modes & GameVisual Presets
- **Normal** — Applies a real X-Rite i1Pro 2 measured `vcgt` calibration curve (`ThinkPad E590` default, nearest to the 7-unit average), the computed **7-Unit Average**, any of 6 other measured units, or your own custom `.icm` file.
- **Eye Care** — 5-level blue-light filter (`5800K` down to `3950K` via Planckian CCT curve) with live blue-channel reduction readout.
- **Vivid** — Adjustable intensity slider with optional Rec.709 saturation matrix (Magnification API) that preserves white and neutral greys.
- **Manual** — Colour temperature (`3800K–9500K`), plus expandable Gamma, Contrast, Brightness (fades cleanly to zero at white to prevent highlight clipping), Saturation, and per-channel R/G/B gains.
- **GameVisual Extra (GL553VD)** — `Scenery`, `Racing`, `Cinema`, `RTS / RPG`, and `FPS` presets. `Scenery`, `Racing`, and `RTS / RPG` preserve true black (`0 -> 0`); `FPS` includes a subtle shadow lift (`0.045`) without clipping highlights before `255`.

### Embedded Measured `B156HAN02.1` Profiles
Includes 7 X-Rite i1Pro 2 measured `.icm` profiles from Notebookcheck (`assets\profiles\`) plus a computed **7-Unit Average**:

| Profile | File | Measured Summary |
| :--- | :--- | :--- |
| ThinkPad E590 *(Default)* | `e590_b156han02_1.icm` | `6736K/γ2.41 -> 6433K/γ2.24 · dE 1.0 · 256 nits · XYZ dist 0.0134` |
| ThinkPad E15 Gen 2 | `e15_gen2_b156han02_1.icm` | `7277K/γ2.48 -> 6498K/γ2.24 · dE 0.9 · 219 nits · XYZ dist 0.0295` |
| IdeaPad 5 15IIL05 | `ideapad5_b156han02_1.icm` | `6262K/γ2.74 -> 6545K/γ2.44 · dE 0.74 · 307 nits · XYZ dist 0.0314` |
| MSI GF63 Thin 9SC (`AUO21ED`) | `gf63_9sc_b156han02_1.icm` | `6158K/γ2.53 -> 6517K/γ2.39 · dE 0.78 · 252 nits · XYZ dist 0.0336` |
| ThinkPad L15 | `l15_b156han02_1.icm` | `6838K/γ2.32 -> 6465K/γ2.23 · dE 0.9 · 208 nits · XYZ dist 0.0401` |
| MSI GF63 8RC (`AUO21ED`) | `gf63_8rc_b156han02_1.icm` | `7192K/γ2.43 -> 6432K/γ2.20 · dE 0.9 · 238 nits · XYZ dist 0.0438` |
| ThinkPad T15 Gen 2 | `t15_gen2_b156han02_1.icm` | `6732K/γ2.26 -> 6574K/γ2.21 · dE 0.8 · 296 nits · XYZ dist 0.0623` |
| 7-Unit Average | *(computed)* | Mean of all 7 units to reduce single-panel warm/cool bias |

Also includes the exported panel-key ICM file `GL553VD_8086_AF0676A8.icm`.

### Live A/B Preview
- Draggable split-screen comparison right inside the **Display Modes** view.
- When correction is active on the display hosting the window, **After** shows the raw source (corrected by hardware) and **Before** inverts the active gamma ramp and active colour matrix.
- Holds the previous preview image and label during mode transitions to prevent flickering.
- Falls back to a simulated preview when bypassed, when applying fails, or when the window is on another display.

### Multi-Display EDID & Hot-Plug Support
- Resolves panel EDID metadata directly for the selected display (`EnumDisplayDevicesW`).
- Built-in `B156HAN02.1` profiles apply **only** to matching `B156HAN02.1` panels; other or unidentified displays get a neutral baseline.
- Custom imported `.icm` profiles are scoped to the hardware ID of the display they were imported for (`custom_icm_hwid`).
- Switching displays automatically restores the previous display's original ramp.
- Periodically detects newly connected or unplugged monitors (every ~3 s and when opening **Settings**), re-reads EDID, captures new displays' original ramps without overwriting tracked originals, and temporarily falls back to primary if the saved display is unplugged while preserving your saved selection.

### Panel Info & ICM Tools
- Live EDID readout (resolution, refresh rate, bit depth, chromaticity primaries, sRGB coverage/area, native CCT, and ASUS Splendid ICM key) plus a CIE 1931 gamut chart.
- Export or install **Normal** calibration as a Windows `.icm` profile. Installing registers the profile without assigning it automatically (assign it in Windows Color Management / `colorcpl.exe`).

### Persistence Without a Tray or Background App
- Closing the window exits immediately while **keeping your gamma LUT active** (any in-progress transition and pending saves are flushed first).
- Optionally enable **Restore original on exit**, or click **Reset to Linear Bypass** / **Quit & Restore Original** (which also disables auto-restore until you turn a mode back on or click the active mode card while bypassed).
- The installer registers a `SplendidRS` scheduled task (`LeastPrivilege`, allowed on battery, `IgnoreNew`, `PT2M`) running `SplendidRS.exe --restore` on:
  - Logon (+10 s delay)
  - Wake from sleep — `Microsoft-Windows-Power-Troubleshooter` Event ID `1` (+5 s delay)
  - Session unlock (+2 s delay)
- `--restore` exits silently if correction is off, auto-restore is disabled, restore-on-exit is on, or the GUI is already open (`OpenMutexW` check). Otherwise it applies immediately, waits 15 s (for drivers that reset LUTs late), re-checks config/GUI/display, and applies again.
- In **Settings**, toggle **"Restore colours after sign-in, sleep and unlock"** without admin rights. The app silently checks the scheduled task at launch and warns if it is missing or points to another copy.
- Also runs a 30-second sleep/wake guard while the GUI is open and not bypassed.

### Reliability & Interface
- **Material 3 Expressive UI** — Embedded Roboto Regular/Medium/Bold + Consolas, matching Dark & Light palettes with `#4F8CFF` / `#1D4ED8` accent, animated vertical **Light / Dark / System** toggle synced with Windows `AppsUseLightTheme` and DWM titlebar, morphing mode cards, chunky sliders, animated switches, and floating pill toasts.
- **Safe config & ramp persistence** — Per-display original and last-applied ramps persist in `%APPDATA%\SplendidRS\ramp_state.json`, so **Restore Original** never restores SplendidRS's own curve. Both `config.json` and `ramp_state.json` use atomic writes (temp file + `sync_all` + `MoveFileExW`) and a 300 ms save debounce while dragging sliders.
- **Backup recovery** — Keeps `config.backup.json` of the last valid settings; if `config.json` is damaged, it is preserved as `config.bad.json` and the backup is loaded automatically.
- **Single GUI instance** — Launching a second GUI window restores and focuses the existing window and exits, while CLI commands continue to work while the GUI is open.

## CLI Options

| Flag | Behavior |
| :--- | :--- |
| `--version` | Print `SplendidRS <version>` |
| `--info` | Print active display, GPU, panel EDID details, and ASUS Splendid ICM key |
| `--apply` | Immediately apply the saved ramp to the selected display and exit |
| `--restore` | Scheduled-task restore (checks flags & GUI mutex, applies, waits 15 s, re-checks, reapplies) |
| `--reset` | Reset the selected display to linear gamma ramp |
| `--dump-icm [path]` | Export the **Normal** calibration `.icm` profile |

## Known Limitations

- **Saturation matrix on exit:** Windows clears the Magnification API (`MagSetFullscreenColorEffect`) colour matrix when its owning process closes. Gamma LUT calibration, colour temperature, Eye Care, and presets remain active after closing the app; saturation boost applies while the GUI is open.
- **ICM assignment:** **Install in Windows** registers the `.icm` file in the system colour store without assigning it to the monitor; assign it manually in **Color Management** (`colorcpl.exe`).
- **Panel matching:** Built-in profiles are measured for `B156HAN02.1` panels only and are never forced onto other monitors.

## Uninstall

Uninstall **SplendidRS** from **Windows Settings → Apps** (or Start Menu). After confirmation and before deleting files, the uninstaller closes any running instance, runs `SplendidRS.exe --reset`, removes the `SplendidRS` scheduled task (and any legacy `SplendidRS Wake` task), and cleans up any legacy `HKCU\...\Run\SplendidRS` value. Cancelling the uninstall leaves everything untouched.

## Build From Source

Prerequisites: Rust (`x86_64-pc-windows-gnu` toolchain) and Inno Setup 6 (optional, for `setup.exe`).

```powershell
$env:RUSTC = "$env:USERPROFILE\.rustup\toolchains\stable-x86_64-pc-windows-gnu\bin\rustc.exe"
$env:RUSTFLAGS = '-C link-self-contained=yes'
& "$env:USERPROFILE\.rustup\toolchains\stable-x86_64-pc-windows-gnu\bin\cargo.exe" test --offline
& "$env:USERPROFILE\.rustup\toolchains\stable-x86_64-pc-windows-gnu\bin\cargo.exe" build --release --offline
Copy-Item 'target\release\SplendidRS.exe' 'dist\SplendidRS.exe' -Force
& "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe" 'installer.iss'
```
