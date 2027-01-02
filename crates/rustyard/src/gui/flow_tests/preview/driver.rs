use super::*;
use iced::advanced::widget::operation::Outcome;
use iced::futures::{FutureExt, StreamExt};
use iced_runtime::Action as Effect;

fn state(app: &Rustyard, screen: &str) -> Value {
    let count = match screen {
        "settings" => LanguageChoice::ALL.len(),
        "recommendations" => app.missing_tools().len(),
        "search" | "empty" | "feature-support" => app.found(1).0,
        "card" => usize::from(app.detail.is_some()),
        "basket" => app.basket.len(),
        "updates" => app.pending.len(),
        "intro" => 0,
        "batch" | "replace" => match &app.dialog {
            Some(Dialog::Install { plans, .. }) => plans.len(),
            _ => 0,
        },
        "apps" | "path-conflicts" => app.installed_shown().len(),
        "history" => app
            .history
            .as_ref()
            .and_then(|entries| entries.as_ref().ok())
            .map_or(0, Vec::len),
        "oxidize" => app.visible_programs().count(),
        "port" => 0,
        "browse" => app.browsed().0.len(),
        _ => app.index.apps.len(),
    };
    json!({"screen":screen,"language":app.config.language,"locale":app.locale().code(),
        "system":app.system_locale.code(),"query":app.query,"card":app.detail,
        "count":count,"catalog":app.index.generated_at})
}

fn preview_history() -> Vec<install::activity::Entry> {
    use install::activity::{Entry, Operation, Outcome};
    [
        (
            "ripgrep",
            Operation::AutomaticUpdate,
            Some("14.1.0"),
            Some("14.1.1"),
            Outcome::Done,
        ),
        ("bat", Operation::Install, None, Some("0.25.0"), Outcome::Done),
        ("fd", Operation::Update, Some("10.2.0"), None, Outcome::DownloadFailed),
        ("eza", Operation::Remove, Some("0.20.2"), None, Outcome::Done),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, (id, operation, before, after, outcome))| Entry {
        at: 1_779_883_200 - i as u64 * 32_820,
        id: id.into(),
        operation,
        before: before.map(String::from),
        after: after.map(String::from),
        outcome,
    })
    .collect()
}

fn preview_sizes(receipts: &[Receipt]) -> install::storage::Sizes {
    let mut sizes = install::storage::Sizes::default();
    let managed = receipts.iter().filter(|r| matches!(r.method, Method::Managed { .. }));
    for (r, bytes) in managed.zip([4_800_000, 3_900_000].into_iter().cycle()) {
        sizes
            .by_app
            .insert(r.id.clone(), install::storage::Size { bytes, partial: false });
        sizes.total.bytes += bytes;
    }
    sizes
}

#[test]
fn the_storage_preview_counts_only_the_apps_in_the_fixture() {
    let sizes = preview_sizes(&[receipt("fd", &[])]);
    assert_eq!(sizes.by_app.len(), 1);
    assert_eq!(sizes.total, sizes.by_app["fd"]);
}

impl Run {
    fn layout<M>(&mut self, view: &mut Element<'_, M>, size: Size) -> layout::Node {
        self.tree.diff(&*view);
        view.as_widget_mut()
            .layout(&mut self.tree, &self.renderer, &layout::Limits::new(Size::ZERO, size))
    }

    pub(super) fn capture(
        &mut self,
        app: &Rustyard,
        screen: &str,
        name: &str,
        size: Size,
        scale: f32,
    ) -> Result<(), String> {
        let mut state = state(app, screen);
        if let Some(source) = &self.manifest
            && state["card"] == source["id"]
        {
            state["manifest"] = source.clone();
        }
        self.frame(app.view(), app.theme(), name, size, scale, state)
    }

