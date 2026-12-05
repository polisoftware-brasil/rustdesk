// PoliDesk: verificação e aplicação de atualização via releases do GitHub
// (github.com/polisoftware-brasil/rustdesk). O fluxo de update oficial do
// RustDesk não serve para custom clients OSS: exige metadados assinados pela
// RustDesk e URLs fixas de github.com/rustdesk/rustdesk.

use hbb_common::{bail, log, ResultType};
use serde_derive::Deserialize;
use std::sync::Mutex;

pub const POLIDESK_VERSION: &str = "1.5.3.10";

const RELEASES_LATEST_URL: &str =
    "https://api.github.com/repos/polisoftware-brasil/rustdesk/releases/latest";
const DOWNLOAD_URL_PREFIX: &str =
    "https://github.com/polisoftware-brasil/rustdesk/releases/download/";
const TAG_PREFIX: &str = "polidesk-";
const CHECK_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);
const DOWNLOAD_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(600);
const MAX_EXE_BYTES: u64 = 200 * 1024 * 1024;

#[derive(Clone)]
pub struct UpdateInfo {
    pub version: String,
    pub url: String,
    pub size: u64,
    // sha256 do asset informado pela API do GitHub (campo digest); pode faltar.
    pub sha256: String,
}

lazy_static::lazy_static! {
    static ref UPDATE_INFO: Mutex<Option<UpdateInfo>> = Mutex::new(None);
    static ref UPDATING: Mutex<bool> = Mutex::new(false);
}

#[derive(Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    digest: Option<String>,
}

#[derive(Deserialize)]
struct GhRelease {
    tag_name: String,
    #[serde(default)]
    assets: Vec<GhAsset>,
}

fn version_segments(v: &str) -> Vec<u64> {
    v.split('.')
        .map(|s| s.trim().parse::<u64>().unwrap_or(0))
        .collect()
}

fn is_newer(latest: &str, current: &str) -> bool {
    let a = version_segments(latest);
    let b = version_segments(current);
    for i in 0..a.len().max(b.len()) {
        let x = a.get(i).copied().unwrap_or(0);
        let y = b.get(i).copied().unwrap_or(0);
        if x != y {
            return x > y;
        }
    }
    false
}

