use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub(super) enum Screen {
    Discover,
    Recommendations,
    Browse,
    Search,
    FeatureSupport,
    Empty,
    Card,
    Basket,
    Settings,
    Apps,
    History,
    PathConflicts,
    Updates,
    Oxidize,
    Port,
    Replace,
    Batch,
    Intro,
    #[cfg(windows)]
    Setup,
}

impl Screen {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Discover => "discover",
            Self::Recommendations => "recommendations",
            Self::Browse => "browse",
            Self::Search => "search",
            Self::FeatureSupport => "feature-support",
            Self::Empty => "empty",
            Self::Card => "card",
            Self::Basket => "basket",
            Self::Settings => "settings",
            Self::Apps => "apps",
            Self::History => "history",
            Self::PathConflicts => "path-conflicts",
            Self::Updates => "updates",
            Self::Oxidize => "oxidize",
            Self::Port => "port",
            Self::Replace => "replace",
            Self::Batch => "batch",
            Self::Intro => "intro",
            #[cfg(windows)]
            Self::Setup => "setup",
        }
    }

    fn current(app: &Rustyard) -> Self {
        if let Some(Dialog::Install { choices, .. }) = &app.dialog {
            return if choices.is_some() { Self::Replace } else { Self::Batch };
        }
        if app.walk.is_some() {
            return Self::Intro;
        }
        if app.detail.is_some() {
            return Self::Card;
        }
        match app.page {
            Page::Discover if app.query.is_empty() && !app.missing_tools().is_empty() => Self::Recommendations,
            Page::Discover if app.query.is_empty() => Self::Discover,
            Page::Discover if !app.need.is_empty() => Self::FeatureSupport,
            Page::Discover if app.found(1).0 == 0 => Self::Empty,
            Page::Discover => Self::Search,
            Page::Basket => Self::Basket,
            Page::Browse | Page::Language => Self::Browse,
            Page::Apps if app.history.is_some() => Self::History,
            Page::Apps if matches!(app.path_check, library::PathCheck::Done(Ok(ref report)) if !report.conflicts.is_empty()) => {
                Self::PathConflicts
            }
            Page::Apps if app.pending.is_empty() => Self::Apps,
            Page::Apps => Self::Updates,
            Page::Settings => Self::Settings,
            Page::Oxidize => Self::Oxidize,
            Page::Port => Self::Port,
        }
    }
}

pub(super) fn catalog(index: &Index) -> Value {
    json!({
        "ok":true,
        "diff":["--diff RUN_OR_PNG","--tolerance 0","--fail-on-diff"],
        "screens":Screen::value_variants().iter().map(|s|s.name()).collect::<Vec<_>>(),
        "locales":Locale::ALL.map(|l|l.code()),
        "doctor":["--doctor","--fail-on-issues"],
        "themes":["light","dark"],
        "steps":["click:LABEL","at:X,Y","scroll:PIXELS","f1","escape","back","cancel"],
        "capture":["--capture LABEL","--occurrence 1","--parent 1","--padding 6"],
        "manifest":["--screen card --manifest registry/apps/ripgrep.toml --doctor"],
        "examples":["--screen settings --locale ru","--screen card --app ripgrep --step scroll:500","--screen search --query editor","--screen batch --step cancel"],
        "apps":index.every_app().map(|a|a.id()).collect::<Vec<_>>()
    })
}

