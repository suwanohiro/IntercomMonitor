use eframe::egui;

pub fn configure_style(style: &mut egui::Style, font_size: f32) {
    let visuals = &mut style.visuals;
    visuals.window_fill = egui::Color32::from_rgb(37, 37, 38);
    visuals.panel_fill = egui::Color32::from_rgb(30, 30, 30);
    visuals.extreme_bg_color = egui::Color32::from_rgb(30, 30, 30);
    visuals.selection.bg_fill = egui::Color32::from_rgb(0, 120, 212);
    visuals.widgets.inactive.bg_fill = egui::Color32::from_rgb(55, 55, 61);
    visuals.widgets.hovered.bg_fill = egui::Color32::from_rgb(70, 70, 78);
    visuals.widgets.active.bg_fill = egui::Color32::from_rgb(0, 120, 212);
    visuals.widgets.open.bg_fill = egui::Color32::from_rgb(55, 55, 61);
    visuals.widgets.inactive.weak_bg_fill = visuals.widgets.inactive.bg_fill;
    visuals.widgets.hovered.weak_bg_fill = visuals.widgets.hovered.bg_fill;
    visuals.widgets.active.weak_bg_fill = visuals.widgets.active.bg_fill;
    visuals.widgets.open.weak_bg_fill = visuals.widgets.open.bg_fill;
    visuals.window_rounding = egui::Rounding::same(8.0);
    for widget in [
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.active,
        &mut visuals.widgets.open,
    ] {
        widget.rounding = egui::Rounding::same(6.0);
    }
    style.spacing.item_spacing = egui::vec2(12.0, 12.0);
    style.spacing.button_padding = egui::vec2(16.0, 10.0);
    style.text_styles.insert(
        egui::TextStyle::Body,
        egui::FontId::proportional(18.0 * font_size / 56.0),
    );
    style.text_styles.insert(
        egui::TextStyle::Button,
        egui::FontId::proportional(18.0 * font_size / 56.0),
    );
    style.text_styles.insert(
        egui::TextStyle::Heading,
        egui::FontId::proportional(26.0 * font_size / 56.0),
    );
}

pub fn configure_ui(ctx: &egui::Context, font_size: f32) {
    let mut fonts = egui::FontDefinitions::default();
    for path in [
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/opentype/ipafont-gothic/ipagp.ttf",
        "/usr/share/fonts/truetype/fonts-japanese-gothic.ttf",
        "C:\\Windows\\Fonts\\meiryo.ttc",
    ] {
        if let Ok(bytes) = std::fs::read(path) {
            fonts
                .font_data
                .insert("japanese".into(), egui::FontData::from_owned(bytes));
            fonts
                .families
                .get_mut(&egui::FontFamily::Proportional)
                .unwrap()
                .push("japanese".into());
            break;
        }
    }
    ctx.set_fonts(fonts);
    let mut style = (*ctx.style()).clone();
    configure_style(&mut style, font_size);
    ctx.set_style(style);
}

pub fn status_text(ui: &mut egui::Ui, text: &str, size: f32) {
    let galley = ui.fonts(|fonts| {
        fonts.layout(
            text.to_owned(),
            egui::FontId::proportional(size),
            egui::Color32::WHITE,
            ui.available_width(),
        )
    });
    let (rect, _) =
        ui.allocate_exact_size(galley.size() + egui::vec2(1.0, 0.0), egui::Sense::hover());
    // egui's built-in font has no bold variant; offset a second pass for heavier glyphs.
    ui.painter()
        .galley(rect.min, galley.clone(), egui::Color32::WHITE);
    ui.painter().galley(
        rect.min + egui::vec2(1.0, 0.0),
        galley,
        egui::Color32::WHITE,
    );
}

pub struct MonitorStatus {
    pub battery: u8,
    pub charging: u8,
    pub temperature: i8,
    pub wifi: u8,
    pub version: u16,
    pub update: bool,
}

pub fn status_chip(ui: &mut egui::Ui, title: &str, value: &str, size: f32, accent: egui::Color32) {
    egui::Frame::none()
        .fill(egui::Color32::from_white_alpha(20))
        .rounding(8.0)
        .inner_margin(egui::Margin::symmetric(12.0, 7.0))
        .show(ui, |ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(egui::RichText::new(title).size(size * 0.30).color(accent));
                ui.label(
                    egui::RichText::new(value)
                        .size(size * 0.55)
                        .color(egui::Color32::WHITE)
                        .strong(),
                );
            });
        });
}
