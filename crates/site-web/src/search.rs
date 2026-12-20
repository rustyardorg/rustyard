//! The front page's search. The page carries the registry cut down to what
//! search reads; the browser runs the same [`search::search`] and
//! [`search::find`] as `rustyard search`, so both rank alike.

use rustyard_core::api::{self, Coverage};
use rustyard_core::features::Feature;
use rustyard_core::platform::Os;
use rustyard_core::registry::Index;
use rustyard_core::search::{self, Found, Hit, Query};
use serde_json::{Value, json};
use wasm_bindgen::prelude::*;

/// The registry the front page carries, ready to search.
#[wasm_bindgen]
pub struct Search {
    index: Index,
}

#[wasm_bindgen]
impl Search {
    /// Reads the page's search data (`search_data` in rustyard-site).
    #[wasm_bindgen(constructor)]
    pub fn new(data: &str) -> Result<Search, JsError> {
        Ok(Search::from_index(serde_json::from_str(data)?))
    }

    /// Apps for `query`, best first, as JSON:
    /// `[{"id", "category", "score", "replaces": {"name", "relation"} | null}]`.
    /// `os` is `windows`, `macos` or `linux`; anything else ranks for no system.
    pub fn run(&self, query: &str, os: &str) -> String {
        let hits: Vec<Value> = self.hits(query, parse_os(os)).iter().map(hit_json).collect();
        Value::Array(hits).to_string()
    }

    /// Apps for `query` known to have every feature in `need` (ids, comma
    /// separated), as `rustyard search --need` finds them, as JSON:
    /// `{"hits": [{"id", "category", "score", "replaces", "coverage"}],
    /// "unknown_left_out"}`. `category` and `works_on` narrow the apps, and
    /// `unknown_left_out` counts only those.
    #[wasm_bindgen(js_name = find)]
    pub fn find_json(
        &self,
        query: &str,
        os: &str,
        category: &str,
        works_on: &str,
        need: &str,
        include_unknown: bool,
    ) -> String {
        let q = query_for(query, parse_os(os), category, parse_os(works_on), need, include_unknown);
        let found = self.find(&q);
        let needed = self.needed(&q);
        let hits: Vec<Value> = found
            .hits
            .iter()
            .map(|h| {
                let mut hit = hit_json(h);
                hit["coverage"] = json!(api::coverage(h.app, &needed, q.os));
                hit
            })
            .collect();
        json!({ "hits": hits, "unknown_left_out": found.unknown_left_out }).to_string()
    }
}

fn hit_json(h: &Hit) -> Value {
    json!({
        "id": h.app.id(),
        "category": h.app.manifest.category,
        "score": h.score,
        "replaces": h.replaces.as_ref().map(|(name, relation)| json!({ "name": name, "relation": relation })),
    })
}

/// A search for the catalog: `need` holds feature ids, comma separated.
pub fn query_for(
    text: &str,
    os: Option<Os>,
    category: &str,
    works_on: Option<Os>,
    need: &str,
    include_unknown: bool,
) -> Query {
    Query {
        text: text.to_owned(),
        os,
        filter: search::Filter {
            os: works_on,
            ..search::Filter::default()
        },
        category: Some(category.to_owned()).filter(|c| !c.is_empty()),
        need: need_ids(need),
        include_unknown,
        ..Query::default()
    }
}

/// The ids in a comma-separated list, each once.
pub fn need_ids(list: &str) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    for id in list.split(',').map(str::trim).filter(|id| !id.is_empty()) {
        if !ids.iter().any(|i| i == id) {
            ids.push(id.to_owned());
        }
    }
    ids
}

impl Search {
    pub fn from_index(index: Index) -> Search {
        Search { index }
    }

