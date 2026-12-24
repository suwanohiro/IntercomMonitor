mod config;
mod net;
mod protocol;
mod ui;
mod update;

use config::Config;
use eframe::egui;
use net::{Event, Network};
use std::{
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use ui::{configure_style, configure_ui, status_chip, status_text, MonitorStatus};

struct App {
    network: Network,
    config: Config,
    caps: Option<protocol::Caps>,
    texture: Option<egui::TextureHandle>,
    status: String,
    monitor_status: Option<MonitorStatus>,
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
    settings_open: bool,
}

impl App {
    fn new(
        cc: &eframe::CreationContext<'_>,
        network: Network,
        config: Config,
        startup_error: Option<String>,
    ) -> Self {
        configure_ui(&cc.egui_ctx, config.font_size);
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
            monitor_status: None,
            error: startup_error,
            update_notice: None,
            fullscreen: true,
            frame_time: None,
            fps: 0.0,
            save,
            save_errors,
            updates,
            update_tx,
            checking: false,
            settings_open: false,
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
                self.monitor_status = Some(MonitorStatus {
                    battery: frame.battery,
                    charging: frame.charging,
                    temperature: frame.temperature,
                    wifi: frame.wifi,
                    version: frame.version,
                    update: frame.update,
                });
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

        if !self.settings_open {
            egui::Area::new(egui::Id::new("status"))
                .fixed_pos(screen.min + egui::vec2(12.0, 12.0))
                .show(ctx, |ui| {
                    egui::Frame::none()
                        .fill(egui::Color32::from_black_alpha(128))
                        .rounding(8.0)
                        .inner_margin(12.0)
                        .show(ui, |ui| {
                            ui.set_width((screen.width() - 160.0).max(1.0));
                            egui::ScrollArea::vertical()
                                .id_source("status-scroll")
                                .max_height((screen.height() - 48.0).max(0.0))
                                .show(ui, |ui| {
                                    if let Some(status) = &self.monitor_status {
                                        ui.horizontal_wrapped(|ui| {
                                            let blue = egui::Color32::from_rgb(117, 190, 255);
                                            let green = egui::Color32::from_rgb(137, 209, 133);
                                            let charging = match status.charging {
                                                1 => "充電中",
                                                2 => "満充電",
                                                _ => "放電中",
                                            };
                                            status_chip(
                                                ui,
                                                "電池",
                                                &format!("{}%  {charging}", status.battery),
                                                self.config.font_size,
                                                green,
                                            );
                                            status_chip(
                                                ui,
                                                "温度",
                                                &format!("{} ℃", status.temperature),
                                                self.config.font_size,
                                                blue,
                                            );
                                            status_chip(
                                                ui,
                                                "Wi-Fi",
                                                &format!("{} / 4", status.wifi),
                                                self.config.font_size,
                                                blue,
                                            );
                                            status_chip(
                                                ui,
                                                "映像",
                                                &format!("{:.1} FPS", self.fps),
                                                self.config.font_size,
                                                blue,
                                            );
                                            status_chip(
                                                ui,
                                                "カメラ",
                                                &format!(
                                                    "v{}",
                                                    protocol::display_version(status.version)
                                                ),
                                                self.config.font_size,
                                                blue,
                                            );
                                            if status.update {
                                                status_chip(
                                                    ui,
                                                    "更新",
                                                    "適用可能",
                                                    self.config.font_size,
                                                    egui::Color32::LIGHT_YELLOW,
                                                );
                                            }
                                        });
                                    } else {
                                        status_text(ui, &self.status, self.config.font_size);
                                    }
                                    if let Some(notice) = &self.update_notice {
                                        ui.label(
                                            egui::RichText::new(notice).color(egui::Color32::WHITE),
                                        );
                                    }
                                    if let Some(error) = &self.error {
                                        ui.colored_label(egui::Color32::LIGHT_RED, error);
                                    }
                                });
                        });
                });
            egui::Area::new(egui::Id::new("settings-button"))
                .anchor(egui::Align2::RIGHT_TOP, egui::vec2(-12.0, 12.0))
                .show(ctx, |ui| {
                    if ui.button("設定").clicked() {
                        self.settings_open = true;
                    }
                });
        }
        if self.settings_open {
            egui::Area::new(egui::Id::new("settings"))
                .order(egui::Order::Foreground)
                .fixed_pos(screen.min)
                .show(ctx, |ui| {
                    egui::Frame::none()
                        .fill(egui::Color32::from_rgb(30, 30, 30))
                        .show(ui, |ui| {
                            ui.set_min_size(screen.size());
                            ui.set_max_size(screen.size());
                            ui.scope(|ui| {
                                ui.set_clip_rect(screen);
                                ui.add_space(16.0);
                                ui.horizontal(|ui| {
                                    ui.add_space(20.0);
                                    ui.heading("設定");
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.add_space(20.0);
                                            if ui.button("閉じる").clicked() {
                                                self.settings_open = false;
                                            }
                                        },
                                    );
                                });
                                ui.separator();
                                egui::ScrollArea::vertical()
                                    .id_source("settings-scroll")
                                    .auto_shrink([false, false])
                                    .max_height((screen.height() - 85.0).max(0.0))
                                    .show(ui, |ui| {
                                        ui.add_space(8.0);
                                        ui.horizontal(|ui| {
                                            ui.add_space(20.0);
                                            ui.vertical(|ui| {
                                                ui.set_max_width(640.0);
                                                ui.spacing_mut().slider_width =
                                                    (ui.available_width() * 0.6).min(360.0);
                                                ui.heading("アプリ");
                                                ui.label(format!(
                                                    "{} バージョン {}",
                                                    if cfg!(windows) { "Windows" } else { "Linux" },
                                                    update::version_label()
                                                ));
                                                #[cfg(unix)]
                                                if ui
                                                    .add_enabled(
                                                        !self.checking,
                                                        egui::Button::new(
                                                            "更新を確認・ダウンロード",
                                                        )
                                                        .wrap(true),
                                                    )
                                                    .clicked()
                                                {
                                                    self.check_update();
                                                }
                                                if let Some(notice) = &self.update_notice {
                                                    ui.label(notice);
                                                }
                                                if let Some(error) = &self.error {
                                                    ui.colored_label(
                                                        egui::Color32::LIGHT_RED,
                                                        error,
                                                    );
                                                }
                                                ui.separator();
                                                ui.heading("表示");
                                                ui.label("画面の文字サイズ");
                                                ui.add(
                                                    egui::Slider::new(
                                                        &mut self.config.font_size,
                                                        24.0..=80.0,
                                                    )
                                                    .suffix(" pt"),
                                                );
                                                ui.separator();
                                                ui.heading("接続");
                                                ui.label("自動検出 UDPポート");
                                                ui.add(
                                                    egui::DragValue::new(
                                                        &mut self.config.discovery_port,
                                                    )
                                                    .clamp_range(1..=65535),
                                                );
                                                ui.label("映像 TCPポート");
                                                ui.add(
                                                    egui::DragValue::new(
                                                        &mut self.config.stream_port,
                                                    )
                                                    .clamp_range(1..=65535),
                                                );
                                                ui.label(
                                                    "ポート変更はアプリの再起動後に反映されます。",
                                                );
                                                ui.separator();
                                                ui.heading("カメラ");
                                                if let Some(caps) = &self.caps {
                                                    ui.label("解像度");
                                                    egui::ComboBox::from_id_source("resolution")
                                                        .width(ui.available_width().min(360.0))
                                                        .selected_text(format!(
                                                            "{}×{}",
                                                            self.config.width, self.config.height
                                                        ))
                                                        .show_ui(ui, |ui| {
                                                            for &(w, h) in &caps.sizes {
                                                                let mut selected = (
                                                                    self.config.width,
                                                                    self.config.height,
                                                                );
                                                                if ui
                                                                    .selectable_value(
                                                                        &mut selected,
                                                                        (w, h),
                                                                        format!("{w}×{h}"),
                                                                    )
                                                                    .changed()
                                                                {
                                                                    (
                                                                        self.config.width,
                                                                        self.config.height,
                                                                    ) = selected;
                                                                }
                                                            }
                                                        });
                                                    ui.label("ズーム");
                                                    ui.add(egui::Slider::new(
                                                        &mut self.config.zoom,
                                                        1.0..=caps.max_zoom,
                                                    ));
                                                } else {
                                                    ui.label("カメラ未接続");
                                                }
                                                ui.label("画質");
                                                ui.add(egui::Slider::new(
                                                    &mut self.config.quality,
                                                    10..=100,
                                                ));
                                                ui.label("FPS");
                                                egui::ComboBox::from_id_source("fps")
                                                    .width(ui.available_width().min(360.0))
                                                    .selected_text(self.config.fps.to_string())
                                                    .show_ui(ui, |ui| {
                                                        for fps in [1, 2, 3, 5] {
                                                            ui.selectable_value(
                                                                &mut self.config.fps,
                                                                fps,
                                                                fps.to_string(),
                                                            );
                                                        }
                                                    });
                                                ui.label("横位置");
                                                ui.add(egui::Slider::new(
                                                    &mut self.config.pan_x,
                                                    0.0..=1.0,
                                                ));
                                                ui.label("縦位置");
                                                ui.add(egui::Slider::new(
                                                    &mut self.config.pan_y,
                                                    0.0..=1.0,
                                                ));
                                            });
                                        });
                                        ui.add_space(20.0);
                                    });
                            });
                        });
                });
        }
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
                    self.monitor_status = None;
                    self.texture = None;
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
            if self.settings_open {
                self.settings_open = false;
            } else {
                self.fullscreen = false;
                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
            }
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
            if self.config.font_size != before.font_size {
                let mut style = (*ctx.style()).clone();
                configure_style(&mut style, self.config.font_size);
                ctx.set_style(style);
            }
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
    let (config, config_error) = match Config::load() {
        Ok(config) => (config, None),
        Err(error) => (Config::default(), Some(error)),
    };
    let mut startup_error = match (startup_error, config_error) {
        (Some(first), Some(second)) => Some(format!("{first}; {second}")),
        (Some(error), None) | (None, Some(error)) => Some(error),
        (None, None) => None,
    };
    let network = match net::start(config.discovery_port, config.stream_port) {
        Ok(network) => network,
        Err(e) => {
            let error = format!(
                "ネットワークの初期化に失敗しました: {e}。ポートを変更して再起動してください"
            );
            eprintln!("{error}");
            startup_error = Some(match startup_error {
                Some(previous) => format!("{previous}; {error}"),
                None => error,
            });
            net::offline()
        }
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_fullscreen(true),
        ..Default::default()
    };
    eframe::run_native(
        "Intercom Monitor",
        options,
        Box::new(|cc| Box::new(App::new(cc, network, config, startup_error))),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[test]
    fn status_and_fullscreen_settings_are_usable() {
        for size in [egui::vec2(1920.0, 1080.0), egui::vec2(800.0, 600.0)] {
            let ctx = egui::Context::default();
            configure_ui(&ctx, 56.0);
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
                status: "2.0 FPS | v1.8 | 電池 100% (充電中) | 35℃ | Wi-Fi 4/4".into(),
                monitor_status: None,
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
                settings_open: false,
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
            assert!(output.shapes.iter().any(|shape| matches!(
                &shape.shape,
                egui::Shape::Rect(rect) if rect.fill == egui::Color32::from_black_alpha(128)
            )));
            let status_texts: Vec<_> = output
                .shapes
                .iter()
                .filter_map(|shape| {
                    if let egui::Shape::Text(text) = &shape.shape {
                        if text.galley.job.text == app.status {
                            return Some(text);
                        }
                    }
                    None
                })
                .collect();
            assert_eq!(status_texts.len(), 2);
            assert_eq!(
                status_texts[0].galley.job.sections[0].format.font_id.size,
                56.0
            );
            assert_eq!(
                status_texts[0].galley.job.sections[0].format.color,
                egui::Color32::WHITE
            );
            assert!(
                status_texts[0].galley.size().y < size.y - 48.0,
                "status text does not fit at {size:?}"
            );
            let (status, button) = ctx.memory(|memory| {
                (
                    memory.area_rect(egui::Id::new("status")).unwrap(),
                    memory.area_rect(egui::Id::new("settings-button")).unwrap(),
                )
            });
            assert!(screen.contains_rect(status), "{size:?}: {status:?}");
            assert!(screen.contains_rect(button), "{size:?}: {button:?}");
            assert!(status.right() <= button.left());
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
            click(&ctx, &mut app, button.center());
            assert!(app.settings_open);
            let _ = ctx.run(input(), |ctx| app.show_overlays(ctx));
            let output = ctx.run(input(), |ctx| app.show_overlays(ctx));
            assert!(output.shapes.iter().any(|shape| matches!(
                &shape.shape,
                egui::Shape::Rect(rect) if rect.fill == egui::Color32::from_rgb(30, 30, 30)
                    && rect.rect.contains_rect(screen)
            )));
            let mut move_pointer = input();
            move_pointer
                .events
                .push(egui::Event::PointerMoved(screen.center()));
            let _ = ctx.run(move_pointer, |ctx| app.show_overlays(ctx));
            for _ in 0..4 {
                let mut scroll = input();
                scroll
                    .events
                    .push(egui::Event::Scroll(egui::vec2(0.0, -2000.0)));
                let _ = ctx.run(scroll, |ctx| app.show_overlays(ctx));
            }
            let output = ctx.run(input(), |ctx| app.show_overlays(ctx));
            assert!(
                find_text(&output.shapes, "縦位置").is_some(),
                "bottom of settings is not reachable at {size:?}"
            );
            let fps = find_text(&output.shapes, "2").expect("visible FPS selection");
            click(&ctx, &mut app, fps);
            let _ = ctx.run(input(), |ctx| app.show_overlays(ctx));
            let output = ctx.run(input(), |ctx| app.show_overlays(ctx));
            let option = find_text(&output.shapes, "1").expect("visible FPS option");
            click(&ctx, &mut app, option);
            assert_eq!(app.config.fps, 1, "FPS menu did not respond at {size:?}");
            let output = ctx.run(input(), |ctx| app.show_overlays(ctx));
            let close = find_text(&output.shapes, "閉じる").expect("visible close button");
            click(&ctx, &mut app, close);
            assert!(!app.settings_open);
            app.monitor_status = Some(MonitorStatus {
                battery: 84,
                charging: 1,
                temperature: 31,
                wifi: 3,
                version: 1009,
                update: true,
            });
            let _ = ctx.run(input(), |ctx| app.show_overlays(ctx));
            let output = ctx.run(input(), |ctx| app.show_overlays(ctx));
            for label in ["電池", "84%  充電中", "31 ℃", "3 / 4", "v1.9", "適用可能"] {
                assert!(
                    find_text(&output.shapes, label).is_some(),
                    "missing status chip: {label}"
                );
            }
            app.config.font_size = 32.0;
            let output = ctx.run(input(), |ctx| app.show_overlays(ctx));
            let battery = output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.job.text == "84%  充電中" => {
                        Some(text)
                    }
                    _ => None,
                })
                .unwrap();
            assert_eq!(
                battery.galley.job.sections[0].format.font_id.size,
                32.0 * 0.55
            );
        }
    }
}
