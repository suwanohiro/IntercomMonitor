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
        cc.egui_ctx.set_fonts(fonts);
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
        egui::TopBottomPanel::top("status").show(ctx, |ui| {
            ui.label(&self.status);
            if let Some(notice) = &self.update_notice {
                ui.label(notice);
            }
            if let Some(error) = &self.error {
                ui.colored_label(egui::Color32::RED, error);
            }
        });
        egui::SidePanel::right("controls")
            .default_width(220.0)
            .show(ctx, |ui| {
                ui.heading("設定");
                ui.label(format!("Linux バージョン {}", update::version_label()));
                #[cfg(unix)]
                if ui
                    .add_enabled(
                        !self.checking,
                        egui::Button::new("更新を確認・ダウンロード"),
                    )
                    .clicked()
                {
                    self.check_update();
                }
                if let Some(caps) = &self.caps {
                    egui::ComboBox::from_label("解像度")
                        .selected_text(format!("{}×{}", self.config.width, self.config.height))
                        .show_ui(ui, |ui| {
                            for &(w, h) in &caps.sizes {
                                let mut selected = (self.config.width, self.config.height);
                                if ui
                                    .selectable_value(&mut selected, (w, h), format!("{w}×{h}"))
                                    .changed()
                                {
                                    (self.config.width, self.config.height) = selected;
                                }
                            }
                        });
                    ui.add(
                        egui::Slider::new(&mut self.config.zoom, 1.0..=caps.max_zoom)
                            .text("ズーム"),
                    );
                } else {
                    ui.label("カメラ未接続");
                }
                ui.add(egui::Slider::new(&mut self.config.quality, 10..=100).text("画質"));
                egui::ComboBox::from_label("FPS")
                    .selected_text(self.config.fps.to_string())
                    .show_ui(ui, |ui| {
                        for fps in [1, 2, 3, 5] {
                            ui.selectable_value(&mut self.config.fps, fps, fps.to_string());
                        }
                    });
                ui.add(egui::Slider::new(&mut self.config.pan_x, 0.0..=1.0).text("横位置"));
                ui.add(egui::Slider::new(&mut self.config.pan_y, 0.0..=1.0).text("縦位置"));
            });
        egui::CentralPanel::default().show(ctx, |ui| {
            if let Some(texture) = &self.texture {
                ui.centered_and_justified(|ui| {
                    ui.add(egui::Image::new(texture).max_size(ui.available_size()));
                });
            }
        });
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
