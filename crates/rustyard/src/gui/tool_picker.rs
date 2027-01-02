use super::*;
use iced::widget::column;
use packs::{PACKS, Status};

const PROJECT_PATH: &str = "project-path";

pub(super) struct Selection {
    source: Source,
    pub(super) ids: BTreeSet<String>,
}

enum Source {
    Pack(usize),
    Folder { path: String, failed: bool },
    Checking(Instant),
    Project(Vec<project::Match>),
}

impl Source {
    fn tools<'a>(&self, app: &'a Rustyard) -> Vec<(&'a App, Option<&'static str>)> {
        match self {
            Self::Pack(i) => PACKS[*i].tools(&app.index).map(|a| (a, None)).collect(),
            Self::Project(matches) => matches
                .iter()
                .filter_map(|m| app.index.app(m.id).map(|a| (a, Some(m.file))))
                .filter(|(a, _)| {
                    a.manifest.kind == Kind::Application && !a.partial_rust() && app.pack_status(a) == Status::Available
                })
                .collect(),
            _ => Vec::new(),
        }
    }
}

impl Rustyard {
    fn select_tools(&mut self, source: Source) {
        let ids = source
            .tools(self)
            .into_iter()
            .filter(|(app, _)| self.pack_status(app) == Status::Available)
            .map(|(app, _)| app.id().to_owned())
            .collect();
        self.pack = Some(Selection { source, ids });
    }

    fn pack_open(&self, index: usize) -> bool {
        matches!(self.pack.as_ref().map(|s| &s.source), Some(Source::Pack(i)) if *i == index)
    }

    pub(super) fn toggle_pack(&mut self, index: usize) {
        if self.pack_open(index) || index >= PACKS.len() {
            self.pack = None;
        } else {
            self.select_tools(Source::Pack(index));
        }
    }

    pub(super) fn project_open(&self) -> bool {
        self.pack.as_ref().is_some_and(|s| !matches!(s.source, Source::Pack(_)))
    }

    pub(super) fn toggle_project(&mut self) -> Task<Message> {
        if self.project_open() {
            self.pack = None;
            return Task::none();
        }
        self.select_tools(Source::Folder {
            path: String::new(),
            failed: false,
        });
        iced::widget::operation::focus(iced::widget::Id::new(PROJECT_PATH))
    }

    pub(super) fn enter_project_path(&mut self, path: String) {
        if self.project_open() && self.features_an_app() {
            self.select_tools(Source::Folder { path, failed: false });
        }
    }

    pub(super) fn start_project_check(&mut self) -> Option<(Instant, String)> {
        if !self.features_an_app() {
            return None;
        }
        let Source::Folder { path, .. } = &mut self.pack.as_mut()?.source else {
            return None;
        };
        if path.trim().is_empty() {
            return None;
        }
        let folder = std::mem::take(path);
        let request = Instant::now();
        self.select_tools(Source::Checking(request));
        Some((request, folder))
    }

    pub(super) fn check_project(&mut self) -> Task<Message> {
        let Some((request, folder)) = self.start_project_check() else {
            return Task::none();
        };
        work(
            move || project::check(&folder),
            move |found| Message::ProjectChecked(request, found),
        )
    }

    pub(super) fn project_checked(&mut self, request: Instant, found: Option<Vec<project::Match>>) {
        if matches!(self.pack.as_ref().map(|s| &s.source), Some(Source::Checking(started)) if *started == request) {
            self.select_tools(match found {
                Some(files) => Source::Project(files),
                None => Source::Folder {
                    path: String::new(),
                    failed: true,
                },
            });
        }
    }

    pub(super) fn picked_tools(&self) -> Vec<String> {
        let Some(selection) = &self.pack else { return Vec::new() };
        selection
            .source
            .tools(self)
            .into_iter()
            .filter(|(app, _)| selection.ids.contains(app.id()) && self.pack_status(app) == Status::Available)
            .map(|(app, _)| app.id().to_owned())
            .collect()
    }

