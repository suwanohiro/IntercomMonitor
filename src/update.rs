use serde::Deserialize;
use std::{
    ffi::OsString,
    fs,
    io::{self, Read, Seek, Write},
    path::{Path, PathBuf},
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
    Binary(DownloadedUpdate),
}

pub struct DownloadedUpdate {
    temporary: PathBuf,
    destination: PathBuf,
}

pub fn version_label() -> &'static str {
    option_env!("INTERCOM_VERSION").unwrap_or(env!("CARGO_PKG_VERSION"))
}

fn package_binary_path(data_home: Option<OsString>, home: Option<OsString>) -> io::Result<PathBuf> {
    let base = data_home
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| {
            home.map(PathBuf::from)
                .filter(|path| path.is_absolute())
                .map(|path| path.join(".local").join("share"))
        })
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "更新先ディレクトリが不明です"))?;
    Ok(base.join("intercom-monitor").join("intercom-monitor"))
}

fn update_destination(packaged: bool, executable: &Path) -> io::Result<PathBuf> {
    if packaged {
        package_binary_path(std::env::var_os("XDG_DATA_HOME"), std::env::var_os("HOME"))
    } else {
        Ok(executable.to_owned())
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
    if latest <= current {
        return Ok(Update::Current);
    }
    let packaged = option_env!("INTERCOM_PACKAGE") == Some("deb");
    let asset_name = if packaged {
        "intercom-monitor-deb-linux"
    } else {
        "intercom-monitor-linux"
    };
    let asset = release
        .assets
        .iter()
        .find(|a| a.name == asset_name)
        .ok_or_else(|| format!("Releaseに{asset_name}がありません"))?;
    if asset.size == 0
        || asset.size > MAX_BINARY
        || !asset.browser_download_url.starts_with("https://")
    {
        return Err("更新ファイルのサイズまたはURLが不正です".into());
    }
    let executable = std::env::current_exe().map_err(|e| e.to_string())?;
    let destination =
        update_destination(packaged, &executable).map_err(|e| format!("更新先が不正: {e}"))?;
    if packaged {
        let parent = destination.parent().ok_or("更新先ディレクトリが不明です")?;
        fs::create_dir_all(parent).map_err(|e| format!("更新先の作成に失敗: {e}"))?;
    }
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| format!("更新用一時ファイルを作成できません: {e}"))?
        .as_nanos();
    let tmp = destination.with_file_name(format!(
        "intercom-monitor.{}.{nonce}.new",
        std::process::id()
    ));
    let response = client
        .get(&asset.browser_download_url)
        .send()
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("ダウンロードに失敗: {e}"))?;
    stage_download(response, asset.size, &tmp, &latest)?;
    Ok(Update::Binary(DownloadedUpdate {
        temporary: tmp,
        destination,
    }))
}

