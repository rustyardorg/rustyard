use super::*;

impl Run {
    fn fresh(&mut self) -> Rustyard {
        self.app(self.opts.system, self.opts.theme, self.opts.size)
    }

    pub(super) fn language_switch(&mut self) -> Result<(), String> {
        let mut card = self.fresh();
        card.paths.config_file.set_file_name("card.toml");
        self.step(&card, "discover", "01-discover")?;
        let at = Point::new(self.size.width * 0.75, self.size.height * 0.55);
        let wheel = mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Pixels { x: 0., y: -75. },
        };
        self.events(&mut card, at, [Event::Mouse(wheel)])?;
        self.step(&card, "discover", "01-scrolled")?;
        if !self.geometry.scrolled() {
            return Err("the catalog did not scroll".into());
        }
        let input = self.geometry.input()?;
        self.click(&mut card, input)?;
        self.events(
            &mut card,
            input.center(),
            [Event::InputMethod(iced::advanced::input_method::Event::Commit(
                "ripgrep".into(),
            ))],
        )?;
        self.step(&card, "search", "02-search")?;
        if card.query != "ripgrep" || card.found(1).0 == 0 {
            return Err("search input did not update results".into());
        }
        self.send(&mut card, Message::Open("ripgrep".into()))?;
        self.step(&card, "card", "03-card")?;

        let mut settings = self.fresh();
        self.send(&mut settings, Message::Nav(Page::Settings))?;
        self.step(&settings, "settings", "04-system")?;
        if settings.locale() != self.opts.system || settings.config.language != LanguageChoice::System {
            return Err("system locale was not applied".into());
        }
        let area = Rectangle::with_size(self.size);
        for (choice, name) in [
            (LanguageChoice::Ru, "05-ru"),
            (LanguageChoice::En, "06-en"),
            (LanguageChoice::Ru, "07-ru"),
        ] {
            self.select(&mut settings, choice, area, name)?;
            self.send(&mut card, Message::SetLanguage(choice))?;
            if card.detail.as_deref() != Some("ripgrep")
                || card.page != Page::Discover
                || card.query != "ripgrep"
                || card.locale() != settings.locale()
            {
                return Err("language switch changed the open card, navigation or search".into());
            }
            self.log(json!({"source":"replay","state":state_for_card(&card)}))?;
        }
        let mut restarted = self.app(Locale::En, self.opts.theme, self.opts.size);
        restarted.config = Config::load(&restarted.paths);
        self.send(&mut restarted, Message::Nav(Page::Settings))?;
        self.step(&restarted, "settings", "08-restart")?;
        if restarted.locale() != Locale::Ru || restarted.config.theme != self.opts.theme {
            return Err("language or theme was lost after restart".into());
        }
        let row = self.geometry.locate("English", area)?;
        let language_row = Rectangle {
            y: row.y - 4.,
            height: self.size.height - row.y + 4.,
            ..area
        };
        self.select(&mut restarted, LanguageChoice::System, language_row, "09-system-en")
    }

    fn select(
        &mut self,
        app: &mut Rustyard,
        choice: LanguageChoice,
        area: Rectangle,
        name: &str,
    ) -> Result<(), String> {
        let label = app.t().language_choice(choice);
        let button = self.geometry.locate(label, area)?;
        self.click(app, button)?;
        self.step(app, "settings", name)?;
        if app.config.language != choice
            || app.locale() != choice.resolve(app.system_locale)
            || Config::load(&app.paths).language != choice
            || app.page != Page::Settings
        {
            return Err(format!("click on {label:?} did not persist the expected language"));
        }
        Ok(())
    }

    pub(super) fn prepare_batch(&mut self, app: &mut Rustyard) -> Result<(), String> {
        let selection = ids(app, 21);
        if selection.len() != 21 {
            return Err("need 21 applications for the batch fixture".into());
        }
        let plans = selection.iter().map(|id| Ok(plan(id, Format::Msi))).collect();
        self.send(app, Message::PlansReady(vec![], plans, Intent::Copy, None))?;
        let Some(Dialog::Install { plans, .. }) = &app.dialog else {
            return Err("confirmation missing".into());
        };
        if !plans.iter().map(|p| &p.id).eq(&selection) {
            return Err("selection changed".into());
        }
        Ok(())
    }

    pub(super) fn batch_cancel(&mut self) -> Result<(), String> {
        let mut app = self.fresh();
        self.prepare_batch(&mut app)?;
        self.step(&app, "batch", "01-confirm")?;
        let button = self
            .geometry
            .locate(app.t().common_cancel(), Rectangle::with_size(self.size))?;
        self.click(&mut app, button)?;
        self.step(&app, "discover", "02-cancelled")?;
        if app.dialog.is_some() || !app.busy.is_empty() || app.run.is_some() {
            return Err("batch did not cancel cleanly".into());
        }
        Ok(())
    }

    pub(super) fn failure_probe(&mut self) -> Result<(), String> {
        let mut app = self.fresh();
        self.step(&app, "discover", "01-before-error")?;
        if matches!(self.opts.scenario, Some(Scenario::BlockedAction)) {
            self.send(&mut app, Message::Confirm)?;
        }
        if matches!(self.opts.scenario, Some(Scenario::Timeout)) {
            self.drain(&app, Task::future(std::future::pending()))?;
        } else {
            self.geometry
                .locate("__missing_button__", Rectangle::with_size(self.size))?;
        }
        Err("failure probe unexpectedly succeeded".into())
    }
}

fn state_for_card(app: &Rustyard) -> Value {
    json!({"query":app.query,"card":app.detail,"locale":app.locale().code()})
}
