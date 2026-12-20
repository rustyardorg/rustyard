//! Feature filters on search results and category pages: chips that require
//! features, as `rustyard search --need` does, and what is said about apps
//! no claim speaks of.

use super::*;
use iced::widget::{Row, column};
use rustyard_core::api;
use rustyard_core::features::{Feature, state_of};

/// Chips shown before "More".
const CHIPS: usize = 8;

/// Apps no claim speaks of for a feature asked for: left out of the list,
/// or listed after the others when asked to.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Unknown {
    pub left_out: usize,
    pub listed: usize,
}

fn and_list(items: &[&str]) -> String {
    match items {
        [] => String::new(),
        [one] => one.to_string(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

fn or_list(items: &[&str]) -> String {
    match items {
        [] => String::new(),
        [one] => one.to_string(),
        [rest @ .., last] => format!("{} or {last}", rest.join(", ")),
    }
}

impl Rustyard {
    /// The category of the list on screen: a category's page narrows to it,
    /// search results do not.
    pub(super) fn list_category(&self) -> Option<&str> {
        match self.query.trim().is_empty() {
            true => self.category.as_deref(),
            false => None,
        }
    }

    /// The features offered as filters for the list on screen: those at
    /// least one app is known to have that apply to its category, the ones
    /// most apps are known to have first.
    pub(super) fn feature_chips(&self) -> Vec<&Feature> {
        let mut records: Vec<_> = api::features_for(&self.index, self.list_category())
            .into_iter()
            .filter(|f| f.apps > 0)
            .collect();
        records.sort_by_key(|f| std::cmp::Reverse(f.apps));
        records.iter().filter_map(|f| self.index.feature(&f.id)).collect()
    }

    /// Requires `id` in the list on screen, or stops requiring it.
    pub(super) fn toggle_need(&mut self, id: String) {
        match self.need.iter().position(|n| *n == id) {
            Some(at) => {
                self.need.remove(at);
            }
            None if self.need.len() < search::MOST_FEATURES => self.need.push(id),
            None => {}
        }
        if self.need.is_empty() {
            self.include_unknown = false;
        }
        self.shown = PAGE;
    }

    pub(super) fn clear_needs(&mut self) {
        self.need.clear();
        self.include_unknown = false;
    }

    /// Keeps the features asked for that still apply to `category` and are
    /// still in the index.
    pub(super) fn keep_needs_for(&mut self, category: Option<&str>) {
        let index = self.index.clone();
        self.need.retain(|id| {
            index
                .feature(id)
                .is_some_and(|f| category.is_none() || f.applies_to_category(category))
        });
        if self.need.is_empty() {
            self.include_unknown = false;
        }
    }

    /// A search of the index as the list on screen asks for it: `text` in
    /// `category`, with the features pressed, ranked for this computer.
    pub(super) fn list_query(&self, text: &str, category: Option<&str>, desktop_only: bool) -> search::Query {
        search::Query {
            text: text.to_string(),
            os: Some(self.host.platform.os),
            filter: search::Filter {
                gui: desktop_only.then_some(true),
                ..search::Filter::default()
            },
            category: category.map(str::to_string),
            need: self.need.clone(),
            include_unknown: self.include_unknown,
            ..search::Query::default()
        }
    }

    pub(super) fn unknowns(&self, found: &search::Found) -> Unknown {
        let os = Some(self.host.platform.os);
        Unknown {
            left_out: found.unknown_left_out,
            listed: found
                .hits
                .iter()
                .filter(|h| self.need.iter().any(|f| state_of(h.app, f, os).is_none()))
                .count(),
        }
    }

    fn needed_names(&self) -> Vec<&str> {
        self.need
            .iter()
            .filter_map(|id| self.index.feature(id))
            .map(|f| f.name.as_str())
            .collect()
    }

    /// What is known of the features pressed for `app`, in a few words:
    /// "Split panes partly", "Split panes unknown". `None` when it is known
    /// to have them all, or none is pressed.
    pub(super) fn coverage_note(&self, app: &App) -> Option<String> {
        let parts = self.coverage_parts(app);
        (!parts.is_empty()).then(|| parts.join(", "))
    }

    /// The parts of [`Self::coverage_note`], one for each way of having.
    pub(super) fn coverage_parts(&self, app: &App) -> Vec<String> {
        if self.need.is_empty() {
            return Vec::new();
        }
        let needed: Vec<&Feature> = self.need.iter().filter_map(|id| self.index.feature(id)).collect();
        let c = api::coverage(app, &needed, Some(self.host.platform.os));
        let names = |ids: &[String]| and_list(&ids.iter().map(|id| self.index.feature_name(id)).collect::<Vec<_>>());
        let mut parts = Vec::new();
        if !c.partly.is_empty() {
            parts.push(format!("{} partly", names(&c.partly)));
        }
        if !c.lacks.is_empty() {
            parts.push(format!("lacks {}", names(&c.lacks)));
        }
        if !c.planned.is_empty() {
            parts.push(format!("{} planned", names(&c.planned)));
        }
        if !c.unknown.is_empty() {
            parts.push(format!("{} unknown", names(&c.unknown)));
        }
        parts
    }

    /// The line under a list about apps no claim speaks of, in the words of
    /// `rustyard search`. `known` is how many apps the list has besides.
    pub(super) fn unknown_line(&self, known: usize, unknown: Unknown) -> Option<String> {
        let names = or_list(&self.needed_names());
        if unknown.left_out > 0 {
            let more = if known == 0 { "" } else { " more" };
            let apps = match unknown.left_out {
                1 => format!("1{more} app has"),
                n => format!("{n}{more} apps have"),
            };
            return Some(format!("{apps} no claim yet for {names}: unknown, not missing."));
        }
        let apps = match unknown.listed {
            0 => return None,
            1 => "1 of these apps has".to_string(),
            n => format!("{n} of these apps have"),
        };
        Some(format!("{apps} no claim yet for {names}: unknown, not missing."))
    }

    /// The unknown line with a button to list those apps too, or to hide
    /// them again.
    pub(super) fn unknown_note(&self, known: usize, unknown: Unknown) -> Option<Element<'_, Message>> {
        let line = self.unknown_line(known, unknown)?;
        let (label, show) = match unknown.left_out {
            0 => ("Hide them", false),
            _ => ("Show them too", true),
        };
        Some(
            row![
                muted(line).size(13.5).width(FILL),
                button(text(label).size(13))
                    .padding([6, 14])
                    .style(style::secondary)
                    .on_press(Message::IncludeUnknown(show)),
            ]
            .spacing(12)
            .align_y(Alignment::Center)
            .into(),
        )
    }

    /// "No app here is known to have Split panes yet."
    pub(super) fn none_known(&self) -> String {
        format!("No app here is known to have {} yet.", and_list(&self.needed_names()))
    }

    /// A row of toggles, one for each feature offered, the first
    /// [`CHIPS`] and those pressed, with "More" for the rest. `None` when no
    /// app is known to have any.
    pub(super) fn feature_filters(&self) -> Option<Element<'_, Message>> {
        let chips = self.feature_chips();
        if chips.is_empty() {
            return None;
        }
        let mut r = Row::new().spacing(8).align_y(Alignment::Center);
        for (i, f) in chips.iter().enumerate() {
            if self.all_features || i < CHIPS || self.need.contains(&f.id) {
                r = r.push(self.feature_chip(f));
            }
        }
        if chips.len() > CHIPS {
            let label = if self.all_features { "Fewer" } else { "More" };
            r = r.push(
                button(text(label).size(13).height(FILL).align_y(Alignment::Center))
                    .height(30)
                    .padding([0, 6])
                    .style(style::link)
                    .on_press(Message::MoreFeatures),
            );
        }
        if !self.need.is_empty() {
            r = r.push(
                button(text("Clear").size(13).height(FILL).align_y(Alignment::Center))
                    .height(30)
                    .padding([0, 6])
                    .style(style::link)
                    .on_press(Message::ClearNeeds),
            );
        }
        Some(
            column![caps("Must have"), r.wrap().vertical_spacing(8)]
                .spacing(8)
                .into(),
        )
    }

    fn feature_chip<'a>(&self, f: &'a Feature) -> Element<'a, Message> {
        let on = self.need.contains(&f.id);
        let chip = button(text(f.name.as_str()).size(13).height(FILL).align_y(Alignment::Center))
            .height(30)
            .padding([0, 12])
            .style(style::filter(on))
            .on_press(Message::Need(f.id.clone()));
        match &f.description {
            Some(d) => tooltip(
                chip,
                container(text(d.as_str()).size(12))
                    .padding([7, 10])
                    .max_width(320)
                    .style(style::hint),
                tooltip::Position::Bottom,
            )
            .gap(6)
            .into(),
            None => chip.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Four features, and claims for a few terminals and editors.
    fn opened() -> Rustyard {
        let dir = std::env::temp_dir().join(format!("rustyard-gui-needs-test-{}", std::process::id()));
        let mut app = Rustyard::boot_in(Paths::under(dir)).0;
        app.index = Arc::new(crate::cli::tests::featured());
        app
    }

    fn chip_ids(app: &Rustyard) -> Vec<&str> {
        app.feature_chips().iter().map(|f| f.id.as_str()).collect()
    }

    fn listed(app: &Rustyard) -> Vec<String> {
        let apps = match app.query.is_empty() {
            true => app.browsed().0,
            false => app.found(usize::MAX).1.into_iter().map(|(a, _)| a).collect(),
        };
        apps.iter().map(|a| a.id().to_string()).collect()
    }

    fn unknown(app: &Rustyard) -> Unknown {
        match app.query.is_empty() {
            true => app.browsed().1,
            false => app.found(usize::MAX).2,
        }
    }

    #[test]
    fn chips_show_only_features_some_app_is_known_to_have() {
        let mut app = opened();
        Arc::make_mut(&mut app.index).features.push(Feature {
            id: "tabs".into(),
            name: "Tabs".into(),
            aliases: Vec::new(),
            applies_to: Vec::new(),
            description: None,
            renamed_from: Vec::new(),
        });
        let _ = app.update(Message::Query("terminal".into()));
        assert_eq!(
            chip_ids(&app),
            ["gpu-rendering", "splits", "vim-keybindings", "terminal-images"],
            "the most known first, and none for tabs, which no app claims"
        );
        assert!(app.feature_filters().is_some());

        Arc::make_mut(&mut app.index).features.clear();
        assert!(chip_ids(&app).is_empty());
        assert!(app.feature_filters().is_none(), "no row at all");
        let _ = app.view();
    }

    #[test]
    fn a_category_offers_only_the_features_that_apply_to_it() {
        let mut app = opened();
        let _ = app.update(Message::Category(Some("terminal".into())));
        assert_eq!(chip_ids(&app), ["gpu-rendering", "splits", "terminal-images"]);
    }

    #[test]
    fn pressing_chips_narrows_the_results_to_apps_known_to_have_them_all() {
        let mut app = opened();
        let _ = app.update(Message::Query("terminal".into()));
        let everything = listed(&app);
        let _ = app.update(Message::Need("gpu-rendering".into()));
        let gpu = listed(&app);
        assert!(gpu.len() < everything.len());
        assert!(
            gpu.iter()
                .all(|id| ["alacritty", "wezterm", "rio"].contains(&id.as_str()))
        );
        let _ = app.update(Message::Need("splits".into()));
        assert_eq!(
            listed(&app),
            ["wezterm", "rio"],
            "all fully first, alacritty lacks splits"
        );
        let _ = app.view();
        let _ = app.update(Message::Need("splits".into()));
        assert_eq!(listed(&app), gpu, "pressed again, it is released");
        let _ = app.update(Message::ClearNeeds);
        assert_eq!(listed(&app), everything);
    }

    #[test]
    fn a_category_page_with_chips_lists_only_apps_known_to_have_them() {
        let mut app = opened();
        let _ = app.update(Message::Category(Some("terminal".into())));
        let _ = app.update(Message::Need("splits".into()));
        assert_eq!(listed(&app), ["wezterm", "rio"]);
        let _ = app.view();
    }

    #[test]
    fn apps_left_out_as_unknown_are_counted_and_can_be_shown() {
        let mut app = opened();
        let _ = app.update(Message::Query("terminal".into()));
        let _ = app.update(Message::Need("splits".into()));
        let left_out = unknown(&app).left_out;
        assert!(left_out > 1);
        assert_eq!(
            app.unknown_line(2, unknown(&app)).unwrap(),
            format!("{left_out} more apps have no claim yet for Split panes: unknown, not missing.")
        );
        assert_eq!(
            app.unknown_line(0, Unknown { left_out: 1, listed: 0 }).unwrap(),
            "1 app has no claim yet for Split panes: unknown, not missing."
        );

        let _ = app.update(Message::IncludeUnknown(true));
        assert_eq!(listed(&app).len(), 2 + left_out);
        assert_eq!(listed(&app)[..2], ["wezterm", "rio"], "the known ones first");
        assert_eq!(
            unknown(&app),
            Unknown {
                left_out: 0,
                listed: left_out
            }
        );
        assert_eq!(
            app.unknown_line(2, unknown(&app)).unwrap(),
            format!("{left_out} of these apps have no claim yet for Split panes: unknown, not missing.")
        );
        let _ = app.view();

        let _ = app.update(Message::Need("gpu-rendering".into()));
        assert!(app.include_unknown, "kept while features are pressed");
        let _ = app.update(Message::ClearNeeds);
        assert!(!app.include_unknown);
        assert!(app.unknown_line(listed(&app).len(), unknown(&app)).is_none());
    }

    #[test]
    fn changing_category_releases_the_chips_that_do_not_apply() {
        let mut app = opened();
        let _ = app.update(Message::Query("editor".into()));
        let _ = app.update(Message::Need("vim-keybindings".into()));
        let _ = app.update(Message::Need("gpu-rendering".into()));
        let _ = app.update(Message::Category(Some("terminal".into())));
        assert_eq!(app.need, ["gpu-rendering"]);
        let _ = app.update(Message::Category(None));
        assert_eq!(app.need, ["gpu-rendering"], "every feature applies to all apps");
        let _ = app.update(Message::Nav(Page::Discover));
        assert!(app.need.is_empty(), "another page starts without them");
    }

    #[test]
    fn emptying_the_search_releases_the_chips() {
        let mut app = opened();
        let _ = app.update(Message::Query("terminal".into()));
        let _ = app.update(Message::Need("splits".into()));
        let _ = app.update(Message::Query("terminals".into()));
        assert_eq!(app.need, ["splits"], "kept while the words change");
        let _ = app.update(Message::Query(" ".into()));
        assert!(app.need.is_empty());
    }

    #[test]
    fn each_row_says_what_it_has_only_in_part_or_is_unknown() {
        let mut app = opened();
        let id = |app: &Rustyard, id: &str| app.index.app(id).unwrap().clone();
        let (wezterm, rio, ripgrep) = (id(&app, "wezterm"), id(&app, "rio"), id(&app, "ripgrep"));
        assert_eq!(app.coverage_note(&rio), None, "nothing pressed");
        let _ = app.update(Message::Query("terminal".into()));
        let _ = app.update(Message::Need("splits".into()));
        assert_eq!(app.coverage_note(&wezterm), None, "it has them all");
        assert_eq!(app.coverage_note(&rio).as_deref(), Some("Split panes partly"));
        assert_eq!(app.coverage_note(&ripgrep).as_deref(), Some("Split panes unknown"));
        let _ = app.update(Message::Need("gpu-rendering".into()));
        let _ = app.update(Message::Need("vim-keybindings".into()));
        assert_eq!(
            app.coverage_note(&rio).as_deref(),
            Some("Split panes partly, Vim keybindings unknown")
        );
    }
}
