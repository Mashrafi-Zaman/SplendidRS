use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Color32, ColorImage, FontId, Layout, Pos2, Rect, RichText, Rounding, Sense,
    Stroke, TextureHandle, TextureOptions, Vec2, ViewportCommand,
};

use crate::color::{
    build_color_matrix, build_gamma_ramp, choose_preview_matrix, compose_ramp, effective_params,
    eye_care_blue_reduction_pct, eye_care_kelvin, lerp_matrix, lerp_ramp, ColorMatrix,
    ColorParams, GammaRamp, SplendidMode,
};
use crate::config::{custom_icm_applies_to, save_config, AppConfig};
use crate::display::{
    apply_dwm_titlebar_theme, cleanup_legacy_run_entry, enumerate_displays,
    query_scheduled_task_status, select_display_name, window_display_name, ApplyStatus,
    DisplayBackend, DisplayTarget, ScheduledTaskStatus,
};
use crate::edid::{srgb_primaries, SystemInfo};
use crate::icc::{
    build_icc_profile, install_icc_profile, load_builtin_vcgt, parse_icc_description,
    parse_icc_vcgt, save_icc_profile, BUILTIN_PROFILES, MY_TUNING_PROFILE_ID,
    MY_TUNING_PROFILE_LABEL,
};
use crate::preview::{build_app_icon_rgba, render_preview_image};
use crate::ui::icons::{
    draw_balance_icon, draw_chevron, draw_eye_icon, draw_monitor_icon, draw_moon_icon,
    draw_palette_icon, draw_panel_icon, draw_settings_icon, draw_sparkle_icon, draw_sun_icon,
};
use crate::ui::toast::ToastManager;
use crate::ui::{
    body_text, color_lerp, display_text, font_medium, font_mono, hand_on_hover, install_fonts,
    m3_badge, m3_card_frame, m3_chunky_slider, m3_filled_button, m3_outlined_button,
    m3_secondary_button, m3_segmented_pill, m3_switch, m3_vertical_theme_selector, medium_text,
    mono_text, sync_theme, Palette,
};

const TRANSITION_DURATION: Duration = Duration::from_millis(260);
const REAPPLY_INTERVAL: Duration = Duration::from_secs(30);
const DISPLAY_POLL_INTERVAL: Duration = Duration::from_secs(3);
const SAVE_DEBOUNCE: Duration = Duration::from_millis(300);

