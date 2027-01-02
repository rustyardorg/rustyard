use super::{FILLER, NEGATIONS, words_of};
use crate::registry::{Index, normalize, normalizes_to};
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::LazyLock;

type Names = HashMap<String, Vec<String>>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Dictionary {
    categories: Names,
    features: Names,
    words: Names,
}

static NAMES: LazyLock<Dictionary> =
    LazyLock::new(|| serde_json::from_str(include_str!("aliases.json")).expect("valid search dictionary"));

fn tokens(text: &str) -> Vec<String> {
    words_of(text)
        .map(|mut word| {
            word.retain(char::is_alphanumeric);
            word
        })
        .collect()
}

#[derive(Default)]
struct Phrases {
    names: HashMap<Vec<String>, &'static str>,
    compact: Vec<(String, &'static str)>,
    longest: usize,
}

static PHRASES: LazyLock<Phrases> = LazyLock::new(|| {
    let mut phrases = Phrases::default();
    for (id, names) in NAMES.categories.iter().chain(&NAMES.features).chain(&NAMES.words) {
        for name in names {
            let words = tokens(name);
            if name.chars().any(|c| matches!(c, 'ぁ'..='ヿ' | '一'..='鿿')) {
                phrases.compact.push((words.concat(), id));
            }
            phrases.longest = phrases.longest.max(words.len());
            assert!(phrases.names.insert(words, id).is_none(), "ambiguous alias {name}");
        }
    }
    phrases.compact.sort_by_key(|(name, _)| std::cmp::Reverse(name.len()));
    phrases
});

pub fn feature_aliases(id: &str) -> &'static [String] {
    NAMES.features.get(id).map_or(&[], Vec::as_slice)
}

pub(super) fn feature_id(name: &str) -> Option<&'static str> {
    let words = tokens(name);
    PHRASES
        .names
        .get(&words)
        .copied()
        .filter(|id| NAMES.features.contains_key(*id))
}

fn compact(mut word: &str) -> Option<Vec<&'static str>> {
    let mut ids = Vec::new();
    while !word.is_empty() {
        let (prefix, id) = PHRASES.compact.iter().find(|(name, _)| word.starts_with(name))?;
        ids.push(*id);
        word = &word[prefix.len()..];
    }
    Some(ids)
}

fn exact_name(index: &Index, query: &str) -> bool {
    let name = normalize(query);
    index.incumbent(query).is_some()
        || index.every_app().any(|app| {
            normalizes_to(app.id(), &name)
                || normalizes_to(&app.manifest.name, &name)
                || app.manifest.binaries.iter().any(|b| normalizes_to(b, &name))
        })
}

pub fn translated_query(index: &Index, query: &str) -> Option<String> {
    let words = tokens(query);
    let mut result = Vec::new();
    let mut changed = false;
    let mut i = 0;
    while i < words.len() {
        let longest = PHRASES.longest.min(words.len() - i);
        if let Some((id, n)) = (1..=longest)
            .rev()
            .find_map(|n| PHRASES.names.get(&words[i..i + n]).map(|id| (*id, n)))
        {
            result.push(id);
            i += n;
            changed = true;
            continue;
        }
        let word = &words[i];
        if !word.is_ascii()
            && let Some(parts) = compact(word)
        {
            result.extend(parts);
            changed = true;
        } else {
            result.push(word.as_str());
        }
        i += 1;
    }
    if !changed || result.iter().all(|w| FILLER.contains(w) || NEGATIONS.contains(w)) || exact_name(index, query) {
        return None;
    }
    Some(result.join(" ").replace('-', " "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::{CATEGORIES, parse_features};
    use crate::registry::bundled;
    use crate::search::{self, feature_ids, read, search};

    fn current() -> Index {
        let mut index = search::feature_tests::index();
        index.features = parse_features(include_str!("../../../../registry/features.toml"), &index.incumbents).unwrap();
        index
    }

    #[test]
    fn dictionary_points_at_real_categories_and_features() {
        let index = current();
        assert_eq!(NAMES.categories.len(), CATEGORIES.len());
        for id in CATEGORIES {
            for name in &NAMES.categories[id] {
                assert_eq!(translated_query(&index, name).as_deref(), Some(id), "{name}");
            }
        }
        for (id, names) in &NAMES.features {
            assert!(index.feature(id).is_some(), "{id}");
            for name in names {
                assert_eq!(feature_ids(&index, &[name]).unwrap(), [id.as_str()]);
                let reading = read(&index, name);
                assert_eq!(reading.features.len(), 1, "{name}");
                assert_eq!(&reading.features[0].feature.id, id, "{name}");
                assert!(reading.without.is_empty());
            }
        }
    }

    #[test]
    fn localized_queries_rank_like_english_with_and_without_feature_data() {
        let mut plain = Index::parse(bundled().as_bytes()).unwrap();
        plain.features.clear();
        for index in [plain, current()] {
            let english = search(&index, "terminal with tabs", None);
            assert!(!english.is_empty());
            for query in [
                "ТЕРМИНАЛ с вкладками",
                "термінал з вкладками",
                "sekmeli terminal",
                "SEKMELİ TERMİNAL",
                "terminal có nhiều thẻ",
                "タブ付きターミナル",
                "带标签页的终端",
            ] {
                assert_eq!(search(&index, query, None), english, "{query}");
            }
            assert_eq!(
                search(&index, "без телеметрии", None),
                search(&index, "no telemetry", None)
            );
        }
    }

    #[test]
    fn a_negative_phrase_can_name_a_wanted_feature() {
        let index = current();
        let reading = read(&index, "редактор без телеметрии и без плагинов");
        assert_eq!(reading.features[0].feature.id, "no-telemetry");
        assert_eq!(reading.without[0].feature.id, "plugins");
        assert_eq!(reading.other_words, ["editor"]);
        assert_eq!(
            feature_ids(&index, &["без телеметрии", "no tracking"]).unwrap(),
            ["no-telemetry"]
        );
        let mut old = Index::parse(bundled().as_bytes()).unwrap();
        old.features.clear();
        assert!(feature_ids(&old, &["без телеметрии"]).is_err());
    }

    #[test]
    fn exact_program_names_and_unknown_words_are_not_translated() {
        let mut index = current();
        index.apps[0].manifest.name = "Вкладки".into();
        index.apps[1].manifest.binaries.push("темы".into());
        index.incumbents[0].aliases.push("Терминал".into());
        for name in ["вкладки", "темы", "терминал", "истерминал", "新タブ名称", "grep", "с"]
        {
            assert!(translated_query(&index, name).is_none(), "{name}");
        }
        assert_eq!(search(&index, "вкладки", None)[0].app.id(), index.apps[0].id());
        assert_eq!(translated_query(&index, "вкладки zed").as_deref(), Some("tabs zed"));
    }
}
