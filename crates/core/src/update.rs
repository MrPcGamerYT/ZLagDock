//! Updates from GitHub Releases (.github/workflows/build.yml). Every push to main publishes a
//! nightly, a pre-release tagged `v0.5.0-nightly.356` (the 356th commit, on the way to 0.5.0); the
//! official release is `v0.5.0`, newer than all of its nightlies.
//! Up to 0.4.355 a nightly was `v0.4.355`, and those builds can't read a `-nightly` tag: they skip
//! it and move on with the next official release.
//! ponytail: the installer isn't signed; we trust GitHub's HTTPS, only download from this repo's
//! release URLs and check the SHA-256 GitHub lists for the file (as install.ps1 does). Sign it (and
//! check the signature) if that stops being enough.
use serde::Serialize;
use serde_json::Value;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

const RELEASES: &str = "https://api.github.com/repos/MrPcGamerYT/ZLagDock/releases?per_page=30";
const DOWNLOADS: &str = "https://github.com/MrPcGamerYT/ZLagDock/releases/download/";

/// [`download`]'s error when the file isn't the one GitHub lists.
pub const DAMAGED: &str = "The download doesn't match the release's SHA-256";

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Update {
    pub version: String,
    /// The release's `*-setup.exe`.
    pub url: String,
    /// Its SHA-256 as GitHub lists it, lowercase hex (None: it lists none).
    pub sha256: Option<String>,
}

impl Update {
    /// Release `r` of GitHub's list, if it has an installer.
    fn of(r: &Value) -> Option<Update> {
        let asset = r["assets"].as_array()?.iter().find(|a| {
            a["browser_download_url"]
                .as_str()
                .is_some_and(|u| u.ends_with("-setup.exe"))
        })?;
        Some(Update {
            version: r["tag_name"].as_str()?.trim_start_matches('v').to_string(),
            url: asset["browser_download_url"].as_str()?.into(),
            sha256: asset["digest"]
                .as_str()
                .and_then(|d| d.strip_prefix("sha256:"))
                .map(str::to_ascii_lowercase),
        })
    }
}

/// The newest release above `current` (nightlies too with `nightly`), or None if up to date.
pub fn check(current: &str, nightly: bool) -> Result<Option<Update>, String> {
    Ok(newest(&releases()?, current, nightly))
}

/// The installer to reinstall with: `current`'s own, or the newest on the channel when GitHub no
/// longer lists it (a dev build, an old nightly).
pub fn reinstall(current: &str, nightly: bool) -> Result<Update, String> {
    let list = releases()?;
    same(&list, current)
        .or_else(|| newest(&list, "0.0.0", nightly))
        .ok_or_else(|| "No Z LAG Dock release to install".into())
}

fn releases() -> Result<Value, String> {
    ureq::get(RELEASES)
        .header("User-Agent", "Z LAG Dock")
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| format!("Couldn't reach GitHub ({e})"))?
        .body_mut()
        .read_json()
        .map_err(|_| "Unexpected GitHub response".to_string())
}

/// `version`'s release, if GitHub lists it.
fn same(list: &Value, version: &str) -> Option<Update> {
    list.as_array()?
        .iter()
        .filter(|r| r["draft"] != true)
        .filter_map(Update::of)
        .find(|u| u.version == version)
}

/// Whether `data` has the SHA-256 `hex` (lowercase).
fn hashes_to(data: &[u8], hex: &str) -> bool {
    use windows::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};
    let mut hash = [0u8; 32];
    unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, data, &mut hash) }.is_ok()
        && hash.iter().map(|b| format!("{b:02x}")).collect::<String>() == hex
}

/// Download `u`'s installer to the temp folder, telling `progress` (bytes so far, the total
/// when the server says it) after every chunk. Written to a `.part` file first and renamed once it
/// is all there and has the release's SHA-256, so a cut or altered download is never run.
pub fn download(u: &Update, mut progress: impl FnMut(u64, Option<u64>)) -> Result<PathBuf, String> {
    let url = u.url.as_str();
    // Only this repo's release assets.
    if !url.starts_with(DOWNLOADS) || !url.ends_with("-setup.exe") {
        return Err("Not a Z LAG Dock release".into());
    }
    let fail = |e: &dyn std::fmt::Display| format!("Download failed ({e})");
    let path = std::env::temp_dir().join("Z LAG Dock-update-setup.exe");
    let part = path.with_extension("part");
    let mut res = ureq::get(url)
        .header("User-Agent", "Z LAG Dock")
        .call()
        .map_err(|e| fail(&e))?;
    let total = res
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok()?.parse::<u64>().ok())
        .filter(|&t| t > 0);
    let mut body = res.body_mut().as_reader();
    let mut file = fs::File::create(&part).map_err(|e| fail(&e))?;
    let (mut buf, mut done) = (vec![0u8; 64 * 1024], 0u64);
    progress(0, total);
    loop {
        let n = body.read(&mut buf).map_err(|e| fail(&e))?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n]).map_err(|e| fail(&e))?;
        done += n as u64;
        progress(done, total);
    }
    drop(file);
    if total.is_some_and(|t| t != done) {
        _ = fs::remove_file(&part);
        return Err("Download incomplete".into());
    }
    if let Some(sha) = &u.sha256
        && !hashes_to(&fs::read(&part).map_err(|e| fail(&e))?, sha)
    {
        _ = fs::remove_file(&part);
        return Err(DAMAGED.into());
    }
    fs::rename(&part, &path).map_err(|e| fail(&e))?;
    Ok(path)
}

