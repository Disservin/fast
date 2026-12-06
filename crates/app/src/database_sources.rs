//! Adds local and downloaded PGN collections without exposing unfinished databases.

use anyhow::{Result, bail, ensure};
use db::{Database, ImportControl, ImportOptions, import_games};
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

/// What an installation is doing, for the progress line and bar.
pub struct InstallProgress {
    pub text: String,
    /// How much of the current step is done, from 0 to 1, when it is known.
    pub fraction: Option<f32>,
}

/// A file that publishes its read position, so progress through a compressed archive
/// can be measured against the archive's size.
pub(crate) struct TrackedFile {
    pub(crate) file: File,
    pub(crate) position: Arc<AtomicU64>,
}

impl Read for TrackedFile {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let read = self.file.read(buf)?;
        self.position.fetch_add(read as u64, Ordering::Relaxed);
        Ok(read)
    }
}

impl Seek for TrackedFile {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        let position = self.file.seek(to)?;
        self.position.store(position, Ordering::Relaxed);
        Ok(position)
    }
}

/// Where a new collection's games come from.
pub enum Source {
    Local(PathBuf),
    Web(String),
}

/// Downloads into a temporary file with bounded memory, progress and cancellation.
pub(crate) fn download(
    url: &str,
    control: &ImportControl,
    progress: &impl Fn(InstallProgress),
) -> Result<tempfile::NamedTempFile> {
    ensure!(url.starts_with("https://"), "Use an HTTPS download URL");
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true)
        .timeout_global(Some(Duration::from_secs(24 * 60 * 60)))
        .timeout_recv_body(Some(Duration::from_secs(30)))
        .build()
        .into();
    let mut response = agent.get(url).call()?;
    let total = response
        .headers()
        .get("content-length")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok())
        .filter(|&total| total > 0);
    let mut output = tempfile::NamedTempFile::new()?;
    let mut input = response.body_mut().as_reader();
    let mut buffer = [0; 64 * 1024];
    let mut bytes = 0_u64;
    loop {
        ensure!(!control.is_cancelled(), "Cancelled");
        let read = input.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        output.write_all(&buffer[..read])?;
        bytes += read as u64;
        let megabytes = |bytes: u64| format!("{:.1}", bytes as f64 / 1_048_576.);
        progress(InstallProgress {
            text: match total {
                Some(total) => ui::i18n::tf(
                    "app.database_sources.downloaded_of_mb",
                    &[&megabytes(bytes), &megabytes(total)],
                ),
                None => ui::i18n::tf("app.database_sources.downloaded_mb", &[&megabytes(bytes)]),
            },
            fraction: total.map(|total| (bytes as f64 / total as f64).min(1.) as f32),
        });
    }
    output.flush()?;
    Ok(output)
}

/// Imports plain, gzipped or zipped PGNs, leaving all work in a temporary database.
fn import_path(
    path: &Path,
    name: &str,
    target: &Path,
    options: &ImportOptions,
    control: &ImportControl,
    progress: &impl Fn(InstallProgress),
) -> Result<()> {
    let mut file = File::open(path)?;
    let size = file.metadata()?.len();
    let mut magic = [0; 6];
    let read = file.read(&mut magic)?;
    file.rewind()?;
    let position = Arc::new(AtomicU64::new(0));
    let file = TrackedFile {
        file,
        position: position.clone(),
    };
    let report = |value: db::ImportProgress| {
        if let Some((done, total)) = value.indexing {
            return progress(InstallProgress {
                text: ui::i18n::tf(
                    "common.indexing_positions",
                    &[
                        &crate::format::format_count(done),
                        &crate::format::format_count(total),
                    ],
                ),
                fraction: (total > 0).then(|| done as f32 / total as f32),
            });
        }
        let done = position.load(Ordering::Relaxed);
        progress(InstallProgress {
            text: ui::i18n::tf(
                "app.database_sources.imported_games",
                &[&crate::format::format_count(value.games)],
            ),
            fraction: (size > 0 && done > 0).then(|| (done as f64 / size as f64).min(1.) as f32),
        })
    };
    let name = name.split('?').next().unwrap_or(name).to_ascii_lowercase();
    if name.ends_with(".7z") || (read == 6 && magic == *b"7z\xbc\xaf\x27\x1c") {
        import_7z(file, target, options, control, &report)?;
    } else if name.ends_with(".zst") || (read >= 4 && magic[..4] == [0x28, 0xb5, 0x2f, 0xfd]) {
        let mut decoder = zstd::stream::read::Decoder::new(file)?;
        // Large dumps such as Lichess' are compressed with long-distance matching.
        decoder.window_log_max(31)?;
        import_games(target, decoder, options, control, report)?;
    } else if name.ends_with(".zip") || (read >= 4 && magic[..4] == *b"PK\x03\x04") {
        let mut zip = zip::ZipArchive::new(file)?;
        let mut found = false;
        for index in 0..zip.len() {
            ensure!(!control.is_cancelled(), "Cancelled");
            let entry = zip.by_index(index)?;
            if entry.is_file() && entry.name()?.to_ascii_lowercase().ends_with(".pgn") {
                found = true;
                import_games(target, entry, options, control, report)?;
            }
        }
        ensure!(found, "The archive contains no PGN files");
    } else if name.ends_with(".gz") || (read >= 2 && magic[..2] == [0x1f, 0x8b]) {
        import_games(
            target,
            flate2::read::MultiGzDecoder::new(file),
            options,
            control,
            report,
        )?;
    } else if name.ends_with(".pgn") || name.starts_with("https://") {
        import_games(target, file, options, control, report)?;
    } else {
        bail!("Choose a PGN, PGN.gz, PGN.zst, ZIP, 7z or Fast SQLite database");
    }
    ensure!(!control.is_cancelled(), "Cancelled");
    Ok(())
}