    pub(super) fn developer_packs(&self) -> Option<Element<'_, Message>> {
        let t = self.t();
        let mut tabs = row![].spacing(8);
        let mut visible = false;
        for (index, pack) in PACKS.iter().enumerate() {
            if pack.tools(&self.index).next().is_none() {
                continue;
            }
            visible = true;
            tabs = tabs.push(apps::filter_button(
                t,
                pack.title(t),
                self.pack_open(index),
                Message::ShowPack(index),
            ));
        }
        visible.then(|| {
            let head = row![
                group_title(t, t.pack_title()).width(FILL),
                apps::filter_button(t, t.project_title(), self.project_open(), Message::ToggleProject)
            ]
            .spacing(12)
            .align_y(Alignment::Center);
            let body = self.pack.as_ref().map(|selection| self.tool_selection(selection));
            column![head, tabs.wrap().vertical_spacing(8), body].spacing(12).into()
        })
    }

    fn tool_selection(&self, selected: &Selection) -> Element<'_, Message> {
        let t = self.t();
        let close = match &selected.source {
            Source::Pack(index) => Message::ShowPack(*index),
            Source::Folder { path, failed } => {
                let check = (!path.trim().is_empty()).then_some(Message::CheckProject);
                let input = text_input(t.project_path(), path)
                    .id(PROJECT_PATH)
                    .font(t.ui_font())
                    .on_input(Message::ProjectPath)
                    .on_submit_maybe(check.clone())
                    .size(14)
                    .padding([9, 12])
                    .style(style::search);
                return panel(
                    column![
                        muted(t, t.project_help()).size(13.5),
                        row![input, small(t, t.project_check(), style::primary).on_press_maybe(check)]
                            .spacing(10)
                            .align_y(Alignment::Center),
                        failed.then(|| dialog::warn(t, t.project_error())),
                    ]
                    .spacing(12),
                );
            }
            Source::Checking(_) => return panel(muted(t, t.library_checking()).size(14)),
            Source::Project(_) => Message::ToggleProject,
        };
        let entries = selected.source.tools(self);
        let mut tools = column![].spacing(12);
        if let Source::Project(files) = &selected.source {
            let label = if files.is_empty() {
                t.project_unknown()
            } else if entries.is_empty() {
                t.project_nothing()
            } else {
                t.pack_intro()
            };
            tools = tools.push(
                row![
                    muted(t, label).size(13.5).width(FILL),
                    small(t, t.project_another(), style::secondary).on_press(Message::ProjectPath(String::new())),
                ]
                .spacing(12)
                .align_y(Alignment::Center),
            );
            if entries.is_empty() {
                return panel(tools);
            }
        } else {
            tools = tools.push(muted(t, t.pack_intro()).size(13.5));
        }
        for (app, file) in entries {
            let id = app.id();
            let name = &app.manifest.name;
            let pick: Element<'_, Message> = match self.pack_status(app) {
                Status::Available => checkbox(selected.ids.contains(id))
                    .label(name.as_str())
                    .font(t.semibold_font())
                    .text_size(15)
                    .on_toggle(move |on| Message::PickTool(id.to_owned(), on))
                    .into(),
                status => row![
                    t.text(name.as_str()).font(t.semibold_font()).size(15),
                    match status {
                        Status::Installed => badge(t, t.common_installed(), Tone::Patina),
                        _ => muted(
                            t,
                            self.busy_label(id).unwrap_or_else(|| t.pack_unavailable().to_owned())
                        )
                        .size(13)
                        .into(),
                    }
                ]
                .spacing(10)
                .align_y(Alignment::Center)
                .into(),
            };
            let description = match (file, app.manifest.alternatives_to.first()) {
                (Some(file), _) => t.project_reason(file),
                (_, Some(alt)) => t.apps_for_old(self.index.incumbent_name(alt.name())),
                _ => app.description().to_string(),
            };
            tools = tools.push(
                row![
                    self.framed(id, name, 34.0),
                    column![
                        pick,
                        muted(t, description).size(12.5).wrapping(text::Wrapping::WordOrGlyph)
                    ]
                    .spacing(2)
                    .width(FILL),
                    small(t, t.common_details(), style::quiet).on_press(Message::Open(id.to_owned())),
                ]
                .spacing(12)
                .align_y(Alignment::Center),
            );
        }
        let count = self.picked_tools().len();
        panel(
            column![
                tools,
                soft_line(),
                row![
                    small(t, t.pack_review(count), style::primary)
                        .on_press_maybe((count > 0).then_some(Message::ReviewPack)),
                    small(t, t.common_close(), style::quiet).on_press(close),
                ]
                .spacing(12)
                .align_y(Alignment::Center),
            ]
            .spacing(14),
        )
    }
}
