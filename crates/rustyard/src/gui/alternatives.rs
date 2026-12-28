use super::*;
use iced::widget::column;

impl Rustyard {
    pub(super) fn port_view(&self) -> Element<'_, Message> {
        let t = self.t();
        let code = |lines: &[&str]| -> Element<'_, Message> {
            container(Column::with_children(lines.iter().map(|l| {
                text(l.to_string()).size(12.5).font(style::MONO).line_height(1.8).into()
            })))
            .padding([12, 18])
            .width(FILL)
            .style(style::code)
            .into()
        };
        let step = |n: &str, title_: &'static str, body: &'static str, extra: Option<Element<'static, Message>>| {
            let mut words = column![text(title_).size(15).font(t.semibold_font()), muted(t, body).size(13.5)]
                .spacing(3)
                .width(FILL);
            if let Some(e) = extra {
                words = words.push(Space::new().height(8)).push(e);
            }
            column![
                row![
                    text(n.to_string())
                        .size(22)
                        .font(style::MONO)
                        .line_height(1.3)
                        .width(28)
                        .style(|t: &Theme| text::Style {
                            color: Some(style::accent(t)),
                        }),
                    words,
                ]
                .spacing(18)
                .padding([16, 2]),
                hairline(),
            ]
        };
        let link = |label: &'static str, url: &'static str| {
            button(text(format!("{label} \u{2192}")).size(14).font(t.semibold_font()))
                .padding(0)
                .style(style::link)
                .on_press(Message::Url(url.into()))
        };
        column![
            heading(t, t.port_title(), t.port_subtitle()),
            column![
                caps(t, t.port_sec1()),
                muted(t, t.port_sec1_body()).size(13.5),
                code(&[
                    "cargo install rust-anything",
                    "rust-anything doctor",
                    "rust-anything analyze ."
                ]),
                muted(t, t.port_sec1_note()).size(13.5),
                link(t.port_sec1_link(), RUST_ANYTHING),
            ]
            .spacing(12),
            column![
                caps(t, t.port_sec2()),
                Space::new().height(10),
                hairline(),
                step("1", t.port_step1_title(), t.port_step1_body(), None),
                step(
                    "2",
                    t.port_step2_title(),
                    t.port_step2_body(),
                    Some(code(&[
                        "name = \"mytool\"",
                        "repository = \"https://github.com/you/mytool\"",
                        "category = \"terminal\"",
                        "alternatives_to = [\"grep\"]",
                    ]))
                ),
                step(
                    "3",
                    t.port_step3_title(),
                    t.port_step3_body(),
                    Some(code(&["rustyard-registry validate registry"]))
                ),
                step("4", t.port_step4_title(), t.port_step4_body(), None),
            ],
            link(t.port_guide_link(), CONTRIBUTING),
        ]
        .spacing(22)
        .into()
    }

    pub(super) fn oxidize_view(&self) -> Element<'_, Message> {
        let t = self.t();
        let scanned = self.found.is_some();
        let mut top = row![container(heading(t, self.oxidize_label(), t.oxidize_subtitle())).width(FILL)]
            .spacing(16)
            .align_y(Alignment::End);
        top = top.push(
            button(
                text(t.oxidize_walk_me())
                    .size(13.5)
                    .font(t.medium_font())
                    .align_y(Alignment::Center),
            )
            .height(34)
            .padding([0, 14])
            .style(style::primary)
            .on_press(Message::Onboard(onboard::Act::Open)),
        );
        if scanned {
            top = top.push(
                button(
                    text(t.oxidize_scan_again())
                        .size(13.5)
                        .font(t.medium_font())
                        .align_y(Alignment::Center),
                )
                .height(34)
                .padding([0, 14])
                .style(style::secondary)
                .on_press(Message::Scan),
            );
        }
        let note = container(faint(t, t.oxidize_scan_note()).size(12.5)).max_width(620);
        let mut col = column![column![top, note].spacing(12)].spacing(22);
        if !self.config.hidden_programs.is_empty() {
            col = col.push(
                button(text(t.oxidize_show_hidden()).size(13))
                    .style(style::secondary)
                    .on_press(Message::ShowHiddenPrograms),
            );
        }
        let Some(found) = &self.found else {
            return col
                .push(panel(
                    row![
                        muted(t, t.oxidize_empty_prompt()).size(14).width(FILL),
                        button(
                            text(t.oxidize_scan_button())
                                .size(13.5)
                                .font(t.medium_font())
                                .align_y(Alignment::Center)
                        )
                        .height(36)
                        .padding([0, 16])
                        .style(style::primary)
                        .on_press(Message::Scan),
                    ]
                    .spacing(12)
                    .align_y(Alignment::Center),
                ))
                .into();
        };
        if found.is_empty() {
            return col.push(panel(muted(t, t.oxidize_none_found()).size(14))).into();
        }
        let os = self.host.platform.os;
        let mut groups = column![].spacing(10);
        for f in self.visible_programs() {
            let mut alts = column![].spacing(4);
            for (id, rel, notes) in &f.alternatives {
                let Some(app) = self.index.app(id) else { continue };
                let installed = self.receipt(id).is_some();
                let available = app.supports(os) && app.manifest.kind == Kind::Application;
                let picked = self.picked.contains(id);
                let pick: Element<'_, Message> = if available && !installed {
                    let id2 = id.clone();
                    checkbox(picked)
                        .size(18)
                        .on_toggle(move |on| Message::Pick(id2.clone(), on))
                        .into()
                } else {
                    Space::new().width(18).into()
                };
                let mut name = row![
                    text(app.manifest.name.clone()).size(15).font(t.semibold_font()),
                    fit(t, *rel),
                    self.stars(app.meta.stars),
                ]
                .spacing(10)
                .align_y(Alignment::Center);
                if installed || self.unmanaged(id).is_some() {
                    name = name.push(badge(t, t.common_installed(), Tone::Patina));
                }
                let mut info = column![name.wrap().vertical_spacing(4)].spacing(2).width(FILL);
                if let Some(n) = notes {
                    info = info.push(muted(t, n.clone()).size(13));
                }
                let trailing: Element<'_, Message> = if !available {
                    faint(t, t.common_not_for_os(os.label())).size(12.5).into()
                } else {
                    button(text(t.common_details()).size(13).font(t.semibold_font()))
                        .padding(0)
                        .style(style::link)
                        .on_press(Message::Open(id.clone()))
                        .into()
                };
                let line = row![pick, self.framed(id, &app.manifest.name, 28.0), info, trailing]
                    .spacing(12)
                    .align_y(Alignment::Center);
                let press = if installed || !available {
                    Message::Open(id.clone())
                } else {
                    Message::Pick(id.clone(), !picked)
                };
                alts = alts.push(
                    button(line)
                        .width(FILL)
                        .padding([6, 8])
                        .style(style::pick_row)
                        .on_press(press),
                );
            }
            let partial: Vec<&App> = f.partial.iter().filter_map(|id| self.index.app(id)).collect();
            if !partial.is_empty() {
                let mut also = row![
                    pill(t, t.common_partly_rust(), Tone::Rust),
                    muted(t, t.oxidize_also_partly()).size(12.5)
                ]
                .spacing(4)
                .align_y(Alignment::Center);
                for app in partial {
                    also = also.push(
                        button(t.text(app.manifest.name.clone()).size(12.5))
                            .padding([2, 6])
                            .style(style::quiet)
                            .on_press(Message::Open(app.id().to_string())),
                    );
                }
                alts = alts.push(container(also.wrap()).padding([4, 8]));
            }
            let program = column![
                text(f.incumbent.clone()).size(15).font(t.semibold_font()),
                faint(t, f.path.clone())
                    .size(12)
                    .font(style::MONO)
                    .wrapping(text::Wrapping::Glyph),
                button(text(t.common_hide()).size(13))
                    .padding(0)
                    .style(style::link)
                    .on_press(Message::HideProgram(f.incumbent_id.clone())),
            ]
            .spacing(2)
            .width(220);
            groups = groups.push(
                container(
                    row![container(program).padding(iced::Padding::ZERO.top(6)), alts]
                        .spacing(20)
                        .padding([10, 16]),
                )
                .width(FILL)
                .style(style::card),
            );
        }
        col.push(groups).into()
    }

    pub(super) fn picked_ids(&self) -> Vec<String> {
        self.picked
            .iter()
            .filter(|id| self.receipt(id).is_none())
            .cloned()
            .collect()
    }

    pub(super) fn oxidize_bar(&self) -> Option<Element<'_, Message>> {
        if self.page != Page::Oxidize || self.detail.is_some() || self.found.as_ref().is_none_or(|f| f.is_empty()) {
            return None;
        }
        let ids = self.picked_ids();
        let n = ids.len();
        if n == 0 {
            return None;
        }
        let t = self.t();
        let choice = |intent| Some(Message::Install(ids.clone(), intent));
        let summary = if n == 1 {
            text(t.oxidize_picked_one()).size(14).font(t.semibold_font())
        } else {
            text(t.oxidize_picked_many(n)).size(14).font(t.semibold_font())
        };
        let content = row![
            summary,
            faint(t, t.oxidize_bar_note()).size(12.5).width(FILL),
            button(
                text(t.oxidize_install_copy())
                    .size(13.5)
                    .font(t.medium_font())
                    .align_y(Alignment::Center)
            )
            .height(36)
            .padding([0, 14])
            .style(style::secondary)
            .on_press_maybe(choice(Intent::Copy)),
            button(
                text(t.common_replace())
                    .size(13.5)
                    .font(t.medium_font())
                    .align_y(Alignment::Center)
            )
            .height(36)
            .padding([0, 16])
            .style(style::primary)
            .on_press_maybe(choice(Intent::Replace)),
        ]
        .spacing(12)
        .align_y(Alignment::Center);
        Some(
            column![
                hairline(),
                container(container(content).width(FILL).max_width(PAGE_WIDTH))
                    .padding([14, PAGE_MARGIN as u16])
                    .center_x(FILL)
                    .style(style::bar),
            ]
            .into(),
        )
    }
}
