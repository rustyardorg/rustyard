use super::*;
use iced::widget::column;

const PARTIAL_NOTE: &str = "It covers only part of what the old program does.";

fn effect(t: I18n, choice: Choice, names: &[String], new: &str) -> String {
    let old = names.join(", ");
    match choice {
        Choice::Redirect => t.dialog_effect_redirect(old, new),
        Choice::Retire => t.dialog_effect_retire(old, new),
        Choice::Alongside => t.dialog_effect_alongside(old),
    }
}

fn download_summary(t: I18n, plans: &[Plan]) -> Option<String> {
    if plans.len() < 2 {
        return None;
    }
    let (bytes, unknown) = plans
        .iter()
        .filter(|p| !p.adopts())
        .fold((0u128, 0usize), |(bytes, unknown), plan| match &plan.action {
            Action::Download { size, .. } if *size > 0 => (bytes + u128::from(*size), unknown),
            _ => (bytes, unknown + 1),
        });
    match (bytes, unknown) {
        (0, 0) => None,
        (0, _) => Some(t.dialog_download_unknown(unknown)),
        (_, 0) => Some(t.dialog_download_total(t.file_size(bytes, false))),
        _ => Some(t.dialog_download_partial(t.file_size(bytes, true), unknown)),
    }
}

fn elsewhere(t: I18n, held: &[(String, String)]) -> String {
    let mut by: Vec<(&str, Vec<&str>)> = Vec::new();
    for (name, owner) in held {
        match by.iter_mut().find(|(o, _)| o == owner) {
            Some((_, names)) => names.push(name),
            None => by.push((owner, vec![name])),
        }
    }
    by.iter()
        .map(|(owner, names)| t.dialog_owner_takes(owner, names.join(", ")))
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
fn replace_title(apps: usize, replacing: usize) -> String {
    replace_title_in(I18n::en(), apps, replacing)
}

fn replace_title_in(t: I18n, apps: usize, replacing: usize) -> String {
    match replacing {
        n if n == apps => t.dialog_replace_all(n),
        1 => t.dialog_replace_one_of(apps),
        n => t.dialog_replace_some_of(apps, n),
    }
}

fn note_text(t: I18n, note: &str) -> String {
    if note == PARTIAL_NOTE {
        t.alt_partial_note().to_string()
    } else {
        note.to_string()
    }
}

pub(super) fn warn<'a>(t: I18n, s: impl text::IntoFragment<'a>) -> text::Text<'a> {
    t.text(s).size(12).style(|t: &Theme| text::Style {
        color: Some(t.palette().warning),
    })
}

impl Rustyard {
    fn choice_control<'a>(&self, i: usize, choices: &Choices) -> Element<'a, Message> {
        let t = self.t();
        let row_ = &choices.rows[i];
        let mut options = vec![(Choice::Redirect, t.dialog_opens(&row_.name))];
        if row_.alongside {
            options.push((Choice::Alongside, t.dialog_alongside().to_string()));
        }
        options.push((
            Choice::Retire,
            match row_.names.as_slice() {
                [one] => t.dialog_retire_one(one),
                _ => t.dialog_retire().to_string(),
            },
        ));
        let mut seg = row![].spacing(2);
        for (choice, label) in options {
            let mut content = row![t.text(label).size(12)].spacing(5).align_y(Alignment::Center);
            if choice == row_.recommended {
                content = content.push(container(Space::new()).width(5).height(5).style(style::meter));
            }
            seg = seg.push(
                button(content)
                    .padding([4, 9])
                    .style(style::segment(row_.choice == choice))
                    .on_press(Message::Choose(i, choice)),
            );
        }
        container(seg).padding(2).style(style::segments).into()
    }