    pub fn hits(&self, query: &str, os: Option<Os>) -> Vec<Hit<'_>> {
        search::search(&self.index, query, os)
    }

    pub fn find(&self, q: &Query) -> Found<'_> {
        search::find(&self.index, q)
    }

    /// The features `q` needs that the index lists.
    pub fn needed(&self, q: &Query) -> Vec<&Feature> {
        q.need.iter().filter_map(|id| self.index.feature(id)).collect()
    }

    /// What a card says of the features `q` needs, when it does not fully
    /// have them all: "Split panes partly, Themes unknown".
    pub fn cover_note(&self, coverage: &Coverage) -> String {
        let mut parts = Vec::new();
        if !coverage.partly.is_empty() {
            parts.push(format!("{} partly", and_list(&self.names(&coverage.partly))));
        }
        if !coverage.unknown.is_empty() {
            parts.push(format!("{} unknown", and_list(&self.names(&coverage.unknown))));
        }
        parts.join(", ")
    }

    /// The line under the count when apps are left out, or kept, only
    /// because no claim says whether they have a needed feature, and what
    /// its button says. `None` when no app is.
    pub fn unknown_line(&self, q: &Query, found: &Found, kept: usize) -> Option<(String, &'static str)> {
        let features = or_list(&self.names(&q.need));
        if q.include_unknown {
            return match kept {
                0 => None,
                1 => Some((
                    format!("1 of these apps has no claim yet for {features}: unknown, not missing."),
                    "Hide it",
                )),
                n => Some((
                    format!("{n} of these apps have no claim yet for {features}: unknown, not missing."),
                    "Hide them",
                )),
            };
        }
        let more = if found.hits.is_empty() { "" } else { " more" };
        let (apps, button) = match found.unknown_left_out {
            0 => return None,
            1 => (format!("1{more} app has"), "Show it too"),
            n => (format!("{n}{more} apps have"), "Show them too"),
        };
        Some((
            format!("{apps} no claim yet for {features}: unknown, not missing."),
            button,
        ))
    }

    fn names(&self, ids: &[String]) -> Vec<String> {
        ids.iter().map(|id| self.index.feature_name(id).to_owned()).collect()
    }
}

fn and_list(items: &[String]) -> String {
    join(items, "and")
}

fn or_list(items: &[String]) -> String {
    join(items, "or")
}

fn join(items: &[String], word: &str) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} {word} {last}", rest.join(", ")),
    }
}

