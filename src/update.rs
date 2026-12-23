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

pub enum Update {
    Current,
    PackageAvailable(String),
    Binary(PathBuf),
}

fn before_download(
    latest: &semver::Version,
    current: &semver::Version,
    tag: &str,
    packaged: bool,
) -> Option<Update> {
    if latest <= current {
        Some(Update::Current)
    } else if packaged {
        Some(Update::PackageAvailable(tag.to_owned()))
    } else {
        None
    }
}

pub fn check() -> Result<Update, String> {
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
    let latest = parse_release_version(&release.tag_name)?;
    let current = current_version()?;
    if let Some(result) = before_download(
        &latest,
        &current,
        &release.tag_name,
        option_env!("INTERCOM_PACKAGE") == Some("deb"),
    ) {
        return Ok(result);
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
    Ok(Update::Binary(tmp))
}

fn parse_release_version(tag: &str) -> Result<semver::Version, String> {
    if let Some(number) = tag.strip_prefix("Version") {
        let (major, minor) = number
            .split_once('.')
            .ok_or_else(|| format!("バージョンが不正: {tag}"))?;
        if major.is_empty()
            || major.starts_with('0')
            || minor.is_empty()
            || (minor.len() > 1 && minor.starts_with('0'))
            || !major.bytes().all(|c| c.is_ascii_digit())
            || !minor.bytes().all(|c| c.is_ascii_digit())
        {
            return Err(format!("バージョンが不正: {tag}"));
        }
        let major: u32 = major
            .parse()
            .map_err(|_| format!("バージョンが不正: {tag}"))?;
        let minor: u32 = minor
            .parse()
            .map_err(|_| format!("バージョンが不正: {tag}"))?;
        if minor > 999 || major > 65 || major * 1000 + minor > 65535 {
            return Err(format!("バージョンが範囲外: {tag}"));
        }
        return semver::Version::parse(&format!("{major}.{minor}.0"))
            .map_err(|e| format!("バージョンが不正: {e}"));
    }
    semver::Version::parse(tag.strip_prefix('v').unwrap_or(tag))
        .map_err(|e| format!("バージョンが不正: {e}"))
}

fn current_version() -> Result<semver::Version, String> {
    match option_env!("INTERCOM_VERSION") {
        Some(version) => parse_release_version(&format!("Version{version}")),
        None => semver::Version::parse(env!("CARGO_PKG_VERSION")).map_err(|e| e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_versions_compare_numerically() {
        let versions: Vec<_> = [
            "Version1.0",
            "Version1.2",
            "Version1.10",
            "Version1.11",
            "Version2.0",
        ]
        .iter()
        .map(|tag| parse_release_version(tag).unwrap())
        .collect();
        assert!(versions.windows(2).all(|pair| pair[0] < pair[1]));
        assert_eq!(
            parse_release_version("v0.1.0").unwrap(),
            semver::Version::new(0, 1, 0)
        );
    }

    #[test]
    fn rejects_invalid_or_unrepresentable_tags() {
        for tag in [
            "Version1",
            "Version01.2",
            "Version1.02",
            "Version1.1000",
            "Version65.536",
            "Version0.1",
        ] {
            assert!(parse_release_version(tag).is_err(), "{tag}");
        }
        assert!(parse_release_version("Version65.535").is_ok());
    }

    #[test]
    fn current_version_uses_release_build_value() {
        if let Some(version) = option_env!("INTERCOM_VERSION") {
            assert_eq!(
                current_version().unwrap(),
                parse_release_version(&format!("Version{version}")).unwrap()
            );
        } else {
            assert_eq!(
                current_version().unwrap(),
                semver::Version::parse(env!("CARGO_PKG_VERSION")).unwrap()
            );
        }
    }

    #[test]
    fn packaged_updates_do_not_replace_the_installed_binary() {
        let current = semver::Version::new(1, 2, 0);
        let latest = semver::Version::new(1, 3, 0);
        assert!(matches!(
            before_download(&latest, &current, "Version1.3", true),
            Some(Update::PackageAvailable(tag)) if tag == "Version1.3"
        ));
        assert!(before_download(&latest, &current, "Version1.3", false).is_none());
        assert!(matches!(
            before_download(&current, &current, "Version1.2", true),
            Some(Update::Current)
        ));
    }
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