    fn dialog_row<'a>(
        &self,
        id: &str,
        name: &str,
        badge: Option<Element<'a, Message>>,
        facts: Element<'a, Message>,
        control: Option<Element<'a, Message>>,
        extra: Vec<Element<'a, Message>>,
    ) -> Element<'a, Message> {
        let t = self.t();
        let head = row![
            self.tile(id, name, 32.0),
            column![
                row![text(name.to_string()).size(14).font(t.semibold_font())]
                    .push(badge)
                    .spacing(8)
                    .align_y(Alignment::Center),
                facts
            ]
            .spacing(2)
            .width(FILL),
        ]
        .push(control)
        .spacing(12)
        .align_y(Alignment::Center);
        let mut col = column![head].spacing(2);
        if !extra.is_empty() {
            col = col.push(row![Space::new().width(32), Column::with_children(extra).spacing(4)].spacing(12));
        }
        col.into()
    }

    fn facts<'a>(&self, effect: Option<String>, plan: Option<&Plan>) -> Element<'a, Message> {
        let t = self.t();
        let theme = self.theme();
        let (muted_c, sep) = (style::muted(&theme), " \u{b7} ");
        let mut parts: Vec<iced::widget::text::Span<'a, (), iced::Font>> = Vec::new();
        let mut push = |s: String, c: iced::Color| {
            if !parts.is_empty() {
                parts.push(span(sep).color(style::faint(&theme)));
            }
            parts.push(span(s).color(c));
        };
        if let Some(e) = effect {
            push(e, muted_c);
        }
        if let Some(p) = plan {
            match &p.action {
                Action::Download { size, .. } if *size > 0 => {
                    push(t.file_size(u128::from(*size), false), muted_c);
                }
                Action::Download { .. } => {}
                Action::Package { manager, .. } => push(t.dialog_with_manager(manager.label()), muted_c),
                Action::Build(_) => push(t.dialog_with_manager(Manager::Cargo.label()), muted_c),
            }
        }
        rich_text(parts).size(12).font(t.ui_font()).into()
    }

    fn verification_badge<'a>(&self, p: &Plan) -> Element<'a, Message> {
        let t = self.t();
        let short = match p.verification {
            Verification::PackageManager => t.dialog_badge_pkg_manager(),
            Verification::SourceCommit => t.dialog_badge_source(),
            v if v.is_verified() => t.dialog_badge_verified(),
            _ => t.dialog_badge_unverified(),
        };
        tooltip(
            badge(t, short, verification_tone(p.verification)),
            container(
                t.text(format!("{}\n{}", t.verification(p.verification), t.plan_summary(p)))
                    .size(12),
            )
            .padding([7, 10])
            .max_width(360)
            .style(style::hint),
            tooltip::Position::Top,
        )
        .gap(6)
        .into()
    }

    fn replace_footer<'a>(&self, blocked: &Option<String>) -> Element<'a, Message> {
        let t = self.t();
        let theme = self.theme();
        let mut col = column![
            rich_text![
                span::<(), _>("\u{25cf} ").color(style::accent(&theme)),
                span(t.dialog_recommended()).color(style::faint(&theme)),
            ]
            .size(12)
            .font(t.ui_font())
        ]
        .spacing(8);
        if blocked.is_some() {
            col = col.push(
                row![
                    warn(t, super::actions::short_blocked_in(t)).width(FILL),
                    button(t.text(t.dialog_copy_command()).size(12))
                        .padding(0)
                        .style(style::link)
                        .on_press(Message::Copy(replace::ALLOW_COMMAND.into())),
                ]
                .spacing(12)
                .align_y(Alignment::Center),
            );
        }
        col.into()
    }

    fn buttons<'a>(&self, verb: &str, danger: bool) -> Element<'a, Message> {
        let t = self.t();
        row![
            Space::new().width(FILL),
            button(t.text(t.common_cancel()).size(13))
                .padding([6, 14])
                .style(style::secondary)
                .on_press(Message::Cancel),
            button(t.text(verb.to_string()).size(13))
                .padding([6, 18])
                .style(if danger { style::danger } else { style::primary })
                .on_press(Message::Confirm),
        ]
        .spacing(8)
        .into()
    }

    pub(super) fn dialog_view(&self, d: &Dialog) -> Element<'_, Message> {
        let t = self.t();
        let locale = self.locale();
        match d {
            Dialog::Shortcuts => self.shortcuts(),
            Dialog::ClearHistory => column![
                text(t.library_history_confirm()).size(20).font(t.semibold_font()),
                muted(t, t.library_history_confirm_body()).size(14),
                self.buttons(t.library_history_clear(), true),
            ]
            .spacing(14)
            .into(),
            Dialog::Install {
                plans,
                intent,
                add_path,
                choices,
                blocked,
            } => {
                let replacing = choices.as_ref().is_some_and(|c| !c.all_alongside());
                let adopting = plans.iter().all(Plan::adopts);
                let taking = choices.as_ref().map_or(0, |c| c.takeovers().len());
                let verb = match (intent, replacing) {
                    (Intent::Update, _) => t.common_update(),
                    _ if replacing && taking < plans.len() => t.common_install(),
                    (_, true) => t.common_replace(),
                    _ if adopting => t.common_manage_with_rustyard(),
                    _ => t.common_install(),
                };
                let title = match (plans.as_slice(), choices) {
                    ([p], Some(c)) if replacing => t.dialog_title_replace(c.taken(0).join(", "), &p.name),
                    (_, Some(_)) if replacing => replace_title_in(t, plans.len(), taking),
                    ([p], _) if adopting => t.dialog_title_manage_one(&p.name),
                    _ if adopting => t.dialog_title_manage_many(plans.len()),
                    ([p], _) => t.dialog_title_verb_one(verb, version::titled(&p.name, &p.version)),
                    _ => t.dialog_title_verb_many(verb, plans.len()),
                };
                let heading = column![text(title).size(20).font(t.semibold_font())]
                    .push(download_summary(t, plans).map(|s| muted(t, s).size(13)))
                    .spacing(4);
                let mut col = column![heading].spacing(16);
                let mut list = column![].spacing(14);
                for (i, p) in plans.iter().enumerate() {
                    let row_ = choices.as_ref().and_then(|c| c.rows.get(i).filter(|r| r.id == p.id));
                    let mut extra: Vec<Element<'_, Message>> = Vec::new();
                    let mut effect_ = None;
                    let mut control = None;
                    if let (Some(c), Some(r)) = (choices, row_) {
                        if r.open() {
                            let held = c.held(i);
                            let names = match r.choice {
                                Choice::Alongside => r.names.clone(),
                                _ => c.taken(i),
                            };
                            effect_ = Some(effect(t, r.choice, &names, &r.name));
                            control = Some(self.choice_control(i, c));
                            if !held.is_empty() {
                                extra.push(faint(t, elsewhere(t, &held)).size(12).into());
                            }
                            if let Some(n) = &r.note {
                                extra.push(faint(t, note_text(t, n)).size(12).into());
                            }
                        } else if !p.is_automatic() {
                            extra.push(faint(t, t.dialog_own_installer_note()).size(12).into());
                        }
                    }
                    if let Some(cmd) = p.command() {
                        extra.push(text(cmd).size(12).font(style::MONO).into());
                    }
                    if !p.verification.is_verified() {
                        extra.push(warn(t, t.verification_explain(p.verification)).into());
                    }
                    if let Some(app) = self.index.app(&p.id) {
                        let warning = app.new_project_warning(p.sha256(), rustyard_core::policy::now_secs());
                        if !warning.is_empty() {
                            let mut w = column![].spacing(4);
                            for line in warning {
                                w = w.push(t.text(line).size(12));
                            }
                            if let Some(url) = p.virustotal_url() {
                                w = w.push(
                                    button(t.text(t.dialog_check_vt()).size(12))
                                        .padding(0)
                                        .style(style::link)
                                        .on_press(Message::Url(url)),
                                );
                            }
                            extra.push(container(w).padding([6, 10]).style(style::tint(Tone::Warn)).into());
                        }
                    }
                    for n in &p.notes {
                        extra.push(muted(t, dates::in_text_in(locale, n)).size(12).into());
                    }
                    if p.elevated {
                        extra.push(muted(t, t.dialog_elevated_note()).size(12).into());
                    }
                    list = list.push(self.dialog_row(
                        &p.id,
                        &p.name,
                        Some(self.verification_badge(p)),
                        self.facts(effect_, Some(p)),
                        control,
                        extra,
                    ));
                }
                col = col.push(if plans.len() > 3 {
                    container(scrolled(list).spacing(style::SCROLLBAR_GAP).width(FILL)).max_height(320)
                } else {
                    container(list)
                });
                if choices.is_none() && plans.iter().any(|p| matches!(p.action, Action::Package { .. })) {
                    col = col.push(muted(t, t.verification_explain(Verification::PackageManager)).size(12));
                }
                if plans.iter().any(|p| matches!(p.action, Action::Build(_))) {
                    col = col.push(warn(t, t.verification_explain(Verification::SourceCommit)));
                }
                if choices.is_some() {
                    col = col.push(self.replace_footer(blocked));
                }
                let ours = choices.is_some()
                    || plans
                        .iter()
                        .any(|p| matches!(p.action, Action::Download { .. } | Action::Build(_)));
                if ours && !pathenv::bin_on_path(&self.paths) {
                    col = col.push(
                        checkbox(*add_path)
                            .label(t.dialog_add_path(self.paths.bin.display()))
                            .font(t.ui_font())
                            .text_size(13)
                            .on_toggle(Message::SetAddPath),
                    );
                }
                col.push(self.buttons(verb, false)).into()
            }
            Dialog::Replace { choices, blocked } => {
                let r = &choices.rows[0];
                let names = choices.taken(0);
                let mut extra: Vec<Element<'_, Message>> = Vec::new();
                if let Some(n) = &r.note {
                    extra.push(faint(t, note_text(t, n)).size(12).into());
                }
                column![
                    text(t.dialog_title_replace(r.names.join(", "), &r.name))
                        .size(20)
                        .font(t.semibold_font()),
                    self.dialog_row(
                        &r.id,
                        &r.name,
                        None,
                        self.facts(Some(effect(t, r.choice, &names, &r.name)), None),
                        Some(self.choice_control(0, choices)),
                        extra,
                    ),
                    self.replace_footer(blocked),
                    self.buttons(t.common_replace(), false),
                ]
                .spacing(16)
                .into()
            }
            Dialog::Uninstall(r) => {
                let command = match &r.method {
                    Method::Package { manager, package, .. } => {
                        manager.command(Job::Remove, package).ok().map(|c| c.display())
                    }
                    _ => None,
                };
                let keep = t.may_be_the_users(r).map(|why| t.dialog_uninstall_keep(why));
                let what = match &r.method {
                    Method::Package { manager, package, .. } => t.dialog_uninstall_pkg(manager.label(), package),
                    Method::Assisted { .. } => t.dialog_uninstall_assisted().into(),
                    Method::Managed { .. } => t.dialog_uninstall_managed(r.files.len() + r.executables.len()),
                };
                column![
                    text(t.dialog_uninstall_title(&r.name)).size(20).font(t.semibold_font()),
                    muted(t, what).size(13),
                    keep.map(|k| muted(t, k).size(13)),
                    command.map(|c| text(c).size(12).font(style::MONO)),
                    self.buttons(t.common_uninstall(), true),
                ]
                .spacing(14)
                .into()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_title_counts_only_the_apps_that_replace_something() {
        assert_eq!(
            replace_title_in(I18n::new(Locale::Ru), 21, 12),
            "Установить приложения (21), из них на замену — 12?"
        );
        assert_eq!(replace_title(3, 3), "Replace 3 tools?");
        assert_eq!(replace_title(3, 1), "Install 3 apps, 1 as a replacement?");
        assert_eq!(replace_title(3, 2), "Install 3 apps, 2 as replacements?");
    }
}