struct Transition {
    from_ramp: GammaRamp,
    to_ramp: GammaRamp,
    from_matrix: ColorMatrix,
    to_matrix: ColorMatrix,
    start: Instant,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ActiveTool {
    DisplayModes,
    PanelIcm,
    Settings,
}

pub struct SplendidApp {
    config: AppConfig,
    system: SystemInfo,
    displays: Vec<DisplayTarget>,
    backend: DisplayBackend,
    status: ApplyStatus,
    transition: Option<Transition>,
    logo_tex: TextureHandle,
    preview_tex: Option<TextureHandle>,
    preview_dirty: bool,
    preview_split: f32,
    simulate_preview: bool,
    preview_inverse_last: bool,
    preview_mag_last: bool,
    show_fine_manual: bool,
    show_gamevisual: bool,
    active_tool: ActiveTool,
    toasts: ToastManager,
    task_status: ScheduledTaskStatus,
    measured_vcgt: Option<GammaRamp>,
    measured_label: String,
    measured_summary: String,
    current_panel: crate::edid::PanelInfo,
    last_reapply: Instant,
    last_display_poll: Instant,
    prev_tool: ActiveTool,
    bypassed: bool,
    dwm_is_dark: Option<bool>,
    save_due_at: Option<Instant>,
}

impl SplendidApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        config: AppConfig,
        system: SystemInfo,
    ) -> Self {
        install_fonts(&cc.egui_ctx);
        sync_theme(&cc.egui_ctx, config.theme_mode);

        let logo_rgba = build_app_icon_rgba(64);
        let logo_img = ColorImage::from_rgba_unmultiplied([64, 64], &logo_rgba);
        let logo_tex =
            cc.egui_ctx
                .load_texture("splendid_logo", logo_img, TextureOptions::LINEAR);

        let displays = enumerate_displays();
        let device = select_display_name(config.selected_display.as_deref(), &displays);

        let current_panel = system
            .panel_for_display(&device)
            .cloned()
            .unwrap_or_else(|| crate::edid::PanelInfo::unknown(&device));
        let (measured_vcgt, measured_label, measured_summary) =
            load_baseline_vcgt(&config, &current_panel);
        let params = effective_params(
            config.mode,
            config.eye_care_level,
            config.vivid_intensity,
            config.normal_calibrated,
            config.use_color_matrix,
            measured_vcgt.is_some(),
            &config.manual,
            &current_panel,
        );
        let base = if config.normal_calibrated {
            measured_vcgt.as_ref()
        } else {
            None
        };
        let init_ramp = compose_ramp(base, &build_gamma_ramp(&params));
        let init_matrix = build_color_matrix(&params, config.use_color_matrix);
        let mut backend = DisplayBackend::new(Some(&device), Some(&init_ramp));
        cleanup_legacy_run_entry();
        let task_status = query_scheduled_task_status();
        let bypassed = !config.correction_enabled || !config.apply_on_startup;
        let status = if !bypassed {
            let st = backend.apply(&device, &init_ramp, &init_matrix);
            if st.gamma_ok {
                backend.record_last_applied(&device, &init_ramp);
            }
            st
        } else {
            ApplyStatus {
                gamma_ok: true,
                gamma_msg: if !config.correction_enabled {
                    "Correction off (saved state)".to_string()
                } else {
                    "Startup apply disabled".to_string()
                },
                matrix_active: false,
                matrix_msg: "Color Matrix idle".to_string(),
            }
        };
        Self {
            config,
            system,
            displays,
            backend,
            status,
            transition: None,
            logo_tex,
            preview_tex: None,
            preview_dirty: true,
            preview_split: 0.0,
            simulate_preview: false,
            preview_inverse_last: false,
            preview_mag_last: false,
            show_fine_manual: false,
            show_gamevisual: false,
            active_tool: ActiveTool::DisplayModes,
            toasts: ToastManager::default(),
            task_status,
            measured_vcgt,
            measured_label,
            measured_summary,
            current_panel,
            last_reapply: Instant::now(),
            last_display_poll: Instant::now(),
            prev_tool: ActiveTool::DisplayModes,
            bypassed,
            dwm_is_dark: None,
            save_due_at: None,
        }
    }

    fn refresh_displays(&mut self) {
        self.last_display_poll = Instant::now();
        let new_displays = enumerate_displays();
        if new_displays == self.displays {
            return;
        }
        let prev_effective_dev = self.device_name();
        // Capture originals for newly connected displays before applying anything.
        self.backend.capture_new_displays(&new_displays);
        self.displays = new_displays;
        // Re-detect EDID panels now that the connected display topology changed.
        self.system = crate::edid::detect_system();
        let new_effective_dev = self.device_name();
        // Note: self.config.selected_display is intentionally preserved so when an
        // unplugged display returns it is automatically selected again.
        if !new_effective_dev.eq_ignore_ascii_case(&prev_effective_dev) {
            self.reload_panel_for_current_display();
            self.preview_dirty = true;
            if !self.bypassed {
                let params = self.active_params();
                let ramp = compose_ramp(self.active_vcgt(), &build_gamma_ramp(&params));
                let mat = build_color_matrix(&params, self.config.use_color_matrix);
                self.status = self.backend.apply(&new_effective_dev, &ramp, &mat);
                if self.status.gamma_ok {
                    self.backend.record_last_applied(&new_effective_dev, &ramp);
                }
                self.last_reapply = Instant::now();
            }
        }
    }

    fn device_name(&self) -> String {
        select_display_name(self.config.selected_display.as_deref(), &self.displays)
    }

    fn reload_panel_for_current_display(&mut self) {
        let dev = self.device_name();
        self.current_panel = self
            .system
            .panel_for_display(&dev)
            .cloned()
            .unwrap_or_else(|| crate::edid::PanelInfo::unknown(&dev));
        let (v, l, s) = load_baseline_vcgt(&self.config, &self.current_panel);
        self.measured_vcgt = v;
        self.measured_label = l;
        self.measured_summary = s;
    }

    fn active_vcgt(&self) -> Option<&GammaRamp> {
        if self.config.normal_calibrated {
            self.measured_vcgt.as_ref()
        } else {
            None
        }
    }

    fn active_params(&self) -> ColorParams {
        effective_params(
            self.config.mode,
            self.config.eye_care_level,
            self.config.vivid_intensity,
            self.config.normal_calibrated,
            self.config.use_color_matrix,
            self.active_vcgt().is_some(),
            &self.config.manual,
            &self.current_panel,
        )
    }

    fn normal_ramp(&self) -> GammaRamp {
        let params = effective_params(
            SplendidMode::Normal,
            self.config.eye_care_level,
            self.config.vivid_intensity,
            self.config.normal_calibrated,
            false,
            self.active_vcgt().is_some(),
            &self.config.manual,
            &self.current_panel,
        );
        compose_ramp(self.active_vcgt(), &build_gamma_ramp(&params))
    }

    fn flush_pending_saves(&mut self) {
        if self.save_due_at.take().is_some() {
            save_config(&self.config);
            self.backend.flush_ramp_state();
        }
    }

    fn trigger_apply_debounced(&mut self) {
        self.bypassed = false;
        self.config.correction_enabled = true;
        let params = self.active_params();
        let target_ramp = compose_ramp(self.active_vcgt(), &build_gamma_ramp(&params));
        let target_matrix = build_color_matrix(&params, self.config.use_color_matrix);
        self.preview_dirty = true;
        self.transition = None;
        let dev = self.device_name();
        self.status = self.backend.apply(&dev, &target_ramp, &target_matrix);
        if self.status.gamma_ok {
            self.backend.stage_last_applied(&dev, &target_ramp);
        }
        self.last_reapply = Instant::now();
        self.save_due_at = Some(Instant::now() + SAVE_DEBOUNCE);
    }

    fn trigger_apply(&mut self, animate: bool) {
        self.bypassed = false;
        self.config.correction_enabled = true;
        self.save_due_at = None;
        let params = self.active_params();
        let target_ramp = compose_ramp(self.active_vcgt(), &build_gamma_ramp(&params));
        let target_matrix = build_color_matrix(&params, self.config.use_color_matrix);
        self.preview_dirty = true;
        save_config(&self.config);
        self.backend.flush_ramp_state();

        if animate && self.config.smooth_transitions {
            self.transition = Some(Transition {
                from_ramp: *self.backend.current_ramp(),
                to_ramp: target_ramp,
                from_matrix: *self.backend.current_matrix(),
                to_matrix: target_matrix,
                start: Instant::now(),
            });
        } else {
            self.transition = None;
            let dev = self.device_name();
            self.status = self.backend.apply(&dev, &target_ramp, &target_matrix);
            if self.status.gamma_ok {
                self.backend.record_last_applied(&dev, &target_ramp);
            }
            self.last_reapply = Instant::now();
        }
    }

    fn step_transition(&mut self, ctx: &egui::Context) {
        let Some(tr) = &self.transition else {
            return;
        };
        let elapsed = tr.start.elapsed().as_secs_f32();
        let raw_t = (elapsed / TRANSITION_DURATION.as_secs_f32()).clamp(0.0, 1.0);
        let eased = 1.0 - (1.0 - raw_t).powi(3);
        let ramp = lerp_ramp(&tr.from_ramp, &tr.to_ramp, eased);
        let mat = lerp_matrix(&tr.from_matrix, &tr.to_matrix, eased);
        let dev = self.device_name();
        self.status = self.backend.apply(&dev, &ramp, &mat);
        if raw_t >= 1.0 {
            if self.status.gamma_ok {
                self.backend.record_last_applied(&dev, &tr.to_ramp);
            }
            self.transition = None;
            self.preview_dirty = true;
            self.last_reapply = Instant::now();
        } else {
            ctx.request_repaint_after(Duration::from_millis(16));
        }
    }

    fn preview_uses_inverse(&self) -> bool {
        if self.transition.is_some() && self.preview_tex.is_some() {
            return self.preview_inverse_last;
        }
        if self.bypassed || !self.status.gamma_ok {
            return false;
        }
        window_display_name()
            .map(|w| w.eq_ignore_ascii_case(&self.device_name()))
            .unwrap_or(false)
    }

    fn ensure_preview_texture(&mut self, ctx: &egui::Context, inverse_mode: bool) {
        // Hold previous preview image while a transition runs; re-render once it settles.
        if self.transition.is_some() && self.preview_tex.is_some() {
            return;
        }
        let mag_active = self.backend.mag_active();
        if inverse_mode != self.preview_inverse_last || mag_active != self.preview_mag_last {
            self.preview_dirty = true;
        }
        if !self.preview_dirty && self.preview_tex.is_some() {
            return;
        }
        let params = self.active_params();
        let ramp = compose_ramp(self.active_vcgt(), &build_gamma_ramp(&params));
        let matrix = choose_preview_matrix(
            inverse_mode,
            mag_active,
            self.backend.mag_available(),
            self.config.use_color_matrix,
            &params,
        );
        let img = render_preview_image(
            560,
            168,
            &ramp,
            &matrix,
            self.preview_split,
            self.simulate_preview,
            inverse_mode,
        );
        self.preview_tex =
            Some(ctx.load_texture("splendid_preview", img, TextureOptions::LINEAR));
        self.preview_inverse_last = inverse_mode;
        self.preview_mag_last = mag_active;
        self.preview_dirty = false;
    }

    fn draw_nav_rail(&mut self, ctx: &egui::Context, p: Palette) {
        egui::SidePanel::left("nav_rail")
            .exact_width(116.0)
            .resizable(false)
            .frame(
                egui::Frame::none()
                    .fill(p.surface_container_low)
                    .stroke(Stroke::new(1.0_f32, p.outline_variant))
                    .inner_margin(egui::Margin::symmetric(0.0, 14.0)),
            )
            .show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add(
                        egui::Image::new(&self.logo_tex).fit_to_exact_size(Vec2::new(40.0, 40.0)),
                    );
                    ui.add_space(6.0);
                    ui.label(display_text("SplendidRS", 13.5, p.on_surface));
                });
                ui.add_space(18.0);

                rail_button(
                    ui,
                    &mut self.active_tool,
                    ActiveTool::DisplayModes,
                    "Display",
                    p,
                    |ui, color| draw_palette_icon(ui, 22.0, color),
                );
                ui.add_space(4.0);
                rail_button(
                    ui,
                    &mut self.active_tool,
                    ActiveTool::PanelIcm,
                    "Panel & ICM",
                    p,
                    |ui, color| draw_panel_icon(ui, 22.0, color),
                );
                ui.add_space(4.0);
                rail_button(
                    ui,
                    &mut self.active_tool,
                    ActiveTool::Settings,
                    "Settings",
                    p,
                    |ui, color| draw_settings_icon(ui, 22.0, color),
                );

                // Vertical animated Light / Dark / System theme switcher pinned to bottom
                let footer_h = 120.0;
                let remaining = ui.available_height();
                if remaining > footer_h + 12.0 {
                    ui.add_space(remaining - footer_h);
                } else {
                    ui.add_space(12.0);
                }

                ui.horizontal(|ui| {
                    ui.add_space(11.0);
                    if m3_vertical_theme_selector(
                        ui,
                        &mut self.config.theme_mode,
                        |ui, c| draw_sun_icon(ui, 13.0, c),
                        |ui, c, cut| draw_moon_icon(ui, 13.0, c, cut),
                        |ui, c| draw_monitor_icon(ui, 13.0, c),
                    ) {
                        save_config(&self.config);
                        sync_theme(ctx, self.config.theme_mode);
                    }
                });

                ui.add_space(8.0);
                ui.vertical_centered(|ui| {
                    ui.label(body_text(
                        concat!("v", env!("CARGO_PKG_VERSION")),
                        11.0,
                        p.on_surface_variant,
                    ));
                });
            });
    }

    fn draw_header(&mut self, ctx: &egui::Context, p: Palette) {
        let panel = &self.current_panel;
        egui::TopBottomPanel::top("header_bar")
            .min_height(62.0)
            .frame(
                egui::Frame::none()
                    .fill(p.surface)
                    .stroke(Stroke::new(1.0_f32, p.outline_variant))
                    .inner_margin(egui::Margin::symmetric(18.0, 12.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let (title, subtitle) = match self.active_tool {
                        ActiveTool::DisplayModes => (
                            "Display Modes",
                            format!(
                                "{} · {} ({}) — Calibrated color & blue-light presets",
                                self.system.model, panel.model_name, panel.hardware_id
                            ),
                        ),
                        ActiveTool::PanelIcm => (
                            "Panel & ICM Profile",
                            "Live EDID specs, CIE 1931 gamut comparison, and ICC/ICM tools"
                                .to_string(),
                        ),
                        ActiveTool::Settings => (
                            "Settings",
                            "Display target, startup persistence, and transition behavior"
                                .to_string(),
                        ),
                    };

                    // Rounded M3 Expressive icon chip in header
                    let (chip_r, _) =
                        ui.allocate_exact_size(Vec2::new(38.0, 38.0), Sense::hover());
                    ui.painter()
                        .rect_filled(chip_r, Rounding::same(12.0), p.primary_container);
                    let mut chip_ui = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(chip_r)
                            .layout(Layout::centered_and_justified(egui::Direction::TopDown)),
                    );
                    match self.active_tool {
                        ActiveTool::DisplayModes => {
                            draw_palette_icon(&mut chip_ui, 20.0, p.on_primary_container)
                        }
                        ActiveTool::PanelIcm => {
                            draw_panel_icon(&mut chip_ui, 20.0, p.on_primary_container)
                        }
                        ActiveTool::Settings => {
                            draw_settings_icon(&mut chip_ui, 20.0, p.on_primary_container)
                        }
                    }

                    ui.add_space(10.0);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.label(display_text(title, 17.5, p.on_surface));
                        ui.label(body_text(&subtitle, 11.8, p.on_surface_variant));
                    });

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if self.bypassed {
                            m3_badge(ui, "BYPASS", p.warning);
                        } else if self.status.gamma_ok {
                            m3_badge(ui, "ACTIVE", p.success);
                        } else {
                            m3_badge(ui, "DRIVER WARN", p.warning);
                        }
                    });
                });
            });
    }

    fn draw_preview_card(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, p: Palette) {
        let inverse_mode = self.preview_uses_inverse();
        self.ensure_preview_texture(ctx, inverse_mode);
        m3_card_frame(10.0).show(ui, |ui| {
            let avail_w = ui.available_width();
            let img_h = (avail_w * (168.0 / 560.0)).round().clamp(124.0, 176.0);
            if let Some(tex) = &self.preview_tex {
                let sense = if self.simulate_preview {
                    Sense::click_and_drag()
                } else {
                    Sense::hover()
                };
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(avail_w, img_h), sense);
                if self.simulate_preview {
                    if resp.hovered() || resp.dragged() {
                        ctx.set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                    }
                    if resp.dragged() || resp.clicked() {
                        if let Some(pos) = resp.interact_pointer_pos() {
                            let new_sp = ((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
                            if (new_sp - self.preview_split).abs() > 0.002 {
                                self.preview_split = new_sp;
                                self.preview_dirty = true;
                            }
                        }
                    }
                }
                let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
                ui.painter().image(tex.id(), rect, uv, Color32::WHITE);
                ui.painter().rect_stroke(
                    rect,
                    Rounding::same(10.0),
                    Stroke::new(1.0_f32, p.outline_variant),
                );
                if self.simulate_preview && self.preview_split > 0.05 && self.preview_split < 0.95 {
                    let badge_bg = Color32::from_rgba_unmultiplied(16, 18, 24, 175);
                    let right_lbl = if inverse_mode { "AFTER" } else { "SIM. AFTER" };
                    let r_w = if inverse_mode { 52.0 } else { 70.0 };
                    let l_rect = Rect::from_min_size(rect.left_top() + Vec2::new(8.0, 8.0), Vec2::new(56.0, 18.0));
                    let r_rect = Rect::from_min_size(rect.right_top() + Vec2::new(-(r_w + 8.0), 8.0), Vec2::new(r_w, 18.0));
                    ui.painter().rect_filled(l_rect, Rounding::same(9.0), badge_bg);
                    ui.painter().rect_filled(r_rect, Rounding::same(9.0), badge_bg);
                    ui.painter().text(l_rect.center(), egui::Align2::CENTER_CENTER, "BEFORE", font_medium(9.5), Color32::WHITE);
                    ui.painter().text(r_rect.center(), egui::Align2::CENTER_CENTER, right_lbl, font_medium(9.5), Color32::WHITE);
                }
            }

            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(body_text(
                    "Live hardware color output active on your display",
                    11.5,
                    p.on_surface_variant,
                ));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let mut sim = self.simulate_preview;
                    if m3_switch(ui, &mut sim) {
                        self.simulate_preview = sim;
                        self.preview_split = if sim { 0.5 } else { 0.0 };
                        self.preview_dirty = true;
                    }
                    ui.label(medium_text("A/B Preview", 11.5, p.on_surface_variant));
                });
            });

            if self.simulate_preview {
                ui.add_space(2.0);
                let mut sp = self.preview_split;
                let sl_w = ui.available_width();
                if m3_chunky_slider(ui, &mut sp, 0.0, 1.0, 0.01, sl_w, p.primary) {
                    self.preview_split = sp;
                    self.preview_dirty = true;
                }
                let note = if inverse_mode {
                    "Before inverts the active curve/matrix. Very bright colours in Before are approximate, as they cannot exceed the corrected maximum."
                } else {
                    "Simulated preview (window is on another display or correction is inactive)."
                };
                ui.add(egui::Label::new(body_text(note, 10.6, p.on_surface_variant)).wrap());
            }
        });
    }

    fn draw_display_modes_view(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, p: Palette) {
        self.draw_preview_card(ui, ctx, p);
        ui.add_space(12.0);

        ui.label(medium_text("SPLENDID MODE", 11.0, p.on_surface_variant));
        ui.add_space(4.0);

        let gap = 10.0;
        let total_w = ui.available_width();
        let tile_w = (total_w - gap * 3.0) / 4.0;
        let normal_sub = if self.config.custom_icm_path.is_none()
            && !BUILTIN_PROFILES
                .iter()
                .any(|pr| pr.id == self.config.builtin_profile_id)
        {
            "My Tuning"
        } else {
            "Measured profile"
        };
        let modes = [
            (SplendidMode::Normal, "Normal", normal_sub, 0),
            (SplendidMode::EyeCare, "Eye Care", "Low Blue Light", 1),
            (SplendidMode::Vivid, "Vivid", "Rich Saturation", 2),
            (SplendidMode::Manual, "Manual", "Custom Tuning", 3),
        ];

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for (mode, title, sub, icon_idx) in modes {
                let selected = self.config.mode == mode;
                let (rect, resp) =
                    ui.allocate_exact_size(Vec2::new(tile_w, 72.0), Sense::click());
                hand_on_hover(&resp);

                let sel_t = ctx.animate_bool_with_time(resp.id.with("mode_sel"), selected, 0.14);
                let hov_t =
                    ctx.animate_bool_with_time(resp.id.with("mode_hov"), resp.hovered(), 0.10);

                let base_fill = color_lerp(
                    p.surface_container,
                    p.surface_container_high,
                    hov_t * 0.7,
                );
                let fill = color_lerp(base_fill, p.primary_container, sel_t);
                let border = color_lerp(p.outline_variant, p.primary, sel_t);
                let fg_title = color_lerp(p.on_surface, p.on_primary_container, sel_t);
                let fg_sub = color_lerp(p.on_surface_variant, p.primary, sel_t * 0.9);
                let rounding = Rounding::same(14.0 + 4.0 * sel_t);

                ui.painter().rect(
                    rect,
                    rounding,
                    fill,
                    Stroke::new(1.0_f32 + 0.6_f32 * sel_t, border),
                );

                // Vector icon chip
                let icon_rect = Rect::from_center_size(
                    Pos2::new(rect.center().x, rect.top() + 22.0),
                    Vec2::splat(20.0),
                );
                let mut icon_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(icon_rect)
                        .layout(Layout::centered_and_justified(egui::Direction::TopDown)),
                );
                let icon_col = color_lerp(p.on_surface_variant, p.primary, sel_t);
                match icon_idx {
                    0 => draw_balance_icon(&mut icon_ui, 18.0, icon_col),
                    1 => draw_eye_icon(&mut icon_ui, 19.0, icon_col),
                    2 => draw_sparkle_icon(&mut icon_ui, 18.0, icon_col),
                    _ => draw_settings_icon(&mut icon_ui, 18.0, icon_col),
                }

                ui.painter().text(
                    Pos2::new(rect.center().x, rect.top() + 44.0),
                    egui::Align2::CENTER_CENTER,
                    title,
                    font_medium(13.0),
                    fg_title,
                );
                ui.painter().text(
                    Pos2::new(rect.center().x, rect.top() + 59.0),
                    egui::Align2::CENTER_CENTER,
                    sub,
                    FontId::proportional(10.5),
                    fg_sub,
                );

                if resp.clicked() && (self.config.mode != mode || self.bypassed) {
                    self.config.mode = mode;
                    self.trigger_apply(true);
                }
            }
        });

        ui.add_space(12.0);

        // Contextual Mode Controls Card
        m3_card_frame(16.0).show(ui, |ui| {
            self.draw_mode_controls(ui, p);
        });

        ui.add_space(10.0);

        // Collapsible GameVisual Presets (GL553VD ColorUGameDLL.dll extra suite)
        ui.horizontal(|ui| {
            let chevr = draw_chevron(ui, 16.0, self.show_gamevisual, p.on_surface_variant);
            let txt_resp = ui.add(
                egui::Label::new(medium_text(
                    "GameVisual Presets (GL553VD Extra)",
                    12.2,
                    p.on_surface,
                ))
                .sense(Sense::click()),
            );
            hand_on_hover(&chevr);
            hand_on_hover(&txt_resp);
            if chevr.clicked() || txt_resp.clicked() {
                self.show_gamevisual = !self.show_gamevisual;
            }
            if self.config.mode.is_gamevisual() {
                ui.add_space(6.0);
                m3_badge(ui, self.config.mode.label(), p.primary);
            }
        });

        if self.show_gamevisual {
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
                for gm in SplendidMode::gamevisual_modes() {
                    let sel = self.config.mode == gm;
                    if m3_segmented_pill(ui, sel, gm.label(), 78.0) {
                        self.config.mode = gm;
                        self.trigger_apply(true);
                    }
                }
            });
        }

        ui.add_space(12.0);

        // Bottom live readout & pill actions
        ui.horizontal(|ui| {
            let eff = self.active_params();
            ui.label(mono_text(
                &format!(
                    "{:.0}K  ·  Gamma {:.2}  ·  Sat {:.0}%",
                    eff.cct_kelvin,
                    eff.gamma,
                    eff.saturation * 100.0
                ),
                11.2,
                p.on_surface_variant,
            ));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add(m3_outlined_button("Reset", Vec2::new(78.0, 32.0), true))
                    .clicked()
                {
                    self.config.manual = ColorParams::default();
                    self.config.mode = SplendidMode::Normal;
                    self.config.builtin_profile_id = MY_TUNING_PROFILE_ID.to_string();
                    self.config.custom_icm_path = None;
                    self.config.custom_icm_hwid = None;
                    self.config.normal_calibrated = true;
                    self.config.use_color_matrix = true;
                    self.config.eye_care_level = 2;
                    self.config.vivid_intensity = 0.65;
                    let panel = self.current_panel.clone();
                    let (v, l, s) = load_baseline_vcgt(&self.config, &panel);
                    self.measured_vcgt = v;
                    self.measured_label = l;
                    self.measured_summary = s;
                    self.trigger_apply(true);
                    self.toasts.push_result("Reset to My Tuning", false);
                }
                if ui
                    .add(m3_secondary_button("Re-apply", Vec2::new(92.0, 32.0), true))
                    .clicked()
                {
                    self.trigger_apply(false);
                    self.toasts
                        .push_result(self.status.gamma_msg.clone(), !self.status.gamma_ok);
                }
            });
        });
    }

    fn draw_mode_controls(&mut self, ui: &mut egui::Ui, p: Palette) {
        let mut changed = false;
        let mut changed_slider = false;
        match self.config.mode {
            SplendidMode::Normal => {
                ui.label(display_text("Normal Mode", 14.0, p.on_surface));
                ui.add_space(4.0);
                // Profile selector: My Tuning (Default), ThinkPad E590, IdeaPad 5
                let panel = self.current_panel.clone();
                if panel.is_b156han02_1() {
                    let prev_id = self.config.builtin_profile_id.clone();
                    let prev_custom = self.config.custom_icm_path.clone();
                    let selected_txt = if self.config.custom_icm_path.is_some() {
                        self.measured_label.clone()
                    } else {
                        BUILTIN_PROFILES
                            .iter()
                            .find(|pr| pr.id == self.config.builtin_profile_id)
                            .map(|pr| pr.label)
                            .unwrap_or(MY_TUNING_PROFILE_LABEL)
                            .to_string()
                    };
                    egui::ComboBox::from_id_salt("builtin_profile_combo")
                        .selected_text(selected_txt)
                        .width((ui.available_width() - 8.0).max(200.0))
                        .show_ui(ui, |ui| {
                            let is_my_tuning = self.config.custom_icm_path.is_none()
                                && !BUILTIN_PROFILES
                                    .iter()
                                    .any(|pr| pr.id == self.config.builtin_profile_id);
                            if ui
                                .selectable_label(is_my_tuning, MY_TUNING_PROFILE_LABEL)
                                .clicked()
                            {
                                self.config.custom_icm_path = None;
                                self.config.custom_icm_hwid = None;
                                self.config.builtin_profile_id = MY_TUNING_PROFILE_ID.to_string();
                            }
                            for pr in BUILTIN_PROFILES {
                                if ui
                                    .selectable_label(
                                        self.config.custom_icm_path.is_none()
                                            && self.config.builtin_profile_id == pr.id,
                                        pr.label,
                                    )
                                    .clicked()
                                {
                                    self.config.custom_icm_path = None;
                                    self.config.custom_icm_hwid = None;
                                    self.config.builtin_profile_id = pr.id.to_string();
                                }
                            }
                        });
                    if self.config.builtin_profile_id != prev_id
                        || self.config.custom_icm_path != prev_custom
                    {
                        let (v, l, s) = load_baseline_vcgt(&self.config, &panel);
                        self.measured_vcgt = v;
                        self.measured_label = l;
                        self.measured_summary = s;
                        self.config.normal_calibrated = true;
                        changed = true;
                    }
                    ui.add_space(3.0);
                } else {
                    ui.label(body_text(&self.measured_label, 12.0, p.on_surface_variant));
                }
                if !self.measured_summary.is_empty() {
                    ui.label(body_text(&self.measured_summary, 11.2, p.on_surface_variant));
                }
                if let Some(vcgt) = &self.measured_vcgt {
                    ui.add_space(3.0);
                    ui.label(mono_text(
                        &format!(
                            "VCGT @128: R {:.3} G {:.3} B {:.3}  |  @255: R {:.1}% G {:.1}% B {:.1}%",
                            vcgt[0][128] as f32 / 65535.0,
                            vcgt[1][128] as f32 / 65535.0,
                            vcgt[2][128] as f32 / 65535.0,
                            vcgt[0][255] as f32 / 655.35,
                            vcgt[1][255] as f32 / 655.35,
                            vcgt[2][255] as f32 / 655.35,
                        ),
                        10.6,
                        p.primary,
                    ));
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    changed |= m3_switch(ui, &mut self.config.normal_calibrated);
                    ui.add_space(4.0);
                    ui.label(body_text(
                        "Apply selected profile (off = 1:1 bypass)",
                        12.0,
                        p.on_surface,
                    ));
                });
            }
            SplendidMode::EyeCare => {
                let lvl = self.config.eye_care_level;
                let pct = eye_care_blue_reduction_pct(lvl);
                let k = eye_care_kelvin(lvl);
                ui.horizontal(|ui| {
                    ui.label(display_text(
                        "Eye Care — Blue Light Filter",
                        14.0,
                        p.on_surface,
                    ));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        m3_badge(ui, &format!("-{pct}% BLUE · {k}K"), p.warning);
                    });
                });
                ui.add_space(10.0);
                let gap = 8.0;
                let w = ((ui.available_width() - gap * 4.0) / 5.0).max(52.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for i in 0u8..5 {
                        let sel = self.config.eye_care_level == i;
                        if m3_segmented_pill(ui, sel, &format!("Level {}", i + 1), w) {
                            self.config.eye_care_level = i;
                            changed = true;
                        }
                    }
                });
                ui.add_space(6.0);
                ui.label(body_text(
                    "Smoothly cuts high-energy blue light while preserving text clarity for late-night reading.",
                    11.8,
                    p.on_surface_variant,
                ));
            }
            SplendidMode::Vivid => {
                ui.horizontal(|ui| {
                    ui.label(display_text(
                        "Vivid Mode — Gamut & Contrast Boost",
                        14.0,
                        p.on_surface,
                    ));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        m3_badge(
                            ui,
                            &format!("{:.0}%", self.config.vivid_intensity * 100.0),
                            p.primary,
                        );
                    });
                });
                ui.add_space(6.0);
                let sl_w = ui.available_width();
                changed_slider |= m3_chunky_slider(
                    ui,
                    &mut self.config.vivid_intensity,
                    0.0,
                    1.0,
                    0.01,
                    sl_w,
                    p.primary,
                );
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    changed |= m3_switch(ui, &mut self.config.use_color_matrix);
                    ui.add_space(4.0);
                    let txt = if self.backend.mag_available() {
                        "True saturation matrix (boosts 62% sRGB panel pop while open)"
                    } else {
                        "True saturation matrix (unavailable — gamma-only fallback)"
                    };
                    ui.label(body_text(txt, 12.0, p.on_surface));
                });
                ui.add_space(4.0);
                ui.label(body_text(
                    "Note: Windows clears the Magnification API matrix when the app closes; gamma LUT & color temp stay applied.",
                    10.9,
                    p.on_surface_variant,
                ));
            }
            SplendidMode::Manual => {
                ui.horizontal(|ui| {
                    ui.label(display_text(
                        "Manual Mode — Color Temperature",
                        14.0,
                        p.on_surface,
                    ));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        m3_badge(
                            ui,
                            &format!("{:.0} K", self.config.manual.cct_kelvin),
                            p.primary,
                        );
                        ui.add_space(6.0);
                        if ui
                            .add(m3_outlined_button("D65", Vec2::new(50.0, 22.0), true))
                            .clicked()
                        {
                            self.config.manual.cct_kelvin = 6500.0;
                            changed = true;
                        }
                    });
                });
                ui.add_space(8.0);
                let bar_w = ui.available_width();
                let (bar_rect, _) =
                    ui.allocate_exact_size(Vec2::new(bar_w, 6.0), Sense::hover());
                let segs = 28;
                for i in 0..segs {
                    let t = i as f32 / (segs - 1) as f32;
                    let col = Color32::from_rgb(
                        (255.0 - t * 130.0) as u8,
                        (165.0 + t * 40.0) as u8,
                        (88.0 + t * 167.0) as u8,
                    );
                    let x0 = bar_rect.left() + bar_w * (i as f32 / segs as f32);
                    let x1 = bar_rect.left() + bar_w * ((i + 1) as f32 / segs as f32) + 0.5;
                    ui.painter().rect_filled(
                        Rect::from_min_max(
                            Pos2::new(x0, bar_rect.top()),
                            Pos2::new(x1, bar_rect.bottom()),
                        ),
                        Rounding::same(3.0),
                        col,
                    );
                }
                // Crisp D65 (6500K) neutral reference tick
                let d65_x = bar_rect.left() + bar_w * ((6500.0 - 3800.0) / (9500.0 - 3800.0));
                ui.painter().line_segment(
                    [Pos2::new(d65_x, bar_rect.top() - 2.0), Pos2::new(d65_x, bar_rect.bottom() + 2.0)],
                    Stroke::new(2.0_f32, p.on_surface),
                );
                ui.horizontal(|ui| {
                    ui.label(body_text("Warm (3800K)", 10.8, p.on_surface_variant));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(body_text("Cool (9500K)", 10.8, p.on_surface_variant));
                    });
                });
                changed_slider |= m3_chunky_slider(
                    ui,
                    &mut self.config.manual.cct_kelvin,
                    3800.0,
                    9500.0,
                    50.0,
                    bar_w,
                    p.primary,
                );

                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let c = draw_chevron(ui, 16.0, self.show_fine_manual, p.on_surface_variant);
                    let lbl = ui.add(
                        egui::Label::new(medium_text(
                            "Fine Tuning (Gamma, Contrast, Brightness, Saturation, RGB)",
                            12.0,
                            p.on_surface,
                        ))
                        .sense(Sense::click()),
                    );
                    hand_on_hover(&c);
                    hand_on_hover(&lbl);
                    if c.clicked() || lbl.clicked() {
                        self.show_fine_manual = !self.show_fine_manual;
                    }
                });

                if self.show_fine_manual {
                    ui.add_space(6.0);
                    let sl_w = (ui.available_width() - 150.0).max(160.0);
                    let mut row = |label: &str,
                                   val: &mut f32,
                                   min: f32,
                                   max: f32,
                                   step: f32,
                                   fmt: fn(f32) -> String,
                                   col: Color32| {
                        ui.horizontal(|ui| {
                            ui.allocate_ui_with_layout(
                                Vec2::new(82.0, 24.0),
                                Layout::left_to_right(Align::Center),
                                |ui| {
                                    ui.label(medium_text(label, 11.8, p.on_surface_variant));
                                },
                            );
                            if m3_chunky_slider(ui, val, min, max, step, sl_w, col) {
                                changed_slider = true;
                            }
                            ui.allocate_ui_with_layout(
                                Vec2::new(56.0, 24.0),
                                Layout::right_to_left(Align::Center),
                                |ui| {
                                    ui.label(mono_text(&fmt(*val), 11.0, p.on_surface));
                                },
                            );
                        });
                    };

                    row("Gamma", &mut self.config.manual.gamma, 0.70, 1.40, 0.01, |v| format!("{v:.2}"), p.primary);
                    row("Contrast", &mut self.config.manual.contrast, -0.25, 0.40, 0.01, |v| format!("{v:+.2}"), p.primary);
                    row("Brightness", &mut self.config.manual.brightness, -0.12, 0.12, 0.005, |v| format!("{v:+.3}"), p.primary);
                    row("Saturation", &mut self.config.manual.saturation, 0.50, 1.60, 0.02, |v| format!("{:.0}%", v * 100.0), p.primary);
                    row("Red Gain", &mut self.config.manual.rgb_gain[0], 0.70, 1.12, 0.005, |v| format!("{v:.3}"), p.danger);
                    row("Green Gain", &mut self.config.manual.rgb_gain[1], 0.70, 1.12, 0.005, |v| format!("{v:.3}"), p.success);
                    row("Blue Gain", &mut self.config.manual.rgb_gain[2], 0.70, 1.12, 0.005, |v| format!("{v:.3}"), p.primary);
                    ui.add_space(4.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add(m3_outlined_button("Reset Sliders", Vec2::new(108.0, 26.0), true))
                            .clicked()
                        {
                            self.config.manual = ColorParams::default();
                            changed = true;
                        }
                    });
                }
            }
            other => {
                ui.label(display_text(
                    &format!("GameVisual Preset — {}", other.label()),
                    14.0,
                    p.on_surface,
                ));
                let desc = match other {
                    SplendidMode::Scenery => "Boosts greens and blues with punchy contrast for landscapes and photos.",
                    SplendidMode::Racing => "Slightly lifted midtones and crisp saturation for fast motion.",
                    SplendidMode::Cinema => "Warmer 6200K tone and deeper shadows for movies.",
                    SplendidMode::RtsRpg => "Enhanced midtone vibrancy and crisp clarity for strategy and RPG games.",
                    SplendidMode::Fps => "Lifts dark shadow gamma so details in dim scenes stand out.",
                    SplendidMode::Srgb => "Strict neutral sRGB target with zero saturation boost.",
                    _ => "",
                };
                ui.add_space(3.0);
                ui.label(body_text(desc, 12.2, p.on_surface_variant));
            }
        }

        if changed {
            self.trigger_apply(false);
        } else if changed_slider {
            self.trigger_apply_debounced();
        }
    }

    fn draw_panel_view(&mut self, ui: &mut egui::Ui, p: Palette) {
        let panel = self.current_panel.clone();
        let icm_name = panel.splendid_icm_filename(&self.system.model, "8086");

        m3_card_frame(16.0).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(display_text("Detected Display Panel", 14.0, p.on_surface));
                if panel.is_fallback {
                    m3_badge(ui, "BASELINE", p.warning);
                } else {
                    m3_badge(ui, "LIVE EDID", p.success);
                }
            });
            ui.add_space(8.0);
            egui::Grid::new("panel_info_grid")
                .num_columns(2)
                .spacing([18.0, 5.0])
                .show(ui, |ui| {
                    kv(ui, "Laptop", &format!("{} {}", self.system.manufacturer, self.system.model), p);
                    kv(ui, "Panel Model", &format!("{} ({})", panel.model_name, panel.hardware_id), p);
                    kv(ui, "Manufacturer", &format!("{} (BE {} / LE {})", panel.manufacturer, panel.vendor_hex_be, panel.vendor_hex_le), p);
                    kv(ui, "Resolution", &format!("{}×{} @ {:.2} Hz ({}-bit)", panel.width_px, panel.height_px, panel.refresh_hz, panel.bit_depth), p);
                    kv(ui, "Physical / EDID", &format!("{}×{} cm ({:.1}\") · EDID {} · {} W{}", panel.width_cm, panel.height_cm, panel.diagonal_in, panel.edid_version, panel.year, panel.week), p);
                    kv(ui, "Gamut vs sRGB", &format!("{:.1}% coverage ({:.1}% area) · Native CCT {:.0}K", panel.srgb_coverage_pct, panel.srgb_area_pct, panel.native_cct_k), p);
                    kv(ui, "Splendid ICM Key", &icm_name, p);
                    kv(ui, "Active Baseline", &self.measured_label, p);
                });
        });

        ui.add_space(12.0);

        m3_card_frame(16.0).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(display_text("CIE 1931 Gamut Comparison", 13.5, p.on_surface));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(medium_text("■ sRGB", 11.0, p.on_surface_variant));
                    ui.add_space(8.0);
                    ui.label(medium_text("○ D65", 10.6, p.on_surface_variant));
                    ui.add_space(8.0);
                    ui.label(medium_text(&format!("■ {}", panel.model_name), 11.0, p.primary));
                });
            });
            ui.add_space(8.0);
            draw_cie_diagram(ui, &panel, p);
            ui.add_space(6.0);
            ui.label(body_text(
                &format!(
                    "Original GL553VD Splendid failed because it only included GL553VD_8086_E430046F.icm (LGD046F), not {icm_name}."
                ),
                11.2,
                p.on_surface_variant,
            ));
        });

        ui.add_space(12.0);

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
            if ui
                .add(m3_filled_button(
                    "Export ICM Profile",
                    Vec2::new(152.0, 36.0),
                    true,
                ))
                .clicked()
            {
                let ramp = self.normal_ramp();
                let bytes = build_icc_profile(
                    &panel,
                    &self.system.model,
                    "Normal",
                    &ramp,
                );
                if let Some(path) = rfd::FileDialog::new()
                    .set_file_name(&icm_name)
                    .add_filter("ICC/ICM Color Profile", &["icm", "icc"])
                    .save_file()
                {
                    match save_icc_profile(&path, &bytes) {
                        Ok(()) => self
                            .toasts
                            .push_result(format!("Saved {}", path.display()), false),
                        Err(e) => self.toasts.push_result(e, true),
                    }
                }
            }

            if ui
                .add(m3_secondary_button(
                    "Install in Windows",
                    Vec2::new(146.0, 36.0),
                    true,
                ))
                .clicked()
            {
                let ramp = self.normal_ramp();
                let bytes = build_icc_profile(
                    &panel,
                    &self.system.model,
                    "Normal",
                    &ramp,
                );
                let tmp = std::env::temp_dir().join(&icm_name);
                match save_icc_profile(&tmp, &bytes).and_then(|()| install_icc_profile(&tmp)) {
                    Ok(msg) => self.toasts.push_result(msg, false),
                    Err(e) => self.toasts.push_result(e, true),
                }
            }

            if ui
                .add(m3_outlined_button(
                    "Import Custom .ICM",
                    Vec2::new(150.0, 36.0),
                    true,
                ))
                .clicked()
            {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("ICC/ICM Color Profile", &["icm", "icc"])
                    .pick_file()
                {
                    match std::fs::read(&path)
                        .map(|b| (parse_icc_vcgt(&b), parse_icc_description(&b)))
                    {
                        Ok((Some(vcgt), desc)) => {
                            let fname = path
                                .file_name()
                                .map(|n| n.to_string_lossy().into_owned())
                                .unwrap_or_else(|| "custom.icm".to_string());
                            self.config.custom_icm_path =
                                Some(path.to_string_lossy().into_owned());
                            self.config.custom_icm_hwid = Some(panel.hardware_id.clone());
                            self.config.normal_calibrated = true;
                            self.measured_vcgt = Some(vcgt);
                            self.measured_label = format!("Custom: {}", desc.unwrap_or(fname));
                            self.measured_summary = "User-imported ICC/ICM vcgt table".to_string();
                            self.trigger_apply(true);
                            self.toasts
                                .push_result("Loaded custom ICC/ICM vcgt baseline", false);
                        }
                        Ok((None, _)) => self.toasts.push_result(
                            "Selected ICC/ICM file has no vcgt calibration table tag",
                            true,
                        ),
                        Err(e) => self
                            .toasts
                            .push_result(format!("Failed to read file: {e}"), true),
                    }
                }
            }

            if self.config.custom_icm_path.is_some()
                && ui
                    .add(m3_outlined_button(
                        "Use Built-in Profile",
                        Vec2::new(146.0, 36.0),
                        true,
                    ))
                    .clicked()
            {
                self.config.custom_icm_path = None;
                self.config.custom_icm_hwid = None;
                let (v, l, s) = load_baseline_vcgt(&self.config, &panel);
                self.measured_vcgt = v;
                self.measured_label = l;
                self.measured_summary = s;
                self.trigger_apply(true);
                self.toasts
                    .push_result("Switched back to built-in B156HAN02.1 profile", false);
            }
        });
    }

    fn draw_settings_view(&mut self, ui: &mut egui::Ui, p: Palette) {
        m3_card_frame(16.0).show(ui, |ui| {
            ui.label(display_text("Display Target", 14.0, p.on_surface));
            ui.add_space(6.0);
            let current_dev = self.device_name();
            egui::ComboBox::from_id_salt("display_combo")
                .selected_text(&current_dev)
                .width(ui.available_width() - 8.0)
                .show_ui(ui, |ui| {
                    for d in &self.displays.clone() {
                        let label = format!(
                            "{}  —  {}{}",
                            d.device_name,
                            d.gpu_name,
                            if d.is_primary { " [Primary]" } else { "" }
                        );
                        if ui
                            .selectable_label(current_dev == d.device_name, label)
                            .clicked()
                            && current_dev != d.device_name
                        {
                            self.backend.restore_display(&current_dev);
                            self.config.selected_display = Some(d.device_name.clone());
                            self.reload_panel_for_current_display();
                            self.trigger_apply(false);
                        }
                    }
                });
            ui.add_space(6.0);
            ui.label(mono_text(
                &format!("LUT: {}", self.status.gamma_msg),
                11.0,
                if self.status.gamma_ok {
                    p.success
                } else {
                    p.warning
                },
            ));
            ui.label(mono_text(
                &format!(
                    "Matrix: {} ({})",
                    self.status.matrix_msg,
                    if self.backend.mag_active() { "ON" } else { "OFF" }
                ),
                11.0,
                p.on_surface_variant,
            ));
        });

        ui.add_space(12.0);

        m3_card_frame(16.0).show(ui, |ui| {
            ui.label(display_text("Behavior & Persistence", 14.0, p.on_surface));
            ui.add_space(8.0);
            let mut dirty = false;

            let row_max_w = ui.available_width();
            let text_w = (row_max_w - 66.0).max(160.0);
            let mut row = |checked: &mut bool, title: &str, desc: &str| {
                let mut changed = false;
                ui.horizontal(|ui| {
                    ui.allocate_ui_with_layout(
                        Vec2::new(text_w, 0.0),
                        Layout::top_down(Align::LEFT),
                        |ui| {
                            ui.spacing_mut().item_spacing.y = 1.0;
                            ui.add(egui::Label::new(medium_text(title, 12.6, p.on_surface)).wrap());
                            ui.add(
                                egui::Label::new(body_text(desc, 11.2, p.on_surface_variant))
                                    .wrap(),
                            );
                        },
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if m3_switch(ui, checked) {
                            changed = true;
                        }
                    });
                });
                ui.add_space(8.0);
                changed
            };

            dirty |= row(
                &mut self.config.smooth_transitions,
                "Smooth gradual transitions",
                "Animate gamma ramps smoothly when switching modes.",
            );
            dirty |= row(
                &mut self.config.apply_on_startup,
                "Apply saved mode on launch",
                "Automatically restore your last saved mode when opening SplendidRS.",
            );
            let mut keep_active = !self.config.restore_on_exit;
            if row(
                &mut keep_active,
                "Keep color calibration after closing",
                "Leaves your gamma LUT active in Windows after closing the window (no tray icon).",
            ) {
                self.config.restore_on_exit = !keep_active;
                dirty = true;
            }

            let auto_desc = match self.task_status {
                ScheduledTaskStatus::Ok => {
                    "Runs SplendidRS.exe --restore silently after sign-in, sleep/wake, and unlock (no tray icon or resident app)."
                }
                ScheduledTaskStatus::Missing => {
                    "Requires the installed version."
                }
                ScheduledTaskStatus::WrongPath => {
                    "Task points to another copy. Reinstall SplendidRS to fix it."
                }
            };
            dirty |= row(
                &mut self.config.auto_restore,
                "Restore colours after sign-in, sleep and unlock",
                auto_desc,
            );

            if dirty {
                save_config(&self.config);
            }
        });

        ui.add_space(12.0);

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
            if ui
                .add(m3_secondary_button(
                    "Open Color Management",
                    Vec2::new(172.0, 36.0),
                    true,
                ))
                .clicked()
            {
                let _ = std::process::Command::new("colorcpl.exe").spawn();
            }
            if ui
                .add(m3_outlined_button(
                    "Reset to Linear Bypass",
                    Vec2::new(164.0, 36.0),
                    true,
                ))
                .clicked()
            {
                self.bypassed = true;
                self.transition = None;
                self.config.correction_enabled = false;
                save_config(&self.config);
                let dev = self.device_name();
                self.status = self.backend.reset_to_linear(&dev);
                self.toasts
                    .push_result("Display LUT reset to linear 1:1 bypass", false);
            }
            if ui
                .add(m3_outlined_button(
                    "Quit & Restore Original",
                    Vec2::new(168.0, 36.0),
                    true,
                ))
                .clicked()
            {
                self.transition = None;
                self.bypassed = true;
                self.config.correction_enabled = false;
                save_config(&self.config);
                self.backend.restore_all();
                ui.ctx().send_viewport_cmd(ViewportCommand::Close);
            }
        });
    }
}

