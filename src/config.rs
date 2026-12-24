use serde::{Deserialize, Serialize};
use std::{
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
};

fn config_path(
    packaged: bool,
    executable: &Path,
    config_home: Option<OsString>,
    home: Option<OsString>,
) -> io::Result<PathBuf> {
    if !packaged {
        return Ok(executable.with_file_name("config.toml"));
    }
    let base = config_home
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| {
            home.map(PathBuf::from)
                .filter(|path| path.is_absolute())
                .map(|path| path.join(".config"))
        })
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "設定ディレクトリが不明です"))?;
    Ok(base.join("intercom-monitor").join("config.toml"))
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Config {
    pub width: u32,
    pub height: u32,
    pub quality: u8,
    pub fps: u8,
    pub zoom: f32,
    pub pan_x: f32,
    pub pan_y: f32,
    pub discovery_port: u16,
    pub stream_port: u16,
    pub font_size: f32,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            width: 1280,
            height: 720,
            quality: 60,
            fps: 2,
            zoom: 1.0,
            pan_x: 0.5,
            pan_y: 0.5,
            discovery_port: 50000,
            stream_port: 50001,
            font_size: 56.0,
        }
    }
}

impl Config {
    fn validate(&self) -> Result<(), String> {
        if self.width == 0
            || self.height == 0
            || !(1..=100).contains(&self.quality)
            || !(1..=30).contains(&self.fps)
            || !self.zoom.is_finite()
            || self.zoom < 1.0
            || !self.pan_x.is_finite()
            || !(0.0..=1.0).contains(&self.pan_x)
            || !self.pan_y.is_finite()
            || !(0.0..=1.0).contains(&self.pan_y)
            || self.discovery_port == 0
            || self.stream_port == 0
            || !self.font_size.is_finite()
            || !(24.0..=80.0).contains(&self.font_size)
        {
            return Err("設定値が範囲外です".into());
        }
        Ok(())
    }

    pub fn path() -> io::Result<PathBuf> {
        config_path(
            option_env!("INTERCOM_PACKAGE") == Some("deb"),
            &std::env::current_exe()?,
            std::env::var_os("XDG_CONFIG_HOME"),
            std::env::var_os("HOME"),
        )
    }

    pub fn load() -> Result<Self, String> {
        let path = Self::path().map_err(|e| e.to_string())?;
        match fs::read_to_string(path) {
            Ok(data) => {
                let c: Self =
                    toml::from_str(&data).map_err(|e| format!("設定の解析に失敗: {e}"))?;
                c.validate()?;
                Ok(c)
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(format!("設定の読み込みに失敗: {e}")),
        }
    }

    pub fn save(&self) -> Result<(), String> {
        let path = Self::path().map_err(|e| e.to_string())?;
        self.save_at(&path, option_env!("INTERCOM_PACKAGE") == Some("deb"))
    }

    fn save_at(&self, path: &Path, packaged: bool) -> Result<(), String> {
        if packaged {
            let parent = path.parent().ok_or("設定ディレクトリが不明です")?;
            fs::create_dir_all(parent).map_err(|e| format!("設定ディレクトリの作成に失敗: {e}"))?;
        }
        let tmp = path.with_extension("toml.tmp");
        let data = toml::to_string(self).map_err(|e| e.to_string())?;
        fs::write(&tmp, data).map_err(|e| format!("設定の書き込みに失敗: {e}"))?;
        fs::rename(tmp, path).map_err(|e| format!("設定の置換に失敗: {e}"))
    }

    pub fn commands(&self) -> [String; 4] {
        [
            format!("RES {} {}\n", self.width, self.height),
            format!("QUALITY {}\n", self.quality),
            format!("FPS {}\n", self.fps),
            format!("CROP {} {} {}\n", self.zoom, self.pan_x, self.pan_y),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standalone_config_stays_next_to_executable() {
        let exe = std::env::temp_dir().join("monitor");
        assert_eq!(
            config_path(false, &exe, None, None).unwrap(),
            exe.with_file_name("config.toml")
        );
    }

    #[test]
    fn packaged_config_uses_xdg_or_home() {
        let root = std::env::temp_dir();
        let xdg = root.join("custom-config");
        let home = root.join("home");
        let exe = root.join("monitor");
        let path = |base: &Path| base.join("intercom-monitor").join("config.toml");
        assert_eq!(
            config_path(
                true,
                &exe,
                Some(xdg.clone().into()),
                Some(home.clone().into())
            )
            .unwrap(),
            path(&xdg)
        );
        assert_eq!(
            config_path(
                true,
                &exe,
                Some("relative".into()),
                Some(home.clone().into())
            )
            .unwrap(),
            path(&home.join(".config"))
        );
        assert!(config_path(true, &exe, None, None).is_err());
    }

    #[test]
    fn packaged_save_creates_config_directory() {
        let root = std::env::temp_dir().join(format!(
            "intercom-config-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let config = Config::default();
        let path = root.join("intercom-monitor").join("config.toml");
        config.save_at(&path, true).unwrap();
        let restored: Config = toml::from_str(&fs::read_to_string(path).unwrap()).unwrap();
        assert_eq!(restored, config);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn older_settings_gain_valid_defaults_and_validate_new_values() {
        let config: Config = toml::from_str("quality = 80\n").unwrap();
        assert_eq!(
            (config.discovery_port, config.stream_port, config.font_size),
            (50000, 50001, 56.0)
        );
        assert!(config.validate().is_ok());
        assert!(Config {
            stream_port: 0,
            ..config.clone()
        }
        .validate()
        .is_err());
        assert!(Config {
            font_size: f32::NAN,
            ..config
        }
        .validate()
        .is_err());
    }
}
