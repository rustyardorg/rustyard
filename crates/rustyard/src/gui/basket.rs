use super::*;
use iced::widget::column;
use packs::Status;

const BASKET_WIDTH: f32 = 34.0;

impl Rustyard {
    pub(super) fn selection_status(&self, app: Option<&App>) -> Status {
        app.filter(|a| a.manifest.kind == Kind::Application)
            .map_or(Status::Unavailable, |a| self.pack_status(a))
    }

    fn basket_entries(&self) -> impl Iterator<Item = (&str, Option<&App>, Status)> {
        self.basket.iter().map(|id| {
            let app = self.index.app(id);
            (id.as_str(), app, self.selection_status(app))
        })
    }

    pub(super) fn basket_ids(&self) -> Vec<String> {
        self.basket_entries()
            .filter(|(.., status)| *status == Status::Available)
            .map(|(id, ..)| id.to_owned())
            .collect()
    }

    pub(super) fn basket_action(&self, app: &App) -> Option<(&'static str, Message)> {
        let selected = self.basket.contains(app.id());
        if !selected && self.selection_status(Some(app)) != Status::Available {
            return None;
        }
        let t = self.t();
        let label = if selected { t.basket_remove() } else { t.basket_add() };
        Some((label, Message::SetBasket(app.id().to_owned(), !selected)))
    }

    pub(super) fn install_or_collect<'a>(&'a self, app: &'a App) -> Element<'a, Message> {
        if self.selection_status(Some(app)) != Status::Available {
            return self.action(app);
        }
        let Some((label, collect)) = self.basket_action(app) else {
            return self.action(app);
        };
        let t = self.t();
        let id = app.id().to_owned();
        let selected = self.basket.contains(app.id());
        let install = button(text(t.common_install()).size(13).font(t.medium_font()).center())
            .width(self.action_width() - 16.0)
            .height(28)
            .padding(0)
            .style(style::split_start)
            .on_press(Message::Install(vec![id], Intent::Copy));
        let collect = button(container(pixels::glyph(pixels::BASKET, 2.0)).center(FILL))
            .width(BASKET_WIDTH)
            .height(28)
            .padding(0)
            .style(style::split_end(selected))
            .on_press(collect);
        container(row![
            install,
            container(Space::new()).width(1).height(28).style(style::split_line),
            hint(t, collect, label, tooltip::Position::Top),
        ])
        .padding(1)
        .style(style::split)
        .into()
    }

    pub(super) fn install_or_collect_width(&self) -> f32 {
        self.action_width() - 16.0 + BASKET_WIDTH + 3.0
    }

    pub(super) fn basket_view(&self) -> Element<'_, Message> {
        let t = self.t();
        if self.basket.is_empty() {
            return empty(
                t,
                t.basket_empty(),
                t.basket_intro(),
                Some((t.library_explore(), Message::Nav(Page::Discover))),
            );
        }
        let entries: Vec<_> = self.basket_entries().collect();
        let count = entries
            .iter()
            .filter(|(.., status)| *status == Status::Available)
            .count();
        let rows = entries
            .into_iter()
            .map(|(id, app, status)| {
                let name = app.map_or(id, |a| a.manifest.name.as_str());
                let status = match status {
                    Status::Available => None,
                    Status::Installed => Some(t.common_installed().to_owned()),
                    Status::Unavailable if app.is_none() => Some(t.apps_no_longer_in_registry().to_owned()),
                    Status::Unavailable => Some(self.busy_label(id).unwrap_or_else(|| t.pack_unavailable().to_owned())),
                };
                let details =
                    app.map(|_| small(t, t.common_details(), style::quiet).on_press(Message::Open(id.to_owned())));
                row![
                    self.framed(id, name, 36.0),
                    column![
                        text(name)
                            .font(t.semibold_font())
                            .size(15)
                            .wrapping(text::Wrapping::WordOrGlyph),
                        status.map(|s| muted(t, s).size(13)),
                    ]
                    .width(FILL)
                    .spacing(2),
                    details,
                    small(t, t.basket_remove(), style::secondary).on_press(Message::SetBasket(id.to_owned(), false)),
                ]
                .spacing(12)
                .align_y(Alignment::Center)
                .into()
            })
            .collect();
        column![
            heading(t, t.basket_title(), t.basket_intro()),
            row![
                small(t, t.pack_review(count), style::primary)
                    .on_press_maybe((count > 0).then_some(Message::ReviewBasket)),
                small(t, t.basket_clear(), style::quiet).on_press(Message::ClearBasket),
            ]
            .spacing(12),
            list(rows, [12, 8]),
        ]
        .spacing(18)
        .into()
    }
}