impl eframe::App for SplendidApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let p = sync_theme(ctx, self.config.theme_mode);
        if self.dwm_is_dark != Some(p.is_dark) {
            apply_dwm_titlebar_theme(p.is_dark);
            self.dwm_is_dark = Some(p.is_dark);
        }
        self.step_transition(ctx);

        // On close: always flush config and ramp_state; flush running transition or restore original.
        if ctx.input(|i| i.viewport().close_requested()) {
            self.save_due_at = None;
            save_config(&self.config);
            if self.config.restore_on_exit {
                self.transition = None;
                self.bypassed = true;
                self.backend.restore_all();
            } else if let Some(tr) = self.transition.take() {
                let dev = self.device_name();
                self.status = self.backend.apply(&dev, &tr.to_ramp, &tr.to_matrix);
                if self.status.gamma_ok {
                    self.backend.record_last_applied(&dev, &tr.to_ramp);
                }
            } else {
                self.backend.flush_ramp_state();
            }
        }

        // Flush debounced slider saves (~300 ms after last drag change)
        if let Some(due) = self.save_due_at {
            let now = Instant::now();
            if now >= due {
                self.flush_pending_saves();
            } else {
                ctx.request_repaint_after(due - now);
            }
        }

        // Poll for newly connected / unplugged displays every 3s, and when Settings is opened.
        let entered_settings =
            self.active_tool == ActiveTool::Settings && self.prev_tool != ActiveTool::Settings;
        self.prev_tool = self.active_tool;
        let poll_elapsed = self.last_display_poll.elapsed();
        if entered_settings || poll_elapsed >= DISPLAY_POLL_INTERVAL {
            self.refresh_displays();
            ctx.request_repaint_after(DISPLAY_POLL_INTERVAL);
        } else {
            ctx.request_repaint_after(DISPLAY_POLL_INTERVAL - poll_elapsed);
        }

        // Guard against sleep/wake resets while open (skip when bypassed)
        if !self.bypassed && self.transition.is_none() {
            let elapsed = self.last_reapply.elapsed();
            if elapsed >= REAPPLY_INTERVAL {
                self.last_reapply = Instant::now();
                let params = self.active_params();
                let ramp = compose_ramp(self.active_vcgt(), &build_gamma_ramp(&params));
                let mat = build_color_matrix(&params, self.config.use_color_matrix);
                let dev = self.device_name();
                self.status = self.backend.apply(&dev, &ramp, &mat);
                ctx.request_repaint_after(REAPPLY_INTERVAL);
            } else {
                ctx.request_repaint_after(REAPPLY_INTERVAL - elapsed);
            }
        }

        self.draw_nav_rail(ctx, p);
        self.draw_header(ctx, p);

        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(p.surface)
                    .inner_margin(egui::Margin::same(16.0)),
            )
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        match self.active_tool {
                            ActiveTool::DisplayModes => self.draw_display_modes_view(ui, ctx, p),
                            ActiveTool::PanelIcm => self.draw_panel_view(ui, p),
                            ActiveTool::Settings => self.draw_settings_view(ui, p),
                        }
                        ui.add_space(12.0);
                    });
            });

        self.toasts.render(ctx);
    }
}