fn stage_download(
    response: impl Read,
    size: u64,
    tmp: &Path,
    latest: &semver::Version,
) -> Result<(), String> {
    let mut created = false;
    let result = (|| -> Result<(), String> {
        let mut file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(tmp)
            .map_err(|e| format!("更新用一時ファイルを作成できません: {e}"))?;
        created = true;
        let copied =
            io::copy(&mut response.take(MAX_BINARY + 1), &mut file).map_err(|e| e.to_string())?;
        if copied != size {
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
            drop(file);
            verify_binary_version(tmp, latest)?;
        }
        Ok(())
    })();
    if let Err(e) = result {
        if created {
            if let Err(cleanup) = fs::remove_file(tmp) {
                if cleanup.kind() != io::ErrorKind::NotFound {
                    return Err(format!("{e}; 一時ファイル削除失敗: {cleanup}"));
                }
            }
        }
        return Err(e);
    }
    Ok(())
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

#[cfg(unix)]
fn binary_version(path: &Path) -> Result<semver::Version, String> {
    let output = std::process::Command::new(path)
        .arg("--version")
        .output()
        .map_err(|e| format!("更新ファイルを実行できません: {e}"))?;
    if !output.status.success() {
        return Err("更新ファイルのバージョンを確認できません".into());
    }
    let label = std::str::from_utf8(&output.stdout)
        .map_err(|e| format!("更新ファイルのバージョンが不正: {e}"))?
        .trim();
    if label.matches('.').count() == 1 {
        parse_release_version(&format!("Version{label}"))
    } else {
        parse_release_version(label)
    }
}

#[cfg(unix)]
fn verify_binary_version(path: &Path, expected: &semver::Version) -> Result<(), String> {
    if binary_version(path)? != *expected {
        return Err("更新ファイルとReleaseのバージョンが一致しません".into());
    }
    Ok(())
}

#[cfg(unix)]
pub fn launch_cached_if_newer() -> Result<(), String> {
    use std::os::unix::process::CommandExt;

    if option_env!("INTERCOM_PACKAGE") != Some("deb") {
        return Ok(());
    }
    let cached = package_binary_path(std::env::var_os("XDG_DATA_HOME"), std::env::var_os("HOME"))
        .map_err(|e| format!("更新先が不正: {e}"))?;
    match fs::metadata(&cached) {
        Ok(metadata) if metadata.is_file() => {}
        Ok(_) => return Err("保存済み更新がファイルではありません".into()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(format!("保存済み更新を確認できません: {e}")),
    }
    let cached_real = fs::canonicalize(&cached).map_err(|e| format!("更新先が不正: {e}"))?;
    let executable = std::env::current_exe().map_err(|e| e.to_string())?;
    if cached_real == executable {
        return Ok(());
    }
    let candidate = binary_version(&cached)?;
    if candidate > current_version()? {
        let error = std::process::Command::new(cached)
            .args(std::env::args_os().skip(1))
            .exec();
        return Err(format!("保存済み更新の起動に失敗: {error}"));
    }
    Ok(())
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
    fn packaged_updates_use_user_data_directory() {
        let root = std::env::temp_dir();
        let xdg = root.join("custom-data");
        let home = root.join("home");
        assert_eq!(
            package_binary_path(Some(xdg.clone().into()), Some(home.clone().into())).unwrap(),
            xdg.join("intercom-monitor").join("intercom-monitor")
        );
        assert_eq!(
            package_binary_path(Some("relative".into()), Some(home.clone().into())).unwrap(),
            home.join(".local")
                .join("share")
                .join("intercom-monitor")
                .join("intercom-monitor")
        );
        assert!(package_binary_path(None, None).is_err());
        let executable = root.join("monitor");
        assert_eq!(update_destination(false, &executable).unwrap(), executable);
    }

    #[cfg(unix)]
    #[test]
    fn applies_update_atomically_and_restarts() {
        const CHILD_DIR: &str = "INTERCOM_TEST_UPDATE_CHILD_DIR";
        if let Some(dir) = std::env::var_os(CHILD_DIR) {
            let dir = PathBuf::from(dir);
            let destination = dir.join("installed");
            let temporary = dir.join("download");
            if std::env::current_exe().unwrap() == destination {
                assert!(!temporary.exists());
                return;
            }
            panic!(
                "更新後に再起動できません: {}",
                apply(DownloadedUpdate {
                    temporary,
                    destination,
                })
                .unwrap_err()
            );
        }

        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("intercom-update-{}-{nonce}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let destination = dir.join("installed");
        fs::write(&destination, b"original").unwrap();
        assert!(apply(DownloadedUpdate {
            temporary: dir.join("missing"),
            destination: destination.clone(),
        })
        .is_err());
        assert_eq!(fs::read(&destination).unwrap(), b"original");
        fs::copy(std::env::current_exe().unwrap(), dir.join("download")).unwrap();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "update::tests::applies_update_atomically_and_restarts",
                "--nocapture",
            ])
            .env(CHILD_DIR, &dir)
            .status()
            .unwrap();
        assert!(status.success());
        fs::remove_file(destination).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn stages_download_and_preserves_existing_on_failure() {
        const CHILD_DIR: &str = "INTERCOM_TEST_DOWNLOAD_CHILD_DIR";
        if let Some(dir) = std::env::var_os(CHILD_DIR) {
            let dir = PathBuf::from(dir);
            panic!(
                "更新後に再起動できません: {}",
                apply_with_args(
                    DownloadedUpdate {
                        temporary: dir.join("intercom-monitor.new"),
                        destination: dir.join("installed"),
                    },
                    [OsString::from("--version")]
                )
                .unwrap_err()
            );
        }
        let Some(binary) = std::env::var_os("INTERCOM_TEST_BINARY") else {
            return;
        };
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("intercom-download-{}-{nonce}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let destination = dir.join("installed");
        let temporary = dir.join("intercom-monitor.new");
        fs::write(&destination, b"original").unwrap();
        let expected = current_version().unwrap();
        assert!(stage_download(io::Cursor::new(b"bad!"), 4, &temporary, &expected).is_err());
        assert!(!temporary.exists());
        assert_eq!(fs::read(&destination).unwrap(), b"original");

        let size = fs::metadata(&binary).unwrap().len();
        assert!(stage_download(
            fs::File::open(&binary).unwrap(),
            size + 1,
            &temporary,
            &expected
        )
        .is_err());
        assert!(!temporary.exists());
        assert!(stage_download(
            fs::File::open(&binary).unwrap(),
            size,
            &temporary,
            &semver::Version::new(0, 0, 0)
        )
        .is_err());
        assert!(!temporary.exists());
        assert_eq!(fs::read(&destination).unwrap(), b"original");
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut request = [0; 1024];
            socket.read(&mut request).unwrap();
            write!(socket, "HTTP/1.1 200 OK\r\nContent-Length: {size}\r\n\r\n").unwrap();
            io::copy(&mut fs::File::open(binary).unwrap(), &mut socket).unwrap();
        });
        let client = reqwest::blocking::Client::builder()
            .no_proxy()
            .build()
            .unwrap();
        let response = client
            .get(format!("http://{address}/asset"))
            .send()
            .unwrap();
        stage_download(response, size, &temporary, &expected).unwrap();
        server.join().unwrap();
        assert_eq!(fs::metadata(&temporary).unwrap().len(), size);
        assert_eq!(fs::read(&destination).unwrap(), b"original");
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "update::tests::stages_download_and_preserves_existing_on_failure",
                "--nocapture",
            ])
            .env(CHILD_DIR, &dir)
            .output()
            .unwrap();
        assert!(output.status.success());
        assert!(String::from_utf8_lossy(&output.stdout).contains(version_label()));
        assert!(!temporary.exists());
        assert_eq!(fs::metadata(&destination).unwrap().len(), size);
        fs::remove_file(destination).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}

#[cfg(unix)]
pub fn apply(update: DownloadedUpdate) -> Result<(), String> {
    apply_with_args(update, std::env::args_os().skip(1))
}

#[cfg(unix)]
fn apply_with_args(
    update: DownloadedUpdate,
    args: impl IntoIterator<Item = OsString>,
) -> Result<(), String> {
    use std::os::unix::process::CommandExt;
    if let Err(error) = fs::rename(&update.temporary, &update.destination) {
        if let Err(cleanup) = fs::remove_file(&update.temporary) {
            if cleanup.kind() != io::ErrorKind::NotFound {
                return Err(format!(
                    "更新ファイルの置換失敗: {error}; 一時ファイル削除失敗: {cleanup}"
                ));
            }
        }
        return Err(format!("更新ファイルの置換失敗: {error}"));
    }
    let error = std::process::Command::new(update.destination)
        .args(args)
        .exec();
    Err(format!("再起動失敗: {error}"))
}