pub fn parse_os(os: &str) -> Option<Os> {
    serde_json::from_value(Value::String(os.to_owned())).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustyard_core::{features, registry};

    fn bundled() -> Search {
        Search::from_index(Index::parse(registry::bundled().as_bytes()).unwrap())
    }

    #[test]
    fn answers_like_the_cli_search() {
        let index = Index::parse(registry::bundled().as_bytes()).unwrap();
        let hits: Vec<Value> = serde_json::from_str(&bundled().run("grep", "linux")).unwrap();
        let want = search::search(&index, "grep", Some(Os::Linux));
        assert_eq!(hits.len(), want.len());
        assert_eq!(hits[0]["id"], "ripgrep");
        assert_eq!(hits[0]["score"], want[0].score);
        assert_eq!(hits[0]["replaces"], json!({ "name": "grep", "relation": "direct" }));
        assert_eq!(hits[0]["category"], json!(want[0].app.manifest.category));
    }

    const FEATURES: &str = include_str!("../../../registry/features.toml");

    /// The bundled index with every feature and the claims of a few
    /// editors and terminals.
    fn with_claims() -> Index {
        let mut index = Index::parse(registry::bundled().as_bytes()).unwrap();
        index.features = features::parse_features(FEATURES, &index.incumbents).unwrap();
        for (id, text) in [
            ("zed", include_str!("../../../registry/claims/zed.toml")),
            ("helix", include_str!("../../../registry/claims/helix.toml")),
            ("alacritty", include_str!("../../../registry/claims/alacritty.toml")),
        ] {
            let app = index.apps.iter_mut().find(|a| a.id() == id).unwrap();
            app.meta.features = features::parse_claims(text, &app.manifest, &index.features).unwrap();
        }
        index
    }

    /// The claims as the front page carries them: no quote, note or
    /// evidence.
    fn cut_down(index: &Index) -> String {
        let mut data = serde_json::to_value(index).unwrap();
        for app in data["apps"].as_array_mut().unwrap() {
            let claims = app["meta"].get_mut("features").and_then(Value::as_array_mut);
            for claim in claims.into_iter().flatten() {
                let claim = claim.as_object_mut().unwrap();
                claim.retain(|k, _| ["feature", "state", "source", "os"].contains(&k.as_str()));
                claim.insert("evidence".into(), json!(""));
            }
        }
        data.to_string()
    }

    #[test]
    fn feature_words_rank_like_the_cli_search() {
        let index = with_claims();
        let site = Search::new(&cut_down(&index)).unwrap();
        assert_eq!(site.index.features.len(), index.features.len());
        assert_eq!(
            site.index.app("zed").unwrap().meta.features.len(),
            index.app("zed").unwrap().meta.features.len()
        );
        for q in [
            "editor with vi mode",
            "vi mode",
            "terminal with gpu rendering",
            "editor without telemetry",
        ] {
            let hits: Vec<Value> = serde_json::from_str(&site.run(q, "linux")).unwrap();
            let want = search::search(&index, q, Some(Os::Linux));
            let ids = |hits: &[Value]| -> Vec<(String, i64)> {
                hits.iter()
                    .map(|h| (h["id"].as_str().unwrap().to_owned(), h["score"].as_i64().unwrap()))
                    .collect()
            };
            let want: Vec<(String, i64)> = want.iter().map(|h| (h.app.id().to_owned(), h.score)).collect();
            assert_eq!(ids(&hits), want, "{q}");
        }
        let zed = |search: &Search| {
            let hits: Vec<Value> = serde_json::from_str(&search.run("editor with vi mode", "linux")).unwrap();
            hits.iter().position(|h| h["id"] == "zed")
        };
        assert_eq!(zed(&site), Some(0), "its claim ranks zed first");
        assert_ne!(zed(&bundled()), Some(0));
    }

    fn found(site: &Search, query: &str, category: &str, need: &str, include_unknown: bool) -> Value {
        serde_json::from_str(&site.find_json(query, "linux", category, "", need, include_unknown)).unwrap()
    }

    fn ids(found: &Value) -> Vec<&str> {
        found["hits"]
            .as_array()
            .unwrap()
            .iter()
            .map(|h| h["id"].as_str().unwrap())
            .collect()
    }

    #[test]
    fn needed_features_find_like_the_cli_search() {
        let index = with_claims();
        let site = Search::new(&cut_down(&index)).unwrap();
        for (text, need, include_unknown) in [
            ("", "vim-keybindings", false),
            ("editor", "vim-keybindings", false),
            ("", "vim-keybindings,themes", false),
            ("", "vim-keybindings", true),
            ("terminal", "gpu-rendering", true),
        ] {
            let q = Query {
                text: text.into(),
                os: Some(Os::Linux),
                need: need_ids(need),
                include_unknown,
                ..Query::default()
            };
            let want = search::find(&index, &q);
            let got = found(&site, text, "", need, include_unknown);
            let want_ids: Vec<&str> = want.hits.iter().map(|h| h.app.id()).collect();
            assert_eq!(ids(&got), want_ids, "{text} {need} {include_unknown}");
            assert_eq!(got["unknown_left_out"], want.unknown_left_out, "{text} {need}");
        }
        let vi = found(&site, "", "", "vim-keybindings", false);
        assert_eq!(ids(&vi), ["zed", "alacritty", "helix"], "known to have it fully first");
        assert_eq!(vi["hits"][2]["coverage"]["partly"], json!(["vim-keybindings"]));
        assert_eq!(vi["unknown_left_out"], index.apps.len() - 3);
        let all = found(&site, "", "", "vim-keybindings", true);
        assert_eq!(ids(&all).len(), index.apps.len());
        assert_eq!(all["unknown_left_out"], 0);
        assert_eq!(all["hits"][3]["coverage"]["unknown"], json!(["vim-keybindings"]));
    }

    #[test]
    fn a_category_counts_only_its_own_unknown_apps() {
        let index = with_claims();
        let site = Search::from_index(index.clone());
        let terminal = |a: &&rustyard_core::registry::App| a.manifest.category.as_deref() == Some("terminal");
        let in_terminal = index.apps.iter().filter(terminal).count();
        let found = found(&site, "", "terminal", "vim-keybindings", false);
        assert_eq!(ids(&found), ["alacritty"]);
        assert_eq!(found["unknown_left_out"], in_terminal - 1);
        let q = query_for("", Some(Os::Linux), "terminal", None, "vim-keybindings", false);
        assert_eq!(q.category.as_deref(), Some("terminal"));
        assert_eq!(query_for("", None, "", None, "", false).category, None);
    }

    #[test]
    fn works_on_leaves_out_apps_for_other_systems() {
        let site = Search::from_index(with_claims());
        let everywhere: Value =
            serde_json::from_str(&site.find_json("", "linux", "", "", "vim-keybindings", true)).unwrap();
        let on_windows: Value =
            serde_json::from_str(&site.find_json("", "linux", "", "windows", "vim-keybindings", true)).unwrap();
        let windows = ids(&on_windows);
        assert!(windows.len() < ids(&everywhere).len());
        for id in windows {
            assert!(site.index.app(id).unwrap().supports(Os::Windows), "{id}");
        }
    }

    #[test]
    fn needs_are_read_from_a_list() {
        assert_eq!(need_ids("splits, themes,,splits"), ["splits", "themes"]);
        assert!(need_ids("").is_empty());
    }

    #[test]
    fn cards_say_what_is_not_fully_known() {
        let site = Search::from_index(with_claims());
        let cover = |partly: &[&str], unknown: &[&str]| {
            site.cover_note(&Coverage {
                has: vec!["themes".into()],
                partly: partly.iter().map(|s| s.to_string()).collect(),
                unknown: unknown.iter().map(|s| s.to_string()).collect(),
                ..Coverage::default()
            })
        };
        assert_eq!(cover(&[], &[]), "", "nothing when it has them all");
        assert_eq!(cover(&["splits"], &[]), "Split panes partly");
        assert_eq!(cover(&[], &["splits", "tabs"]), "Split panes and Tabs unknown");
        assert_eq!(
            cover(&["vim-keybindings"], &["splits", "tabs", "themes"]),
            "Vim keybindings partly, Split panes, Tabs and Themes unknown"
        );
    }

    #[test]
    fn says_how_many_apps_no_claim_speaks_of() {
        let site = Search::from_index(with_claims());
        let line = |need: &str, include_unknown: bool, category: &str| {
            let q = query_for("", Some(Os::Linux), category, None, need, include_unknown);
            let found = site.find(&q);
            let needed = site.needed(&q);
            let kept = found
                .hits
                .iter()
                .filter(|h| !api::coverage(h.app, &needed, q.os).unknown.is_empty())
                .count();
            site.unknown_line(&q, &found, kept)
        };
        let n = site.index.apps.len() - 3;
        assert_eq!(
            line("vim-keybindings", false, ""),
            Some((
                format!("{n} more apps have no claim yet for Vim keybindings: unknown, not missing."),
                "Show them too"
            ))
        );
        assert_eq!(
            line("vim-keybindings", true, ""),
            Some((
                format!("{n} of these apps have no claim yet for Vim keybindings: unknown, not missing."),
                "Hide them"
            ))
        );
        let (two, _) = line("vim-keybindings,splits", false, "").unwrap();
        assert!(two.contains("for Vim keybindings or Split panes:"), "{two}");
        let (none_known, _) = line("collaboration,tui", false, "").unwrap();
        assert!(
            none_known.starts_with(&format!("{} apps have", site.index.apps.len())),
            "{none_known}"
        );
    }

    #[test]
    fn an_unknown_system_ranks_for_none() {
        assert_eq!(parse_os("macos"), Some(Os::Macos));
        assert_eq!(parse_os(""), None);
        assert_eq!(parse_os("MacOS"), None);
        assert_eq!(bundled().run("zed", "beos"), bundled().run("zed", ""));
    }
}
