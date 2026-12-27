use crate::link::{Contributor, REPOSITORY};

const CREW: [(u32, &str); 5] = [
    (1, "Deckhand"),
    (3, "Rigger"),
    (10, "Crane operator"),
    (25, "Foreman"),
    (50, "Harbourmaster"),
];

pub struct Page {
    pub status: u16,
    title: &'static str,
    text: String,
    link: Option<(String, &'static str)>,
}

impl Page {
    pub fn linked(contributor: &Contributor) -> Self {
        let Contributor { login, merged } = contributor;
        if *merged == 0 {
            return Self {
                status: 200,
                title: "Linked, but no merged pull request yet",
                text: format!(
                    "{login} has no merged pull request in Rustyard. Once your first one is merged, link again to become a Deckhand."
                ),
                link: Some((
                    format!("https://github.com/{REPOSITORY}/blob/main/CONTRIBUTING.md"),
                    "How to contribute",
                )),
            };
        }
        let pull_requests = if *merged == 1 { "pull request" } else { "pull requests" };
        Self {
            status: 200,
            title: "Thank you for contributing",
            text: format!(
                "{login} has {merged} merged {pull_requests} in Rustyard. {} Go back to Discord to finish.",
                rank(*merged)
            ),
            link: None,
        }
    }

    pub fn no_github() -> Self {
        Self {
            status: 200,
            title: "Connect GitHub to Discord first",
            text: "Your Discord profile has no verified GitHub account. In Discord, open User Settings, then Connections, add GitHub, and try again.".into(),
            link: Some(("/".into(), "Try again")),
        }
    }

    pub fn cancelled() -> Self {
        Self {
            status: 200,
            title: "Nothing was linked",
            text: "You said no on Discord, so nothing was shared.".into(),
            link: Some(("/".into(), "Try again")),
        }
    }

    pub fn expired() -> Self {
        Self {
            status: 400,
            title: "This link has expired",
            text: "Start again to link your account. Your browser needs to allow cookies for this page.".into(),
            link: Some(("/".into(), "Start again")),
        }
    }

    pub fn failed() -> Self {
        Self {
            status: 502,
            title: "That did not work",
            text: "Discord or GitHub did not answer as expected. Wait a minute and try again.".into(),
            link: Some(("/".into(), "Try again")),
        }
    }

    pub fn busy() -> Self {
        Self {
            status: 429,
            title: "Too many tries",
            text: "Wait a minute and try again.".into(),
            link: None,
        }
    }

    pub fn not_open() -> Self {
        Self {
            status: 503,
            title: "Linking is not open yet",
            text: "The crew roles cannot be claimed here yet.".into(),
            link: None,
        }
    }

    pub fn not_found() -> Self {
        Self {
            status: 404,
            title: "Nothing here",
            text: "This site only links GitHub accounts to the Rustyard Discord.".into(),
            link: Some(("https://rustyard.store".into(), "Go to Rustyard")),
        }
    }

    pub fn html(&self) -> String {
        let link = self.link.as_ref().map_or(String::new(), |(to, label)| {
            format!(r#"<p><a href="{}">{label}</a></p>"#, escape(to))
        });
        format!(
            include_str!("page.html"),
            title = self.title,
            text = escape(&self.text),
            link = link
        )
    }
}

fn rank(merged: u32) -> String {
    let earned = CREW.iter().rev().find(|(needed, _)| merged >= *needed);
    let next = CREW.iter().find(|(needed, _)| merged < *needed);
    let earned = earned.map_or(String::new(), |(_, role)| format!("That makes you {role}."));
    match next {
        Some((needed, role)) => format!("{earned} At {needed} you become {role}, so link again then."),
        None => format!("{earned} That is the top of the crew."),
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn linked(merged: u32) -> String {
        Page::linked(&Contributor {
            login: "<octocat>".into(),
            merged,
        })
        .html()
    }

    #[test]
    fn says_how_many_were_merged() {
        assert!(linked(1).contains("1 merged pull request in"));
        assert!(linked(2).contains("2 merged pull requests in"));
    }

    #[test]
    fn names_the_role_and_the_next_one() {
        assert!(linked(1).contains("That makes you Deckhand. At 3 you become Rigger"));
        assert!(linked(9).contains("That makes you Rigger. At 10 you become Crane operator"));
        assert!(linked(49).contains("That makes you Foreman. At 50 you become Harbourmaster"));
        assert!(linked(50).contains("That makes you Harbourmaster. That is the top"));
    }

    #[test]
    fn someone_without_a_merge_is_told_to_come_back() {
        assert!(linked(0).contains("link again"));
    }

    #[test]
    fn names_are_escaped() {
        assert!(linked(1).contains("&lt;octocat&gt;") && !linked(1).contains("<octocat>"));
    }
}