fn rail_button(
    ui: &mut egui::Ui,
    active: &mut ActiveTool,
    tool: ActiveTool,
    label: &str,
    p: Palette,
    draw_icon: impl FnOnce(&mut egui::Ui, Color32),
) {
    let selected = *active == tool;
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 60.0), Sense::click());
    hand_on_hover(&resp);

    let sel_t = ui
        .ctx()
        .animate_bool_with_time(resp.id.with("rail_sel"), selected, 0.14);
    let hov_t = ui
        .ctx()
        .animate_bool_with_time(resp.id.with("rail_hov"), resp.hovered(), 0.10);

    let pill_rect = Rect::from_center_size(
        Pos2::new(rect.center().x, rect.top() + 21.0),
        Vec2::new(58.0, 32.0),
    );
    let pill_bg = color_lerp(
        color_lerp(Color32::TRANSPARENT, p.surface_container_high, hov_t * 0.8),
        p.primary_container,
        sel_t,
    );
    if pill_bg.a() > 0 {
        ui.painter()
            .rect_filled(pill_rect, Rounding::same(16.0), pill_bg);
    }

    let icon_col = color_lerp(p.on_surface_variant, p.on_primary_container, sel_t);
    let mut icon_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(pill_rect)
            .layout(Layout::centered_and_justified(egui::Direction::TopDown)),
    );
    draw_icon(&mut icon_ui, icon_col);

    let text_col = color_lerp(p.on_surface_variant, p.on_surface, sel_t);
    ui.painter().text(
        Pos2::new(rect.center().x, rect.top() + 47.0),
        egui::Align2::CENTER_CENTER,
        label,
        if selected {
            font_medium(11.4)
        } else {
            FontId::proportional(11.2)
        },
        text_col,
    );

    if resp.clicked() {
        *active = tool;
    }
}

