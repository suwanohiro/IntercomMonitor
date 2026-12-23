use serde::{Deserialize, Serialize};
use std::{fs, io, path::PathBuf};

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
        }
    }
}

impl Config {
    pub fn path() -> io::Result<PathBuf> {
        Ok(std::env::current_exe()?.with_file_name("config.toml"))
    }

    pub fn load() -> Result<Self, String> {
        let path = Self::path().map_err(|e| e.to_string())?;
        match fs::read_to_string(path) {
            Ok(data) => {
                let c: Self =
                    toml::from_str(&data).map_err(|e| format!("設定の解析に失敗: {e}"))?;
                if c.width == 0
                    || c.height == 0
                    || !(1..=100).contains(&c.quality)
                    || !(1..=30).contains(&c.fps)
                    || !c.zoom.is_finite()
                    || c.zoom < 1.0
                    || !c.pan_x.is_finite()
                    || !(0.0..=1.0).contains(&c.pan_x)
                    || !c.pan_y.is_finite()
                    || !(0.0..=1.0).contains(&c.pan_y)
                {
                    return Err("設定値が範囲外です".into());
                }
                Ok(c)
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(format!("設定の読み込みに失敗: {e}")),
        }
    }

    pub fn save(&self) -> Result<(), String> {
        let path = Self::path().map_err(|e| e.to_string())?;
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
