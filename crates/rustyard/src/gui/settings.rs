use super::*;
use iced::widget::column;

impl Rustyard {
    pub(super) fn settings(&self) -> Element<'_, Message> {
        let t = self.t();
        let segment = |label: &'static str, c: ThemeChoice| {
            button(t.text(label).size(13))
                .padding([5, 14])
                .style(style::segment(self.config.theme == c))
                .on_press(Message::SetTheme(c))
        };
        let segments = container(
            row![
                segment(t.theme_choice(ThemeChoice::System), ThemeChoice::System),
                segment(t.theme_choice(ThemeChoice::Dark), ThemeChoice::Dark),
                segment(t.theme_choice(ThemeChoice::Light), ThemeChoice::Light)
            ]
            .spacing(2),
        )
        .padding(3)
        .style(style::segments);
        let lang_segment = |c: LanguageChoice| {
            let font = match c {
                LanguageChoice::System => t.ui_font(),
                LanguageChoice::En => style::ui_font(Locale::En),
                LanguageChoice::Ru => style::ui_font(Locale::Ru),
                LanguageChoice::ZhCn => style::ui_font(Locale::ZhCn),
                LanguageChoice::Ja => style::ui_font(Locale::Ja),
            };
            button(text(t.language_choice(c)).size(13).font(font))
                .padding([5, 14])
                .style(style::segment(self.config.language == c))
                .on_press(Message::SetLanguage(c))
        };
        let mut lang_buttons = row![].spacing(2);
        for c in LanguageChoice::ALL {
            lang_buttons = lang_buttons.push(lang_segment(c));
        }
        let lang_segments = container(lang_buttons.wrap()).padding(3).style(style::segments);
        let lang_note = if self.config.language == LanguageChoice::System {
            t.settings_lang_follows_system(self.system_locale.native_name())
        } else {
            t.settings_lang_custom().to_string()
        };
        let setting = |title: String, notes: Vec<text::Text<'static>>, control: Option<Element<'static, Message>>| {
            let mut info = column![text(title).size(14.5).font(t.semibold_font())]
                .spacing(2)
                .width(FILL);
            for n in notes {
                info = info.push(n);
            }
            let mut r = row![info].spacing(16).align_y(Alignment::Center);
            if let Some(c) = control {
                r = r.push(c);
            }
            Element::from(r)
        };
        let mut labels: Vec<&str> = self.host.managers().iter().map(|m| m.label()).collect();
        labels.dedup();
        let managers = if labels.is_empty() {
            t.common_none().to_string()
        } else {
            labels.join(", ")
        };
        let path_control: Element<'static, Message> = if pathenv::bin_on_path(&self.paths) {
            badge(t, t.common_on_path(), Tone::Patina)
        } else {
            button(t.text(t.common_add_to_path()).size(13))
                .padding([6, 14])
                .style(style::secondary)
                .on_press(Message::AddPath)
                .into()
        };
        let mut path_notes = vec![
            faint(t, self.paths.bin.display().to_string())
                .size(12)
                .font(style::MONO),
        ];
        if let Some(s) = &self.path_status {
            path_notes.push(muted(t, s.clone()).size(12));
        }
        let start_menu = self.start_menu.map(|state| {
            let (what, action) = match state {
                Own::Missing | Own::Broken => (
                    t.settings_start_menu_missing(),
                    Some((t.settings_start_menu_add(), true)),
                ),
                Own::Here => (t.settings_start_menu_here(), Some((t.common_remove(), false))),
                Own::Elsewhere => (
                    t.settings_start_menu_elsewhere(),
                    Some((t.settings_start_menu_use_this(), true)),
                ),
                Own::Scoop => (t.settings_start_menu_scoop(), None),
            };
            setting(
                t.settings_start_menu().into(),
                vec![muted(t, what).size(12)],
                action.map(|(label, on)| {
                    button(t.text(label).size(13))
                        .padding([6, 14])
                        .style(style::secondary)
                        .on_press(Message::StartMenu(on))
                        .into()
                }),
            )
        });
        let choice = self.config.install_with;
        let missing = choice.filter(|m| !self.host.has(*m));
        let mut tools = Manager::tools(self.host.managers());
        tools.extend(missing);
        let way = |label: &'static str, to: Option<Manager>| {
            let chosen = match (choice, to) {
                (Some(a), Some(b)) => a.same_tool(b),
                (a, b) => a.is_none() && b.is_none(),
            };
            button(t.text(label).size(13))
                .padding([5, 14])
                .style(style::segment(chosen))
                .on_press(Message::InstallWith(to))
        };
        let mut ways = row![way(t.settings_direct_download(), None)].spacing(2);
        for m in tools {
            ways = ways.push(way(m.label(), Some(m)));
        }
        let about = match (choice, missing) {
            (None, _) => t.settings_about_direct().to_string(),
            (_, Some(m)) => t.settings_about_missing(m.label()),
            (Some(m), _) => {
                let extra = if m == Manager::Cargo {
                    t.settings_about_cargo_extra()
                } else {
                    ""
                };
                t.settings_about_manager(m.label(), extra)
            }
        };
        let install_with = column![
            setting(
                t.settings_install_with().into(),
                vec![muted(t, t.settings_about_existing_unchanged(about)).size(12)],
                None,
            ),
            container(ways.wrap()).padding(3).style(style::segments),
        ]
        .spacing(10);
        let mut installation = vec![
            install_with.into(),
            setting(
                t.settings_use_pkg_managers().into(),
                vec![muted(t, t.settings_use_pkg_managers_desc(managers)).size(12)],
                Some(
                    checkbox(self.config.use_package_managers)
                        .on_toggle(Message::UsePackageManagers)
                        .into(),
                ),
            ),
            setting(t.settings_install_location().into(), path_notes, Some(path_control)),
        ];
        installation.extend(start_menu);
        let auto_update: Element<'static, Message> = match self.own_managed() {
            Some(m) => setting(
                t.settings_updates().into(),
                vec![muted(t, t.managed_sentence(m)).size(12)],
                None,
            ),
            None => setting(
                t.settings_auto_update_own().into(),
                vec![muted(t, t.settings_auto_update_own_desc()).size(12)],
                Some(
                    checkbox(self.config.auto_update.contains(self_update::ID))
                        .on_toggle(|on| Message::AutoUpdate(self_update::ID.into(), on))
                        .into(),
                ),
            ),
        };
        let generated = dates::day_in(self.locale(), &self.index.generated_at).unwrap_or_else(|| "–".to_string());
        let status = match self.locale() {
            Locale::En | Locale::Ru => capitalize(t.sync_status(self.sync_status)),
            Locale::ZhCn | Locale::Ja => t.sync_status(self.sync_status).to_string(),
        };
        column![
            heading(t, t.settings_title(), t.settings_subtitle()),
            Space::new().height(4),
            caps(t, t.settings_appearance()),
            group(vec![
                setting(t.settings_theme().into(), vec![], Some(segments.into())),
                setting(
                    t.settings_language().into(),
                    vec![muted(t, lang_note).size(12)],
                    Some(lang_segments.into()),
                ),
            ]),
            Space::new().height(4),
            caps(t, t.settings_oxidize()),
            group(vec![setting(
                t.settings_oxidize_again().into(),
                vec![muted(t, t.settings_oxidize_again_desc()).size(12)],
                Some(
                    button(t.text(t.common_start()).size(13))
                        .padding([6, 14])
                        .style(style::secondary)
                        .on_press(Message::Onboard(onboard::Act::Open))
                        .into()
                ),
            )]),
            Space::new().height(4),
            caps(t, t.settings_installation()),
            group(installation),
            Space::new().height(4),
            caps(t, t.settings_registry()),
            group(vec![setting(
                t.settings_registry_apps(self.index.apps.len()),
                vec![
                    muted(t, t.settings_registry_generated(status, generated)).size(12),
                    faint(t, self.config.registry_url.clone()).size(11).font(style::MONO),
                ],
                Some(
                    button(
                        t.text(if self.syncing {
                            t.settings_syncing()
                        } else {
                            t.settings_sync_now()
                        })
                        .size(13),
                    )
                    .padding([6, 14])
                    .style(style::secondary)
                    .on_press_maybe((!self.syncing).then_some(Message::Sync))
                    .into(),
                ),
            )]),
            Space::new().height(4),
            caps(t, t.settings_about()),
            group(vec![
                auto_update,
                setting(
                    t.settings_made_app().into(),
                    vec![muted(t, t.settings_made_app_desc()).size(12)],
                    Some(
                        button(text(t.settings_how_to_list()).size(13).font(t.semibold_font()))
                            .padding(0)
                            .style(style::link)
                            .on_press(Message::Nav(Page::Port))
                            .into()
                    ),
                ),
                setting(
                    t.settings_questions().into(),
                    vec![muted(t, t.settings_questions_desc()).size(12)],
                    Some(
                        button(text(t.settings_join_discord()).size(13).font(t.semibold_font()))
                            .padding(0)
                            .style(style::link)
                            .on_press(Message::Url(DISCORD.to_string()))
                            .into()
                    ),
                ),
                setting(
                    t.settings_version(VERSION),
                    vec![
                        muted(t, t.settings_license_platform(self.host.platform)).size(12),
                        faint(t, self.paths.data.display().to_string()).size(11).font(style::MONO),
                        // EXTERNAL: CC-BY 4.0 asks for credit where the logo is distributed.
                        faint(
                            t,
                            "Rust logo © Rust Foundation, CC-BY 4.0, from rust-lang/rust-artwork (converted to PNG and recoloured). \
                             Rustyard is not affiliated with or endorsed by the Rust Foundation."
                        )
                        .size(11),
                        faint(t, "Geist and Geist Mono by Vercel, SIL Open Font License 1.1.").size(11),
                    ],
                    Some(star(t, t.common_star_rustyard(), REPO).into()),
                ),
                self.credits(t),
            ]),
        ]
        .spacing(12)
        .into()
    }

    fn credits(&self, t: I18n) -> Element<'static, Message> {
        let link = |label: &'static str, url: &'static str| {
            button(t.text(label).size(12))
                .padding(0)
                .style(style::link)
                .on_press(Message::Url(url.into()))
        };
        let mut people = column![
            text(t.settings_made_by()).size(14.5).font(t.semibold_font()),
            muted(t, t.credits_summary()).size(12)
        ]
        .spacing(6);
        for p in rustyard_core::credits::PEOPLE {
            let mut r = row![t.text(p.name).size(13).width(180)]
                .spacing(12)
                .align_y(Alignment::Center);
            if let Some(l) = p.linkedin {
                r = r.push(link("LinkedIn", l));
            }
            r = r.push(link("GitHub", p.github));
            people = people.push(r);
        }
        people.into()
    }
}
