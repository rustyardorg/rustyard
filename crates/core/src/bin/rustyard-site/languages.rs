use crate::cards::card;
use crate::layout::{breadcrumbs, icon, json_ld, layout, trail};
use crate::rustyard::{REPO, SITE, TO_REPO};
use crate::text::{app_count, esc};
use rustyard_core::registry::{Index, Section};
use serde_json::json;
use std::fmt::Write;

pub(super) const PATH: &str = "languages/";

const LINK: &str = r#"<a href="/languages/">Beyond Rust</a>"#;

pub(super) fn link_only_when_listed(index: &Index, html: String) -> String {
    if index.sections.is_empty() {
        html.replace(LINK, "")
    } else {
        html
    }
}

pub(super) fn path(section: &Section) -> String {
    format!("{PATH}{}/", section.id())
}

fn experimental(section: &Section) -> &'static str {
    if section.experimental() {
        r#" <span class="flag">Experimental</span>"#
    } else {
        ""
    }
}

pub(super) fn beyond_rust(index: &Index) -> String {
    if index.sections.is_empty() {
        return String::new();
    }
    let mut out = String::from(
        "<section id=\"beyond\" class=\"beyond shelf wrap\" aria-labelledby=\"beyond-title\">\n<div><h2 id=\"beyond-title\">Beyond Rust</h2><p>Other fast languages, kept apart.</p></div>\n<ul>",
    );
    for section in &index.sections {
        let note = if section.experimental() { " · Experimental" } else { "" };
        let _ = write!(
            out,
            r#"<li><a class="ink-{}" href="/{}"><strong>{}</strong><span>{}{note}</span>{}</a></li>"#,
            section.id(),
            path(section),
            esc(&section.language),
            app_count(section.apps.len()),
            icon("arrow")
        );
    }
    out.push_str("</ul>\n</section>\n");
    out
}

fn cards(index: &Index, section: &Section) -> String {
    let mut apps: Vec<_> = section.apps.iter().collect();
    apps.sort_by_key(|a| (a.partial_rust(), std::cmp::Reverse(a.meta.stars)));
    apps.into_iter().map(|a| card(index, a)).collect()
}

pub(super) fn search_groups(index: &Index) -> String {
    let mut out = String::new();
    for section in &index.sections {
        let _ = write!(
            out,
            "<section class=\"also\" data-section=\"{}\" hidden><h3>Also in {}{}</h3><p>From a separate section.</p>\n<div class=\"grid\">\n{}</div>\n</section>\n",
            section.id(),
            esc(&section.language),
            experimental(section),
            cards(index, section)
        );
    }
    out
}