impl Run {
    pub(super) fn prepare(&mut self, app: &mut Rustyard, screen: Screen) -> Result<(), String> {
        match screen {
            Screen::Discover => (),
            Screen::Recommendations => {
                app.receipts = ["ripgrep", "bat", "uv"].map(|id| receipt(id, &[])).into();
            }
            Screen::Browse => self.send(app, Message::Nav(Page::Browse))?,
            Screen::Basket => {
                for id in ["ripgrep", "bat", "uv"] {
                    self.send(app, Message::SetBasket(id.into(), true))?;
                }
                app.receipts.push(receipt("bat", &[]));
                self.send(app, Message::Nav(Page::Basket))?;
            }
            Screen::Settings => self.send(app, Message::Nav(Page::Settings))?,
            Screen::Port => self.send(app, Message::Nav(Page::Port))?,
            Screen::FeatureSupport => {
                app.index = Arc::new(crate::cli::tests::featured());
                self.send(app, Message::Query("editor".into()))?;
                self.send(app, Message::Need("vim-keybindings".into()))?;
            }
            Screen::Search | Screen::Empty => {
                let query = if screen == Screen::Empty {
                    "hedgehog_975999"
                } else {
                    self.opts.query.as_deref().unwrap_or("grep")
                };
                if query.trim().is_empty() {
                    return Err("provide a nonempty --query".into());
                }
                self.send(app, Message::Query(query.into()))?;
                if (screen == Screen::Empty || self.opts.query.is_none()) && Screen::current(app) != screen {
                    return Err("unexpected search fixture results".into());
                }
            }
            Screen::Card => {
                let id = self.opts.app.as_deref().unwrap_or("ripgrep");
                if app.index.app(id).is_none() {
                    return Err(format!("unknown app {id:?}, use --list to find a bundled ID"));
                }
                self.send(app, Message::Open(id.into()))?;
            }
            Screen::History => {
                self.send(app, Message::Nav(Page::Apps))?;
                self.send(app, Message::ShowHistory)?;
            }
            Screen::PathConflicts => {
                self.send(app, Message::Nav(Page::Apps))?;
                let mut rg = receipt("ripgrep", &[]);
                let managed = app.paths.bin.join("rg");
                rg.executables.push(managed.clone());
                app.receipts = vec![rg];
                app.path_check = library::PathCheck::Done(Ok(pathenv::PathReport {
                    checked: 1,
                    conflicts: vec![pathenv::ShadowedCommand {
                        command: "rg".into(),
                        first: "/fixtures/other/bin/rg".into(),
                        managed,
                    }],
                }));
            }
            Screen::Apps | Screen::Updates => {
                self.send(app, Message::Nav(Page::Apps))?;
                app.receipts = vec![receipt("ripgrep", &[]), receipt("bat", &[])];
                if screen == Screen::Updates {
                    app.receipts[0].method = Method::Assisted {
                        format: Format::Installer,
                    };
                    app.config.auto_update = ["ripgrep".to_string()].into();
                    app.pending = vec![install::Update {
                        id: "ripgrep".into(),
                        name: "ripgrep".into(),
                        installed: "1".into(),
                        latest: "2".into(),
                    }];
                }
            }
            Screen::Oxidize | Screen::Replace => {
                app.found = Some(vec![found("grep", "ripgrep", Relation::Partial, None)]);
                if screen == Screen::Oxidize {
                    self.send(app, Message::Nav(Page::Oxidize))?;
                } else {
                    let plans = vec![Ok(plan("ripgrep", Format::Zip))];
                    self.send(app, Message::PlansReady(vec![], plans, Intent::Replace, None))?;
                    if Screen::current(app) != Screen::Replace || asked(app) != Some("ripgrep") {
                        return Err("expected a replacement choice for ripgrep".into());
                    }
                }
            }
            Screen::Batch => self.prepare_batch(app)?,
            Screen::Intro => {
                let welcome = onboard::Walk::new();
                let at = welcome.opened_at() + Duration::from_secs(3);
                app.walk = Some(welcome);
                self.send(app, Message::Tick(at))?;
            }
            #[cfg(windows)]
            Screen::Setup => return Err("setup is a separate window".into()),
        }
        Ok(())
    }

    #[cfg(windows)]
    pub(super) fn setup_frame(
        &mut self,
        locale: Locale,
        theme: ThemeChoice,
        name: &str,
        scale: f32,
    ) -> Result<(), String> {
        let state = json!({"screen":"setup","language":"system","locale":locale.code(),"system":locale.code(),"query":"","count":0});
        self.tree = Tree::empty();
        setup::preview(locale, |view, size| {
            self.frame(view, style::theme(theme == ThemeChoice::Dark), name, size, scale, state)
        })
    }

