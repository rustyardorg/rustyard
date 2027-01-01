use super::*;
use iced::widget::column;

const UPDATE_SLOT: f32 = 76.0;
const AUTO_UPDATE_SLOT: f32 = 112.0;
const STAR_SLOT: f32 = 76.0;

#[derive(Default)]
pub(super) struct Storage {
    request: u64,
    measuring: bool,
    sizes: Option<install::storage::Sizes>,
    pub(super) largest_first: bool,
}

impl Storage {
    pub(super) fn invalidate(&mut self) {
        *self = Self {
            request: self.request,
            ..Self::default()
        };
    }

    pub(super) fn start(&mut self) -> Option<u64> {
        if self.measuring {
            return None;
        }
        self.request += 1;
        self.measuring = true;
        Some(self.request)
    }

    pub(super) fn finish(&mut self, request: u64, sizes: install::storage::Sizes) {
        if self.measuring && self.request == request {
            self.measuring = false;
            self.sizes = Some(sizes);
        }
    }

    fn controls(&self, t: I18n) -> Element<'static, Message> {
        let label = if self.measuring {
            t.library_storage_working()
        } else if self.sizes.is_some() {
            t.library_storage_again()
        } else {
            t.library_storage_check()
        };
        let summary = self.sizes.as_ref().map_or_else(
            || t.library_storage_hint().to_string(),
            |s| t.library_storage_total(storage_size(t, Some(&s.total))),
        );
        row![
            small(t, label, style::secondary).on_press_maybe((!self.measuring).then_some(Message::MeasureStorage)),
            muted(t, summary).size(13).width(FILL),
            self.sizes.as_ref().filter(|s| s.by_app.len() > 1).map(|_| {
                checkbox(self.largest_first)
                    .label(t.library_storage_largest())
                    .font(t.ui_font())
                    .text_size(13)
                    .on_toggle(Message::LargestFirst)
            }),
        ]
        .spacing(12)
        .align_y(Alignment::Center)
        .into()
    }
}

fn storage_size(t: I18n, size: Option<&install::storage::Size>) -> String {
    let Some(s) = size.filter(|s| s.known_bytes().is_some()) else {
        return t.library_storage_unknown().into();
    };
    let value = t.file_size(u128::from(s.bytes), false);
    if s.partial {
        t.library_storage_partial(value)
    } else {
        value
    }
}

fn slot<'a>(width: f32, content: Option<Element<'a, Message>>) -> Element<'a, Message> {
    match content {
        Some(c) => container(c).width(width).align_x(Alignment::End).into(),
        None => Space::new().width(width).into(),
    }
}

fn notice<'a>(
    t: I18n,
    headline: String,
    aside: Option<String>,
    act: Option<(String, Option<Message>)>,
    detail: Option<String>,
) -> Element<'a, Message> {
    let action: Option<Element<'a, Message>> = act.map(|(label, message)| {
        let link = button(text(format!("{label} \u{2192}")).size(13).font(t.semibold_font()))
            .padding(0)
            .style(style::link)
            .on_press_maybe(message);
        match detail {
            Some(d) => tooltip(
                link,
                container(t.text(d).size(12))
                    .padding([7, 10])
                    .max_width(360)
                    .style(style::hint),
                tooltip::Position::Bottom,
            )
            .gap(8)
            .snap_within_viewport(true)
            .into(),
            None => link.into(),
        }
    });
    container(
        row![
            container(Space::new()).width(7).height(7).style(style::mark),
            text(headline).size(13).font(t.semibold_font()),
            aside.map(|a| muted(t, a).size(13)),
            action.map(|a| container(a).padding(iced::Padding::ZERO.left(6))),
        ]
        .spacing(10)
        .align_y(Alignment::Center),
    )
    .padding([7, 16])
    .style(style::notice)
    .into()
}

impl Rustyard {
    pub(super) fn auto_update_control(&self) -> (String, &'static str, Message) {
        let t = self.t();
        match self.pause_left {
            Some(left) => (
                t.settings_updates_paused(own::clock(left)),
                t.settings_resume_updates(),
                Message::PauseAutoUpdates(false),
            ),
            None => (
                t.settings_auto_updates().into(),
                t.settings_pause_updates(),
                Message::PauseAutoUpdates(true),
            ),
        }
    }