fn switch(index: &Index, here: Option<&Section>) -> String {
    let mut out = String::from(r#"<nav class="switch" aria-label="Languages"><a href="/#apps">Rust</a>"#);
    for section in &index.sections {
        let current = if here.is_some_and(|h| h.language == section.language) {
            r#" aria-current="page""#
        } else {
            ""
        };
        let _ = write!(
            out,
            r#"<a href="/{}"{current}>{}</a>"#,
            path(section),
            esc(&section.language)
        );
    }
    out.push_str("</nav>\n");
    out
}

fn warning(section: &Section) -> String {
    section
        .warning
        .as_deref()
        .map(|w| {
            format!(
                "<p class=\"callout warn\"><strong>Experimental.</strong> {}</p>\n",
                esc(w)
            )
        })
        .unwrap_or_default()
}

pub(super) fn language_page(index: &Index, section: &Section) -> String {
    let name = &section.language;
    let heading = format!("Apps written in {name}");
    let mut body = format!(
        "{}{}<header class=\"page-head\"><h1>{}</h1>\n<p class=\"intro\">{} This is a separate section: these apps do not count towards the Rust catalog.</p>\n{}</header>\n",
        trail(&[("Beyond Rust", Some("/languages/")), (name, None)]),
        switch(index, Some(section)),
        esc(&heading),
        esc(&section.about),
        warning(section)
    );
    let _ = write!(
        body,
        "<div class=\"grid\">\n{}<div class=\"suggest-app\"><h2>Know another one?</h2><p>Suggest a {} app that people can install today.</p><p><a class=\"more\" {TO_REPO} href=\"{REPO}/issues/new\">Suggest an app{}</a></p></div>\n</div>\n",
        cards(index, section),
        esc(name),
        icon("arrow")
    );
    let path = path(section);
    let items: Vec<_> = section
        .apps
        .iter()
        .enumerate()
        .map(|(i, a)| {
            json!({ "@type": "ListItem", "position": i + 1, "name": a.manifest.name, "url": format!("{SITE}/apps/{}/", a.id()) })
        })
        .collect();
    body.push_str(&json_ld(vec![
        json!({ "@type": "ItemList", "name": heading, "itemListElement": items }),
        breadcrumbs(&[("Rustyard", ""), ("Beyond Rust", PATH), (name, &path)]),
    ]));
    layout(
        &format!("{heading} · Rustyard"),
        &format!("{} See the apps and install them with Rustyard.", section.about),
        &path,
        &body,
    )
}

pub(super) fn languages_page(index: &Index) -> String {
    let mut body = format!(
        "{}<header class=\"page-head\"><h1>Beyond Rust</h1>\n<p class=\"intro\">Rustyard is a store for apps written in Rust. A few other languages also make fast, light apps, and each has a section of its own here.</p></header>\n",
        switch(index, None)
    );
    for section in &index.sections {
        let _ = write!(
            body,
            "<section class=\"language\"><h2><a href=\"/{}\">{}</a>{}</h2><p>{}</p>\n<div class=\"grid\">\n{}</div>\n</section>\n",
            path(section),
            esc(&section.language),
            experimental(section),
            esc(&section.about),
            cards(index, section)
        );
    }
    layout(
        "Beyond Rust: fast, light apps in other languages · Rustyard",
        "Fast, light apps written in other languages than Rust, in sections of their own.",
        PATH,
        &body,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::home::home;
    use crate::people::Faces;
    use crate::requests::Requests;
    use rustyard_core::registry::bundled;

    fn with_sections() -> Index {
        let mut index = Index::parse(bundled().as_bytes()).unwrap();
        let section = |language: &str, warning: Option<&str>, id: &str| {
            let mut app = index.apps[0].clone();
            app.manifest.id = id.into();
            app.manifest.name = id.into();
            app.manifest.alternatives_to.clear();
            app.meta.language = Some(language.into());
            app.meta.rust_percent = 79;
            Section {
                language: language.into(),
                about: format!("Fast, light apps in {language}."),
                warning: warning.map(String::from),
                apps: vec![app],
            }
        };
        let sections = vec![
            section("Zig", None, "zig-app"),
            section("Blood", Some("It changes often."), "blood-app"),
        ];
        index.sections = sections;
        index
    }

    #[test]
    fn other_languages_stay_out_of_the_rust_catalog() {
        let index = with_sections();
        let plain = Index::parse(bundled().as_bytes()).unwrap();
        let html = home(&index);
        let grid = html
            .split(r#"id="grid">"#)
            .nth(1)
            .unwrap()
            .split("</div>")
            .next()
            .unwrap();
        assert!(!grid.contains("zig-app"));
        assert!(html.contains(&format!("has {} free apps written in Rust", plain.apps.len())));
        assert!(html.contains(r#"<section class="also" data-section="zig" hidden>"#));
        assert!(html.contains(r#"href="/languages/blood/"><strong>Blood</strong><span>1 app · Experimental</span>"#));
        assert!(!home(&plain).contains(r#"id="beyond""#));
    }

    #[test]
    fn nothing_points_to_the_sections_until_one_has_an_app() {
        let count = |index: &Index| {
            crate::generate::pages(index, &Faces::default(), &Requests::default())
                .iter()
                .filter(|(_, html)| html.contains("Beyond Rust"))
                .count()
        };
        assert_eq!(count(&Index::parse(bundled().as_bytes()).unwrap()), 0);
        assert!(count(&with_sections()) > 0);
    }

    #[test]
    fn each_language_has_a_page_and_its_apps_say_what_they_are_written_in() {
        let index = with_sections();
        let pages = crate::generate::pages(&index, &Faces::default(), &Requests::default());
        let page = |path: &str| &pages.iter().find(|(p, _)| p == path).expect(path).1;
        let zig = page("languages/zig/");
        assert!(zig.contains("<h1>Apps written in Zig</h1>"));
        assert!(zig.contains(r#"href="/apps/zig-app/""#) && !zig.contains("blood-app"));
        assert!(!zig.contains("Experimental"));
        assert!(page("languages/blood/").contains("<strong>Experimental.</strong> It changes often."));
        let app = page("apps/zig-app/");
        assert!(app.contains("written in Zig") && app.contains("79% of its code is Zig"));
        assert!(app.contains("<title>zig-app: written in Zig · Rustyard</title>"));
        assert!(page("apps/blood-app/").contains("Written in Blood, not Rust. It changes often."));
    }
}
