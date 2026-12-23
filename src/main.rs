mod config;
mod net;
mod protocol;
mod update;

use config::Config;
use eframe::egui;
use net::{Event, Network};
use std::{
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

fn overlay_style(style: &mut egui::Style) {
    for font in style.text_styles.values_mut() {
        font.size *= 5.0;
    }
    if let Some(font) = &mut style.override_font_id {
        font.size *= 5.0;
    }
    let visuals = &mut style.visuals;
    visuals.window_fill = egui::Color32::TRANSPARENT;
    visuals.panel_fill = egui::Color32::TRANSPARENT;
    visuals.faint_bg_color = egui::Color32::TRANSPARENT;
    visuals.extreme_bg_color = egui::Color32::TRANSPARENT;
    visuals.code_bg_color = egui::Color32::TRANSPARENT;
    visuals.selection.bg_fill = egui::Color32::TRANSPARENT;
    visuals.window_shadow = egui::epaint::Shadow::NONE;
    visuals.popup_shadow = egui::epaint::Shadow::NONE;
    for widget in [
        &mut visuals.widgets.noninteractive,
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.active,
        &mut visuals.widgets.open,
    ] {
        widget.bg_fill = egui::Color32::TRANSPARENT;
        widget.weak_bg_fill = egui::Color32::TRANSPARENT;
    }
    style.spacing.scroll = egui::style::ScrollStyle::solid();
    style.spacing.scroll.foreground_color = true;
    style.spacing.scroll.bar_width = 12.0;
}

fn configure_ui(ctx: &egui::Context) {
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
    overlay_style(&mut style);
    ctx.set_style(style);
}

fn add_slider(ui: &mut egui::Ui, slider: egui::Slider<'_>) {
    let rail = ui.painter().add(egui::Shape::Noop);
    let width = ui.spacing().slider_width;
    let response = ui.add(slider);
    let y = response.rect.center().y;
    ui.painter().set(
        rail,
        egui::Shape::line_segment(
            [
                egui::pos2(response.rect.left(), y),
                egui::pos2(response.rect.left() + width, y),
            ],
            egui::Stroke::new(2.0_f32, ui.visuals().widgets.noninteractive.fg_stroke.color),
        ),
    );
}

struct App {
    network: Network,
    config: Config,
    caps: Option<protocol::Caps>,
    texture: Option<egui::TextureHandle>,
    status: String,
    error: Option<String>,
    update_notice: Option<String>,
    fullscreen: bool,
    frame_time: Option<Instant>,
    fps: f32,
    save: mpsc::Sender<Config>,
    save_errors: mpsc::Receiver<String>,
    updates: mpsc::Receiver<Result<update::Update, String>>,
    update_tx: mpsc::Sender<Result<update::Update, String>>,
    checking: bool,
}

impl App {
    fn new(
        cc: &eframe::CreationContext<'_>,
        network: Network,
        startup_error: Option<String>,
    ) -> Self {
        configure_ui(&cc.egui_ctx);
        let (config, config_error) = match Config::load() {
            Ok(config) => (config, None),
            Err(error) => (Config::default(), Some(error)),
        };
        let error = match (startup_error, config_error) {
            (Some(first), Some(second)) => Some(format!("{first}; {second}")),
            (Some(error), None) | (None, Some(error)) => Some(error),
            (None, None) => None,
        };
        let (save, rx) = mpsc::channel::<Config>();
        let (err_tx, save_errors) = mpsc::channel();
        let (update_tx, updates) = mpsc::channel();
        thread::spawn(move || {
            while let Ok(mut config) = rx.recv() {
                loop {
                    match rx.recv_timeout(Duration::from_millis(500)) {
                        Ok(next) => config = next,
                        Err(mpsc::RecvTimeoutError::Timeout) => break,
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                }
                if let Err(e) = config.save() {
                    let _ = err_tx.send(e);
                }
            }
        });
        let mut app = Self {
            network,
            config,
            caps: None,
            texture: None,
            status: "接続待ち".into(),
            error,
            update_notice: None,
            fullscreen: true,
            frame_time: None,
            fps: 0.0,
            save,
            save_errors,
            updates,
            update_tx,
            checking: false,
        };
        #[cfg(unix)]
        app.check_update();
        app
    }

    #[cfg(unix)]
    fn check_update(&mut self) {
        if self.checking {
            return;
        }
        self.checking = true;
        self.update_notice = Some("更新を確認・ダウンロード中".into());
        let tx = self.update_tx.clone();
        thread::spawn(move || {
            if let Err(e) = tx.send(update::check()) {
                eprintln!("更新確認結果を送信できません: {e}");
            }
        });
    }

    fn send_settings(&mut self) {
        for command in self.config.commands() {
            if let Err(e) = self.network.commands.send(command) {
                self.error = Some(format!("コマンド送信失敗: {e}"));
                break;
            }
        }
    }

    fn frame(&mut self, ctx: &egui::Context, frame: protocol::Frame) {
        match image::load_from_memory_with_format(&frame.jpeg, image::ImageFormat::Jpeg) {
            Ok(image) => {
                let image = image.to_rgba8();
                let size = [image.width() as usize, image.height() as usize];
                let pixels = egui::ColorImage::from_rgba_unmultiplied(size, image.as_raw());
                if let Some(texture) = &mut self.texture {
                    texture.set(pixels, egui::TextureOptions::LINEAR);
                } else {
                    self.texture =
                        Some(ctx.load_texture("camera", pixels, egui::TextureOptions::LINEAR));
                }
                let now = Instant::now();
                if let Some(previous) = self.frame_time {
                    let elapsed = now.duration_since(previous).as_secs_f32();
                    if elapsed > 0.0 {
                        self.fps = 1.0 / elapsed;
                    }
                }
                self.frame_time = Some(now);
                let state = match frame.charging {
                    1 => "充電中",
                    2 => "満充電",
                    _ => "放電中",
                };
                self.status = format!(
                    "{:.1} FPS | v{} | 電池 {}% ({}) | {}℃ | Wi-Fi {}/4{}",
                    self.fps,
                    protocol::display_version(frame.version),
                    frame.battery,
                    state,
                    frame.temperature,
                    frame.wifi,
                    if frame.update {
                        " | [新バージョンあり]"
                    } else {
                        ""
                    }
                );
            }
            Err(e) => self.error = Some(format!("JPEGデコード失敗: {e}")),
        }
    }

    fn show_overlays(&mut self, ctx: &egui::Context) {
        let screen = ctx.screen_rect();
        if let Some(texture) = &self.texture {
            ctx.layer_painter(egui::LayerId::background()).image(
                texture.id(),
                screen,
                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                egui::Color32::WHITE,
            );
        }

        let margin = 8.0;
        let width = ((screen.width() - 3.0 * margin) / 2.0).max(0.0);
        let height = (screen.height() - 2.0 * margin).max(0.0);
        egui::Area::new(egui::Id::new("status"))
            .fixed_pos(screen.min + egui::vec2(margin, margin))
            .show(ctx, |ui| {
                ui.set_width(width);
                egui::ScrollArea::vertical()
                    .id_source("status-scroll")
                    .max_height(height)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.label(&self.status);
                        if let Some(notice) = &self.update_notice {
                            ui.label(notice);
                        }
                        if let Some(error) = &self.error {
                            ui.colored_label(egui::Color32::RED, error);
                        }
                    });
            });
        egui::Area::new(egui::Id::new("controls"))
            .fixed_pos(egui::pos2(
                screen.center().x + margin / 2.0,
                screen.top() + margin,
            ))
            .show(ctx, |ui| {
                ui.set_width(width);
                egui::ScrollArea::vertical()
                    .id_source("controls-scroll")
                    .max_height(height)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.spacing_mut().slider_width = ui.available_width() * 0.4;
                        ui.heading("設定");
                        ui.label(format!("Linux バージョン {}", update::version_label()));
                        #[cfg(unix)]
                        if ui
                            .add_enabled(
                                !self.checking,
                                egui::Button::new("更新を確認・ダウンロード").wrap(true),
                            )
                            .clicked()
                        {
                            self.check_update();
                        }
                        if let Some(caps) = &self.caps {
                            ui.label("解像度");
                            egui::ComboBox::from_id_source("resolution")
                                .width(ui.available_width())
                                .selected_text(format!(
                                    "{}×{}",
                                    self.config.width, self.config.height
                                ))
                                .show_ui(ui, |ui| {
                                    for &(w, h) in &caps.sizes {
                                        let mut selected = (self.config.width, self.config.height);
                                        if ui
                                            .selectable_value(
                                                &mut selected,
                                                (w, h),
                                                format!("{w}×{h}"),
                                            )
                                            .changed()
                                        {
                                            (self.config.width, self.config.height) = selected;
                                        }
                                    }
                                });
                            ui.label("ズーム");
                            add_slider(
                                ui,
                                egui::Slider::new(&mut self.config.zoom, 1.0..=caps.max_zoom),
                            );
                        } else {
                            ui.label("カメラ未接続");
                        }
                        ui.label("画質");
                        add_slider(ui, egui::Slider::new(&mut self.config.quality, 10..=100));
                        ui.label("FPS");
                        egui::ComboBox::from_id_source("fps")
                            .width(ui.available_width())
                            .selected_text(self.config.fps.to_string())
                            .show_ui(ui, |ui| {
                                for fps in [1, 2, 3, 5] {
                                    ui.selectable_value(&mut self.config.fps, fps, fps.to_string());
                                }
                            });
                        ui.label("横位置");
                        add_slider(ui, egui::Slider::new(&mut self.config.pan_x, 0.0..=1.0));
                        ui.label("縦位置");
                        add_slider(ui, egui::Slider::new(&mut self.config.pan_y, 0.0..=1.0));
                    });
            });
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        while let Ok(event) = self.network.events.try_recv() {
            match event {
                Event::Connected(caps) => {
                    if !caps
                        .sizes
                        .contains(&(self.config.width, self.config.height))
                    {
                        (self.config.width, self.config.height) = caps.sizes[0];
                    }
                    self.config.zoom = self.config.zoom.min(caps.max_zoom);
                    self.caps = Some(caps);
                    self.status = "接続しました".into();
                    self.send_settings();
                    if let Err(e) = self.save.send(self.config.clone()) {
                        self.error = Some(format!("設定保存スレッド停止: {e}"));
                    }
                }
                Event::Disconnected(reason) => {
                    self.caps = None;
                    self.frame_time = None;
                    self.status = reason;
                }
            }
        }
        let frame = match self.network.frames.lock() {
            Ok(mut latest) => latest.take(),
            Err(_) => {
                self.error = Some("フレームバッファが利用できません".into());
                None
            }
        };
        if let Some(frame) = frame {
            self.frame(ctx, frame);
        }
        while let Ok(error) = self.save_errors.try_recv() {
            self.error = Some(error);
        }
        while let Ok(result) = self.updates.try_recv() {
            self.checking = false;
            match result {
                #[cfg(unix)]
                Ok(update::Update::Binary(download)) => {
                    if let Err(e) = update::apply(download) {
                        self.update_notice = Some(e);
                    }
                }
                #[cfg(not(unix))]
                Ok(update::Update::Binary(_)) => {
                    self.error = Some("このOSは自動更新に対応していません".into())
                }
                Ok(update::Update::Current) => {
                    self.update_notice = Some("Linuxソフトウェアは最新です".into());
                }
                Err(e) => self.update_notice = Some(format!("更新に失敗: {e}")),
            }
        }
        if ctx.input(|i| i.key_pressed(egui::Key::F11)) {
            self.fullscreen = !self.fullscreen;
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.fullscreen));
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.fullscreen = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
        }
        let before = self.config.clone();
        ctx.input(|i| {
            if i.key_pressed(egui::Key::ArrowLeft) {
                self.config.pan_x -= 0.05;
            }
            if i.key_pressed(egui::Key::ArrowRight) {
                self.config.pan_x += 0.05;
            }
            if i.key_pressed(egui::Key::ArrowUp) {
                self.config.pan_y -= 0.05;
            }
            if i.key_pressed(egui::Key::ArrowDown) {
                self.config.pan_y += 0.05;
            }
            if self.caps.is_some() && i.key_pressed(egui::Key::Plus) {
                self.config.zoom += 0.1;
            }
            if self.caps.is_some() && i.key_pressed(egui::Key::Minus) {
                self.config.zoom -= 0.1;
            }
        });
        self.config.pan_x = self.config.pan_x.clamp(0.0, 1.0);
        self.config.pan_y = self.config.pan_y.clamp(0.0, 1.0);
        if let Some(caps) = &self.caps {
            self.config.zoom = self.config.zoom.clamp(1.0, caps.max_zoom);
        }
        self.show_overlays(ctx);
        if self.config != before {
            if self.caps.is_some() {
                let old = before.commands();
                for (previous, current) in old.iter().zip(self.config.commands()) {
                    if previous != &current {
                        if let Err(e) = self.network.commands.send(current) {
                            self.error = Some(format!("コマンド送信失敗: {e}"));
                            break;
                        }
                    }
                }
            }
            if let Err(e) = self.save.send(self.config.clone()) {
                self.error = Some(format!("設定保存スレッド停止: {e}"));
            }
        }
        ctx.request_repaint_after(Duration::from_millis(50));
    }
}