    pub(super) fn frame<M>(
        &mut self,
        mut view: Element<'_, M>,
        theme: Theme,
        name: &str,
        size: Size,
        scale: f32,
        mut state: Value,
    ) -> Result<(), String> {
        use ::image::{
            ImageEncoder,
            codecs::png::{CompressionType, FilterType, PngEncoder},
        };
        let node = self.layout(&mut view, size);
        let bounds = Rectangle::with_size(size);
        let mut geometry = Geometry::from_tree(&self.tree, size);
        view.as_widget_mut()
            .operate(&mut self.tree, Layout::new(&node), &self.renderer, &mut geometry);
        state["actions"] = Value::Array(geometry.actions(|at| {
            view.as_widget().mouse_interaction(
                &self.tree,
                Layout::new(&node),
                mouse::Cursor::Available(at),
                &bounds,
                &self.renderer,
            ) == mouse::Interaction::Pointer
        }));
        self.renderer.reset(bounds);
        view.as_widget().draw(
            &self.tree,
            &mut self.renderer,
            &theme,
            &Style {
                text_color: theme.palette().text,
            },
            Layout::new(&node),
            mouse::Cursor::Unavailable,
            &bounds,
        );
        let pixels = Size::new(
            (size.width * scale).round() as u32,
            (size.height * scale).round() as u32,
        );
        let bytes = self.renderer.screenshot(pixels, scale, theme.palette().background);
        let path = self.out.join(format!("{name}.png"));
        let mut file = BufWriter::new(fs::File::create_new(&path).map_err(|e| format!("{}: {e}", path.display()))?);
        PngEncoder::new_with_quality(&mut file, CompressionType::Fast, FilterType::NoFilter)
            .write_image(&bytes, pixels.width, pixels.height, ::image::ExtendedColorType::Rgba8)
            .map_err(|e| e.to_string())?;
        file.flush().map_err(|e| e.to_string())?;
        let data = json!({"state":state, "size":[size.width,size.height], "scale":scale, "theme":theme.to_string(),
            "geometry":geometry.json()});
        self.geometry = geometry;
        let filename = format!("{name}.json");
        write_json(self.out.join(&filename), &data)?;
        self.frames.push(name.into());
        self.log(json!({"frame":name,"warnings":data["geometry"]["warnings"]}))?;
        if self.opts.doctor {
            let mut frame = data;
            if let Some(foreground) = self.geometry.foreground_json() {
                frame["geometry"] = foreground;
            }
            let image = ::image::RgbaImage::from_raw(pixels.width, pixels.height, bytes)
                .ok_or("invalid screenshot dimensions")?;
            self.doctor.record(&self.out, name, &frame, image)?;
        }
        if let Some(dir) = &self.opts.compare {
            let expected = read_json(dir.join(&filename))?;
            let data = read_json(self.out.join(filename))?;
            if data != expected {
                let key = ["size", "theme", "scale", "state", "geometry"]
                    .into_iter()
                    .find(|&k| data[k] != expected[k])
                    .unwrap_or("metadata");
                return Err(format!("{name}: {key} differs from reference"));
            }
        }
        Ok(())
    }

    pub(super) fn step(&mut self, app: &Rustyard, screen: &str, name: &str) -> Result<(), String> {
        self.capture(app, screen, name, self.opts.size, self.opts.scale)
    }

    pub(super) fn send(&mut self, app: &mut Rustyard, message: Message) -> Result<(), String> {
        self.process(app, message, "fixture")
    }

    fn process(&mut self, app: &mut Rustyard, message: Message, source: &str) -> Result<(), String> {
        let kind = match &message {
            Message::Open(id) => {
                app.plans.insert(id.clone(), Ok(plan(id, Format::Zip)));
                "Open"
            }
            Message::PlansReady(..) if source == "fixture" => "PlansReady",
            Message::Tick(_) if source == "fixture" => "Tick",
            Message::Nav(_) => "Nav",
            Message::SetTheme(_) => "SetTheme",
            Message::PauseAutoUpdates(_) if app.config.auto_update.is_empty() => "PauseAutoUpdates",
            Message::Back => "Back",
            Message::SetBasket(..) => "SetBasket",
            Message::ClearBasket => "ClearBasket",
            Message::ReviewBasket => {
                let ids = app.basket_ids();
                let plans = ids.iter().map(|id| Ok(plan(id, Format::Zip))).collect();
                return self.send(app, Message::PlansReady(ids, plans, Intent::Basket, None));
            }
            Message::ToggleShortcuts => "ToggleShortcuts",
            Message::Escape => "Escape",
            Message::ToggleTech => "ToggleTech",
            Message::ToggleCategories => "ToggleCategories",
            Message::ToggleBeyond => "ToggleBeyond",
            Message::Category(_) => "Category",
            Message::Language(_) => "Language",
            Message::Sort(_) => "Sort",
            Message::FilterSearch(_) => "FilterSearch",
            Message::DesktopOnly(_) => "DesktopOnly",
            Message::More => "More",
            Message::ToggleFeatures => "ToggleFeatures",
            Message::Feature(_) => "Feature",
            Message::ShowPack(_) => "ShowPack",
            Message::PickTool(..) => "PickTool",
            Message::ReviewPack => {
                let ids = app.picked_tools();
                let plans = ids.iter().map(|id| Ok(plan(id, Format::Zip))).collect();
                return self.send(app, Message::PlansReady(ids, plans, Intent::Pack, None));
            }
            Message::Need(_) => "Need",
            Message::ClearNeeds => "ClearNeeds",
            Message::IncludeUnknown(_) => "IncludeUnknown",
            Message::FullSupport(_) => "FullSupport",
            Message::Query(_) => "Query",
            Message::HideSuggestions => "HideSuggestions",
            Message::ToggleProject => {
                self.log(json!({"source":source,"message":"ToggleProject"}))?;
                let task = app.update(message);
                app.enter_project_path("/fixtures/project".to_owned());
                return self.drain(app, task);
            }
            Message::ProjectPath(path) if path.is_empty() => "ProjectPath",
            Message::CheckProject => {
                let (request, _) = app.start_project_check().ok_or("no project to check")?;
                self.log(json!({"source":source,"message":"CheckProject"}))?;
                return self.send(app, Message::ProjectChecked(request, Some(project::fixture())));
            }
            Message::ProjectChecked(..) if source == "fixture" => "ProjectChecked",
            Message::HideProgram(_) => "HideProgram",
            Message::ShowHiddenPrograms => "ShowHiddenPrograms",
            Message::ShowHistory => {
                let entries = if self.history_cleared {
                    Vec::new()
                } else {
                    preview_history()
                };
                app.history = Some(Ok(entries));
                return self.log(json!({"source":source,"message":"ShowHistory"}));
            }
            Message::AskClearHistory => "AskClearHistory",
            Message::Confirm if matches!(app.dialog, Some(Dialog::ClearHistory)) => {
                self.history_cleared = true;
                app.history = Some(Ok(Vec::new()));
                app.dialog = None;
                return self.log(json!({"source":source,"message":"ClearHistory"}));
            }
            Message::MeasureStorage => {
                let request = app.storage.start().ok_or("already measuring")?;
                let sizes = preview_sizes(&app.receipts);
                self.log(json!({"source":source,"message":"MeasureStorage"}))?;
                return self.send(app, Message::StorageMeasured(request, sizes));
            }
            Message::StorageMeasured(..) if source == "fixture" => "StorageMeasured",
            Message::LargestFirst(_) => "LargestFirst",
            Message::LanguageMenu(_) => "LanguageMenu",
            Message::SetLanguage(_) => "SetLanguage",
            Message::Cancel => "Cancel",
            other => return Err(format!("blocked unexpected message {other:?}")),
        };
        self.log(json!({"source":source,"message":kind}))?;
        let task = app.update(message);
        self.drain(app, task)
    }

