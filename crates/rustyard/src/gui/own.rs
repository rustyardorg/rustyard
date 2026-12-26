use super::*;
use rustyard_core::console::{Need, Output};
use rustyard_core::install::Progress;
use std::time::{Duration, Instant};

pub(super) const TICK: Duration = Duration::from_millis(80);
const TAIL: usize = 6;
const LOG_HEIGHT: f32 = 260.0;
const SWEEP: f32 = 1.6;

#[derive(Debug, Clone)]
pub(super) struct OwnRun {
    started: Instant,
    now: Instant,
    command: Option<String>,
    output: Output,
    ended: Option<Result<(), String>>,
    pub(super) open: bool,
}

impl OwnRun {
    #[cfg(test)]
    pub(super) fn new() -> Self {
        Self::new_in(I18n::en())
    }

    pub(super) fn new_in(t: I18n) -> Self {
        let now = Instant::now();
        OwnRun {
            started: now,
            now,
            command: None,
            output: Output {
                step: t.own_starting().into(),
                ..Output::default()
            },
            ended: None,
            open: false,
        }
    }

    #[cfg(test)]
    pub(super) fn take(&mut self, p: Option<Progress>) {
        self.take_in(I18n::en(), p);
    }

    pub(super) fn take_in(&mut self, t: I18n, p: Option<Progress>) {
        if self.ended.is_some() {
            return;
        }
        self.now = Instant::now();
        let step = |o: &mut Output, s: String| {
            o.lines.push(s.clone());
            o.step = s;
            o.fraction = None;
        };
        match p {
            None | Some(Progress::Failed(_)) => {}
            Some(Progress::Run(cmd)) => self.command = Some(cmd),
            Some(Progress::Output(out)) => self.output = out,
            Some(Progress::Download { done, total }) => {
                self.output.fraction = (total > 0).then_some((done as f64 / total as f64) as f32);
                let mb = |bytes: u64| t.common_mb(t.decimal(bytes as f64 / 1e6));
                self.output.step = if total > 0 {
                    t.own_downloading_pair(mb(done), mb(total))
                } else {
                    t.own_downloading_one(mb(done))
                };
            }
            Some(Progress::Verify) => step(&mut self.output, t.own_verifying().into()),
            Some(Progress::Extract) => step(&mut self.output, t.own_unpacking().into()),
            Some(Progress::Install) => step(&mut self.output, t.own_installing().into()),
        }
    }

    pub(super) fn end(&mut self, r: Result<(), String>) {
        self.now = Instant::now();
        self.ended = Some(r);
    }

    fn log(&self) -> String {
        let mut all = Vec::new();
        if let Some(cmd) = &self.command {
            all.push(format!("$ {cmd}"));
        }
        all.extend(self.output.lines.iter().cloned());
        all.join("\n")
    }

