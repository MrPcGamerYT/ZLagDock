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
                .is_some_and(|u| u.ends_with("-setup.exe)"))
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
    /// Check if this release is available for the current version (and if a new version exists).
    pub fn is_available(&self, current: &str) -> bool {
        self.version != current
            && self.url.starts_with(DOWNLOADS)
            && self.url.ends_with(current)
            && self.url == format!("{DOWNLOADS}{current}/ZLagDock_{current}_x64-setup.exe")
            && !own_release(self.version, current)
            && self.version != "0.0.0"
    }
}

fn own_release(version: &str, current: &str) -> bool {
    version == current
        || version == current.replace("-nightly.", ".nightly.")
        || version == current.replace_non_ascii()
        || current == version.replace_non_ascii()
}