fn kv(ui: &mut egui::Ui, k: &str, v: &str, p: Palette) {
    ui.label(medium_text(k, 11.6, p.on_surface_variant));
    ui.add(egui::Label::new(RichText::new(v).font(font_mono(11.0)).color(p.on_surface)).wrap());
    ui.end_row();
}

fn draw_cie_diagram(ui: &mut egui::Ui, panel: &crate::edid::PanelInfo, p: Palette) {
    let w = ui.available_width();
    let h = 210.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());
    let painter = ui.painter();

    painter.rect_filled(rect, Rounding::same(12.0), p.surface_container_low);
    painter.rect_stroke(
        rect,
        Rounding::same(12.0),
        Stroke::new(1.0_f32, p.outline_variant),
    );

    let pad = 26.0;
    let plot = Rect::from_min_max(
        rect.left_top() + Vec2::new(pad + 6.0, 14.0),
        rect.right_bottom() - Vec2::new(16.0, pad),
    );
    let map = |x: f64, y: f64| -> Pos2 {
        let nx = (x / 0.78).clamp(0.0, 1.0) as f32;
        let ny = (y / 0.85).clamp(0.0, 1.0) as f32;
        Pos2::new(plot.left() + nx * plot.width(), plot.bottom() - ny * plot.height())
    };

    for step in [0.2, 0.4, 0.6] {
        let gx = map(step, 0.0).x;
        let gy = map(0.0, step).y;
        painter.line_segment(
            [Pos2::new(gx, plot.top()), Pos2::new(gx, plot.bottom())],
            Stroke::new(1.0_f32, p.outline_variant),
        );
        painter.line_segment(
            [Pos2::new(plot.left(), gy), Pos2::new(plot.right(), gy)],
            Stroke::new(1.0_f32, p.outline_variant),
        );
        painter.text(
            Pos2::new(gx, plot.bottom() + 4.0),
            egui::Align2::CENTER_TOP,
            format!("{step:.1}"),
            FontId::proportional(9.5),
            p.on_surface_variant,
        );
        painter.text(
            Pos2::new(plot.left() - 5.0, gy),
            egui::Align2::RIGHT_CENTER,
            format!("{step:.1}"),
            FontId::proportional(9.5),
            p.on_surface_variant,
        );
    }

    let (sr, sg, sb, sw) = srgb_primaries();
    let spts = vec![map(sr.x, sr.y), map(sg.x, sg.y), map(sb.x, sb.y)];
    painter.add(egui::Shape::closed_line(
        spts,
        Stroke::new(1.5_f32, p.on_surface_variant),
    ));

    let ppts = vec![
        map(panel.red.x, panel.red.y),
        map(panel.green.x, panel.green.y),
        map(panel.blue.x, panel.blue.y),
    ];
    let fill = Color32::from_rgba_unmultiplied(p.primary.r(), p.primary.g(), p.primary.b(), 44);
    painter.add(egui::Shape::convex_polygon(
        ppts.clone(),
        fill,
        Stroke::new(2.0_f32, p.primary),
    ));

    painter.circle_filled(ppts[0], 4.2, p.danger);
    painter.circle_filled(ppts[1], 4.2, p.success);
    painter.circle_filled(ppts[2], 4.2, p.primary);

    let d65_pos = map(sw.x, sw.y);
    let pw_pos = map(panel.white.x, panel.white.y);
    painter.circle_stroke(d65_pos, 4.5, Stroke::new(1.3_f32, p.on_surface_variant));
    painter.circle_filled(pw_pos, 3.0, p.on_surface);

    painter.text(
        Pos2::new(plot.right() - 2.0, plot.bottom() + 4.0),
        egui::Align2::RIGHT_TOP,
        "x",
        font_mono(9.5),
        p.on_surface_variant,
    );
    painter.text(
        Pos2::new(plot.left() - 6.0, plot.top() + 2.0),
        egui::Align2::RIGHT_TOP,
        "y",
        font_mono(9.5),
        p.on_surface_variant,
    );

    painter.text(
        plot.right_top() + Vec2::new(-8.0, 6.0),
        egui::Align2::RIGHT_TOP,
        format!(
            "R({:.3},{:.3})\nG({:.3},{:.3})\nB({:.3},{:.3})\nW({:.3},{:.3})",
            panel.red.x,
            panel.red.y,
            panel.green.x,
            panel.green.y,
            panel.blue.x,
            panel.blue.y,
            panel.white.x,
            panel.white.y
        ),
        font_mono(10.0),
        p.on_surface_variant,
    );
}

fn load_baseline_vcgt(
    cfg: &AppConfig,
    panel: &crate::edid::PanelInfo,
) -> (Option<GammaRamp>, String, String) {
    if custom_icm_applies_to(cfg.custom_icm_hwid.as_deref(), panel) {
        if let Some(custom) = &cfg.custom_icm_path {
            if let Ok(bytes) = std::fs::read(custom) {
                if let Some(vcgt) = parse_icc_vcgt(&bytes) {
                    let desc = parse_icc_description(&bytes).unwrap_or_else(|| custom.clone());
                    return (
                        Some(vcgt),
                        format!("Custom ICM: {desc}"),
                        "User-imported ICC/ICM vcgt table".to_string(),
                    );
                }
            }
        }
    }
    if panel.is_b156han02_1() {
        if let Some((vcgt, label, summary)) = load_builtin_vcgt(&cfg.builtin_profile_id) {
            return (Some(vcgt), label.to_string(), summary.to_string());
        }
    }
    (
        None,
        "No measured VCGT for this panel (using neutral 1:1)".to_string(),
        String::new(),
    )
}
