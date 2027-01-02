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

fn experimental<'a>(t: I18n, section: &Section) -> Option<Element<'a, Message>> {
    section
        .experimental()
        .then(|| pill(t, t.beyond_experimental(), Tone::Warn))
}

impl Rustyard {
    pub(super) fn beyond_links(&self) -> Option<Element<'_, Message>> {
        if self.index.sections.is_empty() {
            return None;
        }
        let t = self.t();
        let on_page = self.page == Page::Language && self.detail.is_none() && self.query.is_empty();
        let active = on_page && !self.beyond_open;
        let quiet = move |t: &Theme| if active { style::heading(t) } else { style::faint(t) };
        let heading = button(
            row![
                container(pixels::glyph(pixels::CRATE, 2.0)).style(move |t: &Theme| container::Style {
                    text_color: Some(quiet(t)),
                    ..container::Style::default()
                }),
                text(t.beyond_title())
                    .size(14)
                    .font(if active { t.medium_font() } else { t.ui_font() })
                    .style(move |t: &Theme| text::Style { color: Some(quiet(t)) })
                    .width(FILL),
                sidebar::chevron_mark(self.beyond_open),
            ]
            .spacing(11)
            .height(FILL)
            .align_y(Alignment::Center),
        )
        .width(FILL)
        .height(36)
        .padding([0, 10])
        .style(style::side_link(active))
        .on_press(Message::ToggleBeyond);
        let mut links = column![heading].spacing(1);
        if self.beyond_open {
            for section in &self.index.sections {
                let id = section.id();
                let active = on_page && self.section == id;
                links = links.push(sidebar::sub_link(
                    t,
                    section.language.as_str(),
                    section.apps.len(),
                    active,
                    Message::Language(id),
                ));
            }
        }
        Some(links.into())
    }

    pub(super) fn language_view(&self) -> Element<'_, Message> {
        let t = self.t();
        let Some(section) = self.index.section(&self.section) else {
            return muted(t, t.beyond_missing_section()).into();
        };
        let count = t.app_count(section.apps.len());
        let title = row![
            swatch(section, 3.0),
            text(t.beyond_heading(&section.language))
                .size(30)
                .font(t.semibold_font())
                .style(|t: &Theme| text::Style {
                    color: Some(style::heading(t)),
                }),
            faint(t, count).size(16),
        ]
        .spacing(12)
        .align_y(Alignment::Center);
        let about = muted(t, t.beyond_about(&section.about)).size(15);
        let warning = section.warning.as_deref().map(|w| {
            container(
                rich_text![
                    span::<(), _>(t.beyond_experimental_lead()).font(t.semibold_font()),
                    span::<(), _>(w)
                ]
                .size(14)
                .font(t.ui_font()),
            )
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
        let t = self.t();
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
                    group_title(t, &t.beyond_also_in(&section.language)),
                    experimental(t, section),
                    faint(t, t.beyond_separate_section()).size(13),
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
    fn the_languages_stay_behind_one_row_until_it_is_opened() {
        let mut app = opened("row");
        let renderer = visual::software_renderer();
        let labels = |app: &Rustyard| -> Vec<String> {
            let (_, labels) = visual::lay_out(app.sidebar(), chrome::MIN_SIZE, &renderer);
            labels.into_iter().map(|(text, _)| text).collect()
        };
        let shows = |app: &Rustyard, label: &str| labels(app).iter().any(|l| l == label);
        assert!(shows(&app, "Beyond Rust") && !shows(&app, "Zig"));
        let _ = app.update(Message::ToggleBeyond);
        assert!(shows(&app, "Zig"));
        assert_eq!(app.page, Page::Discover);
        let _ = app.update(Message::ToggleBeyond);
        assert!(!shows(&app, "Zig"));
        let _ = app.update(Message::Language("zig".into()));
        assert!(shows(&app, "Zig"));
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

    #[test]
    fn beyond_strings_localize_across_all_locales() {
        let (en, zh, ja, ru, tr, uk, vi) = (
            I18n::new(Locale::En),
            I18n::new(Locale::ZhCn),
            I18n::new(Locale::Ja),
            I18n::new(Locale::Ru),
            I18n::new(Locale::Tr),
            I18n::new(Locale::Uk),
            I18n::new(Locale::Vi),
        );
        assert_eq!(en.beyond_title(), "Beyond Rust");
        assert_eq!(zh.beyond_title(), "Rust 之外");
        assert_eq!(ja.beyond_title(), "Rust 以外");
        assert_eq!(ru.beyond_title(), "Кроме Rust");
        assert_eq!(tr.beyond_title(), "Rust'ın ötesi");
        assert_eq!(uk.beyond_title(), "За межами Rust");
        assert_eq!(vi.beyond_title(), "Ngoài Rust");

        assert_eq!(en.beyond_heading("Zig"), "Apps written in Zig");
        assert_eq!(zh.beyond_heading("Zig"), "Zig 编写的应用");
        assert_eq!(ja.beyond_heading("Zig"), "Zig 製アプリ");
        assert_eq!(ru.beyond_heading("Zig"), "Приложения на Zig");
        assert_eq!(tr.beyond_heading("Zig"), "Zig ile yazılmış uygulamalar");
        assert_eq!(uk.beyond_heading("Zig"), "Застосунки, написані мовою Zig");
        assert_eq!(vi.beyond_heading("Zig"), "Ứng dụng viết bằng Zig");

        assert_eq!(en.beyond_also_in("Zig"), "Also in Zig");
        assert_eq!(zh.beyond_also_in("Zig"), "另见 Zig");
        assert_eq!(ja.beyond_also_in("Zig"), "Zig の該当アプリ");
        assert_eq!(ru.beyond_also_in("Zig"), "Также на Zig");
        assert_eq!(tr.beyond_also_in("Zig"), "Ayrıca Zig");
        assert_eq!(uk.beyond_also_in("Zig"), "Також у Zig");
        assert_eq!(vi.beyond_also_in("Zig"), "Cũng thuộc Zig");

        assert_eq!(en.common_partly_rust_pct("Zig", 40), "Partly Zig · 40%");
        assert_eq!(zh.common_partly_rust_pct("Zig", 40), "部分 Zig · 40%");
        assert_eq!(ja.common_partly_rust_pct("Zig", 40), "一部 Zig · 40%");
        assert_eq!(ru.common_partly_rust_pct("Zig", 40), "На Zig · 40\u{a0}%");
        assert_eq!(tr.common_partly_rust_pct("Zig", 40), "Kısmen Zig · %40");

        assert_eq!(en.apps_rust_pct(40, "Zig"), "40% Zig");
        assert_eq!(zh.apps_rust_pct(40, "Zig"), "40% Zig");
        assert_eq!(ja.apps_rust_pct(40, "Zig"), "Zig 40%");
        assert_eq!(ru.apps_rust_pct(40, "Zig"), "40\u{a0}% Zig");
        assert_eq!(tr.apps_rust_pct(40, "Zig"), "%40 Zig");

        assert_eq!(ru.app_count(22), "22 приложения");
        assert_eq!(tr.app_count(22), "22 uygulama");
    }
}