/// Imports every PGN inside a 7z archive, stopping at the first error.
fn import_7z(
    file: TrackedFile,
    target: &Path,
    options: &ImportOptions,
    control: &ImportControl,
    report: &impl Fn(db::ImportProgress),
) -> Result<()> {
    let mut archive = sevenz_rust2::ArchiveReader::new(file, sevenz_rust2::Password::empty())?;
    let mut found = false;
    let mut failure = None;
    archive.for_each_entries_with_decision(|entry, reader| {
        if control.is_cancelled() {
            return Ok(sevenz_rust2::EntryDecision::Stop);
        }
        if entry.is_directory() || !entry.name().to_ascii_lowercase().ends_with(".pgn") {
            return Ok(sevenz_rust2::EntryDecision::Continue);
        }
        found = true;
        // The archive library wants its own error type, so keep ours and stop.
        match import_games(target, reader, options, control, report) {
            Ok(_) => Ok(sevenz_rust2::EntryDecision::Continue),
            Err(err) => {
                failure = Some(err);
                Ok(sevenz_rust2::EntryDecision::Stop)
            }
        }
    })?;
    if let Some(err) = failure {
        return Err(err.into());
    }
    ensure!(!control.is_cancelled(), "Cancelled");
    ensure!(found, "The archive contains no PGN files");
    Ok(())
}

