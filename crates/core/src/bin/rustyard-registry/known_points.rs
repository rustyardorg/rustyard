use super::audit::{AppReview, MARKER, plain};
use rustyard_core::good_to_know::{GoodToKnow, Point};
use rustyard_core::registry::App;
use rustyard_core::{github, self_update};
use std::collections::BTreeMap;

const GUIDE: &str = "https://github.com/rustyardorg/rustyard/blob/main/CONTRIBUTING.md#good-to-know";
const START: &str = "<!-- rustyard-review-good-to-know: ";
const END: &str = " -->";
const BOT: &str = "github-actions[bot]";

type ByApp = BTreeMap<String, GoodToKnow>;

pub(super) fn points(app: &AppReview) -> Option<Vec<Point>> {
    let found: Vec<&Vec<Point>> = app.checks.iter().filter_map(|c| c.points.as_ref()).collect();
    (!found.is_empty()).then(|| found.into_iter().flatten().copied().collect())
}

pub(super) fn marker(apps: &[AppReview]) -> String {
    let found: ByApp = apps
        .iter()
        .filter_map(|a| {
            let version = a.target.as_ref()?.tag.as_deref()?;
            Some((a.id.clone(), GoodToKnow::new(Some(version), &points(a)?)))
        })
        .collect();
    if found.is_empty() {
        return String::new();
    }
    let json = serde_json::to_string(&found).unwrap_or_default();
    let json = json.replace('<', "\\u003c").replace('>', "\\u003e");
    format!("{START}{json}{END}\n")
}

pub(super) fn said_in_comment(apps: &[AppReview]) -> String {
    let lines: String = apps.iter().map(said_of).collect();
    if lines.is_empty() {
        return String::new();
    }
    format!(
        "**Good to know.** The app's page will tell people this. It does not stop the listing. To change it, \
         edit `good_to_know` in the app's file ([how]({GUIDE})), or reply here.\n\n{lines}"
    )
}

fn said_of(app: &AppReview) -> String {
    let found = points(app).unwrap_or_default();
    let shown = GoodToKnow::new(None, app.good_to_know.as_deref().unwrap_or(&found)).points;
    let left_out: Vec<String> = found
        .iter()
        .filter(|p| !shown.contains(p))
        .map(|p| format!("`{}`", p.id()))
        .collect();
    if shown.is_empty() && left_out.is_empty() {
        return String::new();
    }
    let ids: Vec<String> = shown.iter().map(|p| format!("\"{}\"", p.id())).collect();
    let mut said = format!("`{}`, `good_to_know = [{}]`:\n\n", plain(&app.id), ids.join(", "));
    said.extend(shown.iter().map(|p| format!("- {}\n", p.sentence())));
    if !left_out.is_empty() {
        said.push_str(&format!(
            "- Found by the check and left out of the app's file: {}\n",
            left_out.join(", ")
        ));
    }
    said.push('\n');
    said
}

fn read(comment: &str, app: &str) -> Option<GoodToKnow> {
    let line = comment.lines().find_map(|l| l.strip_prefix(START)?.strip_suffix(END))?;
    serde_json::from_str::<ByApp>(line).ok()?.remove(app)
}

fn from_comments(comments: &[github::Comment], app: &str) -> Option<GoodToKnow> {
    comments
        .iter()
        .filter(|c| c.user.as_ref().is_some_and(|u| u.login == BOT))
        .filter_map(|c| c.body.as_deref())
        .filter(|body| body.starts_with(MARKER))
        .find_map(|body| read(body, app))
}

pub(super) fn reviewed(app: &str) -> Result<Option<GoodToKnow>, String> {
    let (owner, repo) = (self_update::OWNER, self_update::REPO);
    let look = || -> rustyard_core::Result<Option<GoodToKnow>> {
        let manifest = format!("registry/apps/{app}.toml");
        let Some(commit) = github::last_change(owner, repo, &manifest)? else {
            return Ok(None);
        };
        let Some(pull) = github::merged_as(owner, repo, &commit)? else {
            return Ok(None);
        };
        Ok(from_comments(&github::comments(owner, repo, pull.number)?, app))
    };
    look().map_err(|e| format!("{app}: its review was not read: {e}"))
}

pub(super) fn chosen(file: Option<&[Point]>, reviewed: Option<GoodToKnow>, before: Option<&App>) -> Option<GoodToKnow> {
    let from_an_earlier_review = || before?.meta.good_to_know.clone().filter(|g| g.version.is_some());
    file.map(|points| GoodToKnow::new(None, points))
        .or(reviewed)
        .or_else(from_an_earlier_review)
}

#[cfg(test)]
mod tests {
    use super::super::audit::{Check, Outcome, SOURCE, Target};
    use super::*;

