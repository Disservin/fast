//! Free game collections the Add database dialog can download, and the files each one offers.

use anyhow::{Result, ensure};
use std::time::Duration;

/// A publisher of free PGN downloads.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Catalog {
    Twic,
    LichessElite,
    LichessBroadcasts,
    PgnMentor,
    Tcec,
    Ccrl,
}

/// One downloadable file: what the user picks and where it comes from.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PublicFile {
    pub label: String,
    pub url: String,
    /// The name the new database gets unless the user typed one.
    pub name: String,
}

const TWIC_PAGE: &str = "https://theweekinchess.com/twic";
const ELITE_PAGE: &str = "https://database.nikonoel.fr/";
const BROADCAST_LIST: &str = "https://database.lichess.org/broadcast/list.txt";
const MENTOR_PAGE: &str = "https://www.pgnmentor.com/files.html";
const TCEC_ARCHIVE: &str =
    "https://github.com/TCEC-Chess/tcecgames/releases/latest/download/TCEC-everything-compact.zip";
const CCRL_ROOT: &str = "https://computerchess.org.uk/ccrl/4040/";

impl Catalog {
    pub const ALL: [Catalog; 6] = [
        Catalog::Twic,
        Catalog::LichessElite,
        Catalog::LichessBroadcasts,
        Catalog::PgnMentor,
        Catalog::Tcec,
        Catalog::Ccrl,
    ];

    /// The publisher's name as players know it.
    pub fn name(self) -> &'static str {
        match self {
            Catalog::Twic => "The Week in Chess",
            Catalog::LichessElite => "Lichess Elite",
            Catalog::LichessBroadcasts => "Lichess broadcasts",
            Catalog::PgnMentor => "PGN Mentor",
            Catalog::Tcec => "TCEC",
            Catalog::Ccrl => "CCRL 40/15",
        }
    }

    /// What the games are, in one short sentence.
    pub fn description(self) -> &'static str {
        match self {
            Catalog::Twic => {
                "Weekly over-the-board games from recent events. Free for personal use."
            }
            Catalog::LichessElite => {
                "Monthly Lichess games by players rated 2400+ against 2200+, without bullet."
            }
            Catalog::LichessBroadcasts => {
                "Monthly over-the-board games relayed on Lichess, from club events to world championships."
            }
            Catalog::PgnMentor => "Games of one player, opening or event.",
            Catalog::Tcec => "Every game of the Top Chess Engine Championship.",
            Catalog::Ccrl => "Monthly engine games from the CCRL 40/15 rating list.",
        }
    }

    /// Fetches the files on offer, newest or most useful first.
    pub fn files(self) -> Result<Vec<PublicFile>> {
        let files = match self {
            Catalog::Twic => twic_files(&fetch(TWIC_PAGE)?),
            Catalog::LichessElite => elite_files(&fetch(ELITE_PAGE)?),
            Catalog::LichessBroadcasts => broadcast_files(&fetch(BROADCAST_LIST)?),
            Catalog::PgnMentor => mentor_files(&fetch(MENTOR_PAGE)?),
            Catalog::Tcec => vec![PublicFile {
                label: "All seasons".to_owned(),
                url: TCEC_ARCHIVE.to_owned(),
                name: "TCEC".to_owned(),
            }],
            Catalog::Ccrl => ccrl_files(&fetch(&format!("{CCRL_ROOT}games.html"))?),
        };
        ensure!(!files.is_empty(), "No downloads found");
        Ok(files)
    }
}

/// The size of a download in bytes, from the server's answer to a HEAD request.
/// `None` when the server does not say.
pub fn download_size(url: &str) -> Option<u64> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true)
        .timeout_global(Some(Duration::from_secs(15)))
        .build()
        .into();
    let response = agent.head(url).call().ok()?;
    response
        .headers()
        .get("content-length")?
        .to_str()
        .ok()?
        .trim()
        .parse()
        .ok()
        .filter(|bytes| *bytes > 0)
}

/// Reads a listing page with a short timeout.
fn fetch(url: &str) -> Result<String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true)
        .timeout_global(Some(Duration::from_secs(30)))
        .build()
        .into();
    Ok(agent.get(url).call()?.body_mut().read_to_string()?)
}