    pub(super) fn single(&mut self, screen: Screen) -> Result<(), String> {
        if self.opts.app.is_some() && screen != Screen::Card {
            return Err("--app requires --screen card".into());
        }
        if self.opts.manifest.is_some() && screen != Screen::Card {
            return Err("--manifest requires --screen card".into());
        }
        if self.opts.query.is_some() && screen != Screen::Search {
            return Err("--query requires --screen search".into());
        }
        #[cfg(windows)]
        if screen == Screen::Setup {
            if !self.opts.step.is_empty() {
                return Err("setup is a read-only preview".into());
            }
            return self.setup_frame(self.opts.system, self.opts.theme, screen.name(), self.opts.scale);
        }
        let mut app = self.app(self.opts.system, self.opts.theme, self.opts.size);
        if let Some(path) = self.opts.manifest.as_deref() {
            let source = manifest::prepare(&mut app, path)?;
            self.log(json!({"manifest":source}))?;
            self.manifest = Some(source);
        } else {
            self.prepare(&mut app, screen)?;
        }
        self.step(&app, Screen::current(&app).name(), screen.name())?;
        for (i, step) in std::mem::take(&mut self.opts.step).iter().enumerate() {
            self.log(json!({"step":step}))?;
            self.interact(&mut app, step)?;
            let name = Screen::current(&app).name();
            self.step(&app, name, &format!("{:02}-{name}", i + 1))?;
        }
        if self.opts.capture.is_some() {
            let name = Screen::current(&app).name();
            self.reveal(&mut app, name)?;
        }
        Ok(())
    }

    pub(super) fn click_target(&mut self, app: &mut Rustyard, label: &str) -> Result<Rectangle, String> {
        if Screen::current(app) == Screen::Settings
            && app.language_menu.is_none()
            && LanguageChoice::ALL.into_iter().any(|choice| {
                choice != LanguageChoice::System
                    && choice != app.config.language
                    && app.t().language_choice(choice) == label
            })
        {
            self.open_languages(app, &format!("{:02}-languages", self.frames.len()))?;
        }
        if app.language_menu.is_some()
            && let Ok(target) = self.geometry.target(label, None, 0)
        {
            let frame = format!("{:02}-language-scroll", self.frames.len());
            self.reveal_target(app, "settings", label, target, &frame)?;
        }
        self.geometry.locate(label, Rectangle::with_size(self.size))
    }

    fn interact(&mut self, app: &mut Rustyard, step: &str) -> Result<(), String> {
        let area = Rectangle::with_size(self.size);
        let point = match step.split_once(':') {
            Some(("click", label)) => self.click_target(app, label)?.center(),
            Some(("at", xy)) => parse_point(xy, area)?,
            Some(("scroll", pixels)) => {
                let y = pixels
                    .parse::<i32>()
                    .ok()
                    .filter(|n| *n != 0)
                    .ok_or("expected scroll:PIXELS with a nonzero integer")?;
                let at = Point::new((self.size.width + SIDEBAR) / 2., self.size.height / 2.);
                let wheel = mouse::Event::WheelScrolled {
                    delta: mouse::ScrollDelta::Pixels { x: 0., y: -(y as f32) },
                };
                self.events(app, at, [Event::Mouse(wheel)])?;
                return Ok(());
            }
            None if matches!(step, "f1" | "escape") => {
                let key = if step == "f1" { f1(false) } else { escape(false) };
                self.events(app, area.center(), [Event::Keyboard(key)])?;
                return Ok(());
            }
            None if step == "back" && app.detail.is_some() && app.dialog.is_none() => {
                return self.send(app, Message::Back);
            }
            None if step == "cancel" && app.dialog.is_some() => {
                self.geometry.locate(app.t().common_cancel(), area)?.center()
            }
            _ => return Err(format!("unsupported step {step:?} for this screen, see --list")),
        };
        if self.click(app, Rectangle::new(point, Size::ZERO))? == 0 {
            return Err(format!("{step:?} produced no action at {point:?}"));
        }
        Ok(())
    }
}