    pub(super) fn view(&self, t: I18n) -> Element<'_, Message> {
        let elapsed = clock(self.now.duration_since(self.started));
        let mut col = Column::new().spacing(10);
        match &self.ended {
            None => {
                let what = match self.output.fraction {
                    Some(f) => format!("{:.0}%", f * 100.0),
                    None => elapsed.clone(),
                };
                col = col
                    .push(
                        row![
                            t.text(self.output.step.clone())
                                .size(13)
                                .width(FILL)
                                .wrapping(text::Wrapping::None),
                            faint(t, what).size(12).font(style::MONO),
                        ]
                        .spacing(12)
                        .align_y(Alignment::Center),
                    )
                    .push(match self.output.fraction {
                        Some(f) => progress::bar(f, 4.0),
                        None => progress::sweep((self.now.duration_since(self.started).as_secs_f32() / SWEEP).fract()),
                    });
            }
            Some(Ok(())) => {}
            Some(Err(e)) => {
                let mut line = row![t.text(t.own_failed(elapsed, e)).size(13).width(FILL)]
                    .spacing(8)
                    .align_y(Alignment::Center);
                if self.output.needs.is_some() {
                    line = line.push(self.copy_command(t));
                }
                col = col.push(
                    container(line)
                        .padding([10, 14])
                        .width(FILL)
                        .style(style::tint(Tone::Danger)),
                );
            }
        }
        if let (None, Some(need)) = (&self.ended, self.output.needs) {
            col = col.push(self.needs(t, need));
        }
        let lines = &self.output.lines;
        if lines.is_empty() {
            return col.into();
        }
        let tail = if matches!(self.ended, Some(Ok(()))) { 0 } else { TAIL };
        let shown: Vec<&String> = if self.open {
            lines.iter().collect()
        } else {
            lines.iter().skip(lines.len().saturating_sub(tail)).collect()
        };
        let body = Column::with_children(shown.into_iter().map(|l| {
            text(l.as_str())
                .size(11)
                .font(style::MONO)
                .wrapping(text::Wrapping::None)
                .into()
        }))
        .spacing(2);
        let log = if self.open {
            container(
                scrolled(container(body).padding([8, 12]).width(FILL))
                    .anchor_bottom()
                    .height(Length::Shrink),
            )
            .max_height(LOG_HEIGHT)
        } else {
            container(body).padding([8, 12])
        };
        let count = match lines.len() {
            1 => t.own_line_one().to_string(),
            n => t.own_line_many(n),
        };
        let toggle = match (self.open, tail) {
            (true, _) => t.own_show_less().to_string(),
            (false, 0) => t.own_show_log(count),
            (false, _) => t.own_show_full_log(count),
        };
        if self.open || tail > 0 {
            col = col.push(container(log).width(FILL).clip(true).style(style::code));
        }
        col.push(
            row![
                button(t.text(toggle).size(12))
                    .style(style::link)
                    .on_press(Message::ToggleOwnLog),
                button(t.text(t.own_copy_log()).size(12))
                    .style(style::link)
                    .on_press(Message::Copy(self.log())),
            ]
            .spacing(4),
        )
        .into()
    }

    fn needs(&self, t: I18n, need: Need) -> Element<'_, Message> {
        let mut line = row![
            t.text(t.need_sentence(need, cfg!(target_os = "macos")))
                .size(13)
                .width(FILL)
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        line = line.push(self.copy_command(t));
        container(line)
            .padding([10, 14])
            .width(FILL)
            .style(style::tint(Tone::Warn))
            .into()
    }
}

impl OwnRun {
    fn copy_command(&self, t: I18n) -> Option<Element<'_, Message>> {
        let cmd = self.command.as_ref()?;
        Some(
            button(t.text(t.common_copy_command()).size(12))
                .padding([4, 10])
                .style(style::secondary)
                .on_press(Message::Copy(cmd.clone()))
                .into(),
        )
    }
}

fn clock(d: Duration) -> String {
    let s = d.as_secs();
    format!("{}:{:02}", s / 60, s % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_what_the_package_manager_said() {
        let mut run = OwnRun::new();
        run.take(Some(Progress::Run(
            "brew upgrade --cask rustyardorg/tap/rustyard".into(),
        )));
        run.take(Some(Progress::Output(Output {
            lines: vec!["==> Upgrading rustyard".into()],
            fraction: Some(0.5),
            step: "Upgrading rustyard".into(),
            needs: None,
        })));
        assert_eq!(run.output.fraction, Some(0.5));
        assert_eq!(
            run.log(),
            "$ brew upgrade --cask rustyardorg/tap/rustyard\n==> Upgrading rustyard"
        );
        run.end(Err("`brew upgrade` failed with exit code 1.".into()));
        let now = run.now;
        run.take(None);
        assert_eq!(run.now, now);
    }

    #[test]
    fn a_direct_download_reports_too() {
        let mut run = OwnRun::new();
        run.take(Some(Progress::Download {
            done: 5_000_000,
            total: 20_000_000,
        }));
        assert_eq!(run.output.fraction, Some(0.25));
        assert_eq!(run.output.step, "Downloading 5.0 MB of 20.0 MB");
        run.take(Some(Progress::Verify));
        assert_eq!(run.output.fraction, None);
        assert_eq!(run.output.lines, ["Checking the download against its checksum"]);
    }

    #[test]
    fn clocks_read_as_minutes() {
        assert_eq!(clock(Duration::from_secs(65)), "1:05");
    }
}
