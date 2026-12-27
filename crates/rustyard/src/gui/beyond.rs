use super::apps::grid;
use super::pixels::Ink;
use super::*;
use iced::widget::column;
use rustyard_core::registry::Section;

fn swatch<'a>(section: &Section, cell: f32) -> Element<'a, Message> {
    let ink = Ink::for_language(&section.language).unwrap_or(Ink::Orange);
    container(pixels::glyph(pixels::CRATE, cell))
        .style(move |t: &Theme| container::Style {
            text_color: Some(ink.base(t)),
            ..container::Style::default()
        })
        .into()
}

fn experimental<'a>(section: &Section) -> Option<Element<'a, Message>> {
    section.experimental().then(|| pill("Experimental", Tone::Warn))
}

impl Rustyard {
    pub(super) fn beyond_links(&self) -> Option<Element<'_, Message>> {
        if self.index.sections.is_empty() {
            return None;
        }
        let title = container(caps("Beyond Rust")).padding(iced::Padding {
            top: 16.0,
            right: 10.0,
            bottom: 6.0,
            left: 10.0,
        });
        let mut links = column![title].spacing(2);
        for section in &self.index.sections {
            let id = section.id();
            let active =
                self.page == Page::Language && self.section == id && self.detail.is_none() && self.query.is_empty();
            links = links.push(
                button(
                    row![
                        swatch(section, 2.0),
                        text(section.language.as_str())
                            .size(14)
                            .font(if active { style::MEDIUM } else { style::UI })
                            .width(FILL),
                        faint(section.apps.len().to_string()).size(12.5),
                    ]
                    .spacing(11)
                    .height(FILL)
                    .align_y(Alignment::Center),
                )
                .width(FILL)
                .height(36)
                .padding([0, 10])
                .style(style::side_link(active))
                .on_press(Message::Language(id)),
            );
        }
        Some(links.into())
    }

    pub(super) fn language_view(&self) -> Element<'_, Message> {
        let Some(section) = self.index.section(&self.section) else {
            return muted("This section is no longer in the registry.").into();
        };
        let count = match section.apps.len() {
            1 => "1 app".to_string(),
            n => format!("{n} apps"),
        };
        let title = row![
            swatch(section, 3.0),
            text(format!("Apps written in {}", section.language))
                .size(30)
                .font(style::SEMIBOLD)
                .style(|t: &Theme| text::Style {
                    color: Some(style::heading(t)),
                }),
            faint(count).size(16),
        ]
        .spacing(12)
        .align_y(Alignment::Center);
        let about = muted(format!("{} Kept apart from the Rust catalog.", section.about)).size(15);
        let warning = section.warning.as_deref().map(|w| {
            container(rich_text![span::<(), _>("Experimental. ").font(style::SEMIBOLD), span::<(), _>(w)].size(14))
                .padding([12, 18])
                .width(FILL)
                .style(style::notice_box(Tone::Warn))
        });
        let mut apps: Vec<&App> = section.apps.iter().collect();
        apps.sort_by_key(|a| (a.partial_rust(), std::cmp::Reverse(a.meta.stars)));
        let (cols, width) = self.columns();
        let cards = apps.into_iter().map(|a| self.card(a, None, width)).collect();
        column![title, about, warning, grid(cards, cols)].spacing(16).into()
    }

    pub(super) fn also_found(&self) -> Vec<Element<'_, Message>> {
        let searched = self.searched.borrow();
        let Some(searched) = searched.as_ref() else {
            return Vec::new();
        };
        searched
            .also
            .iter()
            .filter_map(|(section, apps)| {
                let section = self.index.sections.get(*section)?;
                let rows: Vec<Element<'_, Message>> = apps
                    .iter()
                    .filter_map(|at| section.apps.get(*at))
                    .filter(|app| self.matches_search_filters(app))
                    .map(|app| self.result_row(app, None))
                    .collect();
                if rows.is_empty() {
                    return None;
                }
                let title = row![
                    swatch(section, 2.0),
                    group_title(&format!("Also in {}", section.language)),
                    experimental(section),
                    faint("From a separate section").size(13),
                ]
                .spacing(10)
                .align_y(Alignment::Center);
                Some(column![title, list(rows, [2, 0])].spacing(12).into())
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opened(name: &str) -> Rustyard {
        let dir = std::env::temp_dir().join(format!("rustyard-gui-beyond-{name}-{}", std::process::id()));
        let mut app = Rustyard::boot_in(Paths::under(dir)).0;
        app.index = Arc::new(with_zig((*app.index).clone()));
        app
    }

    fn with_zig(mut index: Index) -> Index {
        let mut app = index.apps[0].clone();
        app.manifest.id = "zig-app".into();
        app.manifest.name = "Zigzagger".into();
        app.manifest.alternatives_to.clear();
        app.meta.language = Some("Zig".into());
        index.sections = vec![Section {
            language: "Zig".into(),
            about: "Fast, light apps.".into(),
            warning: Some("It changes often.".into()),
            apps: vec![app],
        }];
        index
    }

    #[test]
    fn a_language_has_a_page_of_its_own_and_stays_out_of_the_catalog() {
        let mut app = opened("page");
        let rust = app.index.apps.len();
        assert_eq!(app.browsed().0.len(), rust);
        assert!(app.beyond_links().is_some());
        let _ = app.update(Message::Language("zig".into()));
        assert_eq!((app.page, app.section.as_str()), (Page::Language, "zig"));
        let _ = app.view();
        let _ = app.update(Message::Open("zig-app".into()));
        assert_eq!(app.back_label(), "Back to Zig");
        let _ = app.view();
        let _ = app.update(Message::Back);
        assert_eq!(app.page, Page::Language);
        Arc::make_mut(&mut app.index).sections.clear();
        assert!(app.beyond_links().is_none());
        let _ = app.view();
    }

    #[test]
    fn a_search_finds_other_languages_after_rust() {
        let mut app = opened("search");
        let _ = app.update(Message::Query("zigzagger".into()));
        let (_, _, hits, _) = app.found(10);
        assert!(hits.iter().all(|(a, _)| a.id() != "zig-app"));
        assert_eq!(app.also_found().len(), 1);
        let _ = app.view();
        let _ = app.update(Message::Query("ripgrep".into()));
        app.found(10);
        assert!(app.also_found().is_empty());
    }

    #[test]
    fn a_card_in_a_section_has_the_colour_of_its_language() {
        for (language, ink) in [("Zig", Ink::Zig), ("Blood", Ink::Blood), ("Rattle", Ink::Rattle)] {
            assert_eq!(Ink::for_language(language), Some(ink));
        }
        assert_eq!(Ink::for_language("Rust"), None);
    }
}