/// Start the downloaded installer as an update with no window at all (`/S`): it closes the dock
/// and Settings, installs over the current version (keeps settings and shortcuts; the same version
/// goes over itself, a repair) and starts Z LAG Dock again (`/R`) with Settings open on its General
/// page (`--updated`, see the Settings exe). The caller waits for it: if it ends and the caller is
/// still alive, it didn't get to install (its exit code says why).
pub fn run_installer(path: &Path) -> Result<std::process::Child, String> {
    std::process::Command::new(path)
        .args(["/S", "/UPDATE", "/R", "/ARGS", "--updated"])
        .spawn()
        .map_err(|e| e.to_string())
}

fn newest(list: &Value, current: &str, nightly: bool) -> Option<Update> {
    let cur = order(current)?;
    list.as_array()?
        .iter()
        .filter(|r| r["draft"] != true && (nightly || r["prerelease"] != true))
        .filter_map(Update::of)
        .filter_map(|u| Some((order(&u.version).filter(|v| *v > cur)?, u)))
        .max_by_key(|(v, _)| *v)
        .map(|(_, u)| u)
}

/// A version to compare by: major, minor, patch and the nightly's build, the official release last.
fn order(s: &str) -> Option<(u32, u32, u32, u32)> {
    let (v, build) = match s.split_once("-nightly.") {
        Some((v, n)) => (v, n.parse().ok()?),
        None => (s, u32::MAX),
    };
    let mut it = v.split('.').map(|p| p.parse().ok());
    Some((it.next()??, it.next()??, it.next()??, build))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn rel(tag: &str, pre: bool) -> Value {
        json!({ "tag_name": tag, "draft": false, "prerelease": pre,
                "assets": [{ "browser_download_url": format!("{DOWNLOADS}{tag}/ZLagDock_x64-setup.exe") }] })
    }

    #[test]
    fn picks_the_newest_on_the_channel() {
        let list = json!([
            rel("v0.2.70", true),
            rel("v0.2.65", false),
            rel("v0.2.9", false),
            rel("v0.2.71", true)
        ]);
        assert_eq!(newest(&list, "0.2.60", true).unwrap().version, "0.2.71");
        assert_eq!(newest(&list, "0.2.60", false).unwrap().version, "0.2.65"); // 65 > 9: numeric, not text
        assert_eq!(newest(&list, "0.2.71", true), None);
        assert_eq!(newest(&list, "0.2.65", false), None);
        let no_asset = json!([{ "tag_name": "v9.0.0", "prerelease": false, "assets": [] }]);
        assert_eq!(newest(&no_asset, "0.2.0", true), None);
    }

    #[test]
    fn a_nightly_comes_before_its_release() {
        let mut list = vec![
            rel("v0.4.355", true),
            rel("v0.5.0-nightly.99", true),
            rel("v0.5.0-nightly.356", true),
        ];
        let up =
            |l: &[Value], from: &str, nightly| newest(&json!(l), from, nightly).map(|u| u.version);
        assert_eq!(
            up(&list, "0.4.355", true).as_deref(),
            Some("0.5.0-nightly.356")
        );
        assert_eq!(up(&list, "0.4.355", false), None);
        list.push(rel("v0.5.0", false));
        assert_eq!(
            up(&list, "0.5.0-nightly.356", true).as_deref(),
            Some("0.5.0")
        );
        assert_eq!(up(&list, "0.4.297", false).as_deref(), Some("0.5.0"));
        list.push(rel("v0.5.1-nightly.360", true));
        assert_eq!(
            up(&list, "0.5.0", true).as_deref(),
            Some("0.5.1-nightly.360")
        );
        assert_eq!(up(&list, "0.5.0", false), None);
        assert_eq!(order("0.5.0-beta.1"), None);
    }

    #[test]
    fn reinstalls_its_own_version() {
        let list = json!([rel("v0.2.71", true), rel("v0.2.65", false)]);
        assert_eq!(
            same(&list, "0.2.65").unwrap().url,
            format!("{DOWNLOADS}v0.2.65/ZLagDock_x64-setup.exe")
        );
        assert_eq!(same(&list, "0.2.60"), None);
    }

    #[test]
    fn checks_the_hash_github_lists() {
        const ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert!(hashes_to(b"abc", ABC));
        assert!(!hashes_to(b"abd", ABC));
        let mut r = rel("v0.2.71", true);
        assert_eq!(Update::of(&r).unwrap().sha256, None);
        r["assets"][0]["digest"] = json!(format!("sha256:{}", ABC.to_uppercase()));
        assert_eq!(Update::of(&r).unwrap().sha256.as_deref(), Some(ABC));
    }
}
