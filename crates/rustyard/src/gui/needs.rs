//! Feature filters on search results and category pages: chips that require
//! features, as `rustyard search --need` does, and what is said about apps
//! no claim speaks of.

use super::*;
use iced::widget::{Row, column};
use rustyard_core::api::{self, Coverage};
use rustyard_core::features::{Feature, state_of};
use rustyard_core::wording;

/// Chips shown before "More".
const CHIPS: usize = 8;

/// Apps no claim speaks of for a feature asked for: left out of the list,
/// or listed after the others when asked to.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Unknown {
    pub left_out: usize,
    pub listed: usize,
}

/// `note`, at most `room` characters long when it can be: the `names` in it
/// are cut, never the words around them that say how much is known.
fn cut_names(note: &str, names: &str, room: usize) -> String {
    if note.chars().count() <= room {
        return note.to_string();
    }
    match note.split_once(names) {
        Some((before, after)) => {
            let keep = room
                .saturating_sub(before.chars().count() + after.chars().count())
                .max(4);
            format!("{before}{}{after}", apps::clip(names, keep))
        }
        None => note.to_string(),
    }
}

/// The label of the button under the unknown line, and whether it lists
/// the apps no claim speaks of or hides them.
fn unknown_button(unknown: Unknown) -> (&'static str, bool) {
    match unknown.left_out {
        0 => (wording::hide_unknown(unknown.listed), false),
        n => (wording::show_unknown(n), true),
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

    /// The ids of the features some app the words `text` find in
    /// `category`, or any app, is known to have, the ones most of them have
    /// first.
    fn offered(&self, text: &str, category: Option<&str>) -> Vec<String> {
        let text = text.trim();
        let mut offered = self.offered.borrow_mut();
        let fresh = offered.as_ref().is_some_and(|o| {
            o.text == text
                && o.category.as_deref() == category
                && std::ptr::eq(o.index.as_ptr(), Arc::as_ptr(&self.index))
        });
        if !fresh {
            *offered = Some(Offered {
                text: text.to_string(),
                category: category.map(str::to_string),
                index: Arc::downgrade(&self.index),
                ids: api::offered_for_search(&self.index, text, category, Some(self.host.platform.os))
                    .into_iter()
                    .map(|f| f.id)
                    .collect(),
            });
        }
        offered.as_ref().map(|o| o.ids.clone()).unwrap_or_default()
    }

    /// The features offered as filters for the list on screen: on a
    /// category's page those some app in it is known to have, in search
    /// results those some app the words find is known to have, the ones
    /// most of them have first. Features pressed are always among them.
    pub(super) fn feature_chips(&self) -> Vec<&Feature> {
        let offered = self.offered(&self.query, self.list_category());
        let pressed = self.need.iter().filter(|id| !offered.contains(id));
        pressed
            .chain(offered.iter())
            .filter_map(|id| self.index.feature(id))
            .collect()
    }

    /// Whether the chip for `id` can be pressed: it is pressed already, or
    /// fewer than [`search::MOST_FEATURES`] are.
    pub(super) fn can_press(&self, id: &str) -> bool {
        self.need.iter().any(|n| n == id) || self.need.len() < search::MOST_FEATURES
    }

    /// Requires `id` in the list on screen, or stops requiring it.
    pub(super) fn toggle_need(&mut self, id: String) {
        match self.need.iter().position(|n| *n == id) {
            Some(at) => {
                self.need.remove(at);
            }
            None if self.can_press(&id) => self.need.push(id),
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

    /// Keeps the features asked for that some app in `category`, or any
    /// app, is still known to have.
    pub(super) fn keep_needs_for(&mut self, category: Option<&str>) {
        let offered = self.offered("", category);
        self.need.retain(|id| offered.contains(id));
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

    /// What is known of the features pressed for `app`. `None` when none is
    /// pressed.
    fn coverage(&self, app: &App) -> Option<Coverage> {
        let needed: Vec<&Feature> = self.need.iter().filter_map(|id| self.index.feature(id)).collect();
        (!needed.is_empty()).then(|| api::coverage(app, &needed, Some(self.host.platform.os)))
    }

    /// What is known of the features pressed for `app`, in the words of
    /// `rustyard search`: "Split panes partly, Vim keybindings unknown".
    /// `None` when it is known to have them all, or none is pressed.
    pub(super) fn coverage_note(&self, app: &App) -> Option<String> {
        let note = wording::coverage_note(&self.index, &self.coverage(app)?, false);
        (!note.is_empty()).then_some(note)
    }

    /// The parts of [`Self::coverage_note`], one for each way of having,
    /// each cut to about `room` characters, with the whole part: the names
    /// are cut, never "partly" or "unknown".
    pub(super) fn coverage_parts(&self, app: &App, room: usize) -> Vec<(String, String)> {
        let Some(c) = self.coverage(app) else {
            return Vec::new();
        };
        let only = |ids: &[String], put: fn(&mut Coverage) -> &mut Vec<String>| {
            let mut part = Coverage::default();
            *put(&mut part) = ids.to_vec();
            part
        };
        [
            only(&c.partly, |c| &mut c.partly),
            only(&c.lacks, |c| &mut c.lacks),
            only(&c.planned, |c| &mut c.planned),
            only(&c.unknown, |c| &mut c.unknown),
        ]
        .into_iter()
        .map(|part| {
            let ids = [&part.partly, &part.lacks, &part.planned, &part.unknown]
                .into_iter()
                .flatten()
                .map(|id| self.index.feature_name(id));
            (
                wording::coverage_note(&self.index, &part, false),
                wording::and_list(ids),
            )
        })
        .filter(|(note, _)| !note.is_empty())
        .map(|(note, names)| (cut_names(&note, &names, room), note))
        .collect()
    }

    /// The line under a list about apps no claim speaks of, in the words of
    /// `rustyard search`. `known` is how many apps the list has besides.
    pub(super) fn unknown_line(&self, known: usize, unknown: Unknown) -> Option<String> {
        match unknown.left_out {
            0 => wording::unknown_line(&self.index, &self.need, unknown.listed, known, true),
            n => wording::unknown_line(&self.index, &self.need, n, known, false),
        }
    }

    /// The unknown line with a button to list those apps too, or to hide
    /// them again.
    pub(super) fn unknown_note(&self, known: usize, unknown: Unknown) -> Option<Element<'_, Message>> {
        let line = self.unknown_line(known, unknown)?;
        let (label, show) = unknown_button(unknown);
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

    /// What a list that needs features says when it lists nothing, in the
    /// words of `rustyard search`. Search results say so when the words
    /// alone find nothing, and a category's page when "Desktop apps only"
    /// is what leaves nothing.
    pub(super) fn nothing_listed(&self) -> String {
        if !self.query.trim().is_empty() {
            return match self.words_find() {
                true => wording::nothing_known(&self.index, &self.need, true),
                false => apps::nothing_found(&self.query),
            };
        }
        let narrowed = self.category.is_some() || self.desktop_only;
        let none = wording::nothing_known(&self.index, &self.need, narrowed);
        let q = self.list_query("", self.category.as_deref(), false);
        match self.desktop_only && !search::find(&self.index, &q).hits.is_empty() {
            true => format!("{none} Turn off “Desktop apps only” to see the rest."),
            false => none,
        }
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

    /// A feature's toggle, with what the feature is on hover. Once
    /// [`search::MOST_FEATURES`] are pressed, the others cannot be, and say
    /// why on hover.
    fn feature_chip<'a>(&self, f: &'a Feature) -> Element<'a, Message> {
        let on = self.need.contains(&f.id);
        let pressable = self.can_press(&f.id);
        let chip = button(text(f.name.as_str()).size(13).height(FILL).align_y(Alignment::Center))
            .height(30)
            .padding([0, 12])
            .style(style::filter(on))
            .on_press_maybe(pressable.then(|| Message::Need(f.id.clone())));
        let hint = match (pressable, &f.description) {
            (false, _) => Some(wording::too_many_features()),
            (true, Some(d)) => Some(d.clone()),
            (true, None) => None,
        };
        match hint {
            Some(hint) => tooltip(
                chip,
                container(text(hint).size(12))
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
            ["gpu-rendering", "splits", "terminal-images"],
            "the most known first, and none for tabs, which no app claims"
        );
        assert!(app.feature_filters().is_some());

        Arc::make_mut(&mut app.index).features.clear();
        assert!(chip_ids(&app).is_empty());
        assert!(app.feature_filters().is_none(), "no row at all");
        let _ = app.view();
    }

    #[test]
    fn search_results_offer_what_the_apps_found_are_known_to_have() {
        let mut app = opened();
        let _ = app.update(Message::Query("editor".into()));
        let editor: Vec<String> = chip_ids(&app).into_iter().map(str::to_string).collect();
        assert!(editor.contains(&"vim-keybindings".to_string()), "{editor:?}");
        assert!(
            !editor.contains(&"gpu-rendering".to_string()),
            "no editor found claims it: {editor:?}"
        );
        let _ = app.update(Message::Need("vim-keybindings".into()));
        let _ = app.update(Message::Query("terminal".into()));
        assert_eq!(
            chip_ids(&app)[0],
            "vim-keybindings",
            "a pressed chip stays while the words change"
        );
        assert!(chip_ids(&app).contains(&"gpu-rendering"));
    }

    #[test]
    fn a_category_offers_only_the_features_that_apply_to_it() {
        let mut app = opened();
        let _ = app.update(Message::Category(Some("terminal".into())));
        assert_eq!(chip_ids(&app), ["gpu-rendering", "splits", "terminal-images"]);
    }

    #[test]
    fn a_category_offers_only_features_some_app_in_it_is_known_to_have() {
        let mut app = opened();
        let _ = app.update(Message::Category(Some("development".into())));
        assert_eq!(
            chip_ids(&app),
            ["vim-keybindings"],
            "split panes apply to development, but only terminals claim them"
        );
        let _ = app.update(Message::Category(Some("games".into())));
        assert!(chip_ids(&app).is_empty());
        assert!(app.feature_filters().is_none());
    }

    #[test]
    fn a_pressed_feature_no_app_has_any_longer_is_released_by_a_sync() {
        let mut app = opened();
        let _ = app.update(Message::Category(Some("terminal".into())));
        let _ = app.update(Message::Need("splits".into()));
        let _ = app.update(Message::Need("gpu-rendering".into()));
        let mut synced = (*app.index).clone();
        for a in &mut synced.apps {
            a.meta.features.retain(|c| c.feature != "splits");
        }
        Arc::make_mut(&mut app.index).apps = synced.apps.clone();
        assert_eq!(
            chip_ids(&app)[0],
            "splits",
            "a pressed feature keeps its chip, so it can be released"
        );
        let _ = app.update(Message::Synced(Ok(Some(synced))));
        assert_eq!(app.need, ["gpu-rendering"]);
        assert!(!chip_ids(&app).contains(&"splits"));
    }

    #[test]
    fn at_most_ten_features_can_be_pressed_and_the_rest_say_so() {
        let mut app = opened();
        let _ = app.update(Message::Query("terminal".into()));
        app.need = (0..search::MOST_FEATURES).map(|i| format!("f{i}")).collect();
        assert!(!app.can_press("splits"));
        assert!(app.can_press("f3"), "a pressed one can be released");
        let _ = app.update(Message::Need("splits".into()));
        assert_eq!(app.need.len(), search::MOST_FEATURES);
        let _ = app.view();
        let _ = app.update(Message::Need("f3".into()));
        assert!(app.can_press("splits"));
    }

    #[test]
    fn closing_the_categories_releases_the_chips() {
        let mut app = opened();
        let _ = app.update(Message::Category(Some("terminal".into())));
        let _ = app.update(Message::Need("splits".into()));
        let _ = app.update(Message::ToggleCategories);
        assert_eq!(app.page, Page::Discover);
        let _ = app.update(Message::Category(Some("development".into())));
        let _ = app.update(Message::Category(Some("terminal".into())));
        assert!(app.need.is_empty(), "another page starts without them");
    }

    #[test]
    fn an_empty_list_says_what_left_it_empty() {
        let mut app = opened();
        let _ = app.update(Message::Query("zzqqxxnothing".into()));
        let _ = app.update(Message::Need("splits".into()));
        assert!(listed(&app).is_empty());
        assert_eq!(
            app.nothing_listed(),
            apps::nothing_found("zzqqxxnothing"),
            "the words find nothing"
        );

        let _ = app.update(Message::Query("terminal".into()));
        let _ = app.update(Message::Need("vim-keybindings".into()));
        assert!(listed(&app).is_empty());
        assert_eq!(
            app.nothing_listed(),
            "No app known to have Split panes and Vim keybindings matches this search."
        );

        let _ = app.update(Message::Category(Some("terminal".into())));
        for a in &mut Arc::make_mut(&mut app.index).apps {
            a.manifest.gui = false;
        }
        let _ = app.update(Message::DesktopOnly(true));
        assert_eq!(app.need, ["splits"], "no terminal is known to have Vim keybindings");
        assert!(listed(&app).is_empty());
        assert_eq!(
            app.nothing_listed(),
            "No app known to have Split panes matches this search. Turn off “Desktop apps only” to see the rest."
        );
        let _ = app.update(Message::DesktopOnly(false));
        assert!(!listed(&app).is_empty());
        let _ = app.view();
    }

    #[test]
    fn the_unknown_line_and_its_button_speak_of_one_app_as_one() {
        assert_eq!(
            unknown_button(Unknown { left_out: 1, listed: 0 }),
            ("Show it too", true)
        );
        assert_eq!(
            unknown_button(Unknown { left_out: 3, listed: 0 }),
            ("Show them too", true)
        );
        assert_eq!(unknown_button(Unknown { left_out: 0, listed: 1 }), ("Hide it", false));
        assert_eq!(unknown_button(Unknown { left_out: 0, listed: 2 }), ("Hide them", false));
        let mut app = opened();
        let _ = app.update(Message::Query("terminal".into()));
        let _ = app.update(Message::Need("splits".into()));
        let one = Unknown { left_out: 0, listed: 1 };
        assert_eq!(
            app.unknown_line(2, one),
            wording::unknown_line(&app.index, &app.need, 1, 2, true)
        );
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

    #[test]
    fn a_card_cuts_the_feature_names_and_keeps_how_much_is_known() {
        let mut app = opened();
        let rio = app.index.app("rio").unwrap().clone();
        let _ = app.update(Message::Query("terminal".into()));
        let _ = app.update(Message::Need("splits".into()));
        let _ = app.update(Message::Need("vim-keybindings".into()));
        let _ = app.update(Message::Need("terminal-images".into()));
        let whole = app.coverage_parts(&rio, 100);
        assert_eq!(
            whole,
            [
                ("Split panes partly".to_string(), "Split panes partly".to_string()),
                (
                    "Vim keybindings and Images in the terminal unknown".to_string(),
                    "Vim keybindings and Images in the terminal unknown".to_string()
                ),
            ]
        );
        let cut = app.coverage_parts(&rio, 26);
        assert_eq!(cut[0].0, "Split panes partly");
        assert_eq!(cut[1].0, "Vim keybindings a… unknown");
        assert_eq!(cut[1].1, whole[1].1, "the whole note stays for the hover");
        assert_eq!(cut_names("Split panes partly", "Split panes", 10), "Spl… partly");
    }
}
