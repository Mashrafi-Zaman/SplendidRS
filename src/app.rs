use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Color32, ColorImage, FontId, Layout, Pos2, Rect, Rounding, Sense,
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
    parse_icc_vcgt, save_icc_profile, BUILTIN_PROFILES, MY_TUNING_CONTRAST, MY_TUNING_GAMMA,
    MY_TUNING_PROFILE_ID, MY_TUNING_PROFILE_LABEL,
};
use crate::preview::{
    build_app_icon_rgba, render_preview_source, source_image, transformed_image, PreviewSource,
};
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
    preview_src: Option<PreviewSource>,
    preview_before: Option<TextureHandle>,
    preview_after: Option<TextureHandle>,
    preview_pending: [usize; 2],
    preview_pending_since: Instant,
    preview_dirty: bool,
    preview_split: f32,
    simulate_preview: bool,
    preview_inverse_last: bool,
    preview_mag_last: bool,
    show_fine_manual: bool,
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
            preview_src: None,
            preview_before: None,
            preview_after: None,
            preview_pending: [0, 0],
            preview_pending_since: Instant::now(),
            preview_dirty: true,
            preview_split: 0.5,
            simulate_preview: false,
            preview_inverse_last: false,
            preview_mag_last: false,
            show_fine_manual: false,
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
        if self.transition.is_some() && self.preview_after.is_some() {
            return self.preview_inverse_last;
        }
        if self.bypassed || !self.status.gamma_ok {
            return false;
        }
        window_display_name()
            .map(|w| w.eq_ignore_ascii_case(&self.device_name()))
            .unwrap_or(false)
    }

    fn ensure_preview_texture(&mut self, ctx: &egui::Context, inverse_mode: bool, px: [usize; 2]) {
        // Hold the previous images while a transition runs; re-render once it settles.
        if self.transition.is_some() && self.preview_after.is_some() {
            return;
        }

        // Re-render the test image at the real pixel size, after resizing has settled.
        let size_ok = self.preview_src.as_ref().map(|s| s.size()) == Some(px);
        if !size_ok {
            if self.preview_pending != px {
                self.preview_pending = px;
                self.preview_pending_since = Instant::now();
            }
            let settle = Duration::from_millis(150);
            if self.preview_src.is_none() || self.preview_pending_since.elapsed() >= settle {
                self.preview_src = Some(render_preview_source(px[0], px[1]));
                self.preview_dirty = true;
            } else {
                ctx.request_repaint_after(settle);
            }
        }

        let mag_active = self.backend.mag_active();
        if inverse_mode != self.preview_inverse_last || mag_active != self.preview_mag_last {
            self.preview_dirty = true;
        }
        if !self.preview_dirty && self.preview_after.is_some() {
            return;
        }
        let Some(src) = self.preview_src.as_ref() else {
            return;
        };
        let params = self.active_params();
        let ramp = compose_ramp(self.active_vcgt(), &build_gamma_ramp(&params));
        let matrix = choose_preview_matrix(
            inverse_mode,
            mag_active,
            self.backend.mag_available(),
            self.config.use_color_matrix,
            &params,
        );
        let (before, after) = if inverse_mode {
            (transformed_image(src, &ramp, &matrix, true), source_image(src))
        } else {
            (source_image(src), transformed_image(src, &ramp, &matrix, false))
        };
        self.preview_before =
            Some(ctx.load_texture("splendid_preview_before", before, TextureOptions::LINEAR));
        self.preview_after =
            Some(ctx.load_texture("splendid_preview_after", after, TextureOptions::LINEAR));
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
        let full_w = ui.available_width();
        let pad = 14.0;
        let img_w = full_w - pad * 2.0;
        let img_h = (img_w / 3.0).clamp(170.0, 330.0).round();
        let compare = self.simulate_preview;
        let footer_h = 34.0;
        let card_h = pad + img_h + 12.0 + footer_h + pad;
        let (card, _) = ui.allocate_exact_size(Vec2::new(full_w, card_h), Sense::hover());
        paint_card(ui.painter(), card, p);
        let img = Rect::from_min_size(card.min + Vec2::splat(pad), Vec2::new(img_w, img_h));

        let ppp = ctx.pixels_per_point();
        let px = [
            ((img_w * ppp).round() as usize).clamp(64, 2400),
            ((img_h * ppp).round() as usize).clamp(32, 900),
        ];
        self.ensure_preview_texture(ctx, inverse_mode, px);

        let sense = if compare { Sense::click_and_drag() } else { Sense::hover() };
        let resp = click_area(ui, img, sense);
        if compare {
            if resp.hovered() || resp.dragged() {
                ctx.set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            }
            if resp.dragged() || resp.clicked() {
                if let Some(pos) = resp.interact_pointer_pos() {
                    self.preview_split = ((pos.x - img.left()) / img.width()).clamp(0.02, 0.98);
                }
            }
        }

        let r = 12.0;
        let painter = ui.painter().clone();
        let (before, after) = (self.preview_before.as_ref(), self.preview_after.as_ref());
        if let (Some(before), Some(after)) = (before, after) {
            if compare {
                let s = self.preview_split;
                let sx = img.left() + img.width() * s;
                let left = Rect::from_min_max(img.min, Pos2::new(sx, img.bottom()));
                let right = Rect::from_min_max(Pos2::new(sx, img.top()), img.max);
                egui::Image::new((before.id(), img.size()))
                    .uv(Rect::from_min_max(Pos2::ZERO, Pos2::new(s, 1.0)))
                    .rounding(Rounding { nw: r, sw: r, ne: 0.0, se: 0.0 })
                    .paint_at(ui, left);
                egui::Image::new((after.id(), img.size()))
                    .uv(Rect::from_min_max(Pos2::new(s, 0.0), Pos2::new(1.0, 1.0)))
                    .rounding(Rounding { nw: 0.0, sw: 0.0, ne: r, se: r })
                    .paint_at(ui, right);

                // Divider with a round grip.
                painter.vline(sx, img.y_range(), Stroke::new(2.0_f32, Color32::WHITE));
                let grip = Pos2::new(sx, img.center().y);
                painter.circle(
                    grip,
                    15.0,
                    Color32::from_rgba_unmultiplied(16, 18, 24, 215),
                    Stroke::new(2.0_f32, Color32::WHITE),
                );
                for dir in [-1.0f32, 1.0] {
                    let tip = grip + Vec2::new(dir * 9.0, 0.0);
                    let back = grip + Vec2::new(dir * 3.5, 0.0);
                    painter.add(egui::Shape::convex_polygon(
                        vec![tip, back + Vec2::new(0.0, -4.5), back + Vec2::new(0.0, 4.5)],
                        Color32::WHITE,
                        Stroke::NONE,
                    ));
                }
                let after_label = if inverse_mode { "AFTER" } else { "SIMULATED" };
                image_label(&painter, img.left_top() + Vec2::new(10.0, 10.0), egui::Align2::LEFT_TOP, "BEFORE");
                image_label(&painter, img.right_top() + Vec2::new(-10.0, 10.0), egui::Align2::RIGHT_TOP, after_label);
            } else {
                // What is on screen: the raw source when the correction is live,
                // the raw source too when bypassed (nothing to simulate).
                let live = if inverse_mode { after } else { before };
                egui::Image::new((live.id(), img.size()))
                    .rounding(Rounding::same(r))
                    .paint_at(ui, img);
            }
        } else {
            painter.rect_filled(img, Rounding::same(r), p.surface_container_low);
        }
        painter.rect_stroke(img, Rounding::same(r), Stroke::new(1.0_f32, p.outline_variant));

        // Footer: status on the left, Live / Compare switch on the right.
        let footer = Rect::from_min_size(
            Pos2::new(img.left(), img.bottom() + 12.0),
            Vec2::new(img_w, footer_h),
        );
        let seg_w = 196.0;
        let seg = Rect::from_min_size(
            Pos2::new(footer.right() - seg_w, footer.top()),
            Vec2::new(seg_w, footer_h),
        );
        let (dot, status) = if self.bypassed {
            (p.warning, "Correction is off. The preview shows your screen uncorrected.".to_string())
        } else if inverse_mode && compare {
            (p.success, "Drag the divider to compare. Bright colours in Before are approximate.".to_string())
        } else if inverse_mode {
            (p.success, format!("Live on {}: this is your corrected output.", self.device_name()))
        } else {
            (p.primary, "Simulated: the window is on another display or correction failed.".to_string())
        };
        painter.circle_filled(Pos2::new(footer.left() + 5.0, footer.center().y), 4.0, dot);
        paint_text(
            ui,
            "preview_status",
            &painter,
            Pos2::new(footer.left() + 16.0, footer.center().y),
            egui::Align2::LEFT_CENTER,
            &status,
            FontId::proportional(12.0),
            p.on_surface_variant,
            footer.width() - seg_w - 30.0,
        );
        if let Some(choice) = segmented_two(ui, "preview_mode", seg, ["Live", "Compare"], compare as usize, p) {
            let want = choice == 1;
            if want != compare {
                self.simulate_preview = want;
                self.preview_split = 0.5;
            }
        }
    }

    fn draw_display_modes_view(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, p: Palette) {
        let gap = 12.0;
        self.draw_preview_card(ui, ctx, p);
        ui.add_space(gap + 4.0);

        section_label(ui, "SPLENDID MODE", p);
        ui.add_space(6.0);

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
            (SplendidMode::EyeCare, "Eye Care", "Low blue light", 1),
            (SplendidMode::Vivid, "Vivid", "Rich saturation", 2),
            (SplendidMode::Manual, "Manual", "Custom tuning", 3),
        ];

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for (mode, title, sub, icon_idx) in modes {
                let selected = self.config.mode == mode;
                let (rect, resp) =
                    ui.allocate_exact_size(Vec2::new(tile_w, 84.0), Sense::click());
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

                ui.painter().rect(
                    rect,
                    Rounding::same(18.0),
                    fill,
                    Stroke::new(1.0_f32 + 0.6_f32 * sel_t, border),
                );

                let icon_rect = Rect::from_center_size(
                    Pos2::new(rect.center().x, rect.top() + 25.0),
                    Vec2::splat(22.0),
                );
                let mut icon_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(icon_rect)
                        .layout(Layout::centered_and_justified(egui::Direction::TopDown)),
                );
                let icon_col = color_lerp(p.on_surface_variant, p.primary, sel_t);
                match icon_idx {
                    0 => draw_balance_icon(&mut icon_ui, 19.0, icon_col),
                    1 => draw_eye_icon(&mut icon_ui, 20.0, icon_col),
                    2 => draw_sparkle_icon(&mut icon_ui, 19.0, icon_col),
                    _ => draw_settings_icon(&mut icon_ui, 19.0, icon_col),
                }

                ui.painter().text(
                    Pos2::new(rect.center().x, rect.top() + 50.0),
                    egui::Align2::CENTER_CENTER,
                    title,
                    font_medium(13.5),
                    fg_title,
                );
                ui.painter().text(
                    Pos2::new(rect.center().x, rect.top() + 67.0),
                    egui::Align2::CENTER_CENTER,
                    sub,
                    FontId::proportional(11.0),
                    fg_sub,
                );

                if resp.clicked() && (self.config.mode != mode || self.bypassed) {
                    self.config.mode = mode;
                    self.trigger_apply(true);
                }
            }
        });

        ui.add_space(gap);

        // Controls for the selected mode.
        egui::Frame::none()
            .fill(p.surface_container)
            .stroke(Stroke::new(1.0_f32, p.outline_variant))
            .rounding(Rounding::same(18.0))
            .inner_margin(egui::Margin::same(18.0))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                self.draw_mode_controls(ui, p);
            });

        ui.add_space(gap);

        // GameVisual presets: always visible, equal-width choices.
        let pad = 18.0;
        let pill_h = 36.0;
        let gv_h = pad * 2.0 + 40.0 + pill_h;
        let (gv, _) = ui.allocate_exact_size(Vec2::new(total_w, gv_h), Sense::hover());
        let painter = ui.painter().clone();
        paint_card(&painter, gv, p);
        let gi = gv.shrink(pad);
        paint_text(ui, "gv_title", &painter, gi.left_top(), egui::Align2::LEFT_TOP,
            "GameVisual presets", font_medium(14.5), p.on_surface, gi.width() * 0.6);
        paint_text(ui, "gv_sub", &painter, gi.left_top() + Vec2::new(0.0, 20.0), egui::Align2::LEFT_TOP,
            "Extra looks from the GL553VD's GameVisual suite, built on your Normal profile.",
            FontId::proportional(11.6), p.on_surface_variant, gi.width());
        if self.config.mode.is_gamevisual() {
            paint_pill(&painter, gi.right_top(), "ACTIVE", p.primary);
        }
        let presets = SplendidMode::gamevisual_modes();
        let n = presets.len() as f32;
        let pgap = 10.0;
        let pw = (gi.width() - pgap * (n - 1.0)) / n;
        for (i, gm) in presets.iter().enumerate() {
            let r = Rect::from_min_size(
                Pos2::new(gi.left() + i as f32 * (pw + pgap), gi.bottom() - pill_h),
                Vec2::new(pw, pill_h),
            );
            if choice_pill(ui, ("gv", i), r, gm.label(), self.config.mode == *gm, p) {
                self.config.mode = *gm;
                self.trigger_apply(true);
            }
        }

        ui.add_space(gap);

        // Status: the settings actually applied (base profile plus the current mode).
        let eff = self.active_params();
        let profile_on = self.config.normal_calibrated && self.measured_vcgt.is_some();
        let my_tuning = profile_on
            && self.config.custom_icm_path.is_none()
            && !BUILTIN_PROFILES
                .iter()
                .any(|pr| pr.id == self.config.builtin_profile_id);
        let (base_gamma, base_contrast) = if my_tuning {
            (MY_TUNING_GAMMA, MY_TUNING_CONTRAST)
        } else {
            (1.0, 0.0)
        };
        let profile_name = if !self.config.normal_calibrated {
            "Off (1:1)".to_string()
        } else if self.measured_vcgt.is_none() {
            "None".to_string()
        } else {
            self.measured_label
                .trim_end_matches(" (Default)")
                .trim_end_matches(" (measured)")
                .to_string()
        };
        let gamma = base_gamma * eff.gamma;
        let contrast = base_contrast + eff.contrast;
        let contrast_txt = if contrast.abs() < 0.005 {
            "0.00".to_string()
        } else {
            format!("{contrast:+.2}")
        };
        let stats = [
            ("PROFILE", profile_name),
            ("TEMPERATURE", format!("{:.0} K", eff.cct_kelvin)),
            ("GAMMA", format!("{gamma:.2}")),
            ("CONTRAST", contrast_txt),
            ("SATURATION", format!("{:.0}%", eff.saturation * 100.0)),
        ];
        let btn_w = 112.0;
        let btn_gap = 10.0;
        let inline_w = total_w - pad * 2.0 - (btn_w * 2.0 + btn_gap) - 20.0;
        let two_rows = (inline_w / stats.len() as f32) < 100.0;
        let st_h = if two_rows { 128.0 } else { 72.0 };
        let (st, _) = ui.allocate_exact_size(Vec2::new(total_w, st_h), Sense::hover());
        paint_card(&painter, st, p);
        let si = st.shrink2(Vec2::new(pad, 14.0));
        let stats_rect = if two_rows {
            Rect::from_min_size(si.min, Vec2::new(si.width(), 44.0))
        } else {
            Rect::from_min_size(si.min, Vec2::new(inline_w, si.height()))
        };
        let col_w = stats_rect.width() / stats.len() as f32;
        for (i, (k, v)) in stats.iter().enumerate() {
            let x = stats_rect.left() + i as f32 * col_w;
            if i > 0 {
                painter.vline(
                    x - 10.0,
                    egui::Rangef::new(stats_rect.top() + 4.0, stats_rect.bottom() - 4.0),
                    Stroke::new(1.0_f32, p.outline_variant),
                );
            }
            let value_font = if i == 0 { font_medium(15.0) } else { font_mono(15.0) };
            paint_text(ui, ("stat_k", i), &painter, Pos2::new(x, stats_rect.top() + 2.0), egui::Align2::LEFT_TOP,
                k, font_medium(10.5), p.on_surface_variant, col_w - 16.0);
            paint_text(ui, ("stat_v", i), &painter, Pos2::new(x, stats_rect.bottom() - 2.0), egui::Align2::LEFT_BOTTOM,
                v, value_font, p.on_surface, col_w - 16.0);
        }
        let bsize = Vec2::new(btn_w, 38.0);
        let btn_cy = if two_rows { si.bottom() - 19.0 } else { si.center().y };
        let reset_r = Rect::from_min_size(
            Pos2::new(si.right() - btn_w, btn_cy - 19.0),
            bsize,
        );
        let reapply_r = reset_r.translate(Vec2::new(-(btn_w + btn_gap), 0.0));
        if put_at(ui, reapply_r, m3_secondary_button("Re-apply", bsize, true)).clicked() {
            self.trigger_apply(false);
            self.toasts
                .push_result(self.status.gamma_msg.clone(), !self.status.gamma_ok);
        }
        if put_at(ui, reset_r, m3_outlined_button("Reset", bsize, true)).clicked() {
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
        let gap = 12.0;
        let full_w = ui.available_width();

        // ---------- Summary tiles ----------
        let resolution = if panel.width_px > 0 {
            format!("{} × {}", panel.width_px, panel.height_px)
        } else {
            "Unknown".to_string()
        };
        let refresh = if panel.refresh_hz > 0.0 {
            format!("{:.2} Hz · {}-bit", panel.refresh_hz, panel.bit_depth)
        } else {
            format!("{}-bit", panel.bit_depth)
        };
        let d65_delta = panel.native_cct_k - 6504.0;
        let white_sub = if d65_delta.abs() < 100.0 {
            "Close to D65 (6504 K)".to_string()
        } else if d65_delta < 0.0 {
            format!("{:.0} K warmer than D65", -d65_delta)
        } else {
            format!("{:.0} K cooler than D65", d65_delta)
        };
        let profile_sub = if !self.config.normal_calibrated {
            "Profile switched off (1:1)".to_string()
        } else if self.measured_vcgt.is_none() {
            "Neutral baseline".to_string()
        } else {
            "Base for every mode".to_string()
        };
        let tiles: [(&str, String, String, Option<f32>); 4] = [
            ("RESOLUTION", resolution, refresh, None),
            (
                "sRGB COVERAGE",
                format!("{:.1}%", panel.srgb_coverage_pct),
                format!("{:.1}% of the sRGB area", panel.srgb_area_pct),
                Some((panel.srgb_coverage_pct / 100.0) as f32),
            ),
            ("NATIVE WHITE", format!("{:.0} K", panel.native_cct_k), white_sub, None),
            (
                "ACTIVE PROFILE",
                self.measured_label.trim_end_matches(" (Default)").to_string(),
                profile_sub,
                None,
            ),
        ];
        let cols = if full_w < 560.0 { 2 } else { 4 };
        let rows = (tiles.len() + cols - 1) / cols;
        let tile_w = (full_w - gap * (cols as f32 - 1.0)) / cols as f32;
        let tile_h = 94.0;
        let (tiles_rect, _) = ui.allocate_exact_size(
            Vec2::new(full_w, rows as f32 * tile_h + (rows as f32 - 1.0) * gap),
            Sense::hover(),
        );
        for (i, (label, value, sub, frac)) in tiles.iter().enumerate() {
            let (r, c) = (i / cols, i % cols);
            let rect = Rect::from_min_size(
                tiles_rect.min + Vec2::new(c as f32 * (tile_w + gap), r as f32 * (tile_h + gap)),
                Vec2::new(tile_w, tile_h),
            );
            draw_stat_tile(ui, rect, ("tile", i), label, value, sub, *frac, p);
        }

        ui.add_space(gap);

        // ---------- Panel details + gamut chart ----------
        let two_col = full_w >= 700.0;
        let col_w = if two_col { (full_w - gap) / 2.0 } else { full_w };
        let pad = 18.0;
        let header_h = 30.0;
        let chart_h = if two_col {
            (col_w * 0.66).clamp(270.0, 430.0)
        } else {
            (col_w * 0.72).clamp(250.0, 380.0)
        };
        let detail_rows = 7.0;
        let chroma_rows = 4.0;
        let section_gap = 30.0;
        let details_min_h = pad * 2.0 + header_h + section_gap + (detail_rows + chroma_rows) * 23.0;
        let chart_card_h = pad * 2.0 + header_h + chart_h;
        let (details_h, chart_card_h) = if two_col {
            let h = details_min_h.max(chart_card_h);
            (h, h)
        } else {
            (details_min_h, chart_card_h)
        };

        let total_h = if two_col { details_h } else { details_h + gap + chart_card_h };
        let (block, _) = ui.allocate_exact_size(Vec2::new(full_w, total_h), Sense::hover());
        let details_rect = Rect::from_min_size(block.min, Vec2::new(col_w, details_h));
        let chart_rect = if two_col {
            Rect::from_min_size(
                block.min + Vec2::new(col_w + gap, 0.0),
                Vec2::new(col_w, chart_card_h),
            )
        } else {
            Rect::from_min_size(
                block.min + Vec2::new(0.0, details_h + gap),
                Vec2::new(col_w, chart_card_h),
            )
        };

        // Details card
        paint_card(ui.painter(), details_rect, p);
        let inner = details_rect.shrink(pad);
        let painter = ui.painter().clone();
        paint_text(
            ui,
            "det_title",
            &painter,
            inner.left_top(),
            egui::Align2::LEFT_TOP,
            "Display panel",
            font_medium(14.5),
            p.on_surface,
            inner.width() - 110.0,
        );
        if panel.is_fallback {
            paint_pill(&painter, inner.right_top(), "BASELINE", p.warning);
        } else {
            paint_pill(&painter, inner.right_top(), "LIVE EDID", p.success);
        }

        let rows_total = detail_rows + chroma_rows;
        let row_h = ((inner.height() - header_h - section_gap) / rows_total).clamp(23.0, 42.0);
        let label_w = (inner.width() * 0.36).clamp(104.0, 150.0);
        let manufactured = if panel.year == 0 {
            "Unknown".to_string()
        } else if panel.week == 0 || panel.week > 54 {
            panel.year.to_string()
        } else {
            format!("Week {}, {}", panel.week, panel.year)
        };
        let size = if panel.width_cm > 0 {
            format!(
                "{:.1}\" · {} × {} cm",
                panel.diagonal_in, panel.width_cm, panel.height_cm
            )
        } else {
            "Unknown".to_string()
        };
        let details: [(&str, String); 7] = [
            ("Laptop", format!("{} {}", self.system.manufacturer, self.system.model)),
            ("Panel", panel.model_name.clone()),
            ("Hardware ID", format!("{} · vendor {}", panel.hardware_id, panel.vendor_hex_be)),
            ("Screen size", size),
            ("Manufactured", manufactured),
            ("EDID", format!("Version {} · gamma {:.2}", panel.edid_version, panel.gamma)),
            ("Splendid ICM key", icm_name.clone()),
        ];
        let mut y = inner.top() + header_h;
        for (i, (k, v)) in details.iter().enumerate() {
            let row = Rect::from_min_size(Pos2::new(inner.left(), y), Vec2::new(inner.width(), row_h));
            paint_row(ui, ("det", i), &painter, row, label_w, k, v, None, i > 0, p);
            y += row_h;
        }

        y += section_gap - 22.0;
        paint_text(
            ui,
            "chroma_title",
            &painter,
            Pos2::new(inner.left(), y),
            egui::Align2::LEFT_TOP,
            "CHROMATICITY (CIE xy)",
            font_medium(10.5),
            p.on_surface_variant,
            inner.width(),
        );
        y += 22.0;
        let chroma = [
            ("Red", &panel.red, PRIMARY_RED),
            ("Green", &panel.green, PRIMARY_GREEN),
            ("Blue", &panel.blue, PRIMARY_BLUE),
            ("White point", &panel.white, Color32::WHITE),
        ];
        for (i, (k, c, dot)) in chroma.iter().enumerate() {
            let row = Rect::from_min_size(Pos2::new(inner.left(), y), Vec2::new(inner.width(), row_h));
            let v = format!("x {:.4}   y {:.4}", c.x, c.y);
            paint_row(ui, ("chroma", i), &painter, row, label_w, k, &v, Some(*dot), i > 0, p);
            y += row_h;
        }

        // Chart card
        paint_card(&painter, chart_rect, p);
        let cinner = chart_rect.shrink(pad);
        paint_text(
            ui,
            "chart_title",
            &painter,
            cinner.left_top(),
            egui::Align2::LEFT_TOP,
            "Colour gamut",
            font_medium(14.5),
            p.on_surface,
            cinner.width() * 0.4,
        );
        paint_chart_legend(&painter, cinner.right_top() + Vec2::new(0.0, 2.0), p);
        let plot_area = Rect::from_min_max(
            Pos2::new(cinner.left(), cinner.top() + header_h),
            cinner.right_bottom(),
        );
        draw_cie_diagram(ui, plot_area, &panel, p);

        ui.add_space(gap);

        // ---------- Profile tools ----------
        let has_custom = self.config.custom_icm_path.is_some();
        let n_buttons = if has_custom { 4 } else { 3 };
        let btn_h = 38.0;
        let tools_h = pad * 2.0 + 44.0 + btn_h;
        let (tools_rect, _) = ui.allocate_exact_size(Vec2::new(full_w, tools_h), Sense::hover());
        paint_card(ui.painter(), tools_rect, p);
        let tinner = tools_rect.shrink(pad);
        paint_text(
            ui,
            "tools_title",
            &painter,
            tinner.left_top(),
            egui::Align2::LEFT_TOP,
            "Colour profile",
            font_medium(14.5),
            p.on_surface,
            tinner.width(),
        );
        paint_text(
            ui,
            "tools_sub",
            &painter,
            tinner.left_top() + Vec2::new(0.0, 21.0),
            egui::Align2::LEFT_TOP,
            "Exports Normal mode with the active profile. Installing adds it to Windows without assigning it to the display.",
            egui::FontId::proportional(11.6),
            p.on_surface_variant,
            tinner.width(),
        );
        let bgap = 10.0;
        let bw = (tinner.width() - bgap * (n_buttons as f32 - 1.0)) / n_buttons as f32;
        let btn_y = tinner.bottom() - btn_h;
        let btn_rect = |i: usize| {
            Rect::from_min_size(
                Pos2::new(tinner.left() + i as f32 * (bw + bgap), btn_y),
                Vec2::new(bw, btn_h),
            )
        };
        let size = Vec2::new(bw, btn_h);
        let export_clicked = put_at(ui, btn_rect(0), m3_filled_button("Export ICM Profile", size, true))
            .clicked();
        let install_clicked = put_at(ui, btn_rect(1), m3_secondary_button("Install in Windows", size, true))
            .clicked();
        let import_clicked = put_at(ui, btn_rect(2), m3_outlined_button("Import Custom .ICM", size, true))
            .clicked();
        let builtin_clicked = has_custom
            && put_at(ui, btn_rect(3), m3_outlined_button("Use Built-in Profile", size, true))
                .clicked();

        if export_clicked {
            let ramp = self.normal_ramp();
            let bytes = build_icc_profile(&panel, &self.system.model, "Normal", &ramp);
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

        if install_clicked {
            let ramp = self.normal_ramp();
            let bytes = build_icc_profile(&panel, &self.system.model, "Normal", &ramp);
            let tmp = std::env::temp_dir().join(&icm_name);
            match save_icc_profile(&tmp, &bytes).and_then(|()| install_icc_profile(&tmp)) {
                Ok(msg) => self.toasts.push_result(msg, false),
                Err(e) => self.toasts.push_result(e, true),
            }
        }

        if import_clicked {
            if let Some(path) = rfd::FileDialog::new()
                .add_filter("ICC/ICM Color Profile", &["icm", "icc"])
                .pick_file()
            {
                match std::fs::read(&path).map(|b| (parse_icc_vcgt(&b), parse_icc_description(&b))) {
                    Ok((Some(vcgt), desc)) => {
                        let fname = path
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_else(|| "custom.icm".to_string());
                        self.config.custom_icm_path = Some(path.to_string_lossy().into_owned());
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

        if builtin_clicked {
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

const PRIMARY_RED: Color32 = Color32::from_rgb(244, 81, 72);
const PRIMARY_GREEN: Color32 = Color32::from_rgb(62, 196, 104);
const PRIMARY_BLUE: Color32 = Color32::from_rgb(76, 139, 255);

/// CIE 1931 2° spectral locus (x, y) from 380 nm to 700 nm in 5 nm steps.
const SPECTRAL_LOCUS: [(f64, f64); 65] = [
    (0.1741, 0.004964), (0.1740, 0.004981), (0.1738, 0.004915), (0.1736, 0.004923),
    (0.1733, 0.004797), (0.1730, 0.004775), (0.1726, 0.004799), (0.1721, 0.004833),
    (0.1714, 0.005102), (0.1703, 0.005789), (0.1689, 0.0069), (0.1669, 0.008556),
    (0.1644, 0.01086), (0.1611, 0.01379), (0.1566, 0.0177), (0.1510, 0.02274),
    (0.1440, 0.0297), (0.1355, 0.03988), (0.1241, 0.0578), (0.1096, 0.08684),
    (0.09129, 0.1327), (0.06871, 0.2007), (0.04539, 0.295), (0.02346, 0.4127),
    (0.008168, 0.5384), (0.003859, 0.6548), (0.01387, 0.7502), (0.03885, 0.812),
    (0.0743, 0.8338), (0.1142, 0.8262), (0.1547, 0.8059), (0.1929, 0.7816),
    (0.2296, 0.7543), (0.2658, 0.7243), (0.3016, 0.6923), (0.3374, 0.6588),
    (0.3731, 0.6245), (0.4087, 0.5896), (0.4441, 0.5547), (0.4788, 0.5202),
    (0.5125, 0.4866), (0.5448, 0.4544), (0.5752, 0.4242), (0.6029, 0.3965),
    (0.6270, 0.3725), (0.6482, 0.3514), (0.6658, 0.334), (0.6801, 0.3197),
    (0.6915, 0.3083), (0.7006, 0.2993), (0.7079, 0.292), (0.7140, 0.2859),
    (0.7190, 0.2809), (0.7230, 0.2769), (0.7260, 0.274), (0.7283, 0.2717),
    (0.7300, 0.27), (0.7311, 0.2689), (0.7320, 0.268), (0.7327, 0.2673),
    (0.7334, 0.2666), (0.7340, 0.266), (0.7344, 0.2656), (0.7346, 0.2654),
    (0.7347, 0.2653),
];

fn paint_card(painter: &egui::Painter, rect: Rect, p: Palette) {
    painter.rect(
        rect,
        Rounding::same(18.0),
        p.surface_container,
        Stroke::new(1.0_f32, p.outline_variant),
    );
}

/// Paints single-line text truncated with "…" to `max_w`; shows the full text on hover
/// when it had to be shortened. Returns the painted rect.
#[allow(clippy::too_many_arguments)]
fn paint_text(
    ui: &egui::Ui,
    id: impl std::hash::Hash,
    painter: &egui::Painter,
    pos: Pos2,
    anchor: egui::Align2,
    text: &str,
    font: FontId,
    color: Color32,
    max_w: f32,
) -> Rect {
    let mut job = egui::text::LayoutJob::single_section(
        text.to_owned(),
        egui::TextFormat::simple(font, color),
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width(max_w.max(8.0));
    let galley = painter.layout_job(job);
    let elided = galley.elided;
    let rect = anchor.anchor_size(pos, galley.size());
    painter.galley(rect.min, galley, color);
    if elided {
        ui.interact(rect, ui.id().with(id), Sense::hover())
            .on_hover_text(text);
    }
    rect
}

fn paint_pill(painter: &egui::Painter, right_top: Pos2, text: &str, color: Color32) {
    let galley = painter.layout_no_wrap(text.to_owned(), crate::ui::font_bold(10.0), color);
    let size = galley.size() + Vec2::new(18.0, 8.0);
    let rect = Rect::from_min_size(right_top - Vec2::new(size.x, 0.0), size);
    painter.rect(
        rect,
        Rounding::same(size.y * 0.5),
        Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 28),
        Stroke::new(
            1.0_f32,
            Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 120),
        ),
    );
    painter.galley(rect.center() - galley.size() * 0.5, galley, color);
}

#[allow(clippy::too_many_arguments)]
fn paint_row(
    ui: &egui::Ui,
    id: impl std::hash::Hash,
    painter: &egui::Painter,
    row: Rect,
    label_w: f32,
    label: &str,
    value: &str,
    dot: Option<Color32>,
    separator: bool,
    p: Palette,
) {
    if separator {
        painter.hline(
            row.x_range(),
            row.top(),
            Stroke::new(1.0_f32, color_lerp(p.surface_container, p.outline_variant, 0.6)),
        );
    }
    let cy = row.center().y;
    let mut lx = row.left();
    if let Some(c) = dot {
        painter.circle(
            Pos2::new(lx + 5.0, cy),
            4.5,
            c,
            Stroke::new(1.0_f32, color_lerp(c, p.on_surface_variant, 0.55)),
        );
        lx += 16.0;
    }
    paint_text(
        ui,
        (&id, "k"),
        painter,
        Pos2::new(lx, cy),
        egui::Align2::LEFT_CENTER,
        label,
        font_medium(12.0),
        p.on_surface_variant,
        label_w - (lx - row.left()) - 8.0,
    );
    paint_text(
        ui,
        (&id, "v"),
        painter,
        Pos2::new(row.left() + label_w, cy),
        egui::Align2::LEFT_CENTER,
        value,
        font_mono(11.8),
        p.on_surface,
        row.width() - label_w,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_stat_tile(
    ui: &egui::Ui,
    rect: Rect,
    id: impl std::hash::Hash + Copy,
    label: &str,
    value: &str,
    sub: &str,
    fraction: Option<f32>,
    p: Palette,
) {
    let painter = ui.painter();
    paint_card(painter, rect, p);
    let inner = rect.shrink2(Vec2::new(16.0, 14.0));
    paint_text(
        ui,
        (id, 0),
        painter,
        inner.left_top(),
        egui::Align2::LEFT_TOP,
        label,
        font_medium(10.5),
        p.on_surface_variant,
        inner.width(),
    );
    paint_text(
        ui,
        (id, 1),
        painter,
        inner.left_top() + Vec2::new(0.0, 17.0),
        egui::Align2::LEFT_TOP,
        value,
        crate::ui::font_bold(19.0),
        p.on_surface,
        inner.width(),
    );
    paint_text(
        ui,
        (id, 2),
        painter,
        inner.left_top() + Vec2::new(0.0, 43.0),
        egui::Align2::LEFT_TOP,
        sub,
        FontId::proportional(11.3),
        p.on_surface_variant,
        inner.width(),
    );
    if let Some(f) = fraction {
        let track = Rect::from_min_size(
            Pos2::new(inner.left(), inner.bottom() - 4.0),
            Vec2::new(inner.width(), 4.0),
        );
        painter.rect_filled(track, Rounding::same(2.0), p.surface_container_high);
        let mut fill = track;
        fill.set_width(track.width() * f.clamp(0.0, 1.0));
        painter.rect_filled(fill, Rounding::same(2.0), p.primary);
    }
}

fn paint_chart_legend(painter: &egui::Painter, right_top: Pos2, p: Palette) {
    let font = FontId::proportional(11.3);
    let items: [(&str, u8); 3] = [("This panel", 0), ("sRGB", 1), ("D65", 2)];
    let mut x = right_top.x;
    let cy = right_top.y + 8.0;
    for (text, kind) in items.iter().rev() {
        let galley = painter.layout_no_wrap(text.to_string(), font.clone(), p.on_surface_variant);
        x -= galley.size().x;
        painter.galley(Pos2::new(x, cy - galley.size().y * 0.5), galley, p.on_surface_variant);
        x -= 6.0;
        match kind {
            0 => {
                let r = Rect::from_min_size(Pos2::new(x - 14.0, cy - 5.0), Vec2::new(14.0, 10.0));
                painter.rect(
                    r,
                    Rounding::same(3.0),
                    Color32::from_rgba_unmultiplied(255, 255, 255, if p.is_dark { 28 } else { 0 }),
                    Stroke::new(1.6_f32, p.on_surface),
                );
                x -= 14.0;
            }
            1 => {
                for s in 0..3 {
                    let x0 = x - 16.0 + s as f32 * 6.0;
                    painter.line_segment(
                        [Pos2::new(x0, cy), Pos2::new(x0 + 3.5, cy)],
                        Stroke::new(1.6_f32, p.on_surface_variant),
                    );
                }
                x -= 16.0;
            }
            _ => {
                painter.circle_stroke(Pos2::new(x - 5.0, cy), 4.0, Stroke::new(1.4_f32, p.on_surface));
                x -= 10.0;
            }
        }
        x -= 14.0;
    }
}

/// Approximate display colour of a chromaticity, normalised to full brightness.
fn xy_display_color(x: f64, y: f64, alpha: f32) -> Color32 {
    let y = y.max(1e-4);
    let (cx, cz) = (x / y, (1.0 - x - y) / y);
    let r = (3.2406 * cx - 1.5372 - 0.4986 * cz).max(0.0);
    let g = (-0.9689 * cx + 1.8758 + 0.0415 * cz).max(0.0);
    let b = (0.0557 * cx - 0.2040 + 1.0570 * cz).max(0.0);
    let m = r.max(g).max(b).max(1e-6);
    let enc = |v: f64| -> u8 {
        let v = (v / m).clamp(0.0, 1.0);
        let s = if v <= 0.003_130_8 { 12.92 * v } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
        (s * 255.0).round() as u8
    };
    Color32::from_rgba_unmultiplied(enc(r), enc(g), enc(b), (alpha.clamp(0.0, 1.0) * 255.0) as u8)
}

fn draw_cie_diagram(ui: &egui::Ui, area: Rect, panel: &crate::edid::PanelInfo, p: Palette) {
    let painter = ui.painter_at(area);
    painter.rect(
        area,
        Rounding::same(12.0),
        p.surface_container_low,
        Stroke::new(1.0_f32, p.outline_variant),
    );

    // Equal x/y scale so the horseshoe keeps its true shape.
    let (x_max, y_max) = (0.8_f64, 0.9_f64);
    let margin_l = 34.0;
    let margin_b = 26.0;
    let margin_t = 12.0;
    let margin_r = 14.0;
    let avail = Rect::from_min_max(
        area.min + Vec2::new(margin_l, margin_t),
        area.max - Vec2::new(margin_r, margin_b),
    );
    let scale = (avail.width() / x_max as f32).min(avail.height() / y_max as f32);
    let plot_size = Vec2::new(x_max as f32 * scale, y_max as f32 * scale);
    let plot = Rect::from_center_size(avail.center(), plot_size);
    let to = |x: f64, y: f64| -> Pos2 {
        Pos2::new(plot.left() + x as f32 * scale, plot.bottom() - y as f32 * scale)
    };

    // Grid every 0.1, labels every 0.2.
    let grid = color_lerp(p.surface_container_low, p.outline_variant, 0.75);
    for i in 0..=8 {
        let v = i as f64 * 0.1;
        let gx = to(v, 0.0).x;
        painter.vline(gx, plot.y_range(), Stroke::new(1.0_f32, grid));
        if i % 2 == 0 && i < 8 {
            painter.text(
                Pos2::new(gx, plot.bottom() + 6.0),
                egui::Align2::CENTER_TOP,
                format!("{v:.1}"),
                FontId::proportional(10.0),
                p.on_surface_variant,
            );
        }
    }
    for i in 0..=9 {
        let v = i as f64 * 0.1;
        let gy = to(0.0, v).y;
        painter.hline(plot.x_range(), gy, Stroke::new(1.0_f32, grid));
        if i % 2 == 0 {
            painter.text(
                Pos2::new(plot.left() - 7.0, gy),
                egui::Align2::RIGHT_CENTER,
                format!("{v:.1}"),
                FontId::proportional(10.0),
                p.on_surface_variant,
            );
        }
    }
    painter.text(
        Pos2::new(plot.right(), plot.bottom() + 6.0),
        egui::Align2::CENTER_TOP,
        "x",
        font_medium(10.5),
        p.on_surface,
    );
    painter.text(
        Pos2::new(plot.left() - 7.0, plot.top()),
        egui::Align2::RIGHT_TOP,
        "y",
        font_medium(10.5),
        p.on_surface,
    );

    // Spectral locus: closed boundary (with points along the purple line).
    let mut boundary: Vec<(f64, f64)> = SPECTRAL_LOCUS.to_vec();
    let (first, last) = (SPECTRAL_LOCUS[0], SPECTRAL_LOCUS[SPECTRAL_LOCUS.len() - 1]);
    for k in 1..12 {
        let t = k as f64 / 12.0;
        boundary.push((last.0 + (first.0 - last.0) * t, last.1 + (first.1 - last.1) * t));
    }
    let (wx, wy) = (0.3127, 0.3290);
    let dim = if p.is_dark { 0.2 } else { 0.3 };
    let rings = [0.0, 0.25, 0.5, 0.75, 1.0];
    let mut mesh = egui::Mesh::default();
    let n = boundary.len();
    for (bi, &(bx, by)) in boundary.iter().enumerate() {
        for &t in rings.iter() {
            let (x, y) = (wx + (bx - wx) * t, wy + (by - wy) * t);
            mesh.colored_vertex(to(x, y), xy_display_color(x, y, dim));
        }
        let next = (bi + 1) % n;
        for r in 0..rings.len() - 1 {
            let a = (bi * rings.len() + r) as u32;
            let b = (next * rings.len() + r) as u32;
            mesh.add_triangle(a, a + 1, b);
            mesh.add_triangle(a + 1, b + 1, b);
        }
    }
    painter.add(egui::Shape::mesh(mesh));

    // The panel's own gamut, lit at full strength.
    let tri = [
        (panel.red.x, panel.red.y),
        (panel.green.x, panel.green.y),
        (panel.blue.x, panel.blue.y),
    ];
    let steps = 16usize;
    let mut tmesh = egui::Mesh::default();
    let mut index = std::collections::HashMap::new();
    let lit = if p.is_dark { 0.92 } else { 0.95 };
    for i in 0..=steps {
        for j in 0..=(steps - i) {
            let (a, b) = (i as f64 / steps as f64, j as f64 / steps as f64);
            let c = 1.0 - a - b;
            let x = tri[0].0 * a + tri[1].0 * b + tri[2].0 * c;
            let y = tri[0].1 * a + tri[1].1 * b + tri[2].1 * c;
            index.insert((i, j), tmesh.vertices.len() as u32);
            tmesh.colored_vertex(to(x, y), xy_display_color(x, y, lit));
        }
    }
    for i in 0..steps {
        for j in 0..(steps - i) {
            let v0 = index[&(i, j)];
            let v1 = index[&(i + 1, j)];
            let v2 = index[&(i, j + 1)];
            tmesh.add_triangle(v0, v1, v2);
            if j + 1 <= steps - i - 1 {
                let v3 = index[&(i + 1, j + 1)];
                tmesh.add_triangle(v1, v3, v2);
            }
        }
    }
    painter.add(egui::Shape::mesh(tmesh));

    // Locus outline.
    let outline: Vec<Pos2> = SPECTRAL_LOCUS.iter().map(|&(x, y)| to(x, y)).collect();
    painter.add(egui::Shape::closed_line(
        outline,
        Stroke::new(1.2_f32, color_lerp(p.surface_container_low, p.on_surface_variant, 0.7)),
    ));

    // Wavelength labels when there is room.
    if plot.width() > 240.0 {
        for (nm, idx) in [(460, 16), (480, 20), (500, 24), (520, 28), (540, 32), (560, 36), (580, 40), (600, 44), (620, 48)] {
            let (x, y) = SPECTRAL_LOCUS[idx];
            let dir = Vec2::new((x - wx) as f32, -(y - wy) as f32).normalized();
            let at = to(x, y);
            painter.line_segment(
                [at, at + dir * 5.0],
                Stroke::new(1.0_f32, p.on_surface_variant),
            );
            let anchor = if dir.x < -0.3 {
                egui::Align2::RIGHT_CENTER
            } else if dir.x > 0.3 {
                egui::Align2::LEFT_CENTER
            } else {
                egui::Align2::CENTER_BOTTOM
            };
            painter.text(
                at + dir * 8.0,
                anchor,
                nm.to_string(),
                FontId::proportional(9.5),
                p.on_surface_variant,
            );
        }
    }

    // sRGB reference (dashed) and panel gamut outline.
    let (sr, sg, sb, sw) = srgb_primaries();
    let srgb = [to(sr.x, sr.y), to(sg.x, sg.y), to(sb.x, sb.y), to(sr.x, sr.y)];
    painter.extend(egui::Shape::dashed_line(
        &srgb,
        Stroke::new(1.5_f32, p.on_surface_variant),
        6.0,
        4.0,
    ));
    let pts = [to(tri[0].0, tri[0].1), to(tri[1].0, tri[1].1), to(tri[2].0, tri[2].1)];
    painter.add(egui::Shape::closed_line(pts.to_vec(), Stroke::new(1.8_f32, p.on_surface)));

    let centroid = Pos2::new(
        (pts[0].x + pts[1].x + pts[2].x) / 3.0,
        (pts[0].y + pts[1].y + pts[2].y) / 3.0,
    );
    for (pt, col, name) in [
        (pts[0], PRIMARY_RED, "R"),
        (pts[1], PRIMARY_GREEN, "G"),
        (pts[2], PRIMARY_BLUE, "B"),
    ] {
        painter.circle(pt, 5.0, col, Stroke::new(1.6_f32, p.surface_container_low));
        let dir = (pt - centroid).normalized();
        painter.text(
            pt + dir * 13.0,
            egui::Align2::CENTER_CENTER,
            name,
            crate::ui::font_bold(11.0),
            p.on_surface,
        );
    }

    let d65 = to(sw.x, sw.y);
    painter.circle_stroke(d65, 5.5, Stroke::new(1.5_f32, p.on_surface));
    let pw = to(panel.white.x, panel.white.y);
    painter.circle(pw, 2.8, p.on_surface, Stroke::new(1.0_f32, p.surface_container_low));

    // Hover readout.
    let resp = ui.interact(plot, ui.id().with("cie_plot_hover"), Sense::hover());
    if let Some(pos) = resp.hover_pos() {
        let hx = ((pos.x - plot.left()) / scale) as f64;
        let hy = ((plot.bottom() - pos.y) / scale) as f64;
        let cross = Stroke::new(1.0_f32, color_lerp(p.surface_container_low, p.on_surface, 0.35));
        painter.vline(pos.x, plot.y_range(), cross);
        painter.hline(plot.x_range(), pos.y, cross);
        let galley = painter.layout_no_wrap(
            format!("x {hx:.3}   y {hy:.3}"),
            font_mono(11.0),
            p.on_surface,
        );
        let r = Rect::from_min_size(
            Pos2::new(plot.right() - galley.size().x - 18.0, plot.top() + 4.0),
            galley.size() + Vec2::new(14.0, 8.0),
        );
        painter.rect(r, Rounding::same(8.0), p.surface_container_high, Stroke::new(1.0_f32, p.outline_variant));
        painter.galley(r.min + Vec2::new(7.0, 4.0), galley, p.on_surface);
    }
}

/// Clickable area placed at an exact rect, allocated like a regular widget.
/// Places a widget at an exact rect without moving the parent's layout cursor.
fn put_at(ui: &mut egui::Ui, rect: Rect, widget: impl egui::Widget) -> egui::Response {
    ui.new_child(egui::UiBuilder::new().max_rect(rect)).put(rect, widget)
}

fn click_area(ui: &mut egui::Ui, rect: Rect, sense: Sense) -> egui::Response {
    // A child Ui keeps the parent's layout cursor where it is.
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    child.allocate_exact_size(rect.size(), sense).1
}

fn section_label(ui: &mut egui::Ui, text: &str, p: Palette) {
    ui.label(egui::RichText::new(text).font(font_medium(11.0)).color(p.on_surface_variant));
}

/// Small dark caption pill drawn over the preview image.
fn image_label(painter: &egui::Painter, anchor_pos: Pos2, anchor: egui::Align2, text: &str) {
    let galley = painter.layout_no_wrap(text.to_owned(), font_medium(10.0), Color32::WHITE);
    let size = galley.size() + Vec2::new(16.0, 8.0);
    let rect = anchor.anchor_size(anchor_pos, size);
    painter.rect_filled(rect, Rounding::same(size.y * 0.5), Color32::from_rgba_unmultiplied(12, 14, 20, 190));
    painter.galley(rect.center() - galley.size() * 0.5, galley, Color32::WHITE);
}

/// Equal-width option pill. Returns true when clicked.
fn choice_pill(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash,
    rect: Rect,
    text: &str,
    selected: bool,
    p: Palette,
) -> bool {
    let resp = click_area(ui, rect, Sense::click());
    hand_on_hover(&resp);
    let key = ui.id().with(id);
    let t = ui.ctx().animate_bool_with_time(key.with("sel"), selected, 0.14);
    let h = ui.ctx().animate_bool_with_time(key.with("hov"), resp.hovered(), 0.10);
    let fill = color_lerp(
        color_lerp(p.surface_container_high, p.surface_container_highest, h * 0.6),
        p.primary_container,
        t,
    );
    let stroke = color_lerp(Color32::TRANSPARENT, p.primary, t);
    let fg = color_lerp(p.on_surface, p.on_primary_container, t);
    let painter = ui.painter().clone();
    painter.rect(rect, Rounding::same(rect.height() * 0.5), fill, Stroke::new(1.2_f32, stroke));
    painter.text(rect.center(), egui::Align2::CENTER_CENTER, text, font_medium(12.5), fg);
    resp.clicked()
}

/// Two-option segmented control. Returns the clicked option.
fn segmented_two(
    ui: &mut egui::Ui,
    id: &str,
    rect: Rect,
    labels: [&str; 2],
    selected: usize,
    p: Palette,
) -> Option<usize> {
    let painter = ui.painter().clone();
    painter.rect(
        rect,
        Rounding::same(rect.height() * 0.5),
        p.surface_container_high,
        Stroke::new(1.0_f32, p.outline_variant),
    );
    let t = ui
        .ctx()
        .animate_value_with_time(ui.id().with(id).with("knob"), selected as f32, 0.16);
    let half = rect.width() / 2.0;
    let knob = Rect::from_min_size(
        Pos2::new(rect.left() + 3.0 + t * half, rect.top() + 3.0),
        Vec2::new(half - 6.0, rect.height() - 6.0),
    );
    painter.rect_filled(knob, Rounding::same(knob.height() * 0.5), p.primary);
    let mut clicked = None;
    for (i, label) in labels.iter().enumerate() {
        let r = Rect::from_min_size(
            Pos2::new(rect.left() + i as f32 * half, rect.top()),
            Vec2::new(half, rect.height()),
        );
        let resp = click_area(ui, r, Sense::click());
        hand_on_hover(&resp);
        let on = (t - i as f32).abs() < 0.5;
        let fg = if on { p.on_primary } else { p.on_surface_variant };
        painter.text(r.center(), egui::Align2::CENTER_CENTER, *label, font_medium(12.5), fg);
        if resp.clicked() {
            clicked = Some(i);
        }
    }
    clicked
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