/// Every `prefix…suffix` link target in a page, each once, in page order.
fn links<'a>(html: &'a str, prefix: &str, suffix: &str) -> Vec<&'a str> {
    let mut found = Vec::new();
    for (start, _) in html.match_indices(prefix) {
        let tail = &html[start..];
        let Some(end) = tail.find(['"', '\'', '<', '>', ' ', '\n']) else {
            continue;
        };
        let link = &tail[..end];
        if link.ends_with(suffix) && !found.contains(&link) {
            found.push(link);
        }
    }
    found
}

/// TWIC issues, newest first.
fn twic_files(html: &str) -> Vec<PublicFile> {
    let mut issues: Vec<u32> = links(html, "twic", "g.zip")
        .into_iter()
        .filter_map(|link| {
            link.strip_prefix("twic")?
                .strip_suffix("g.zip")?
                .parse()
                .ok()
        })
        .collect();
    issues.sort_unstable_by(|a, b| b.cmp(a));
    issues.dedup();
    issues
        .into_iter()
        .map(|issue| PublicFile {
            label: format!("Issue {issue}"),
            url: format!("https://theweekinchess.com/zips/twic{issue}g.zip"),
            name: format!("The Week in Chess {issue}"),
        })
        .collect()
}

/// Lichess Elite months, newest first.
fn elite_files(html: &str) -> Vec<PublicFile> {
    let mut months: Vec<&str> = links(html, "lichess_elite_", ".zip")
        .into_iter()
        .filter_map(|link| link.strip_prefix("lichess_elite_")?.strip_suffix(".zip"))
        .filter(|month| is_month(month))
        .collect();
    months.sort_unstable_by(|a, b| b.cmp(a));
    months.dedup();
    months
        .into_iter()
        .map(|month| PublicFile {
            label: month.to_owned(),
            url: format!("{ELITE_PAGE}lichess_elite_{month}.zip"),
            name: format!("Lichess Elite {month}"),
        })
        .collect()
}

/// Lichess broadcast months, newest first.
fn broadcast_files(list: &str) -> Vec<PublicFile> {
    let mut files: Vec<PublicFile> = list
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with("https://"))
        .filter_map(|url| {
            let month = url
                .rsplit('/')
                .next()?
                .strip_prefix("lichess_db_broadcast_")?
                .strip_suffix(".pgn.zst")?;
            is_month(month).then(|| PublicFile {
                label: month.to_owned(),
                url: url.to_owned(),
                name: format!("Lichess broadcasts {month}"),
            })
        })
        .collect();
    files.sort_unstable_by(|a, b| b.label.cmp(&a.label));
    files.dedup();
    files
}

/// PGN Mentor's players, then openings, then events, in the page's order.
fn mentor_files(html: &str) -> Vec<PublicFile> {
    let mut files: Vec<PublicFile> = Vec::new();
    for (folder, kind) in [
        ("players/", "player"),
        ("openings/", "opening"),
        ("events/", "event"),
    ] {
        // Players and openings come zipped, most events as plain PGN.
        for link in links(html, folder, "") {
            let Some(name) = link
                .strip_prefix(folder)
                .and_then(|rest| {
                    rest.strip_suffix(".zip")
                        .or_else(|| rest.strip_suffix(".pgn"))
                })
                .filter(|name| !name.is_empty() && !name.contains('/'))
            else {
                continue;
            };
            let label = format!("{name} ({kind})");
            if files.iter().any(|file| file.label == label) {
                continue;
            }
            files.push(PublicFile {
                label,
                url: format!("https://www.pgnmentor.com/{link}"),
                name: name.to_owned(),
            });
        }
    }
    files
}

/// CCRL months, newest first, then the whole archive.
fn ccrl_files(html: &str) -> Vec<PublicFile> {
    let mut files: Vec<PublicFile> = links(html, "games-by-month/", ".pgn.7z")
        .into_iter()
        .filter_map(|link| {
            let rest = link.strip_prefix("games-by-month/")?;
            let (month, count) = rest.strip_suffix("].pgn.7z")?.split_once(".bare.[")?;
            let count: u64 = count.parse().ok()?;
            is_month(month).then(|| PublicFile {
                label: format!("{month}, {} games", crate::format::format_count(count)),
                url: format!("{CCRL_ROOT}{}", encode_brackets(link)),
                name: format!("CCRL 40/15 {month}"),
            })
        })
        .collect();
    files.sort_unstable_by(|a, b| b.label.cmp(&a.label));
    files.extend(
        links(html, "CCRL-4040.[", "].pgn.7z")
            .first()
            .and_then(|link| {
                let count: u64 = link
                    .strip_prefix("CCRL-4040.[")?
                    .strip_suffix("].pgn.7z")?
                    .parse()
                    .ok()?;
                Some(PublicFile {
                    label: format!("All games, {}", crate::format::format_count(count)),
                    url: format!("{CCRL_ROOT}{}", encode_brackets(link)),
                    name: "CCRL 40/15".to_owned(),
                })
            }),
    );
    files
}