    fn reviewed_app(id: &str, tag: &str, points: Option<&[Point]>) -> AppReview {
        AppReview {
            id: id.into(),
            added: true,
            markdown: String::new(),
            checks: vec![Check {
                points: points.map(<[Point]>::to_vec),
                ..Check::new(SOURCE, Outcome::Pass, "x")
            }],
            notes: String::new(),
            target: Some(Target {
                owner: "o".into(),
                repo: "r".into(),
                tag: Some(tag.into()),
                commit: None,
                downloads: false,
                linux: None,
                files: Vec::new(),
            }),
            maker: None,
            good_to_know: None,
        }
    }

    fn comment(login: &str, body: &str) -> github::Comment {
        serde_json::from_value(serde_json::json!({ "user": { "login": login }, "body": body })).unwrap()
    }

    #[test]
    fn the_points_come_back_from_the_comment_for_the_app_they_are_about() {
        let apps = [
            reviewed_app("one", "v1 --><b>", Some(&[Point::GoesOnline, Point::UpdatesItself])),
            reviewed_app("two", "v2", Some(&[])),
            reviewed_app("three", "v3", None),
        ];
        let line = marker(&apps);
        assert_eq!(line.matches("-->").count(), 1);
        let body = format!("{MARKER}\n{line}## New app check\n");
        assert_eq!(
            read(&body, "one"),
            Some(GoodToKnow::new(
                Some("v1 --><b>"),
                &[Point::UpdatesItself, Point::GoesOnline]
            ))
        );
        assert_eq!(read(&body, "two"), Some(GoodToKnow::new(Some("v2"), &[])));
        assert_eq!(read(&body, "three"), None);
        assert_eq!(marker(&apps[2..]), "");
    }

    #[test]
    fn a_warning_from_the_scan_joins_what_the_source_review_found() {
        let with_scan = |points: Option<&[Point]>| {
            let mut app = reviewed_app("one", "v1", points);
            app.checks.push(Check {
                points: Some(vec![Point::DefenderWarning]),
                ..Check::new("VirusTotal", Outcome::Noted, "x")
            });
            read(&format!("{MARKER}\n{}", marker(&[app])), "one").unwrap().points
        };
        assert_eq!(
            with_scan(Some(&[Point::GoesOnline])),
            [Point::GoesOnline, Point::DefenderWarning]
        );
        assert_eq!(with_scan(None), [Point::DefenderWarning]);
    }

    #[test]
    fn only_the_checks_own_comment_counts() {
        let line = marker(&[reviewed_app("one", "v1", Some(&[Point::GoesOnline]))]);
        let real = format!("{MARKER}\n{line}");
        assert!(from_comments(&[comment("someone", &real)], "one").is_none());
        assert!(from_comments(&[comment(BOT, &format!("A quote:\n{real}"))], "one").is_none());
        assert!(from_comments(&[comment("someone", "hi"), comment(BOT, &real)], "one").is_some());
    }

    #[test]
    fn the_comment_tells_the_author_only_when_there_is_something_to_tell() {
        assert_eq!(said_in_comment(&[reviewed_app("one", "v1", Some(&[]))]), "");
        assert_eq!(said_in_comment(&[reviewed_app("one", "v1", None)]), "");
        let mut app = reviewed_app("one", "v1", Some(&[Point::UpdatesItself, Point::GoesOnline]));
        let said = said_in_comment(std::slice::from_ref(&app));
        for part in [
            "`one`, `good_to_know = [\"updates-itself\", \"goes-online\"]`:",
            "- Downloads and installs its own updates.\n",
        ] {
            assert!(said.contains(part), "{said}");
        }
        assert!(!said.contains("left out"), "{said}");
        app.good_to_know = Some(vec![Point::UpdatesItself]);
        let said = said_in_comment(&[app]);
        assert!(!said.contains("Goes online"), "{said}");
        assert!(said.contains("left out of the app's file: `goes-online`"), "{said}");
    }

    #[test]
    fn the_apps_file_wins_then_the_new_review_then_the_earlier_one() {
        let earlier = GoodToKnow::new(Some("v1"), &[Point::GoesOnline]);
        let newer = GoodToKnow::new(Some("v2"), &[Point::UpdatesItself]);
        let mut before = crate::test_support::app("v1", None, None, &[]);
        before.meta.good_to_know = Some(earlier.clone());
        assert_eq!(
            chosen(Some(&[]), Some(newer.clone()), Some(&before)),
            Some(GoodToKnow::new(None, &[]))
        );
        assert_eq!(chosen(None, Some(newer.clone()), Some(&before)), Some(newer));
        assert_eq!(chosen(None, None, Some(&before)), Some(earlier));
        before.meta.good_to_know = Some(GoodToKnow::new(None, &[Point::GoesOnline]));
        assert_eq!(chosen(None, None, Some(&before)), None, "the file no longer says it");
        assert_eq!(chosen(None, None, None), None);
    }
}
