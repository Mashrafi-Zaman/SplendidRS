//! Crisp vector icons matching LiteCleaner & nacodex-rust (no missing glyph boxes in Roboto).

use eframe::egui::{self, pos2, vec2, Color32, Pos2, Rect, Rounding, Stroke, Ui};

pub fn draw_sun_icon(ui: &mut Ui, size: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(size, size), egui::Sense::hover());
    let p = ui.painter();
    let c = rect.center();
    p.circle_filled(c, size * 0.22, color);
    let ray_in = size * 0.31;
    let ray_out = size * 0.44;
    let st = Stroke::new(1.3_f32, color);
    for i in 0..8 {
        let a = i as f32 * std::f32::consts::FRAC_PI_4;
        p.line_segment(
            [
                pos2(c.x + a.cos() * ray_in, c.y + a.sin() * ray_in),
                pos2(c.x + a.cos() * ray_out, c.y + a.sin() * ray_out),
            ],
            st,
        );
    }
}

pub fn draw_moon_icon(ui: &mut Ui, size: f32, color: Color32, cutout_bg: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(size, size), egui::Sense::hover());
    let p = ui.painter();
    let c = rect.center();
    p.circle_filled(c, size * 0.36, color);
    p.circle_filled(pos2(c.x + size * 0.16, c.y - size * 0.12), size * 0.29, cutout_bg);
}

pub fn draw_monitor_icon(ui: &mut Ui, size: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(size, size), egui::Sense::hover());
    let p = ui.painter();
    let scr = Rect::from_center_size(
        pos2(rect.center().x, rect.center().y - size * 0.08),
        vec2(size * 0.78, size * 0.56),
    );
    let st = Stroke::new(1.3_f32, color);
    p.rect_stroke(scr, Rounding::same(1.8), st);
    p.line_segment(
        [
            pos2(rect.center().x, scr.bottom()),
            pos2(rect.center().x, scr.bottom() + size * 0.16),
        ],
        st,
    );
    p.line_segment(
        [
            pos2(rect.center().x - size * 0.22, scr.bottom() + size * 0.16),
            pos2(rect.center().x + size * 0.22, scr.bottom() + size * 0.16),
        ],
        st,
    );
}

pub fn draw_palette_icon(ui: &mut Ui, size: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(size, size), egui::Sense::hover());
    let p = ui.painter();
    let c = rect.center();
    let r = size * 0.39;
    let st = Stroke::new((size * 0.08).max(1.4), color);
    p.circle_stroke(c, r, st);
    p.circle_filled(c + vec2(-r * 0.38, -r * 0.22), size * 0.085, color);
    p.circle_filled(c + vec2(r * 0.02, -r * 0.42), size * 0.085, color);
    p.circle_filled(c + vec2(r * 0.38, -r * 0.14), size * 0.085, color);
    p.circle_filled(c + vec2(-r * 0.14, r * 0.34), size * 0.105, color);
}

pub fn draw_panel_icon(ui: &mut Ui, size: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(size, size), egui::Sense::hover());
    let p = ui.painter();
    let scr = Rect::from_center_size(
        pos2(rect.center().x, rect.center().y - size * 0.06),
        vec2(size * 0.80, size * 0.56),
    );
    let st = Stroke::new((size * 0.08).max(1.4), color);
    p.rect_stroke(scr, Rounding::same(size * 0.10), st);
    // Tiny gamut triangle inside monitor
    let tri = vec![
        pos2(scr.center().x, scr.top() + scr.height() * 0.22),
        pos2(scr.center().x + scr.width() * 0.24, scr.bottom() - scr.height() * 0.22),
        pos2(scr.center().x - scr.width() * 0.24, scr.bottom() - scr.height() * 0.22),
    ];
    p.add(egui::Shape::closed_line(tri, Stroke::new(1.2_f32, color)));
    p.line_segment(
        [
            pos2(rect.center().x, scr.bottom()),
            pos2(rect.center().x, scr.bottom() + size * 0.15),
        ],
        st,
    );
    p.line_segment(
        [
            pos2(rect.center().x - size * 0.22, scr.bottom() + size * 0.15),
            pos2(rect.center().x + size * 0.22, scr.bottom() + size * 0.15),
        ],
        st,
    );
}

pub fn draw_settings_icon(ui: &mut Ui, size: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(size, size), egui::Sense::hover());
    let p = ui.painter();
    let c = rect.center();
    let st = Stroke::new((size * 0.085).max(1.4), color);
    for (i, kx) in [-0.28_f32, 0.22_f32, -0.05_f32].into_iter().enumerate() {
        let y = c.y + (i as f32 - 1.0) * size * 0.25;
        let x_l = c.x - size * 0.36;
        let x_r = c.x + size * 0.36;
        let xk = c.x + kx * size;
        p.line_segment([pos2(x_l, y), pos2(x_r, y)], st);
        p.circle_filled(pos2(xk, y), size * 0.095, color);
    }
}

pub fn draw_eye_icon(ui: &mut Ui, size: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(size, size), egui::Sense::hover());
    let p = ui.painter();
    let c = rect.center();
    let st = Stroke::new((size * 0.085).max(1.4), color);
    let mut top = Vec::new();
    let mut bot = Vec::new();
    let w = size * 0.42;
    let h = size * 0.25;
    for i in 0..=10 {
        let t = (i as f32 / 10.0) * 2.0 - 1.0;
        let x = c.x + t * w;
        let y = (1.0 - t * t) * h;
        top.push(pos2(x, c.y - y));
        bot.push(pos2(x, c.y + y));
    }
    p.add(egui::Shape::line(top, st));
    p.add(egui::Shape::line(bot, st));
    p.circle_filled(c, size * 0.12, color);
}

pub fn draw_sparkle_icon(ui: &mut Ui, size: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(size, size), egui::Sense::hover());
    let p = ui.painter();
    let c = rect.center();
    let outer = size * 0.40;
    let inner = size * 0.13;
    let mut pts = Vec::with_capacity(8);
    for i in 0..8 {
        let a = i as f32 * std::f32::consts::FRAC_PI_4 - std::f32::consts::FRAC_PI_2;
        let r = if i % 2 == 0 { outer } else { inner };
        pts.push(Pos2::new(c.x + a.cos() * r, c.y + a.sin() * r));
    }
    p.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
}

pub fn draw_balance_icon(ui: &mut Ui, size: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(size, size), egui::Sense::hover());
    let p = ui.painter();
    let c = rect.center();
    let r = size * 0.34;
    let st = Stroke::new((size * 0.085).max(1.4), color);
    p.circle_stroke(c, r, st);
    p.line_segment([pos2(c.x - r * 0.9, c.y), pos2(c.x + r * 0.9, c.y)], st);
    p.line_segment([pos2(c.x, c.y - r * 0.9), pos2(c.x, c.y + r * 0.9)], st);
}

pub fn draw_chevron(ui: &mut Ui, size: f32, open: bool, color: Color32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(size, size), egui::Sense::click());
    let c = rect.center();
    let r = size * 0.28;
    let pts = if open {
        vec![
            pos2(c.x - r, c.y - r * 0.55),
            pos2(c.x + r, c.y - r * 0.55),
            pos2(c.x, c.y + r * 0.75),
        ]
    } else {
        vec![
            pos2(c.x - r * 0.55, c.y - r),
            pos2(c.x + r * 0.75, c.y),
            pos2(c.x - r * 0.55, c.y + r),
        ]
    };
    ui.painter().add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
    resp
}
