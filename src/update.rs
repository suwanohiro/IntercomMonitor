use serde::Deserialize;
use std::{
    fs,
    io::{self, Read, Seek, Write},
    path::PathBuf,
    time::Duration,
};

const API: &str = "https://api.github.com/repos/suwanohiro/IntercomMonitor/releases/latest";
const MAX_BINARY: u64 = 128 * 1024 * 1024;

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    size: u64,
}

pub fn check() -> Result<Option<PathBuf>, String> {
    let client = reqwest::blocking::Client::builder()
        .user_agent("IntercomMonitor")
        .timeout(Duration::from_secs(120))
        .build()
        .map_err(|e| e.to_string())?;
    let release: Release = client
        .get(API)
        .send()
        .and_then(|r| r.error_for_status())
        .and_then(|r| r.json())
        .map_err(|e| format!("更新確認に失敗: {e}"))?;
    let latest = semver::Version::parse(release.tag_name.trim_start_matches('v'))
        .map_err(|e| format!("バージョンが不正: {e}"))?;
    let current = semver::Version::parse(env!("CARGO_PKG_VERSION")).map_err(|e| e.to_string())?;
    if latest <= current {
        return Ok(None);
    }
    let asset = release
        .assets
        .iter()
        .find(|a| a.name == "intercom-monitor-linux")
        .ok_or("ReleaseにLinuxバイナリがありません")?;
    if asset.size == 0
        || asset.size > MAX_BINARY
        || !asset.browser_download_url.starts_with("https://")
    {
        return Err("更新ファイルのサイズまたはURLが不正です".into());
    }
    let executable = std::env::current_exe().map_err(|e| e.to_string())?;
    let tmp = executable.with_file_name("intercom-monitor.new");
    let mut created = false;
    let result = (|| -> Result<(), String> {
        let response = client
            .get(&asset.browser_download_url)
            .send()
            .and_then(|r| r.error_for_status())
            .map_err(|e| format!("ダウンロードに失敗: {e}"))?;
        let mut file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&tmp)
            .map_err(|e| format!("更新用一時ファイルを作成できません: {e}"))?;
        created = true;
        let copied =
            io::copy(&mut response.take(MAX_BINARY + 1), &mut file).map_err(|e| e.to_string())?;
        if copied != asset.size {
            return Err("ダウンロードが不完全です".into());
        }
        file.rewind().map_err(|e| e.to_string())?;
        let mut magic = [0; 4];
        file.read_exact(&mut magic).map_err(|e| e.to_string())?;
        if magic != *b"\x7fELF" {
            return Err("Linux実行ファイルではありません".into());
        }
        file.flush()
            .and_then(|_| file.sync_all())
            .map_err(|e| e.to_string())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(fs::Permissions::from_mode(0o755))
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    })();
    if let Err(e) = result {
        if created {
            if let Err(cleanup) = fs::remove_file(&tmp) {
                if cleanup.kind() != io::ErrorKind::NotFound {
                    return Err(format!("{e}; 一時ファイル削除失敗: {cleanup}"));
                }
            }
        }
        return Err(e);
    }
    Ok(Some(tmp))
}

#[cfg(unix)]
pub fn apply(tmp: PathBuf) -> Result<(), String> {
    use std::os::unix::process::CommandExt;
    let executable = std::env::current_exe().map_err(|e| e.to_string())?;
    fs::rename(tmp, &executable).map_err(|e| format!("更新ファイルの置換失敗: {e}"))?;
    let error = std::process::Command::new(executable)
        .args(std::env::args_os().skip(1))
        .exec();
    Err(format!("再起動失敗: {error}"))
}