    pub(super) fn drain(&mut self, app: &mut Rustyard, task: Task<Message>) -> Result<(), String> {
        let Some(mut pending) = iced_runtime::task::into_stream(task) else {
            return Ok(());
        };
        let deadline = Instant::now() + Duration::from_millis(self.opts.timeout_ms);
        loop {
            if Instant::now() >= deadline {
                return Err(format!(
                    "timed out draining iced events after {} ms",
                    self.opts.timeout_ms
                ));
            }
            match pending.next().now_or_never() {
                None => std::thread::sleep(Duration::from_millis(1)),
                Some(None) => return Ok(()),
                Some(Some(Effect::Widget(mut operation))) => {
                    let mut view = app.view();
                    let node = self.layout(&mut view, self.size);
                    loop {
                        view.as_widget_mut().operate(
                            &mut self.tree,
                            Layout::new(&node),
                            &self.renderer,
                            operation.as_mut(),
                        );
                        match operation.finish() {
                            Outcome::Chain(next) if Instant::now() < deadline => operation = next,
                            Outcome::Chain(_) => return Err("timed out processing widget operations".into()),
                            _ => break,
                        }
                    }
                }
                Some(Some(Effect::Output(message @ Message::LanguageMenu(language_menu::Action::Show(_))))) => {
                    self.process(app, message, "widget")?;
                }
                Some(Some(effect)) => return Err(format!("blocked unexpected runtime effect {effect:?}")),
            }
        }
    }

    pub(super) fn events(
        &mut self,
        app: &mut Rustyard,
        at: Point,
        events: impl IntoIterator<Item = Event>,
    ) -> Result<usize, String> {
        let mut messages = vec![];
        {
            let mut view = app.view();
            let node = self.layout(&mut view, self.size);
            for event in events {
                self.log(json!({"event":format!("{event:?}"),"point":[at.x,at.y]}))?;
                let mut shell = Shell::new(&mut messages);
                view.as_widget_mut().update(
                    &mut self.tree,
                    &event,
                    Layout::new(&node),
                    mouse::Cursor::Available(at),
                    &self.renderer,
                    &mut clipboard::Null,
                    &mut shell,
                    &Rectangle::with_size(self.size),
                );
                if app.language_menu.is_some() && !app.modal() {
                    messages.extend(language_menu::shortcut(event));
                } else if !shell.is_event_captured()
                    && let Event::Keyboard(key) = event
                {
                    messages.extend(shortcut(key));
                }
            }
        }
        let count = messages.len();
        for message in messages {
            self.process(app, message, "widget")?;
        }
        Ok(count)
    }

    pub(super) fn type_text(&mut self, app: &mut Rustyard, at: Point, text: &str) -> Result<usize, String> {
        self.events(
            app,
            at,
            [Event::InputMethod(iced::advanced::input_method::Event::Commit(
                text.into(),
            ))],
        )
    }

    pub(super) fn click(&mut self, app: &mut Rustyard, bounds: Rectangle) -> Result<usize, String> {
        use mouse::{Button::Left, Event::*};
        self.events(
            app,
            bounds.center(),
            [Event::Mouse(ButtonPressed(Left)), Event::Mouse(ButtonReleased(Left))],
        )
    }
}