fn push_event(pairs: Vec<(&'static str, String)>) {
    #[cfg(feature = "flutter")]
    {
        let m: std::collections::HashMap<&str, String> = pairs.into_iter().collect();
        let _ = crate::flutter::push_global_event(
            crate::flutter::APP_TYPE_MAIN,
            serde_json::ser::to_string(&m).unwrap_or_default(),
        );
    }
    #[cfg(not(feature = "flutter"))]
    let _ = pairs;
}

fn push_status(status: &str, msg: &str) {
    push_event(vec![
        ("name", "polidesk_update_status".to_owned()),
        ("status", status.to_owned()),
        ("msg", msg.to_owned()),
    ]);
}

pub fn check_update() {
    std::thread::spawn(|| match do_check_update() {
        Ok(Some(info)) => {
            log::info!(
                "PoliDesk update available: {} -> {}",
                POLIDESK_VERSION,
                info.version
            );
            *UPDATE_INFO.lock().unwrap() = Some(info.clone());
            push_event(vec![
                ("name", "polidesk_update_available".to_owned()),
                ("version", info.version),
            ]);
        }
        Ok(None) => log::info!("PoliDesk {} is up to date", POLIDESK_VERSION),
        Err(e) => log::warn!("PoliDesk update check failed: {}", e),
    });
}

fn do_check_update() -> ResultType<Option<UpdateInfo>> {
    let client = crate::hbbs_http::create_http_client_with_url_strict(RELEASES_LATEST_URL)?;
    let resp = client
        .get(RELEASES_LATEST_URL)
        .header("User-Agent", "PoliDesk")
        .header("Accept", "application/vnd.github+json")
        .timeout(CHECK_TIMEOUT)
        .send()?;
    if !resp.status().is_success() {
        bail!("HTTP status {}", resp.status());
    }
    let release: GhRelease = resp.json()?;
    let latest = match release.tag_name.strip_prefix(TAG_PREFIX) {
        Some(v) => v,
        None => bail!("unexpected release tag: {}", release.tag_name),
    };
    if !is_newer(latest, POLIDESK_VERSION) {
        return Ok(None);
    }
    let asset = match release
        .assets
        .iter()
        .find(|a| a.name.ends_with("-x86_64.exe"))
    {
        Some(a) => a,
        None => bail!("release {} has no x86_64 exe asset", release.tag_name),
    };
    if !asset.browser_download_url.starts_with(DOWNLOAD_URL_PREFIX) {
        bail!("unexpected asset url: {}", asset.browser_download_url);
    }
    let sha256 = asset
        .digest
        .as_deref()
        .and_then(|d| d.strip_prefix("sha256:"))
        .unwrap_or("")
        .to_owned();
    Ok(Some(UpdateInfo {
        version: latest.to_owned(),
        url: asset.browser_download_url.clone(),
        size: asset.size,
        sha256,
    }))
}

pub fn update_me() {
    let info = match UPDATE_INFO.lock().unwrap().clone() {
        Some(info) => info,
        None => {
            push_status("error", "Nenhuma atualização disponível.");
            return;
        }
    };
    {
        let mut updating = UPDATING.lock().unwrap();
        if *updating {
            return;
        }
        *updating = true;
    }
    std::thread::spawn(move || {
        push_status("downloading", "");
        match do_update(&info) {
            // O processo será encerrado pelo próprio update; este status cobre
            // o intervalo até lá.
            Ok(()) => push_status("launched", ""),
            Err(e) => {
                log::error!("PoliDesk update failed: {}", e);
                push_status("error", &e.to_string());
            }
        }
        *UPDATING.lock().unwrap() = false;
    });
}

#[cfg(target_os = "windows")]
fn do_update(info: &UpdateInfo) -> ResultType<()> {
    use sha2::{Digest, Sha256};
    use std::io::Write;

    let client = crate::hbbs_http::create_http_client_with_url_strict(&info.url)?;
    let resp = client
        .get(&info.url)
        .header("User-Agent", "PoliDesk")
        .timeout(DOWNLOAD_TIMEOUT)
        .send()?;
    if !resp.status().is_success() {
        bail!("HTTP status {}", resp.status());
    }
    let bytes = resp.bytes()?;
    if bytes.len() as u64 > MAX_EXE_BYTES {
        bail!("downloaded file is too large: {} bytes", bytes.len());
    }
    if info.size > 0 && bytes.len() as u64 != info.size {
        bail!(
            "downloaded size mismatch: expected {}, got {}",
            info.size,
            bytes.len()
        );
    }
    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    let sha256 = hasher
        .finalize()
        .iter()
        .map(|b| format!("{:02x}", b))
        .collect::<String>();
    if !info.sha256.is_empty() && !sha256.eq_ignore_ascii_case(&info.sha256) {
        bail!(
            "sha256 mismatch: expected {}, got {}",
            info.sha256,
            sha256
        );
    }
    let path = std::env::temp_dir().join(format!("polidesk-update-{}.exe", info.version));
    {
        let mut f = std::fs::File::create(&path)?;
        f.write_all(&bytes)?;
    }
    let path_str = match path.to_str() {
        Some(p) => p.to_owned(),
        None => bail!("invalid temp path"),
    };
    let res = crate::platform::update_to_verified(&path_str, &sha256, bytes.len() as u64);
    std::fs::remove_file(&path).ok();
    res
}

#[cfg(not(target_os = "windows"))]
fn do_update(_info: &UpdateInfo) -> ResultType<()> {
    bail!("update is only supported on Windows");
}

#[cfg(test)]
mod tests {
    use super::is_newer;

    #[test]
    fn test_is_newer() {
        assert!(is_newer("1.5.3.2", "1.5.3.1"));
        assert!(is_newer("1.5.4", "1.5.3.9"));
        assert!(is_newer("2.0.0", "1.5.3.1"));
        assert!(!is_newer("1.5.3.1", "1.5.3.1"));
        assert!(!is_newer("1.5.3", "1.5.3.1"));
        assert!(!is_newer("1.5.2.9", "1.5.3"));
    }
}