    pub(super) fn own_update_row(&self) -> Option<Element<'_, Message>> {
        let head = self.own_update_head()?;
        let t = self.t();
        Some(match &self.own_run {
            Some(run) => column![head, run.view(t)].spacing(12).into(),
            None => head,
        })
    }

    pub(super) fn restart_waits_for(&self) -> Option<String> {
        let t = self.t();
        let mut busy = self.busy.keys();
        let id = busy.next()?;
        Some(match busy.count() {
            0 => {
                let name = self.index.app(id).map(|a| a.manifest.name.as_str());
                let name = name.or_else(|| self.receipt(id).map(|r| r.name.as_str()));
                t.library_restart_waits_one(name.unwrap_or(id))
            }
            more => t.library_restart_waits_many(more + 1),
        })
    }

    fn own_update_head(&self) -> Option<Element<'_, Message>> {
        let t = self.t();
        if self.own_update == OwnUpdate::Done {
            let restart = self.busy.is_empty().then_some(Message::Restart);
            return Some(notice(
                t,
                t.library_updated().into(),
                self.restart_waits_for(),
                Some((t.library_restart().into(), restart)),
                None,
            ));
        }
        let new = version::display(&self.own_release()?.version);
        let running = self.own_update == OwnUpdate::Running;
        let headline = t.library_version_out(new);
        let have = t.library_you_have(VERSION);
        let Some(managed) = self.own_managed() else {
            let act = (!running).then(|| (t.common_update().to_string(), Some(Message::UpdateSelf)));
            return Some(notice(t, headline, Some(have), act, None));
        };
        let mut why = managed.advice.to_string();
        if managed.admin && managed.package.is_some() {
            why.push_str(t.library_macos_admin_note());
        }
        let (act, detail) = match (managed.package, &managed.command) {
            (Some((manager, _)), command) => (
                (!running).then(|| (t.library_update_with(manager.label()), Some(Message::UpdateSelf))),
                match command {
                    Some(c) => format!("{why}\n{}", t.library_runs_cmd(c)),
                    None => why,
                },
            ),
            (None, Some(command)) => (
                Some((
                    t.library_copy_update_cmd().to_string(),
                    Some(Message::Copy(command.clone())),
                )),
                format!("{why}\n{command}"),
            ),
            (None, None) => (
                Some((
                    t.library_open_release_page().to_string(),
                    Some(Message::Url(self_update::RELEASES.into())),
                )),
                why,
            ),
        };
        Some(notice(t, headline, Some(have), act, Some(detail)))
    }

    pub(super) fn replaced<'a>(&self, r: &'a Receipt) -> Element<'a, Message> {
        let t = self.t();
        let names = |mode| {
            let v: Vec<&str> = r
                .replaces
                .iter()
                .filter(|t| t.mode == mode)
                .map(|t| t.command.as_str())
                .collect();
            (!v.is_empty()).then(|| v.join(", "))
        };
        let mut line = row![].spacing(8).align_y(Alignment::Center);
        if let Some(n) = names(NameMode::Redirect) {
            line = line.push(muted(t, t.library_replaces_redirect(n, &r.name)).size(12));
        }
        if let Some(n) = names(NameMode::Retire) {
            line = line.push(muted(t, t.library_replaces_retire(n)).size(12));
        }
        if !self.busy.contains_key(&r.id) {
            line = line.push(
                button(t.text(t.common_undo()).size(12))
                    .padding(0)
                    .style(style::link)
                    .on_press(Message::Restore(r.id.clone())),
            );
        }
        line.into()
    }

    pub(super) fn installed_shown(&self) -> Vec<&Receipt> {
        let q = self.installed_query.trim().to_lowercase();
        let mut shown: Vec<&Receipt> = self
            .receipts
            .iter()
            .filter(|r| q.is_empty() || r.name.to_lowercase().contains(&q) || r.id.contains(&q))
            .collect();
        let waiting = |r: &Receipt| !self.updates().iter().any(|u| u.id == r.id);
        let sizes = self.storage.sizes.as_ref().filter(|_| self.storage.largest_first);
        shown.sort_by_cached_key(|r| {
            let bytes = sizes.and_then(|s| s.by_app.get(&r.id)?.known_bytes());
            (std::cmp::Reverse(bytes), waiting(r), r.name.to_lowercase())
        });
        shown
    }

    fn unmanaged_apps(&self) -> (usize, Option<Element<'_, Message>>) {
        let t = self.t();
        let q = self.installed_query.trim().to_lowercase();
        let mut apps: Vec<(&App, &oxidize::Present)> = self
            .present
            .iter()
            .filter(|p| self.unmanaged(&p.id).is_some())
            .filter_map(|p| Some((self.index.app(&p.id)?, p)))
            .collect();
        let total = apps.len();
        apps.retain(|(a, _)| q.is_empty() || a.manifest.name.to_lowercase().contains(&q) || a.id().contains(&q));
        apps.sort_by_key(|(a, _)| a.manifest.name.to_lowercase());
        let rows: Vec<Element<'_, Message>> = apps
            .into_iter()
            .map(|(app, here)| {
                let (id, name) = (app.id(), &app.manifest.name);
                let info = mouse_area(
                    row![
                        self.framed(id, name, 40.0),
                        column![
                            text(name.clone()).size(15).font(t.semibold_font()),
                            muted(t, t.method_package(here.manager.label(), &here.package)).size(12.5),
                        ]
                        .spacing(3)
                        .width(FILL)
                    ]
                    .spacing(14)
                    .align_y(Alignment::Center),
                )
                .interaction(mouse::Interaction::Pointer)
                .on_press(Message::Open(id.to_string()));
                let action: Element<'_, Message> = match self.busy_label(id) {
                    Some(s) => muted(t, s).size(13).into(),
                    None => small(t, t.common_manage(), style::secondary)
                        .on_press(Message::Install(vec![id.to_string()], Intent::Copy))
                        .into(),
                };
                row![info, action].spacing(16).align_y(Alignment::Center).into()
            })
            .collect();
        let section = (!rows.is_empty()).then(|| {
            column![
                column![
                    text(t.library_also_here()).size(17).font(t.semibold_font()),
                    muted(t, t.library_also_here_desc()).size(13.5),
                ]
                .spacing(2),
                list(rows, [12, 8]),
            ]
            .spacing(12)
            .into()
        });
        (total, section)
    }

    pub(super) fn installed<'a>(&'a self) -> Element<'a, Message> {
        let t = self.t();
        if let Some(entries) = &self.history {
            return history::view(t, entries);
        }
        let sub = match self.receipts.len() {
            0 => t.library_sub_none().to_string(),
            1 => t.library_sub_one().to_string(),
            n => t.library_sub_many(n),
        };
        let check = button(
            text(if self.syncing {
                t.library_checking()
            } else {
                t.library_check_updates()
            })
            .size(13.5)
            .font(t.medium_font())
            .align_y(Alignment::Center),
        )
        .height(36)
        .padding([0, 14])
        .style(style::secondary)
        .on_press_maybe((!self.syncing).then_some(Message::Sync));
        let row_width = if matches!(t.locale(), Locale::Ru | Locale::Tr | Locale::Uk | Locale::Vi) {
            880.0
        } else {
            760.0
        };
        let compact = self.page_width() < row_width + 100.0;
        let title = column![
            row![
                title(t, t.sidebar_my_apps()),
                small(t, t.library_history(), style::secondary).on_press(Message::ShowHistory),
            ]
            .spacing(16)
            .align_y(Alignment::Center),
            muted(t, sub).size(14.5),
        ]
        .spacing(6);
        let mut tools = row![check].spacing(10).align_y(Alignment::End);
        let (unmanaged_count, unmanaged) = self.unmanaged_apps();
        let total = self.receipts.len() + unmanaged_count;
        if total > 1 || !self.installed_query.is_empty() {
            tools = tools.push(
                text_input(t.library_filter_placeholder(), &self.installed_query)
                    .font(t.ui_font())
                    .on_input(Message::FilterInstalled)
                    .padding([9, 14])
                    .size(14)
                    .width(240)
                    .style(style::search),
            );
        }
        let top: Element<'_, Message> = if compact {
            column![title, tools].spacing(12).into()
        } else {
            row![title, Space::new().width(FILL), tools]
                .spacing(10)
                .align_y(Alignment::End)
                .into()
        };
        let waiting: Vec<String> = self
            .updates()
            .iter()
            .filter(|u| self.receipt(&u.id).is_some())
            .map(|u| u.id.clone())
            .collect();
        let mut col = column![top, self.own_update_row()].spacing(22);
        if !self.config.auto_update.is_empty() || self.pause_left.is_some() {
            let (title, label, action) = self.auto_update_control();
            col = col.push(notice(t, title, None, Some((label.into(), Some(action))), None));
        }
        if !waiting.is_empty() {
            let names: Vec<String> = self
                .updates()
                .iter()
                .filter(|u| waiting.contains(&u.id))
                .map(|u| u.name.clone())
                .collect();
            let shown = names.iter().take(4).cloned().collect::<Vec<_>>().join(", ");
            let rest = names.len().saturating_sub(4);
            let title = match waiting.len() {
                1 => t.library_updates_one().to_string(),
                n => t.library_updates_many(n),
            };
            col = col.push(
                container(
                    row![
                        column![
                            text(title).size(17).font(t.semibold_font()),
                            muted(
                                t,
                                if rest > 0 {
                                    t.library_updates_more(shown, rest)
                                } else {
                                    shown
                                }
                            )
                            .size(13.5),
                        ]
                        .spacing(2)
                        .width(FILL),
                        button(
                            text(if waiting.len() == 1 {
                                t.common_update()
                            } else {
                                t.library_update_all()
                            })
                            .size(14)
                            .font(t.semibold_font())
                            .height(FILL)
                            .align_y(Alignment::Center),
                        )
                        .height(40)
                        .padding([0, 20])
                        .style(style::primary)
                        .on_press(Message::Install(waiting, Intent::Update)),
                    ]
                    .spacing(16)
                    .align_y(Alignment::Center),
                )
                .padding([16, 20])
                .width(FILL)
                .style(style::callout(true)),
            );
        }
        if total == 0 {
            return col
                .push(empty(
                    t,
                    t.library_empty_title(),
                    t.library_empty_body(),
                    Some((t.library_explore(), Message::Nav(Page::Discover))),
                ))
                .into();
        }
        if self.receipts.iter().any(|r| matches!(r.method, Method::Managed { .. })) {
            col = col.push(self.storage.controls(t));
        }
        let shown = self.installed_shown();
        if shown.is_empty() && unmanaged.is_none() {
            col = col.push(muted(t, t.library_no_match(&self.installed_query)).size(14));
        }
        let mut list_rows = Vec::new();
        for r in shown {
            let update = self.updates().iter().find(|u| u.id == r.id);
            let package = matches!(r.method, Method::Package { .. });
            let mut actions = row![].spacing(8).align_y(Alignment::Center);
            match self.busy_label(&r.id) {
                Some(s) => actions = actions.push(muted(t, s).size(13)),
                None => {
                    let id = r.id.clone();
                    let auto = self.config.auto_update.contains(&r.id);
                    let can_auto = match r.method {
                        Method::Managed { .. } => true,
                        Method::Assisted { .. } => auto,
                        Method::Package { .. } => false,
                    };
                    actions = actions.push(slot(
                        if matches!(t.locale(), Locale::Ru | Locale::Tr | Locale::Uk | Locale::Vi) {
                            140.0
                        } else {
                            AUTO_UPDATE_SLOT
                        },
                        if package {
                            Some(
                                small(t, t.library_stop_managing(), style::quiet)
                                    .padding(0)
                                    .on_press(Message::StopManaging(id))
                                    .into(),
                            )
                        } else {
                            can_auto.then(|| {
                                checkbox(auto)
                                    .label(t.library_auto_update())
                                    .font(t.ui_font())
                                    .text_size(12.5)
                                    .on_toggle(move |on| Message::AutoUpdate(id.clone(), on))
                                    .into()
                            })
                        },
                    ));
                    actions = actions.push(slot(
                        STAR_SLOT,
                        self.index.app(&r.id).map(|app| {
                            button(self.stars(app.meta.stars))
                                .padding([4, 6])
                                .style(style::quiet)
                                .on_press(Message::Url(app.manifest.repository.clone()))
                                .into()
                        }),
                    ));
                    actions = actions.push(slot(
                        if matches!(t.locale(), Locale::Ru | Locale::Tr | Locale::Uk | Locale::Vi) {
                            92.0
                        } else {
                            UPDATE_SLOT
                        },
                        (update.is_some() || package).then(|| {
                            small(
                                t,
                                t.common_update(),
                                if package { style::secondary } else { style::primary },
                            )
                            .on_press(Message::Install(vec![r.id.clone()], Intent::Update))
                            .into()
                        }),
                    ));
                    actions = actions
                        .push(small(t, t.common_open(), style::secondary).on_press(Message::Launch(r.id.clone())))
                        .push(
                            small(t, t.common_uninstall(), style::quiet).on_press(Message::AskUninstall(r.id.clone())),
                        );
                }
            }
            let mut name = row![
                text(r.name.clone()).size(15).font(t.semibold_font()),
                faint(t, version::display(&r.version).to_string())
                    .size(12)
                    .font(style::MONO),
            ]
            .spacing(10)
            .align_y(Alignment::Center);
            if let Some(u) = update {
                name = name.push(pill(
                    t,
                    t.library_version_available(version::display(&u.latest)),
                    Tone::Rust,
                ));
            }
            let checked = match r.verification {
                Verification::PackageManager => None,
                Verification::SourceCommit => Some(t.verification(r.verification)),
                v if v.is_verified() => Some(t.common_verified()),
                _ => Some(t.common_unverified()),
            };
            let how = rich_text![
                span::<(), _>(t.method_label(&r.method)),
                span(if checked.is_some() { " · " } else { "" }),
                span(checked.unwrap_or_default()).color(style::tone(&self.theme(), verification_tone(r.verification))),
            ]
            .size(12.5)
            .font(t.ui_font())
            .style(|t: &Theme| text::Style {
                color: Some(style::muted(t)),
            });
            let info = mouse_area(
                row![
                    self.framed(&r.id, &r.name, 40.0),
                    column![
                        name,
                        how,
                        self.storage
                            .sizes
                            .as_ref()
                            .map(|sizes| { muted(t, storage_size(t, sizes.by_app.get(&r.id))).size(12.5) }),
                        (!r.replaces.is_empty()).then(|| self.replaced(r)),
                        self.index
                            .block(&r.id, Some(&r.version), r.sha256.as_deref())
                            .map(|b| row![
                                badge(t, t.library_pulled(), Tone::Danger),
                                t.text(t.library_pulled_uninstall(&b.reason)).size(12),
                            ]
                            .spacing(8)
                            .align_y(Alignment::Center)),
                    ]
                    .spacing(3)
                    .width(FILL)
                ]
                .spacing(14)
                .align_y(Alignment::Center),
            )
            .interaction(mouse::Interaction::Pointer)
            .on_press(Message::Open(r.id.clone()));
            list_rows.push(if compact {
                column![info, actions].spacing(10).into()
            } else {
                row![info, actions].spacing(16).align_y(Alignment::Center).into()
            });
        }
        if !list_rows.is_empty() {
            col = col.push(list(list_rows, [12, 8]));
        }
        col = col.push(unmanaged);
        if self.receipts.iter().any(|r| !r.executables.is_empty()) {
            col = col.push(self.path_section());
        }
        col.into()
    }

    fn path_section(&self) -> Element<'_, Message> {
        let t = self.t();
        let dir = self.paths.bin.display();
        let note = |s| muted(t, s).size(13).width(FILL).wrapping(text::Wrapping::WordOrGlyph);
        if matches!(self.path_check, PathCheck::Idle) && !pathenv::bin_on_path(&self.paths) {
            return column![
                row![
                    note(t.library_path_missing(dir)),
                    small(t, t.common_add_to_path(), style::secondary).on_press(Message::AddPath)
                ]
                .spacing(12)
                .align_y(Alignment::Center),
                self.path_status.as_ref().map(|s| muted(t, s.as_str()).size(12.5))
            ]
            .spacing(8)
            .into();
        }
        if !self
            .receipts
            .iter()
            .any(|r| matches!(r.method, Method::Managed { .. }) && !r.executables.is_empty())
        {
            return faint(t, t.library_path_present(dir)).size(12.5).into();
        }
        let label = match self.path_check {
            PathCheck::Idle => t.library_check_path(),
            PathCheck::Checking(_) => t.library_checking(),
            PathCheck::Done(_) => t.library_check_again(),
        };
        let summary = match &self.path_check {
            PathCheck::Done(Err(error)) => dialog::warn(t, t.library_path_error(error)),
            PathCheck::Done(Ok(report)) if report.checked == 0 => muted(t, t.library_path_empty()),
            PathCheck::Done(Ok(report)) if report.conflicts.is_empty() => muted(t, t.library_path_clear()),
            _ => muted(t, t.library_path_present(dir)),
        };
        let mut section = column![
            row![
                summary.size(13).width(FILL).wrapping(text::Wrapping::WordOrGlyph),
                small(t, label, style::secondary)
                    .on_press_maybe((!matches!(self.path_check, PathCheck::Checking(_))).then_some(Message::CheckPath))
            ]
            .spacing(12)
            .align_y(Alignment::Center)
        ]
        .spacing(10);
        if let PathCheck::Done(Ok(report)) = &self.path_check
            && report.checked > 0
        {
            if !report.conflicts.is_empty() {
                let conflicts = report
                    .conflicts
                    .iter()
                    .map(|r| {
                        column![
                            dialog::warn(t, t.library_path_conflict(&r.command))
                                .size(14)
                                .wrapping(text::Wrapping::WordOrGlyph),
                            note(t.library_path_first(r.first.display())),
                            note(t.library_path_managed(r.managed.display()))
                        ]
                        .spacing(4)
                        .into()
                    })
                    .collect();
                section = section.push(list(conflicts, [12, 14]));
            }
            section = section.push(faint(t, t.library_path_shell()).size(12.5));
        }
        section.into()
    }
}

pub(super) type PathResult = Result<pathenv::PathReport, String>;

pub(super) enum PathCheck {
    Idle,
    Checking(Instant),
    Done(PathResult),
}