/// Validates a Fast database and copies a consistent snapshot without changing the source.
fn copy_local_database(source: &Path, target: &Path) -> Result<()> {
    let connection =
        rusqlite::Connection::open_with_flags(source, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    connection.prepare("SELECT id, white, black, moves, start_fen, chess960 FROM games LIMIT 0")?;
    // The position index is not checked: a copy without the current one rebuilds it.
    connection.prepare("SELECT key, value FROM meta LIMIT 0")?;
    connection.execute("VACUUM INTO ?1", [target.to_string_lossy().as_ref()])?;
    Ok(())
}

/// Installs a complete collection atomically; errors and cancellation remove all staged work.
pub fn install(
    directory: &Path,
    source: Source,
    name: &str,
    description: &str,
    options: &ImportOptions,
    control: &ImportControl,
    progress: impl Fn(InstallProgress),
) -> Result<PathBuf> {
    std::fs::create_dir_all(directory)?;
    let staged = tempfile::NamedTempFile::new_in(directory)?;
    let local_pgn = match &source {
        Source::Local(path)
            if path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("pgn")) =>
        {
            Some(path.clone())
        }
        _ => None,
    };
    let downloaded;
    let (file, filename) = match source {
        Source::Local(path) => {
            let name = path.to_string_lossy().into_owned();
            (path, name)
        }
        Source::Web(url) => {
            downloaded = download(&url, control, &progress)?;
            (downloaded.path().to_owned(), url)
        }
    };
    ensure!(!control.is_cancelled(), "Cancelled");
    if filename.to_ascii_lowercase().ends_with(".sqlite") {
        copy_local_database(&file, staged.path())?;
    } else {
        // The staged file is new and deleted on failure, so it needs no crash-safe log.
        let options = ImportOptions {
            scratch_file: true,
            ..options.clone()
        };
        import_path(
            &file,
            &filename,
            staged.path(),
            &options,
            control,
            &progress,
        )?;
    }
    {
        let mut database = Database::open(staged.path())?;
        ensure!(database.game_count()? > 0, "The file contains no games");
        database.set_details(
            name,
            if description.is_empty() && filename.starts_with("https://") {
                &filename
            } else {
                description
            },
        )?;
        if let Some(path) = &local_pgn {
            database.set_source_file(path)?;
        }
        let busy: i64 = db::open_sqlite(staged.path())?.query_row(
            "PRAGMA wal_checkpoint(TRUNCATE)",
            [],
            |row| row.get(0),
        )?;
        ensure!(busy == 0, "Database is busy");
    }
    ensure!(!control.is_cancelled(), "Cancelled");
    for number in 1_u64.. {
        let path = directory.join(format!("collection-{number}.sqlite"));
        if path.exists() {
            continue;
        }
        staged.persist_noclobber(&path)?;
        return Ok(path);
    }
    unreachable!("an unused collection name")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Zip, gzip, zstd and 7z imports keep PGN annotations and never publish invalid or cancelled collections.
    #[test]
    fn imports_archives_and_rejects_invalid_sources() {
        let dir = tempfile::tempdir().unwrap();
        let pgn = b"[Result \"1-0\"]\n\n1. e4 {A note} e5 1-0";
        let zip_path = dir.path().join("games.zip");
        let mut zip = zip::ZipWriter::new(File::create(&zip_path).unwrap());
        zip.start_file("nested/games.pgn", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(pgn).unwrap();
        zip.finish().unwrap();
        let gzip_path = dir.path().join("games.pgn.gz");
        let mut gzip = flate2::write::GzEncoder::new(
            File::create(&gzip_path).unwrap(),
            flate2::Compression::default(),
        );
        gzip.write_all(pgn).unwrap();
        gzip.finish().unwrap();
        let zstd_path = dir.path().join("games.pgn.zst");
        std::fs::write(&zstd_path, zstd::encode_all(&pgn[..], 3).unwrap()).unwrap();
        let sevenz_path = dir.path().join("games.7z");
        let mut sevenz = sevenz_rust2::ArchiveWriter::create(&sevenz_path).unwrap();
        sevenz
            .push_archive_entry(
                sevenz_rust2::ArchiveEntry::new_file("nested/games.pgn"),
                Some(&pgn[..]),
            )
            .unwrap();
        sevenz.finish().unwrap();
        let target = dir.path().join("databases");
        let options = ImportOptions {
            keep_annotations: true,
            ..Default::default()
        };
        let control = ImportControl::default();
        for source in [zip_path, gzip_path, zstd_path, sevenz_path] {
            let path = install(
                &target,
                Source::Local(source),
                "common.games",
                "",
                &options,
                &control,
                |_| {},
            )
            .unwrap();
            let database = Database::open(&path).unwrap();
            assert_eq!(database.game_count().unwrap(), 1);
            assert!(
                database
                    .game(1)
                    .unwrap()
                    .unwrap()
                    .to_pgn()
                    .contains("A note")
            );
        }
        let invalid = dir.path().join("bad.sqlite");
        std::fs::write(&invalid, b"invalid database").unwrap();
        assert!(
            install(
                &target,
                Source::Local(invalid),
                "Bad",
                "",
                &options,
                &control,
                |_| {}
            )
            .is_err()
        );
        assert_eq!(
            std::fs::read_dir(&target)
                .unwrap()
                .filter_map(|entry| entry.ok())
                .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "sqlite"))
                .count(),
            4
        );
    }

    /// Native copying reads the source without modifying it, and failed imports stay hidden.
    #[test]
    fn local_installs_are_atomic_and_preserve_the_source() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.pgn");
        std::fs::write(&source, "[Result \"1-0\"]\n\n1. e4 e5 1-0").unwrap();
        let options = ImportOptions::default();
        let control = ImportControl::default();
        let directory = dir.path().join("databases");
        let installed = install(
            &directory,
            Source::Local(source.clone()),
            "common.games",
            "common.notes",
            &options,
            &control,
            |_| {},
        )
        .unwrap();
        let copy = install(
            &directory,
            Source::Local(installed.clone()),
            "common.copy",
            "",
            &options,
            &control,
            |_| {},
        )
        .unwrap();
        assert_eq!(Database::open(&copy).unwrap().game_count().unwrap(), 1);
        assert_eq!(
            Database::open(&installed).unwrap().name().unwrap(),
            "common.games"
        );
        assert_eq!(
            Database::open(&installed).unwrap().description().unwrap(),
            "common.notes"
        );
        control.cancel();
        assert!(
            install(
                &directory,
                Source::Local(source),
                "Cancelled",
                "",
                &options,
                &control,
                |_| {}
            )
            .is_err()
        );
        assert_eq!(
            std::fs::read_dir(directory)
                .unwrap()
                .filter_map(|entry| entry.ok())
                .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "sqlite"))
                .count(),
            2
        );
    }
}
