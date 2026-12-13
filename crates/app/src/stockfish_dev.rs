//! The newest Stockfish development build, looked up on GitHub at download time.
//!
//! Stockfish publishes a prerelease after every change to its master branch, with the same
//! assets as the release in the bundled catalog. Those builds cannot be pinned, so the entry
//! is built from the release's own metadata and each archive is checked against the SHA-256
//! digest GitHub reports for it.

use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use std::{io::Read, time::Duration};

use crate::engine_catalog::{Catalog, Entry};

const RELEASES: &str =
    "https://api.github.com/repos/official-stockfish/Stockfish/releases?per_page=20";
const REPOSITORY: &str = "https://github.com/official-stockfish/Stockfish";
const DOWNLOADS: &str = "https://github.com/official-stockfish/Stockfish/releases/download/";
const TAG_PREFIX: &str = "stockfish-dev-";
/// The catalog id the development builds install under, apart from the release.
pub const ID: &str = "stockfish-dev";

/// GitHub release metadata, as much of it as picking a build needs.
#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}

/// One downloadable file of a release, with the digest GitHub computed for it.
#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    digest: Option<String>,
}

/// The bundled Stockfish release, whose settings and platforms the development build shares.
pub fn release_entry() -> Result<Entry> {
    Catalog::bundled()?
        .engines
        .into_iter()
        .find(|entry| entry.id == "stockfish")
        .context("The engine catalog has no Stockfish")
}

/// Asks GitHub for the newest development build and returns it as a catalog entry.
/// Runs on a background thread: it waits on the network.
pub fn latest() -> Result<Entry> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true)
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_global(Some(Duration::from_secs(60)))
        .build()
        .into();
    let limit = 8 * 1024 * 1024;
    let mut response = agent
        .get(RELEASES)
        .header("User-Agent", concat!("Fast/", env!("CARGO_PKG_VERSION")))
        .header("Accept", "application/vnd.github+json")
        .call()
        .context("Looking up Stockfish prereleases")?;
    let mut bytes = Vec::new();
    response
        .body_mut()
        .as_reader()
        .take(limit + 1)
        .read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= limit,
        "Release list exceeds size limit"
    );
    let releases: Vec<Release> = serde_json::from_slice(&bytes)?;
    entry_from(&release_entry()?, &releases)
}

/// Builds the entry for the first published development build in `releases`, newest first.
fn entry_from(release: &Entry, releases: &[Release]) -> Result<Entry> {
    let dev = releases
        .iter()
        .find(|r| r.prerelease && !r.draft && r.tag_name.starts_with(TAG_PREFIX))
        .context("Stockfish has no published prerelease")?;
    let tag = &dev.tag_name;
    let mut entry = release.clone();
    entry.id = ID.to_owned();
    // "stockfish-dev-20261213-24e2040f" becomes "dev-20261213-24e2040f", as the engine
    // names itself.
    entry.version = tag.trim_start_matches("stockfish-").to_owned();
    entry.name = "Stockfish".to_owned();
    entry.source_url = format!("{REPOSITORY}/tree/{tag}");
    entry.license_url =
        format!("https://raw.githubusercontent.com/official-stockfish/Stockfish/{tag}/Copying.txt");
    entry.downloads.retain_mut(|download| {
        let name = download.url.rsplit('/').next().unwrap_or_default();
        let Some(asset) = dev.assets.iter().find(|asset| asset.name == name) else {
            return false;
        };
        let Some(sha256) = asset
            .digest
            .as_deref()
            .and_then(|digest| digest.strip_prefix("sha256:"))
        else {
            return false;
        };
        if asset.browser_download_url != format!("{DOWNLOADS}{tag}/{name}") {
            return false;
        }
        download.url = asset.browser_download_url.clone();
        download.sha256 = sha256.to_owned();
        true
    });
    ensure!(
        !entry.downloads.is_empty(),
        "The newest Stockfish prerelease has no verifiable builds"
    );
    // The same checks as the bundled catalog: safe version token, HTTPS, valid digests.
    let checked = Catalog::parse(&serde_json::to_string(&Catalog {
        schema_version: 1,
        engines: vec![entry],
    })?)?;
    Ok(checked.engines.into_iter().next().expect("one engine"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asset(tag: &str, name: &str, digest: Option<&str>) -> Asset {
        Asset {
            name: name.to_owned(),
            browser_download_url: format!("{DOWNLOADS}{tag}/{name}"),
            digest: digest.map(str::to_owned),
        }
    }

    #[test]
    fn newest_prerelease_becomes_a_verified_entry() {
        let release = release_entry().unwrap();
        let tag = "stockfish-dev-20261213-24e2040f";
        let names: Vec<String> = release
            .downloads
            .iter()
            .map(|d| d.url.rsplit('/').next().unwrap().to_owned())
            .collect();
        let digest = format!("sha256:{}", "a".repeat(64));
        let releases = vec![
            Release {
                tag_name: "sf_19".into(),
                draft: false,
                prerelease: false,
                assets: Vec::new(),
            },
            Release {
                tag_name: tag.into(),
                draft: false,
                prerelease: true,
                assets: names
                    .iter()
                    .enumerate()
                    // The first build has no digest, so it cannot be offered.
                    .map(|(i, name)| asset(tag, name, (i > 0).then_some(digest.as_str())))
                    .collect(),
            },
        ];
        let entry = entry_from(&release, &releases).unwrap();
        assert_eq!(entry.id, ID);
        assert_eq!(entry.version, "dev-20261213-24e2040f");
        assert_eq!(entry.downloads.len(), release.downloads.len() - 1);
        assert!(entry.downloads.iter().all(
            |d| d.sha256 == "a".repeat(64) && d.url.starts_with(&format!("{DOWNLOADS}{tag}/"))
        ));
        assert!(entry.license_url.contains(tag));
    }

    #[test]
    fn foreign_urls_and_missing_prereleases_are_refused() {
        let release = release_entry().unwrap();
        let tag = "stockfish-dev-20261213-24e2040f";
        let name = release.downloads[0].url.rsplit('/').next().unwrap();
        let mut moved = asset(tag, name, Some(&format!("sha256:{}", "b".repeat(64))));
        moved.browser_download_url = format!("https://example.com/{name}");
        let releases = vec![Release {
            tag_name: tag.into(),
            draft: false,
            prerelease: true,
            assets: vec![moved],
        }];
        assert!(entry_from(&release, &releases).is_err());
        assert!(entry_from(&release, &[]).is_err());
    }

    /// Resolves and installs the real newest prerelease from GitHub.
    #[test]
    #[ignore = "downloads the newest Stockfish prerelease"]
    fn the_published_prerelease_installs() {
        let entry = latest().unwrap();
        println!("{} {}", entry.version, entry.native_download().unwrap().url);
        let data = tempfile::tempdir().unwrap();
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let program = crate::engine_catalog::install(&entry, data.path(), cancel, |_| {}).unwrap();
        assert!(program.is_file());
    }
}
