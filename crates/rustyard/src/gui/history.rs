use super::*;
use iced::widget::column;
use install::activity::{self, Entry, Operation, Outcome};

pub(super) type Entries = rustyard_core::Result<Vec<Entry>>;

impl Rustyard {
    pub(super) fn refresh_history(&mut self) {
        if let Some(entries) = &mut self.history {
            *entries = activity::read(&self.paths);
        }
    }
}

pub(super) fn view(t: I18n, entries: &Entries) -> Element<'_, Message> {
    let mut actions = row![
        small(t, t.apps_back_to(t.sidebar_my_apps()), style::secondary).on_press(Message::Nav(Page::Apps)),
        Space::new().width(FILL),
    ];
    if !matches!(entries, Ok(rows) if rows.is_empty()) {
        actions =
            actions.push(small(t, t.library_history_clear(), style::secondary).on_press(Message::AskClearHistory));
    }
    let content = match entries {
        Err(_) => panel(muted(t, t.library_history_unavailable())),
        Ok(rows) if rows.is_empty() => panel(muted(t, t.library_history_empty())),
        Ok(rows) => group(rows.iter().map(|e| entry(t, e)).collect()),
    };
    column![
        actions,
        heading(t, t.library_history(), t.library_history_hint(activity::LIMIT)),
        content
    ]
    .spacing(20)
    .into()
}

fn entry(t: I18n, e: &Entry) -> Element<'_, Message> {
    let operation = match e.operation {
        Operation::Install => t.library_history_install(),
        Operation::Update => t.library_history_update(),
        Operation::AutomaticUpdate => t.library_history_auto(),
        Operation::Remove => t.library_history_remove(),
    };
    let (label, tone) = match e.outcome {
        Outcome::Done => (t.common_done(), Tone::Patina),
        Outcome::Assisted => (t.library_history_assisted(), Tone::Warn),
        Outcome::Partial => (t.library_history_partial(), Tone::Warn),
        Outcome::DownloadFailed => (t.library_history_download_failed(), Tone::Danger),
        Outcome::Failed => (t.library_history_failed(), Tone::Danger),
    };
    let stamp = rustyard_core::policy::rfc3339(e.at);
    let date = dates::day_in(t.locale(), &stamp).unwrap_or_else(|| stamp[..10].to_string());
    let when = t.library_history_when(operation, date, &stamp[11..16]);
    let versions = match (&e.before, &e.after) {
        (Some(old), Some(new)) => Some(format!("{old} → {new}")),
        (Some(v), None) | (None, Some(v)) => Some(v.clone()),
        _ => None,
    };
    let app = row![
        text(&e.id).size(16).font(t.semibold_font()),
        versions.map(|v| muted(t, v).size(14)),
    ]
    .spacing(10)
    .align_y(Alignment::Center);
    row![
        column![app, muted(t, when).size(13)].spacing(4).width(FILL),
        badge(t, label, tone),
    ]
    .spacing(12)
    .align_y(Alignment::Center)
    .into()
}