fn parse_point(xy: &str, area: Rectangle) -> Result<Point, String> {
    xy.split_once(',')
        .and_then(|(x, y)| Some(Point::new(x.parse().ok()?, y.parse().ok()?)))
        .filter(|p| area.contains(*p))
        .ok_or_else(|| format!("expected at:X,Y inside {area:?}"))
}

#[test]
fn keyboard_shortcuts_keep_the_search_cursor_and_ignore_typing_behind_the_guide() -> Result<(), String> {
    use iced::keyboard::key::{Code, Named};
    let (home, mut app) = opened("shortcuts-focus");
    fs::create_dir_all(&home.0).map_err(|e| e.to_string())?;
    let opts = Options::try_parse_from(["gui-preview", "--screen", "search", "--timeout-ms", "30000"]).unwrap();
    let mut run = Run::new(app.index.clone(), opts, home.0.clone())?;
    run.prepare(&mut app, Screen::Search)?;
    let task = app.update(Message::FocusSearch);
    run.drain(&mut app, task)?;
    let at = Point::ORIGIN;
    let left = Event::Keyboard(key_press(Named::ArrowLeft, Code::ArrowLeft, false));
    run.events(&mut app, at, [left.clone()])?;
    run.interact(&mut app, "f1")?;
    assert!(matches!(app.dialog, Some(Dialog::Shortcuts)));
    run.events(&mut app, at, [left, Event::Keyboard(f1(true))])?;
    assert_eq!(run.type_text(&mut app, at, "ignored")?, 0);
    run.interact(&mut app, "escape")?;
    assert!(app.dialog.is_none());
    run.type_text(&mut app, at, "!")?;
    assert_eq!(app.query, "gre!p");
    Ok(())
}

#[test]
fn basket_preview_adds_from_details_reviews_cancels_and_clears() -> Result<(), String> {
    let (home, app) = opened("basket-preview");
    fs::create_dir_all(&home.0).map_err(|e| e.to_string())?;
    let opts = Options::try_parse_from([
        "gui-preview",
        "--screen",
        "card",
        "--locale",
        "en",
        "--step",
        "click:Add to basket",
        "--step",
        "click:Basket",
        "--step",
        "click:Review selection (1)",
        "--step",
        "cancel",
        "--step",
        "click:Clear basket",
    ])
    .unwrap();
    let mut run = Run::new(app.index.clone(), opts, home.0.clone())?;
    run.single(Screen::Card)?;
    assert_eq!(read_json(home.0.join("03-batch.json"))?["state"]["count"], 1);
    assert_eq!(read_json(home.0.join("04-basket.json"))?["state"]["count"], 1);
    assert_eq!(read_json(home.0.join("05-basket.json"))?["state"]["count"], 0);
    Ok(())
}

#[test]
fn catalog_lists_the_options_that_clap_accepts() {
    for screen in Screen::value_variants() {
        let opts = Options::try_parse_from(["gui-preview", "--screen", screen.name(), "--locale", "ja"]).unwrap();
        assert_eq!(opts.screen, Some(*screen));
        assert_eq!(opts.system, Locale::Ja);
    }
    for args in [
        ["--screen", "settings", "--scenario", "language-switch"],
        ["--screen", "settings", "--locale", "unknown"],
        ["--screen", "unknown", "--step", "back"],
    ] {
        assert!(Options::try_parse_from(std::iter::once("gui-preview").chain(args)).is_err());
    }
}

#[test]
fn coordinates_must_be_inside_the_virtual_window() {
    let area = Rectangle::with_size(chrome::MIN_SIZE);
    assert_eq!(parse_point("12.5,60", area), Ok(Point::new(12.5, 60.0)));
    for xy in ["1", "-1,2", "10000,42", "NaN,42", "24,inf"] {
        assert!(parse_point(xy, area).is_err());
    }
}
