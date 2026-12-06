//! Interface translations. Each language has a catalogue in `locales/<code>.toml` that
//! maps structured keys (`screen.file.name`) to its text. English is the reference
//! catalogue and the fallback for keys another language has not translated yet.
//! To add a language, add its catalogue and a `Language` variant.
use std::collections::HashMap;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering};

use serde::{Deserialize, Serialize};

use crate::DisplayName;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Language {
    #[default]
    #[serde(rename = "en")]
    English,
    #[serde(rename = "de")]
    German,
    #[serde(rename = "zh")]
    Chinese,
}

impl Language {
    pub const ALL: [Self; 3] = [Self::English, Self::German, Self::Chinese];
    pub fn code(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::German => "de",
            Self::Chinese => "zh",
        }
    }
}

impl DisplayName for Language {
    fn name(&self) -> &'static str {
        match self {
            Self::English => "English",
            Self::German => "Deutsch",
            Self::Chinese => "简体中文",
        }
    }
}

static LANGUAGE: AtomicU8 = AtomicU8::new(0);

/// Set before constructing views, or refresh views after changing the language.
pub fn set_language(language: Language) {
    LANGUAGE.store(language as u8, Ordering::Relaxed);
}

/// The catalogue for each language: dotted keys such as `analyse.engines_panel.expand`
/// mapped to the text shown. English is a catalogue like any other.
fn catalog(language: Language) -> &'static HashMap<String, String> {
    static ENGLISH: OnceLock<HashMap<String, String>> = OnceLock::new();
    static GERMAN: OnceLock<HashMap<String, String>> = OnceLock::new();
    static CHINESE: OnceLock<HashMap<String, String>> = OnceLock::new();
    match language {
        Language::English => ENGLISH.get_or_init(|| parse(include_str!("../locales/en.toml"))),
        Language::German => GERMAN.get_or_init(|| parse(include_str!("../locales/de.toml"))),
        Language::Chinese => CHINESE.get_or_init(|| parse(include_str!("../locales/zh.toml"))),
    }
}

/// English wording mapped back to its key, for text that arrives in English rather
/// than as a key: default tag and database names stored on disk, and messages from the
/// crates that have no translations.
fn english_keys() -> &'static HashMap<&'static str, &'static str> {
    static KEYS: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    KEYS.get_or_init(|| {
        catalog(Language::English)
            .iter()
            .map(|(key, text)| (text.as_str(), key.as_str()))
            .collect()
    })
}

/// Reads a catalogue file, flattening its tables into dotted keys.
fn parse(source: &str) -> HashMap<String, String> {
    fn flatten(prefix: &str, table: &toml::Table, out: &mut HashMap<String, String>) {
        for (name, value) in table {
            let key = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{prefix}.{name}")
            };
            match value {
                toml::Value::String(text) => {
                    out.insert(key, text.clone());
                }
                toml::Value::Table(table) => flatten(&key, table, out),
                _ => {}
            }
        }
    }
    let table: toml::Table = source.parse().expect("a locale catalogue is valid TOML");
    let mut out = HashMap::new();
    flatten("", &table, &mut out);
    out
}

/// The text for `key` in `language`, falling back to English when the language has no
/// entry. English wording is accepted in place of a key, and anything else, such as an
/// engine or player name, is returned unchanged.
pub fn translate(language: Language, key: &str) -> &str {
    let key = english_keys().get(key).copied().unwrap_or(key);
    catalog(language)
        .get(key)
        .or_else(|| catalog(Language::English).get(key))
        .map_or(key, String::as_str)
}

/// The text for `key` in the current language.
pub fn t(key: &str) -> &str {
    let index = usize::from(LANGUAGE.load(Ordering::Relaxed));
    let language = Language::ALL.get(index).copied().unwrap_or_default();
    translate(language, key)
}

/// Translates a message with `{}` placeholders, then fills them with `args` in order,
/// so formatted messages such as "Imported {} games." are translated too.
pub fn tf(key: &str, args: &[&str]) -> String {
    let mut out = String::new();
    let mut parts = t(key).split("{}");
    if let Some(first) = parts.next() {
        out.push_str(first);
    }
    for (index, part) in parts.enumerate() {
        out.push_str(args.get(index).copied().unwrap_or(""));
        out.push_str(part);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn translations_and_fallback() {
        assert_eq!(
            translate(Language::German, "common.settings"),
            "Einstellungen"
        );
        assert_eq!(translate(Language::English, "common.settings"), "Settings");
        assert_eq!(translate(Language::German, "Settings"), "Einstellungen");
        assert_eq!(translate(Language::German, "Stockfish 18"), "Stockfish 18");
        assert_eq!(translate(Language::Chinese, "common.settings"), "设置");
    }

    #[test]
    fn templates_fill_placeholders_in_order() {
        assert_eq!(
            tf("database.download.new_games_already_stored", &["3", "10"]),
            "3 new games, 10 already stored"
        );
        assert_eq!(tf("common.settings", &["x"]), "Settings");
    }

    #[test]
    fn every_translation_has_an_english_original_with_the_same_placeholders() {
        let english = catalog(Language::English);
        for language in Language::ALL {
            for (key, text) in catalog(language) {
                let original = english.get(key).unwrap_or_else(|| {
                    panic!("{} has {key}, which en.toml lacks", language.code())
                });
                assert_eq!(
                    text.matches("{}").count(),
                    original.matches("{}").count(),
                    "{key} in {}",
                    language.code()
                );
            }
        }
    }

    /// Every dotted key the interface code names must exist in the English catalogue,
    /// so a typo or a forgotten entry fails here instead of showing the key.
    #[test]
    fn keys_in_the_code_exist() {
        let english = catalog(Language::English);
        let tables: Vec<&str> = english
            .keys()
            .filter_map(|key| key.split('.').next())
            .collect();
        let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let mut missing = Vec::new();
        for dir in ["app/src", "ui/src"] {
            visit(&crates.join(dir), &mut |path, source| {
                for literal in source.split('"').skip(1).step_by(2) {
                    let looks_like_key = literal.contains('.')
                        && literal.chars().all(|c| {
                            c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '.'
                        })
                        && tables.contains(&literal.split('.').next().unwrap_or(""))
                        && !literal.ends_with('.')
                        && !is_file_name(literal);
                    if looks_like_key && !english.contains_key(literal) {
                        missing.push(format!("{}: {literal}", path.display()));
                    }
                }
            });
        }
        assert!(
            missing.is_empty(),
            "keys missing from en.toml:\n{}",
            missing.join("\n")
        );
    }

    /// File names such as `puzzles.sqlite` look like keys of the screen they belong to.
    fn is_file_name(literal: &str) -> bool {
        let extension = literal.rsplit('.').next().unwrap_or_default();
        ["sqlite", "csv", "zst", "json", "toml", "pgn"].contains(&extension)
    }

    fn visit(dir: &Path, check: &mut dyn FnMut(&Path, &str)) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                visit(&path, check);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                check(&path, &std::fs::read_to_string(&path).unwrap());
            }
        }
    }
}