fn main() -> eframe::Result<()> {
    #[cfg(unix)]
    let startup_error = update::launch_cached_if_newer().err();
    #[cfg(not(unix))]
    let startup_error: Option<String> = None;
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--version")) {
        if let Some(error) = startup_error {
            eprintln!("{error}");
            std::process::exit(1);
        }
        println!("{}", update::version_label());
        return Ok(());
    }
    let network = match net::start() {
        Ok(network) => network,
        Err(e) => {
            eprintln!("ネットワークの初期化に失敗しました: {e}");
            std::process::exit(1);
        }
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_fullscreen(true),
        ..Default::default()
    };
    eframe::run_native(
        "Intercom Monitor",
        options,
        Box::new(|cc| Box::new(App::new(cc, network, startup_error))),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    fn assert_no_backgrounds(shapes: &[egui::epaint::ClippedShape]) {
        for shape in shapes {
            if let egui::Shape::Rect(rect) = &shape.shape {
                if rect.fill.a() != 0 {
                    assert!(
                        rect.rect.width() <= 12.0,
                        "unexpected filled UI background: {rect:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn overlay_scales_all_text_styles_and_removes_backgrounds() {
        let mut style = egui::Style::default();
        style.override_font_id = Some(egui::FontId::proportional(17.0));
        let original = style.clone();
        overlay_style(&mut style);
        for (name, font) in &original.text_styles {
            assert_eq!(style.text_styles[name].size, font.size * 5.0);
        }
        assert_eq!(style.override_font_id.unwrap().size, 85.0);
        let visuals = &style.visuals;
        assert_eq!(visuals.window_fill, egui::Color32::TRANSPARENT);
        assert_eq!(visuals.panel_fill, egui::Color32::TRANSPARENT);
        assert_eq!(visuals.extreme_bg_color, egui::Color32::TRANSPARENT);
        assert_eq!(visuals.selection.bg_fill, egui::Color32::TRANSPARENT);
        for widget in [
            &visuals.widgets.noninteractive,
            &visuals.widgets.inactive,
            &visuals.widgets.hovered,
            &visuals.widgets.active,
            &visuals.widgets.open,
        ] {
            assert_eq!(widget.bg_fill, egui::Color32::TRANSPARENT);
            assert_eq!(widget.weak_bg_fill, egui::Color32::TRANSPARENT);
        }
    }

    #[test]
    fn camera_and_scrollable_overlays_render_within_the_screen() {
        for size in [egui::vec2(1920.0, 1080.0), egui::vec2(800.0, 600.0)] {
            let ctx = egui::Context::default();
            configure_ui(&ctx);
            let texture = ctx.load_texture(
                "test-camera",
                egui::ColorImage::new([640, 480], egui::Color32::GREEN),
                egui::TextureOptions::LINEAR,
            );
            let texture_id = texture.id();
            let (_, events) = mpsc::channel();
            let (commands, _) = mpsc::channel();
            let (save, _) = mpsc::channel();
            let (_, save_errors) = mpsc::channel();
            let (update_tx, updates) = mpsc::channel();
            let mut app = App {
                network: Network {
                    events,
                    frames: Arc::new(Mutex::new(None)),
                    commands,
                },
                config: Config::default(),
                caps: Some(protocol::Caps {
                    sizes: vec![(1280, 720), (640, 480)],
                    max_zoom: 4.0,
                }),
                texture: Some(texture),
                status: "Connected".into(),
                error: None,
                update_notice: None,
                fullscreen: true,
                frame_time: None,
                fps: 0.0,
                save,
                save_errors,
                updates,
                update_tx,
                checking: false,
            };
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
            let input = || egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            let _ = ctx.run(input(), |ctx| app.show_overlays(ctx));
            let output = ctx.run(input(), |ctx| app.show_overlays(ctx));
            let image = output
                .shapes
                .iter()
                .position(|shape| matches!(&shape.shape, egui::Shape::Mesh(mesh) if mesh.texture_id == texture_id))
                .expect("camera image");
            let egui::Shape::Mesh(mesh) = &output.shapes[image].shape else {
                unreachable!()
            };
            assert_eq!(mesh.calc_bounds(), screen);
            assert_eq!(
                mesh.vertices
                    .iter()
                    .fold(egui::Rect::NOTHING, |mut bounds, vertex| {
                        bounds.extend_with(vertex.uv);
                        bounds
                    }),
                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0))
            );
            assert!(output.shapes[image + 1..]
                .iter()
                .any(|shape| matches!(shape.shape, egui::Shape::Text(_))));
            assert_no_backgrounds(&output.shapes[image + 1..]);
            let (status, controls) = ctx.memory(|memory| {
                (
                    memory.area_rect(egui::Id::new("status")).unwrap(),
                    memory.area_rect(egui::Id::new("controls")).unwrap(),
                )
            });
            assert!(screen.contains_rect(status), "{size:?}: {status:?}");
            assert!(screen.contains_rect(controls), "{size:?}: {controls:?}");
            assert!(status.right() <= controls.left());

            let scroll_id = egui::Id::new("controls").with(egui::Id::new("controls-scroll"));
            let mut move_pointer = input();
            move_pointer
                .events
                .push(egui::Event::PointerMoved(controls.center()));
            let _ = ctx.run(move_pointer, |ctx| app.show_overlays(ctx));
            let mut scroll = input();
            scroll
                .events
                .push(egui::Event::Scroll(egui::vec2(0.0, -1000.0)));
            let _ = ctx.run(scroll, |ctx| app.show_overlays(ctx));
            let state = egui::scroll_area::State::load(&ctx, scroll_id).unwrap();
            assert!(
                state.offset.y > 0.0,
                "controls cannot be scrolled at {size:?}"
            );

            for _ in 0..4 {
                let mut scroll = input();
                scroll
                    .events
                    .push(egui::Event::Scroll(egui::vec2(0.0, -5000.0)));
                let _ = ctx.run(scroll, |ctx| app.show_overlays(ctx));
            }
            let output = ctx.run(input(), |ctx| app.show_overlays(ctx));
            let rail = output
                .shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    egui::Shape::LineSegment { points, .. }
                        if shape.clip_rect.contains(points[0])
                            && shape.clip_rect.contains(points[1])
                            && controls.contains(points[0]) =>
                    {
                        Some(*points)
                    }
                    _ => None,
                })
                .last()
                .expect("visible slider");
            let pos = egui::pos2(egui::lerp(rail[0].x..=rail[1].x, 0.9), rail[0].y);
            let mut press = input();
            press.events.push(egui::Event::PointerMoved(pos));
            press.events.push(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            });
            let _ = ctx.run(press, |ctx| app.show_overlays(ctx));
            let mut release = input();
            release.events.push(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            });
            let _ = ctx.run(release, |ctx| app.show_overlays(ctx));
            assert!(app.config.pan_y > 0.5, "slider did not respond at {size:?}");

            let output = ctx.run(input(), |ctx| app.show_overlays(ctx));
            let find_text = |shapes: &[egui::epaint::ClippedShape], text: &str| {
                shapes.iter().find_map(|shape| {
                    if let egui::Shape::Text(label) = &shape.shape {
                        let center = label.pos + label.galley.size() * 0.5;
                        if label.galley.job.text == text && shape.clip_rect.contains(center) {
                            return Some(center);
                        }
                    }
                    None
                })
            };
            let fps = find_text(&output.shapes, "2").expect("visible FPS selection");
            let click = |ctx: &egui::Context, app: &mut App, pos| {
                let mut press = input();
                press.events.push(egui::Event::PointerMoved(pos));
                press.events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                });
                let _ = ctx.run(press, |ctx| app.show_overlays(ctx));
                let mut release = input();
                release.events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                });
                let _ = ctx.run(release, |ctx| app.show_overlays(ctx));
            };
            click(&ctx, &mut app, fps);
            let _ = ctx.run(input(), |ctx| app.show_overlays(ctx));
            let output = ctx.run(input(), |ctx| app.show_overlays(ctx));
            assert_no_backgrounds(&output.shapes);
            let option = find_text(&output.shapes, "1").expect("visible FPS option");
            click(&ctx, &mut app, option);
            assert_eq!(app.config.fps, 1, "FPS menu did not respond at {size:?}");
        }
    }
}