/// Whether text is a `YYYY-MM` month.
fn is_month(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() == 7
        && bytes[4] == b'-'
        && bytes
            .iter()
            .enumerate()
            .all(|(index, byte)| index == 4 || byte.is_ascii_digit())
}

/// CCRL puts game counts in brackets, which URLs must escape.
fn encode_brackets(link: &str) -> String {
    link.replace('[', "%5B").replace(']', "%5D")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// TWIC issues are ordered by number, whatever the page order, and only PGN zips count.
    #[test]
    fn lists_twic_issues_newest_first() {
        let files = twic_files(
            r#"<a href="https://theweekinchess.com/zips/twic99g.zip"> twic100g.zip twic101c.zip twic100g.zip"#,
        );
        let labels: Vec<_> = files.iter().map(|file| file.label.as_str()).collect();
        assert_eq!(labels, ["Issue 100", "Issue 99"]);
        assert_eq!(files[0].url, "https://theweekinchess.com/zips/twic100g.zip");
        assert!(twic_files("no downloads").is_empty());
    }

    /// Lichess Elite months come from the page's links, newest first.
    #[test]
    fn lists_elite_months() {
        let files = elite_files(
            r#"<a href="https://database.nikonoel.fr/lichess_elite_2020-06.zip">
               <a href="https://database.nikonoel.fr/lichess_elite_2025-11.zip">
               <a href="lichess_elite_bad.zip">"#,
        );
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].label, "2025-11");
        assert_eq!(
            files[0].url,
            "https://database.nikonoel.fr/lichess_elite_2025-11.zip"
        );
    }

    /// Broadcast months come from the official list, newest first.
    #[test]
    fn lists_broadcast_months() {
        let files = broadcast_files(
            "https://database.lichess.org/broadcast/lichess_db_broadcast_2020-01.pgn.zst\n\
             https://database.lichess.org/broadcast/lichess_db_broadcast_2026-10.pgn.zst\n",
        );
        assert_eq!(files[0].label, "2026-10");
        assert_eq!(files[0].name, "Lichess broadcasts 2026-10");
        assert_eq!(files.len(), 2);
    }

    /// PGN Mentor files are grouped by kind, and each appears once.
    #[test]
    fn lists_mentor_files() {
        let files = mentor_files(
            r#"<a href="events/Wijk2024.zip"> <a href="players/Carlsen.zip">Carlsen.pgn</a>
               <a href="players/Carlsen.zip" class="view"> <a href="players/Carlsen/">
               <a href="openings/Sicilian.zip"> <a href="events/Aachen1868/">
               <a href="events/Aachen1868.pgn">"#,
        );
        let labels: Vec<_> = files.iter().map(|file| file.label.as_str()).collect();
        assert_eq!(
            labels,
            [
                "Carlsen (player)",
                "Sicilian (opening)",
                "Wijk2024 (event)",
                "Aachen1868 (event)"
            ]
        );
        assert_eq!(
            files[0].url,
            "https://www.pgnmentor.com/players/Carlsen.zip"
        );
    }

    /// CCRL months are newest first, the full archive is last, and brackets are escaped.
    #[test]
    fn lists_ccrl_files() {
        let files = ccrl_files(
            r#"<a href="CCRL-4040.[2499611].pgn.7z"> <a href="CCRL-4040-commented.[2499611].pgn.7z">
               <a href="games-by-month/2005-12.bare.[534].pgn.7z">
               <a href="games-by-month-commented/2005-12.commented.[534].pgn.7z">
               <a href="games-by-month/2026-11.bare.[19730].pgn.7z">"#,
        );
        assert_eq!(files.len(), 3);
        assert!(files[0].label.starts_with("2026-11"));
        assert_eq!(
            files[0].url,
            "https://computerchess.org.uk/ccrl/4040/games-by-month/2026-11.bare.%5B19730%5D.pgn.7z"
        );
        assert!(files[2].label.starts_with("All games"));
        assert_eq!(files[2].name, "CCRL 40/15");
    }
}
