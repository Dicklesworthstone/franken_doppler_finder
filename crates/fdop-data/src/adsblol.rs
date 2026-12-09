//! adsb.lol `globe_history_{year}` release discovery.
//!
//! One release per UTC day and feed, tagged `v{YYYY.MM.DD}-planes-readsb-{feed}-{N}`
//! (verified for 2023-2026; some days are missing). Large releases are split into
//! `.tar.aa`, `.tar.ab`, ... parts that concatenate into one tar stream.

use crate::DataError;
use fdop_http::Net;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Feed {
    /// Main readsb feed (ADS-B + MLAT + TIS-B as received by adsb.lol).
    Prod,
    /// MLAT-only positions (adds Mode-S aircraft without ADS-B out).
    Mlatonly,
    /// Parallel staging instance; used only when a day's prod release is missing.
    Staging,
}

impl Feed {
    /// Word used in release tags.
    pub fn tag_word(self) -> &'static str {
        match self {
            Self::Prod => "prod",
            Self::Mlatonly => "mlatonly",
            Self::Staging => "staging",
        }
    }
    /// Short label stored in `FlightLeg::source`.
    pub fn label(self) -> &'static str {
        match self {
            Self::Prod => "prod",
            Self::Mlatonly => "mlat",
            Self::Staging => "staging",
        }
    }
    /// Preference when the same instant appears in several feeds (lower wins).
    pub fn rank(self) -> u8 {
        match self {
            Self::Prod => 0,
            Self::Staging => 1,
            Self::Mlatonly => 2,
        }
    }
    pub fn from_label(s: &str) -> Option<Self> {
        match s {
            "prod" => Some(Self::Prod),
            "mlat" | "mlatonly" => Some(Self::Mlatonly),
            "staging" => Some(Self::Staging),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AssetPart {
    pub name: String,
    pub url: String,
    pub size: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DayRelease {
    pub feed: Feed,
    pub repo: String,
    pub tag: String,
    /// Ordered parts; concatenated they form one tar stream.
    pub parts: Vec<AssetPart>,
}

impl DayRelease {
    pub fn total_bytes(&self) -> u64 {
        self.parts.iter().map(|p| p.size).sum()
    }
    pub fn urls(&self) -> Vec<String> {
        self.parts.iter().map(|p| p.url.clone()).collect()
    }
}

pub fn repo_for_year(y: i64) -> String {
    format!("adsblol/globe_history_{y}")
}

/// December 31 archives have been published in the following year's repository.
pub(crate) fn release_repos((year, month, day): (i64, u32, u32)) -> impl Iterator<Item = String> {
    let rollover = (month == 12 && day == 31).then(|| year.checked_add(1)).flatten();
    rollover.into_iter().chain(std::iter::once(year)).map(repo_for_year)
}

pub fn tag_for(y: i64, m: u32, d: u32, feed: Feed, n: u32) -> String {
    format!(
        "v{y:04}.{m:02}.{d:02}-planes-readsb-{}-{n}",
        feed.tag_word()
    )
}

fn api_headers() -> Vec<(String, String)> {
    let mut h = vec![
        (
            "Accept".to_string(),
            "application/vnd.github+json".to_string(),
        ),
        ("X-GitHub-Api-Version".to_string(), "2022-11-28".to_string()),
    ];
    if let Ok(tok) = std::env::var("GITHUB_TOKEN") {
        let tok = tok.trim().to_string();
        if !tok.is_empty() {
            h.push(("Authorization".to_string(), format!("Bearer {tok}")));
        }
    }
    h
}

/// A release is either one tar or the consecutive split pieces of that same tar.
/// A final missing piece is detected by the tar terminator when the stream is ingested.
pub(crate) fn valid_archive_parts(tag: &str, parts: &[AssetPart]) -> bool {
    if parts.is_empty()
        || parts.len() > 26 * 26
        || parts.iter().any(|p| p.size == 0 || p.url.is_empty())
    {
        return false;
    }
    let stem = format!("{tag}.tar");
    if parts.len() == 1 && parts[0].name == stem {
        return true;
    }
    parts.iter().enumerate().all(|(i, p)| {
        p.name
            == format!(
                "{stem}.{}{}",
                char::from(b'a' + (i / 26) as u8),
                char::from(b'a' + (i % 26) as u8)
            )
    })
}

/// Parse a usable uploaded tar asset set, ignoring sidecars and unrelated files.
/// Split parts must start at .aa with no gaps or duplicates; an incomplete upload
/// or a mixture of the full tar and split pieces is not a usable release.
pub fn parse_release_json(v: &serde_json::Value, feed: Feed, repo: &str) -> Option<DayRelease> {
    let tag = v.get("tag_name")?.as_str()?.to_string();
    let stem = format!("{tag}.tar");
    let prefix = format!("{stem}.");
    let mut parts = Vec::new();
    for asset in v.get("assets")?.as_array()? {
        let Some(name) = asset.get("name").and_then(|n| n.as_str()) else {
            continue;
        };
        let split = name.strip_prefix(&prefix).is_some_and(|suffix| {
            suffix.len() == 2 && suffix.bytes().all(|b| b.is_ascii_lowercase())
        });
        if name != stem && !split {
            continue;
        }
        if asset.get("state").is_some_and(|s| s.as_str() != Some("uploaded")) {
            return None;
        }
        parts.push(AssetPart {
            name: name.to_string(),
            url: asset.get("browser_download_url")?.as_str()?.to_string(),
            size: asset.get("size")?.as_u64()?,
        });
    }
    parts.sort_by(|a, b| a.name.cmp(&b.name));
    valid_archive_parts(&tag, &parts).then_some(DayRelease {
        feed,
        repo: repo.to_string(),
        tag,
        parts,
    })
}

/// Look up one feed's release for a UTC day, trying suffixes `-0` .. `-3`.
pub fn find_release(
    net: &Net,
    y: i64,
    m: u32,
    d: u32,
    feed: Feed,
) -> Result<Option<DayRelease>, DataError> {
    let hdrs = api_headers();
    let refs: Vec<(&str, &str)> = hdrs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    lookup_release_tags(y, m, d, feed, |url| match net.get(url, &refs) {
        Ok(r) => r
            .json()
            .map(Some)
            .map_err(|e| DataError(format!("{url}: {e}"))),
        Err(e) if e.status == Some(404) => Ok(None),
        Err(e) if e.status == Some(403) || e.status == Some(429) => Err(DataError(format!(
            "GitHub API refused {url} ({e}); unauthenticated calls are limited to 60/hour, set GITHUB_TOKEN"
        ))),
        Err(e) => Err(e.into()),
    })
}

fn lookup_release_tags(
    y: i64,
    m: u32,
    d: u32,
    feed: Feed,
    mut get: impl FnMut(&str) -> Result<Option<serde_json::Value>, DataError>,
) -> Result<Option<DayRelease>, DataError> {
    let mut unusable = Vec::new();
    for repo in release_repos((y, m, d)) {
        for n in 0..4 {
            let tag = tag_for(y, m, d, feed, n);
            let url = format!("https://api.github.com/repos/{repo}/releases/tags/{tag}");
            let Some(json) = get(&url)? else { continue };
            if let Some(release) = parse_release_json(&json, feed, &repo)
                && release.tag == tag
            {
                return Ok(Some(release));
            }
            // Try other revisions and the alternate repository before declaring an upload unusable.
            unusable.push(format!("{repo}/{tag}"));
        }
    }
    if unusable.is_empty() {
        Ok(None)
    } else {
        Err(DataError(format!(
            "no usable ADS-B archive for published release tag(s) {}: expected a matching tag and complete uploaded tar assets",
            unusable.join(", ")
        )))
    }
}

/// An available main release, optionally with failed preferred/MLAT lookups.
/// Outages must never certify that the preferred or optional feed is absent.
#[derive(Debug)]
pub(crate) struct ReleaseDiscovery {
    pub releases: Vec<DayRelease>,
    pub prod_error: Option<DataError>,
    pub mlat_error: Option<DataError>,
}

impl ReleaseDiscovery {
    fn strict(self) -> Result<Vec<DayRelease>, DataError> {
        match self.prod_error.or(self.mlat_error) {
            Some(error) => Err(error),
            None => Ok(self.releases),
        }
    }
}

fn discover_day_releases(
    mut lookup: impl FnMut(Feed) -> Result<Option<DayRelease>, DataError>,
    include_mlat: bool,
    recover_prod: bool,
) -> Result<ReleaseDiscovery, DataError> {
    let mut out = Vec::new();
    let mut prod_error = None;
    match lookup(Feed::Prod) {
        Ok(Some(r)) => out.push(r),
        Ok(None) => {
            if let Some(r) = lookup(Feed::Staging)? {
                out.push(r);
            }
        }
        Err(error) if recover_prod => match lookup(Feed::Staging) {
            Ok(Some(r)) => {
                out.push(r);
                prod_error = Some(error);
            }
            Ok(None) => {
                return Err(DataError(format!(
                    "{error}; no staging release available after the prod lookup failed"
                )));
            }
            Err(staging_error) => {
                return Err(DataError(format!(
                    "{error}; staging release lookup also failed: {staging_error}"
                )));
            }
        },
        Err(error) => return Err(error),
    }
    let mut mlat_error = None;
    if include_mlat {
        match lookup(Feed::Mlatonly) {
            Ok(Some(r)) => out.push(r),
            Ok(None) => {}
            Err(error) if !out.is_empty() => mlat_error = Some(error),
            Err(error) => return Err(error),
        }
    }
    Ok(ReleaseDiscovery {
        releases: out,
        prod_error,
        mlat_error,
    })
}

/// Prod and MLAT-only releases for a UTC day. Staging is looked up only when prod is missing.
/// This public full-discovery API remains strict when either requested lookup fails.
pub fn find_day_releases(net: &Net, y: i64, m: u32, d: u32) -> Result<Vec<DayRelease>, DataError> {
    discover_day_releases(|feed| find_release(net, y, m, d, feed), true, false)?.strict()
}

/// True when a listing has everything a day can have (prod and mlatonly).
pub fn releases_complete(v: &[DayRelease]) -> bool {
    v.iter().any(|r| r.feed == Feed::Prod) && v.iter().any(|r| r.feed == Feed::Mlatonly)
}

/// True when the UTC day ended more than [`crate::fetch::PUBLISH_LAG_S`] ago: whatever releases
/// it has now are all it will ever have.
pub fn day_settled(y: i64, m: u32, d: u32) -> bool {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|t| t.as_secs_f64())
        .unwrap_or(f64::NEG_INFINITY);
    day_settled_at(y, m, d, now)
}

fn day_settled_at(y: i64, m: u32, d: u32, checked_at: f64) -> bool {
    let end = (fdop_types::time::days_from_civil(y, m, d) + 1) as f64 * 86_400.0;
    end + crate::fetch::PUBLISH_LAG_S < checked_at
}

/// [`find_day_releases`] with a JSON cache at `<dir>/releases.json`. Only non-empty results are
/// cached. Every listing fetched before the day [settled](day_settled), and every split-archive
/// listing regardless of age, is re-checked: missing feeds or final split assets may have been
/// published since that lookup. `offline` never touches the network and uses valid cached sets.
pub fn find_day_releases_cached(
    net: Option<&Net>,
    y: i64,
    m: u32,
    d: u32,
    dir: &Path,
    offline: bool,
) -> Result<Vec<DayRelease>, DataError> {
    let path = dir.join("releases.json");
    let cached = read_listing_for_request(&path, (y, m, d), (!offline).then_some(true));
    if let Some(releases) = cached {
        return Ok(releases);
    }
    if offline {
        return Ok(Vec::new());
    }
    let owned;
    let net = match net {
        Some(n) => n,
        None => {
            owned = Net::new()?;
            &owned
        }
    };
    let settled = day_settled(y, m, d);
    let rels = find_day_releases(net, y, m, d)?;
    if !rels.is_empty() {
        std::fs::create_dir_all(dir)?;
        fdop_http::write_atomic(
            &path,
            &encode_checked_listing(&rels, true, settled)?,
        )?;
    }
    Ok(rels)
}

// Keep the existing array of release objects readable by older builds and raw recovery.
// Missing fields identify older listings whose negative lookups might include broken uploads.
#[derive(Serialize, Deserialize)]
struct ListingEntry<T> {
    #[serde(flatten)]
    release: T,
    checked_mlat: Option<bool>, // Some(false) certifies only the main-feed lookup.
    /// The day was past its publication window before this lookup began.
    checked_after_settlement: Option<bool>,
    /// Older lookups could certify a missing feed after searching only the calendar-year repo.
    checked_rollover_repos: Option<bool>,
}

fn encode_checked_listing(
    releases: &[DayRelease],
    include_mlat: bool,
    settled: bool,
) -> Result<Vec<u8>, DataError> {
    let entries: Vec<_> = releases
        .iter()
        .map(|release| ListingEntry {
            release,
            checked_mlat: Some(include_mlat),
            checked_after_settlement: Some(settled),
            checked_rollover_repos: Some(true),
        })
        .collect();
    serde_json::to_vec_pretty(&entries).map_err(|e| DataError(e.to_string()))
}

fn read_cached_listing(path: &Path, day: (i64, u32, u32)) -> Option<Vec<DayRelease>> {
    read_listing_for_request(path, day, None)
}

fn read_listing_for_request(
    path: &Path,
    day: (i64, u32, u32),
    online_include_mlat: Option<bool>,
) -> Option<Vec<DayRelease>> {
    let bytes = std::fs::read(path).ok()?;
    let entries: Vec<ListingEntry<DayRelease>> = serde_json::from_slice(&bytes).ok()?;
    if entries.is_empty() || !entries.iter().all(|entry| {
        let r = &entry.release;
        crate::fetch::release_for_day(r, day) && valid_archive_parts(&r.tag, &r.parts)
    }) {
        return None;
    }
    // Offline reads only need positive archive identities. Online, a listing lacking
    // a requested feed must prove the lookup distinguished absence from a broken upload.
    if let Some(include_mlat) = online_include_mlat {
        // Copying the listing or replacing it concurrently must never turn a provisional
        // lookup into a final one. Read the evidence from the same bytes as the releases.
        // Even after settlement a split listing can lack the last piece.
        if entries.iter().any(|entry| {
            entry.checked_after_settlement != Some(true)
                || entry.release.parts.len() != 1
                || !entry.release.parts[0].name.ends_with(".tar")
        }) {
            return None;
        }
        let has = |feed| entries.iter().any(|entry| entry.release.feed == feed);
        // An MLAT release can arrive before either main feed, even days after
        // settlement. Without a main feed the day cannot serve a fetch.
        if !has(Feed::Prod) && !has(Feed::Staging) {
            return None;
        }
        if day.1 == 12 && day.2 == 31
            && (!has(Feed::Prod) || (include_mlat && !has(Feed::Mlatonly)))
            && entries.iter().any(|entry| entry.checked_rollover_repos != Some(true))
        {
            return None;
        }
        if (!has(Feed::Prod) && entries.iter().any(|entry| entry.checked_mlat.is_none()))
            || (include_mlat && !has(Feed::Mlatonly)
                && entries.iter().any(|entry| entry.checked_mlat != Some(true)))
        {
            return None;
        }
    }
    Some(entries.into_iter().map(|entry| entry.release).collect())
}

/// Fetch/availability discovery can use a completed main lookup without MLAT. Its separate
/// cache records only main-feed evidence; an online full request always retries MLAT unless
/// the original full listing is reusable under its existing finality rules.
pub(crate) fn find_day_releases_for_fetch_cached(
    net: Option<&Net>,
    y: i64,
    m: u32,
    d: u32,
    dir: &Path,
    offline: bool,
    include_mlat: bool,
) -> Result<ReleaseDiscovery, DataError> {
    let mut owned = None;
    cached_fetch_releases(y, m, d, dir, offline, include_mlat, |feed| {
        let net = match net {
            Some(net) => net,
            None => {
                if owned.is_none() {
                    owned = Some(Net::new()?);
                }
                owned.as_ref().unwrap()
            }
        };
        find_release(net, y, m, d, feed)
    })
}

/// Look up staging after a prod lookup or advertised archive has failed. Keep this
/// alternative separate from the preferred day listing so a later run retries prod.
pub(crate) fn find_staging_release_for_fetch_cached(
    net: Option<&Net>,
    y: i64,
    m: u32,
    d: u32,
    dir: &Path,
) -> Result<Option<DayRelease>, DataError> {
    cached_staging_release(y, m, d, dir, || {
        let owned;
        let net = match net {
            Some(net) => net,
            None => {
                owned = Net::new()?;
                &owned
            }
        };
        find_release(net, y, m, d, Feed::Staging)
    })
}

fn cached_staging_release(
    y: i64,
    m: u32,
    d: u32,
    dir: &Path,
    lookup: impl FnOnce() -> Result<Option<DayRelease>, DataError>,
) -> Result<Option<DayRelease>, DataError> {
    let path = dir.join("releases-staging.json");
    let valid = |r: &DayRelease| {
        r.feed == Feed::Staging
            && crate::fetch::release_for_day(r, (y, m, d))
            && valid_archive_parts(&r.tag, &r.parts)
    };
    if let Some(mut releases) = read_listing_for_request(&path, (y, m, d), Some(false))
        && releases.len() == 1
        && valid(&releases[0])
    {
        return Ok(releases.pop());
    }
    let settled = day_settled(y, m, d);
    let Some(release) = lookup()? else {
        return Ok(None);
    };
    if !valid(&release) {
        return Err(DataError::new(
            "staging lookup returned an invalid release for the requested day",
        ));
    }
    fdop_http::write_atomic(
        &path,
        &encode_checked_listing(std::slice::from_ref(&release), false, settled)?,
    )?;
    Ok(Some(release))
}

fn cached_fetch_releases(
    y: i64,
    m: u32,
    d: u32,
    dir: &Path,
    offline: bool,
    include_mlat: bool,
    mut lookup: impl FnMut(Feed) -> Result<Option<DayRelease>, DataError>,
) -> Result<ReleaseDiscovery, DataError> {
    let full_path = dir.join("releases.json");
    let main_path = dir.join("releases-main.json");
    if let Some(mut releases) =
        read_listing_for_request(&full_path, (y, m, d), (!offline).then_some(include_mlat))
    {
        if !include_mlat {
            releases.retain(|r| r.feed != Feed::Mlatonly);
        }
        // Offline, a completed main lookup can supplement a listing containing only MLAT.
        // Existing main entries keep their priority, and this combined view is never certified.
        if offline
            && !releases.iter().any(|r| r.feed != Feed::Mlatonly)
            && let Some(main) = read_cached_listing(&main_path, (y, m, d))
            && main.iter().all(|r| r.feed != Feed::Mlatonly)
        {
            releases.splice(0..0, main);
        }
        if !releases.is_empty() || !offline {
            return Ok(ReleaseDiscovery {
                releases,
                prod_error: None,
                mlat_error: None,
            });
        }
    }
    // A main-only result cannot prove that a requested optional feed is absent online.
    if (!include_mlat || offline)
        && let Some(releases) = read_listing_for_request(&main_path, (y, m, d), (!offline).then_some(false))
        && releases.iter().all(|r| r.feed != Feed::Mlatonly)
    {
        return Ok(ReleaseDiscovery {
            releases,
            prod_error: None,
            mlat_error: None,
        });
    }
    if offline {
        return Ok(ReleaseDiscovery {
            releases: Vec::new(),
            prod_error: None,
            mlat_error: None,
        });
    }
    let settled = day_settled(y, m, d);
    let mut prod_failed = false;
    let found = discover_day_releases(
        |feed| {
            if feed == Feed::Staging && prod_failed {
                // An outage is not proof that prod is absent. Validate and cache only
                // this alternative, reusing it when the requested day preflight and
                // fetch repeat discovery. Never advance the full/main listing.
                return cached_staging_release(y, m, d, dir, || lookup(feed));
            }
            let result = lookup(feed);
            if feed == Feed::Prod {
                prod_failed = result.is_err();
            }
            result
        },
        include_mlat,
        true,
    )?;
    if found.prod_error.is_none() && !found.releases.is_empty() {
        let checked_mlat = include_mlat && found.mlat_error.is_none();
        let path = if checked_mlat {
            &full_path
        } else {
            &main_path
        };
        std::fs::create_dir_all(dir)?;
        fdop_http::write_atomic(
            path,
            &encode_checked_listing(&found.releases, checked_mlat, settled)?,
        )?;
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cached_release(feed: Feed) -> DayRelease {
        DayRelease {
            feed,
            repo: repo_for_year(2026),
            tag: tag_for(2026, 9, 8, feed, 0),
            parts: vec![AssetPart {
                name: format!("{}.tar", tag_for(2026, 9, 8, feed, 0)),
                url: format!("https://example.invalid/{}.tar", feed.tag_word()),
                size: 1024,
            }],
        }
    }

    fn cache_dir(label: &str) -> std::path::PathBuf {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "fdop-release-cache-{label}-{}-{nonce}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_listing(path: &Path, releases: &[DayRelease], checked_at: f64) {
        std::fs::write(
            path,
            encode_checked_listing(releases, true, day_settled_at(2026, 9, 8, checked_at)).unwrap(),
        )
        .unwrap();
        std::fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs_f64(checked_at))
            .unwrap();
    }

    #[test]
    fn misplaced_release_listings_refresh_before_selecting_archive_data() {
        let settled = fdop_types::time::unix_from_utc(2026, 9, 11, 1, 0, 0.0);
        for main in [Feed::Prod, Feed::Staging] {
            for include_mlat in [false, true] {
                for problem in ["day", "year", "feed", "mixed-day"] {
                    let dir = cache_dir(&format!("misplaced-{main:?}-{include_mlat}-{problem}"));
                    let path = dir.join(if include_mlat {
                        "releases.json"
                    } else {
                        "releases-main.json"
                    });
                    let main_release = cached_release(main);
                    let mut wrong = main_release.clone();
                    match problem {
                        "day" | "mixed-day" => {
                            wrong.tag = tag_for(2026, 9, 7, main, 0);
                            wrong.parts[0].name = format!("{}.tar", wrong.tag);
                        }
                        "year" => wrong.repo = repo_for_year(2025),
                        "feed" => wrong.feed = Feed::Mlatonly,
                        _ => unreachable!(),
                    }
                    let mut misplaced = vec![wrong];
                    if problem == "mixed-day" {
                        misplaced.push(cached_release(Feed::Mlatonly));
                    }
                    assert!(
                        misplaced
                            .iter()
                            .all(|r| valid_archive_parts(&r.tag, &r.parts))
                    );
                    write_listing(&path, &misplaced, settled);
                    let original = std::fs::read(&path).unwrap();
                    assert!(read_listing_for_request(&path, (2026, 9, 8), Some(include_mlat)).is_none());
                    // Offline cache rejection cannot start a lookup or replace bytes.
                    let offline =
                        cached_fetch_releases(2026, 9, 8, &dir, true, include_mlat, |_| {
                            panic!("offline discovery opened the network")
                        })
                        .unwrap();
                    assert!(offline.releases.is_empty());
                    assert!(
                        find_day_releases_cached(None, 2026, 9, 8, &dir, true)
                            .unwrap()
                            .is_empty()
                    );
                    assert_eq!(std::fs::read(&path).unwrap(), original);

                    let mut calls = Vec::new();
                    let found =
                        cached_fetch_releases(2026, 9, 8, &dir, false, include_mlat, |feed| {
                            calls.push(feed);
                            Ok((feed == main || feed == Feed::Mlatonly)
                                .then(|| cached_release(feed)))
                        })
                        .unwrap();
                    let mut expected = vec![main_release];
                    let mut expected_calls = if main == Feed::Prod {
                        vec![Feed::Prod]
                    } else {
                        vec![Feed::Prod, Feed::Staging]
                    };
                    if include_mlat {
                        expected.push(cached_release(Feed::Mlatonly));
                        expected_calls.push(Feed::Mlatonly);
                    }
                    assert_eq!(calls, expected_calls);
                    assert_eq!(found.releases, expected);
                    assert_eq!(read_cached_listing(&path, (2026, 9, 8)).unwrap(), expected);
                }
            }
        }
    }

    #[test]
    fn misplaced_full_listing_leaves_the_valid_main_cache_usable_offline() {
        let settled = fdop_types::time::unix_from_utc(2026, 9, 11, 1, 0, 0.0);
        for main in [Feed::Prod, Feed::Staging] {
            let dir = cache_dir(&format!("misplaced-full-{main:?}"));
            let full_path = dir.join("releases.json");
            let main_path = dir.join("releases-main.json");
            let valid = cached_release(main);
            let mut misplaced = cached_release(Feed::Mlatonly);
            misplaced.tag = tag_for(2026, 9, 7, Feed::Mlatonly, 0);
            misplaced.parts[0].name = format!("{}.tar", misplaced.tag);
            write_listing(&full_path, &[misplaced], settled);
            write_listing(&main_path, std::slice::from_ref(&valid), settled);
            let before = [&full_path, &main_path].map(|path| std::fs::read(path).unwrap());
            let got = cached_fetch_releases(2026, 9, 8, &dir, true, true, |_| {
                panic!("offline discovery opened the network")
            })
            .unwrap();
            assert_eq!(got.releases, [valid]);
            assert_eq!(
                [&full_path, &main_path].map(|path| std::fs::read(path).unwrap()),
                before
            );
        }
    }

    #[test]
    fn main_only_discovery_uses_its_own_cache_and_never_queries_mlat() {
        for main in [Feed::Prod, Feed::Staging] {
            let dir = cache_dir(main.tag_word());
            let release = cached_release(main);
            let mut calls = Vec::new();
            let found = cached_fetch_releases(2026, 9, 8, &dir, false, false, |feed| {
                calls.push(feed);
                assert_ne!(feed, Feed::Mlatonly);
                Ok((feed == main).then(|| release.clone()))
            })
            .unwrap();
            assert_eq!(found.releases, [release.clone()]);
            assert!(found.mlat_error.is_none());
            assert_eq!(
                calls,
                if main == Feed::Prod {
                    vec![Feed::Prod]
                } else {
                    vec![Feed::Prod, Feed::Staging]
                }
            );
            assert!(!dir.join("releases.json").exists());
            let main_path = dir.join("releases-main.json");
            assert_eq!(
                read_cached_listing(&main_path, (2026, 9, 8)).unwrap(),
                [release.clone()]
            );
            let settled = fdop_types::time::unix_from_utc(2026, 9, 11, 1, 0, 0.0);
            write_listing(&main_path, std::slice::from_ref(&release), settled);
            for offline in [false, true] {
                let cached = cached_fetch_releases(2026, 9, 8, &dir, offline, false, |_| {
                    panic!("a usable main listing must avoid all network lookups")
                })
                .unwrap();
                assert_eq!(cached.releases, [release.clone()]);
            }
            // A completed full listing can serve this narrower request without being rewritten.
            let path = dir.join("releases.json");
            write_listing(
                &path,
                &[release.clone(), cached_release(Feed::Mlatonly)],
                settled,
            );
            let bytes = std::fs::read(&path).unwrap();
            let cached = cached_fetch_releases(2026, 9, 8, &dir, false, false, |_| {
                panic!("the established full listing has priority")
            })
            .unwrap();
            assert_eq!(cached.releases, [release]);
            assert_eq!(std::fs::read(&path).unwrap(), bytes);
        }
    }

    #[test]
    fn optional_lookup_outage_keeps_main_without_certifying_a_full_listing() {
        for main in [Feed::Prod, Feed::Staging] {
            for existing_full in [false, true] {
                let dir = cache_dir("optional-outage");
                let path = dir.join("releases.json");
                let release = cached_release(main);
                if existing_full {
                    let provisional = fdop_types::time::unix_from_utc(2026, 9, 9, 1, 0, 0.0);
                    write_listing(&path, std::slice::from_ref(&release), provisional);
                }
                let before = std::fs::read(&path).ok();
                let modified = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
                let found = cached_fetch_releases(2026, 9, 8, &dir, false, true, |feed| {
                    if feed == Feed::Mlatonly {
                        Err(DataError("optional API unavailable".into()))
                    } else {
                        Ok((feed == main).then(|| release.clone()))
                    }
                })
                .unwrap();
                assert_eq!(found.releases, [release.clone()]);
                assert!(
                    found
                        .mlat_error
                        .as_ref()
                        .unwrap()
                        .to_string()
                        .contains("optional API")
                );
                assert_eq!(std::fs::read(&path).ok(), before);
                assert_eq!(
                    std::fs::metadata(&path).and_then(|m| m.modified()).ok(),
                    modified,
                    "an incomplete lookup must not advance the full listing's certification"
                );
                assert_eq!(
                    read_cached_listing(&dir.join("releases-main.json"), (2026, 9, 8)).unwrap(),
                    [release.clone()]
                );
                assert!(
                    found
                        .strict()
                        .unwrap_err()
                        .to_string()
                        .contains("optional API")
                );
                // Even a settled main cache must not suppress a later requested MLAT lookup.
                let mut queried_mlat = false;
                let complete = cached_fetch_releases(2026, 9, 8, &dir, false, true, |feed| {
                    if feed == Feed::Mlatonly {
                        queried_mlat = true;
                        Ok(Some(cached_release(feed)))
                    } else {
                        Ok((feed == main).then(|| release.clone()))
                    }
                })
                .unwrap();
                assert!(queried_mlat);
                assert!(complete.mlat_error.is_none());
                assert_eq!(complete.releases, [release, cached_release(Feed::Mlatonly)]);
                assert_eq!(
                    find_day_releases_cached(None, 2026, 9, 8, &dir, true).unwrap(),
                    complete.releases
                );
            }
        }
    }

    #[test]
    fn prod_lookup_outage_recovers_staging_without_certifying_prod_absence() {
        for (include_mlat, mlat_available) in [(false, false), (true, true), (true, false)] {
            for existing in [false, true] {
                let dir = cache_dir("prod-outage");
                let full = dir.join("releases.json");
                let main = dir.join("releases-main.json");
                if existing {
                    let provisional = fdop_types::time::unix_from_utc(2026, 9, 9, 1, 0, 0.0);
                    for path in [&full, &main] {
                        write_listing(path, &[cached_release(Feed::Prod)], provisional);
                    }
                }
                let before = [&full, &main].map(|path| {
                    (
                        std::fs::read(path).ok(),
                        std::fs::metadata(path).and_then(|m| m.modified()).ok(),
                    )
                });
                let staging = cached_release(Feed::Staging);
                let mut calls = Vec::new();
                let found = cached_fetch_releases(2026, 9, 8, &dir, false, include_mlat, |feed| {
                    calls.push(feed);
                    match feed {
                        Feed::Prod => Err(DataError("main API unavailable".into())),
                        Feed::Staging => Ok(Some(staging.clone())),
                        Feed::Mlatonly if include_mlat && mlat_available => {
                            Ok(Some(cached_release(feed)))
                        }
                        Feed::Mlatonly if include_mlat => {
                            Err(DataError("optional API unavailable".into()))
                        }
                        Feed::Mlatonly => panic!("MLAT was not requested"),
                    }
                })
                .expect("a usable staging release must survive the prod lookup outage");
                let mut expected = vec![staging.clone()];
                let mut expected_calls = vec![Feed::Prod, Feed::Staging];
                if include_mlat {
                    expected_calls.push(Feed::Mlatonly);
                    if mlat_available {
                        expected.push(cached_release(Feed::Mlatonly));
                    }
                }
                assert_eq!(calls, expected_calls);
                assert_eq!(found.releases, expected);
                assert!(
                    found
                        .prod_error
                        .as_ref()
                        .unwrap()
                        .to_string()
                        .contains("main API")
                );
                assert_eq!(found.mlat_error.is_some(), include_mlat && !mlat_available);
                assert!(found.strict().unwrap_err().to_string().contains("main API"));
                for (path, (bytes, modified)) in [&full, &main].into_iter().zip(before) {
                    assert_eq!(std::fs::read(path).ok(), bytes);
                    assert_eq!(
                        std::fs::metadata(path).and_then(|m| m.modified()).ok(),
                        modified,
                        "an outage cannot certify that prod is absent"
                    );
                }
                let alternative = dir.join("releases-staging.json");
                assert_eq!(
                    read_cached_listing(&alternative, (2026, 9, 8)).unwrap(),
                    [staging.clone()]
                );
                // Availability preflight and fetch can repeat discovery. Reuse the
                // validated alternative, but keep trying prod on each online request.
                let settled = fdop_types::time::unix_from_utc(2026, 9, 11, 1, 0, 0.0);
                write_listing(&alternative, std::slice::from_ref(&staging), settled);
                let mut retries = Vec::new();
                let retried =
                    cached_fetch_releases(2026, 9, 8, &dir, false, include_mlat, |feed| {
                        retries.push(feed);
                        match feed {
                            Feed::Prod => Err(DataError("main API still unavailable".into())),
                            Feed::Staging => panic!("the complete alternative is already cached"),
                            Feed::Mlatonly => Ok(Some(cached_release(feed))),
                        }
                    })
                    .unwrap();
                assert!(retried.prod_error.is_some());
                assert_eq!(
                    retries,
                    if include_mlat {
                        vec![Feed::Prod, Feed::Mlatonly]
                    } else {
                        vec![Feed::Prod]
                    }
                );
                let mut upgraded = Vec::new();
                let preferred =
                    cached_fetch_releases(2026, 9, 8, &dir, false, include_mlat, |feed| {
                        upgraded.push(feed);
                        assert_ne!(feed, Feed::Staging, "successful prod never needs staging");
                        Ok(Some(cached_release(feed)))
                    })
                    .unwrap();
                assert!(preferred.prod_error.is_none() && preferred.mlat_error.is_none());
                assert_eq!(upgraded, retries);
                let expected: Vec<_> = upgraded.into_iter().map(cached_release).collect();
                assert_eq!(preferred.strict().unwrap(), expected);
                let path = if include_mlat { &full } else { &main };
                assert_eq!(read_cached_listing(path, (2026, 9, 8)).unwrap(), expected);
            }
        }
    }

    #[test]
    fn main_lookup_errors_remain_fatal_without_valid_staging() {
        for problem in ["absent", "outage", "feed", "repo", "day", "parts"] {
            let dir = cache_dir("main-error");
            let mut calls = Vec::new();
            let error = cached_fetch_releases(2026, 9, 8, &dir, false, true, |feed| {
                calls.push(feed);
                if feed == Feed::Prod {
                    return Err(DataError("main API unavailable".into()));
                }
                assert_eq!(feed, Feed::Staging, "no main feed means no optional lookup");
                if problem == "absent" {
                    return Ok(None);
                }
                if problem == "outage" {
                    return Err(DataError("staging API unavailable".into()));
                }
                let mut invalid = cached_release(Feed::Staging);
                match problem {
                    "feed" => invalid = cached_release(Feed::Prod),
                    "repo" => invalid.repo = repo_for_year(2025),
                    "day" => {
                        invalid.tag = tag_for(2026, 9, 7, Feed::Staging, 0);
                        invalid.parts[0].name = format!("{}.tar", invalid.tag);
                    }
                    "parts" => invalid.parts[0].name.push_str(".ab"),
                    _ => unreachable!(),
                }
                Ok(Some(invalid))
            })
            .unwrap_err();
            assert!(error.to_string().contains("main API"), "{problem}: {error}");
            assert!(error.to_string().contains("staging"), "{problem}: {error}");
            assert_eq!(calls, [Feed::Prod, Feed::Staging]);
            for name in [
                "releases.json",
                "releases-main.json",
                "releases-staging.json",
            ] {
                assert!(!dir.join(name).exists(), "{problem}: {name}");
            }
        }
        // The public full-discovery path remains strict and does not add lookups.
        let error = discover_day_releases(
            |feed| {
                assert_eq!(feed, Feed::Prod);
                Err(DataError("strict main API unavailable".into()))
            },
            true,
            false,
        )
        .unwrap_err();
        assert_eq!(error.to_string(), "strict main API unavailable");
    }

    #[test]
    fn staging_lookup_keeps_preferred_metadata_and_refreshes_split_archives() {
        let dir = cache_dir("staging-alternative");
        let settled = fdop_types::time::unix_from_utc(2026, 9, 11, 1, 0, 0.0);
        let full = dir.join("releases.json");
        let main = dir.join("releases-main.json");
        write_listing(
            &full,
            &[cached_release(Feed::Prod), cached_release(Feed::Mlatonly)],
            settled,
        );
        write_listing(&main, &[cached_release(Feed::Prod)], settled);
        let originals = [std::fs::read(&full).unwrap(), std::fs::read(&main).unwrap()];
        let staging = cached_release(Feed::Staging);
        let got = cached_staging_release(2026, 9, 8, &dir, || Ok(Some(staging.clone())))
            .unwrap()
            .unwrap();
        assert_eq!(got, staging);
        let path = dir.join("releases-staging.json");
        write_listing(&path, std::slice::from_ref(&staging), settled);
        assert_eq!(
            cached_staging_release(2026, 9, 8, &dir, || panic!(
                "settled complete tar is cached"
            ))
            .unwrap(),
            Some(staging.clone())
        );

        let mut split = staging.clone();
        split.parts[0].name.push_str(".aa");
        for checked_at in [settled, settled - 3.0 * 86_400.0] {
            write_listing(&path, std::slice::from_ref(&split), checked_at);
            let mut queried = false;
            let got = cached_staging_release(2026, 9, 8, &dir, || {
                queried = true;
                Ok(Some(staging.clone()))
            })
            .unwrap();
            assert!(queried, "a split prefix cannot certify the last asset");
            assert_eq!(got, Some(staging.clone()));
        }
        assert_eq!(std::fs::read(&full).unwrap(), originals[0]);
        assert_eq!(std::fs::read(&main).unwrap(), originals[1]);
    }

    #[test]
    fn staging_lookup_rejects_wrong_day_feed_and_incomplete_identities() {
        let settled = fdop_types::time::unix_from_utc(2026, 9, 11, 1, 0, 0.0);
        for problem in ["feed", "repo", "day", "parts"] {
            let dir = cache_dir(&format!("staging-{problem}"));
            let valid = cached_release(Feed::Staging);
            let mut wrong = valid.clone();
            match problem {
                "feed" => wrong = cached_release(Feed::Prod),
                "repo" => wrong.repo = repo_for_year(2025),
                "day" => {
                    wrong.tag = tag_for(2026, 9, 7, Feed::Staging, 0);
                    wrong.parts[0].name = format!("{}.tar", wrong.tag);
                }
                "parts" => wrong.parts[0].name.push_str(".ab"),
                _ => unreachable!(),
            }
            let path = dir.join("releases-staging.json");
            write_listing(&path, std::slice::from_ref(&wrong), settled);
            let before = std::fs::read(&path).unwrap();
            let mut calls = 0;
            assert!(
                cached_staging_release(2026, 9, 8, &dir, || {
                    calls += 1;
                    Ok(Some(wrong.clone()))
                })
                .is_err(),
                "{problem}"
            );
            assert_eq!(calls, 1);
            assert_eq!(std::fs::read(&path).unwrap(), before);
            assert!(
                cached_staging_release(2026, 9, 8, &dir, || Ok(None))
                    .unwrap()
                    .is_none()
            );
            assert_eq!(std::fs::read(&path).unwrap(), before);
            assert_eq!(
                cached_staging_release(2026, 9, 8, &dir, || Ok(Some(valid.clone()))).unwrap(),
                Some(valid)
            );
        }
    }

    #[test]
    fn provisional_release_cache_does_not_become_final_with_age() {
        let dir = cache_dir("provisional");
        let path = dir.join("releases.json");
        let end = fdop_types::time::unix_from_utc(2026, 9, 9, 0, 0, 0.0);
        let settled = end + crate::fetch::PUBLISH_LAG_S;
        let releases = vec![cached_release(Feed::Prod)];

        // A lookup just after the day ended can precede MLAT publication. Even when
        // the day is long settled now, that listing still needs an online refresh.
        write_listing(&path, &releases, end + 3600.0);
        assert!(day_settled_at(2026, 9, 8, settled + 30.0 * 86_400.0));
        assert!(read_listing_for_request(&path, (2026, 9, 8), Some(true)).is_none());
        assert_eq!(
            find_day_releases_cached(None, 2026, 9, 8, &dir, true).unwrap(),
            releases,
            "offline runs must keep using the available partial listing"
        );

        // Once a successful lookup after the publication window still finds no MLAT,
        // the missing feed is genuinely settled and later runs need no new API lookup.
        write_listing(&path, &releases, settled + 1.0);
        assert!(read_listing_for_request(&path, (2026, 9, 8), Some(true)).is_some());
        for checked_at in [settled - 1.0, settled] {
            write_listing(&path, &releases, checked_at);
            assert!(read_listing_for_request(&path, (2026, 9, 8), Some(true)).is_none());
        }
    }

    #[test]
    fn settled_optional_only_listing_recovers_a_late_main_feed() {
        let day = (2026, 9, 8);
        for include_mlat in [false, true] {
            let dir = cache_dir("mlat-before-main");
            let mlat = cached_release(Feed::Mlatonly);
            let prod = cached_release(Feed::Prod);
            // Exercise the writer as well: the first online lookup genuinely
            // found only the optional release, after the usual publication lag.
            let early = cached_fetch_releases(day.0, day.1, day.2, &dir, false, true, |feed| {
                Ok((feed == Feed::Mlatonly).then(|| mlat.clone()))
            }).unwrap();
            assert_eq!(early.releases, [mlat.clone()]);
            let settled = fdop_types::time::unix_from_utc(2026, 9, 12, 0, 0, 0.0);
            write_listing(&dir.join("releases.json"), &early.releases, settled);
            assert_eq!(find_day_releases_cached(None, day.0, day.1, day.2, &dir, true).unwrap(), [mlat.clone()]);
            let mut calls = Vec::new();
            let later = cached_fetch_releases(day.0, day.1, day.2, &dir, false, include_mlat, |feed| {
                calls.push(feed);
                Ok(Some(cached_release(feed)))
            }).unwrap();
            let expected = if include_mlat { vec![prod.clone(), mlat.clone()] } else { vec![prod.clone()] };
            assert_eq!(later.releases, expected);
            assert_eq!(calls, if include_mlat { vec![Feed::Prod, Feed::Mlatonly] } else { vec![Feed::Prod] });
            // A main-only refresh can supplement the old positive MLAT listing offline.
            let offline = cached_fetch_releases(day.0, day.1, day.2, &dir, true, true, |_| panic!("offline lookup")).unwrap();
            assert_eq!(offline.releases, [prod, mlat]);
        }
    }

    #[test]
    fn copied_provisional_listing_recovers_a_late_feed_online() {
        let day = (2026, 9, 8);
        let dir = cache_dir("restored-provisional");
        let path = dir.join("releases.json");
        let original = dir.join("backup.json");
        let early = fdop_types::time::unix_from_utc(2026, 9, 9, 1, 0, 0.0);
        let prod = cached_release(Feed::Prod);
        write_listing(&original, std::slice::from_ref(&prod), early);
        // Restoring the bytes to a new file updates its timestamp.
        std::fs::write(&path, std::fs::read(original).unwrap()).unwrap();
        std::fs::File::options().write(true).open(&path).unwrap()
            .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(
                (early + crate::fetch::PUBLISH_LAG_S + 86_400.0) as u64,
            )).unwrap();
        let offline = cached_fetch_releases(day.0, day.1, day.2, &dir, true, true, |_| {
            panic!("offline lookup");
        }).unwrap();
        assert_eq!(offline.releases, [prod.clone()]);
        let mut calls = Vec::new();
        let refresh = cached_fetch_releases(day.0, day.1, day.2, &dir, false, true, |feed| {
            calls.push(feed);
            Ok(Some(cached_release(feed)))
        }).unwrap();
        assert_eq!(calls, [Feed::Prod, Feed::Mlatonly]);
        assert_eq!(refresh.releases, [prod, cached_release(Feed::Mlatonly)]);
        let cached = cached_fetch_releases(day.0, day.1, day.2, &dir, false, true, |_| {
            panic!("already refreshed");
        }).unwrap();
        assert_eq!(cached.releases, refresh.releases);
    }

    #[test]
    fn both_feed_release_cache_stays_provisional_while_assets_can_arrive() {
        let dir = cache_dir("complete");
        let path = dir.join("releases.json");
        let checked_at = fdop_types::time::unix_from_utc(2026, 9, 9, 1, 0, 0.0);
        let prod = cached_release(Feed::Prod);
        let mlat = cached_release(Feed::Mlatonly);
        let staging = cached_release(Feed::Staging);
        for releases in [vec![prod.clone(), mlat.clone()], vec![staging, mlat]] {
            write_listing(&path, &releases, checked_at);
            assert!(
                read_listing_for_request(&path, (2026, 9, 8), Some(true)).is_none(),
                "both feed releases can exist before the final split asset is uploaded"
            );
            assert_eq!(
                find_day_releases_cached(None, 2026, 9, 8, &dir, true).unwrap(),
                releases
            );
            let settled = checked_at - 3600.0 + crate::fetch::PUBLISH_LAG_S + 1.0;
            write_listing(&path, &releases, settled);
            assert!(read_listing_for_request(&path, (2026, 9, 8), Some(true)).is_some());
        }
        let absent = dir.join("missing.json");
        assert!(read_listing_for_request(&absent, (2026, 9, 8), Some(true)).is_none());
    }

    #[test]
    fn tags_and_parts_order() {
        assert_eq!(
            tag_for(2026, 9, 8, Feed::Prod, 0),
            "v2026.09.08-planes-readsb-prod-0"
        );
        assert_eq!(
            tag_for(2025, 1, 2, Feed::Mlatonly, 1),
            "v2025.01.02-planes-readsb-mlatonly-1"
        );
        let v = serde_json::json!({
            "tag_name": "v2026.09.08-planes-readsb-prod-0",
            "assets": [
                {"name": "v2026.09.08-planes-readsb-prod-0.tar.ab", "size": 2, "browser_download_url": "https://x/ab"},
                {"name": "notes.txt", "size": 1, "browser_download_url": "https://x/n"},
                {"name": "v2026.09.08-planes-readsb-prod-0.tar.aa", "size": 3, "browser_download_url": "https://x/aa"}
            ]
        });
        let r = parse_release_json(&v, Feed::Prod, "adsblol/globe_history_2026").unwrap();
        assert_eq!(
            r.urls(),
            vec!["https://x/aa".to_string(), "https://x/ab".to_string()]
        );
        assert_eq!(r.total_bytes(), 5);
        assert!(
            parse_release_json(
                &serde_json::json!({"tag_name": "x", "assets": []}),
                Feed::Prod,
                "r"
            )
            .is_none()
        );
    }

    #[test]
    fn release_parts_ignore_sidecars_and_require_a_complete_ordered_prefix() {
        let release = |names: &[&str]| {
            serde_json::json!({
                "tag_name": "day",
                "assets": names.iter().map(|name| serde_json::json!({
                    "name": name,
                    "size": 1024,
                    "state": "uploaded",
                    "browser_download_url": format!("https://example.invalid/{name}")
                })).collect::<Vec<_>>()
            })
        };
        for (names, expected_len) in [
            (vec!["day.tar", "day.tar.sha256", "notes.txt"], 1),
            (vec!["day.tar.ab", "day.tar.sha256", "day.tar.aa"], 2),
        ] {
            let parsed = parse_release_json(&release(&names), Feed::Prod, "r").unwrap();
            assert!(parsed.parts.iter().all(|p| !p.name.ends_with("sha256")));
            assert_eq!(parsed.parts.len(), expected_len);
        }
        for names in [
            vec!["day.tar.ab"],
            vec!["day.tar.aa", "day.tar.ac"],
            vec!["day.tar", "day.tar.aa"],
            vec!["day.tar.aa", "day.tar.aa"],
            vec!["unrelated.tar"],
        ] {
            assert!(
                parse_release_json(&release(&names), Feed::Prod, "r").is_none(),
                "{names:?}"
            );
        }
        for (key, value) in [
            ("size", serde_json::json!(0)),
            ("state", serde_json::json!("starter")),
            ("browser_download_url", serde_json::json!(null)),
        ] {
            let mut incomplete = release(&["day.tar.aa", "day.tar.ab"]);
            incomplete["assets"][1][key] = value;
            assert!(
                parse_release_json(&incomplete, Feed::Prod, "r").is_none(),
                "{key}"
            );
        }
    }

    #[test]
    fn december_31_discovers_archives_in_the_publisher_year_and_reuses_them_offline() {
        let day = (2025, 12, 31);
        let dir = cache_dir("year-boundary");
        let found = cached_fetch_releases(day.0, day.1, day.2, &dir, false, true, |feed| {
            let tag = tag_for(day.0, day.1, day.2, feed, 0);
            lookup_release_tags(day.0, day.1, day.2, feed, |url| {
                let repo = "adsblol/globe_history_2026";
                if url != format!("https://api.github.com/repos/{repo}/releases/tags/{tag}") {
                    return Ok(None);
                }
                let assets = ["aa", "ab"].map(|suffix| {
                        let name = format!("{tag}.tar.{suffix}");
                        serde_json::json!({ "name": name, "size": 128, "state": "uploaded",
                            "browser_download_url": format!("https://github.com/{repo}/releases/download/{tag}/{name}") })
                    });
                Ok(Some(serde_json::json!({"tag_name": tag, "assets": assets})))
            })
        }).unwrap().strict().unwrap();
        assert!(releases_complete(&found));
        assert!(found.iter().all(|r| r.repo == repo_for_year(2026)
            && crate::fetch::release_for_day(r, day) && r.parts.len() == 2));
        assert_eq!(find_day_releases_cached(None, day.0, day.1, day.2, &dir, true).unwrap(), found);
        assert!(!crate::fetch::release_for_day(&found[0], (2025, 12, 30)));
    }

    #[test]
    fn year_end_falls_back_to_the_calendar_repo_and_refreshes_old_negative_evidence() {
        let day = (2025, 12, 31);
        let tag = tag_for(day.0, day.1, day.2, Feed::Staging, 0);
        let repo = repo_for_year(day.0);
        let release = lookup_release_tags(day.0, day.1, day.2, Feed::Staging, |url| {
            Ok((url == format!("https://api.github.com/repos/{repo}/releases/tags/{tag}")).then(|| {
                serde_json::json!({"tag_name": tag, "assets": [{"name": format!("{tag}.tar"),
                    "size": 128, "browser_download_url": format!("https://github.com/{repo}/releases/download/{tag}/{tag}.tar")}]})
            }))
        }).unwrap().unwrap();
        assert_eq!(release.repo, repo);
        let dir = cache_dir("year-boundary-old-negative");
        let listing = dir.join("releases.json");
        let mut legacy = serde_json::to_value(&release).unwrap();
        legacy["checked_mlat"] = true.into();
        legacy["checked_after_settlement"] = true.into();
        std::fs::write(&listing, serde_json::to_vec(&[legacy]).unwrap()).unwrap();
        assert_eq!(read_cached_listing(&listing, day).unwrap(), [release.clone()]);
        assert!(read_listing_for_request(&listing, day, Some(true)).is_none());
        std::fs::write(&listing, encode_checked_listing(std::slice::from_ref(&release), true, true).unwrap()).unwrap();
        assert_eq!(read_listing_for_request(&listing, day, Some(true)).unwrap(), [release]);
        assert_eq!(release_repos((2025, 12, 30)).collect::<Vec<_>>(), [repo_for_year(2025)]);
    }

    #[test]
    fn published_unusable_release_is_retried_without_certifying_absence() {
        let dir = cache_dir("incomplete-upload");
        let discover = |feed, repaired: bool| {
            lookup_release_tags(2026, 9, 8, feed, |url| {
                let tag = url.rsplit('/').next().unwrap();
                let suffixes: &[&str] = match (feed, tag.ends_with("-0"), repaired) {
                    (Feed::Prod, true, _) => &[".tar"],
                    (Feed::Mlatonly, true, _) => &[".tar.aa", ".tar.ac"],
                    (Feed::Mlatonly, false, true) if tag.ends_with("-1") => &[".tar"],
                    _ => return Ok(None),
                };
                Ok(Some(serde_json::json!({
                    "tag_name": tag,
                    "assets": suffixes.iter().map(|suffix| serde_json::json!({
                        "name": format!("{tag}{suffix}"),
                        "state": "uploaded",
                        "size": 1024,
                        "browser_download_url": format!("https://example.invalid/{tag}{suffix}"),
                    })).collect::<Vec<_>>()
                })))
            })
        };
        let first = cached_fetch_releases(2026, 9, 8, &dir, false, true, |f| discover(f, false))
            .unwrap();
        assert_eq!(first.releases.len(), 1);
        assert_eq!(first.releases[0].feed, Feed::Prod);
        assert!(first.mlat_error.unwrap().to_string().contains(&tag_for(2026, 9, 8, Feed::Mlatonly, 0)));
        assert!(dir.join("releases-main.json").is_file());
        assert!(!dir.join("releases.json").exists());

        let retry = cached_fetch_releases(2026, 9, 8, &dir, false, true, |f| discover(f, true))
            .unwrap()
            .strict()
            .unwrap();
        assert_eq!(retry[1].tag, tag_for(2026, 9, 8, Feed::Mlatonly, 1));
        assert_eq!(find_day_releases_cached(None, 2026, 9, 8, &dir, true).unwrap(), retry);
        assert!(discover(Feed::Staging, false).unwrap().is_none());
    }

    #[test]
    fn legacy_listings_work_offline_and_refresh_once_online() {
        for (path_name, main, include_mlat) in [
            ("releases.json", Feed::Prod, true),
            ("releases-main.json", Feed::Staging, false),
        ] {
            let dir = cache_dir("legacy-negative");
            let path = dir.join(path_name);
            let old = vec![cached_release(main)];
            std::fs::write(&path, serde_json::to_vec(&old).unwrap()).unwrap();
            let day = (2026, 9, 8);
            assert_eq!(read_cached_listing(&path, day).unwrap(), old);
            assert!(read_listing_for_request(&path, day, Some(false)).is_none());
            assert!(read_listing_for_request(&path, day, Some(include_mlat)).is_none());

            // Rechecking a genuine absence upgrades only the small listing. The old
            // reader can still recover the same release from the upgraded representation.
            let found = cached_fetch_releases(day.0, day.1, day.2, &dir, false, include_mlat, |f| {
                Ok((f == main).then(|| cached_release(f)))
            }).unwrap();
            assert_eq!(found.releases, old);
            assert_eq!(read_listing_for_request(&path, day, Some(include_mlat)).unwrap(), old);
            assert_eq!(serde_json::from_slice::<Vec<DayRelease>>(&std::fs::read(path).unwrap()).unwrap(), old);
        }
    }

    #[test]
    fn malformed_cached_parts_do_not_become_a_final_release_listing() {
        let dir = cache_dir("missing-part");
        let path = dir.join("releases.json");
        let mut prod = cached_release(Feed::Prod);
        prod.parts[0].name.push_str(".ab"); // the .aa prefix is missing
        let checked_at = fdop_types::time::unix_from_utc(2026, 9, 11, 1, 0, 0.0);
        let releases = vec![prod, cached_release(Feed::Mlatonly)];
        write_listing(&path, &releases, checked_at);
        assert!(read_listing_for_request(&path, (2026, 9, 8), Some(true)).is_none());
        assert!(
            find_day_releases_cached(None, 2026, 9, 8, &dir, true)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn split_release_listings_remain_refreshable_after_the_publication_window() {
        let dir = cache_dir("late-split-part");
        let path = dir.join("releases.json");
        let checked_at = fdop_types::time::unix_from_utc(2026, 9, 11, 1, 0, 0.0);
        assert!(day_settled_at(2026, 9, 8, checked_at));
        let mut prod = cached_release(Feed::Prod);
        prod.parts = ["aa", "ab"]
            .iter()
            .map(|suffix| AssetPart {
                name: format!("{}.tar.{suffix}", prod.tag),
                url: format!("https://example.invalid/archive.tar.{suffix}"),
                size: 2_000_000_000,
            })
            .collect();
        for part_count in [1, 2] {
            let mut partial = prod.clone();
            partial.parts.truncate(part_count);
            let releases = vec![partial, cached_release(Feed::Mlatonly)];
            write_listing(&path, &releases, checked_at);
            assert!(releases_complete(&releases));
            assert!(
                read_listing_for_request(&path, (2026, 9, 8), Some(true)).is_none(),
                "feed presence and a contiguous split prefix cannot prove the final part exists"
            );
            assert_eq!(
                find_day_releases_cached(None, 2026, 9, 8, &dir, true).unwrap(),
                releases,
                "offline access preserves the available listing"
            );
        }
    }
}
