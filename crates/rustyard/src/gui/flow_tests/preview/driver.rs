use super::*;
use iced::advanced::widget::operation::Outcome;
use iced::futures::{FutureExt, StreamExt};
use iced_runtime::Action as Effect;

fn state(app: &Rustyard, screen: &str) -> Value {
    let count = match screen {
        "settings" => LanguageChoice::ALL.len(),
        "search" | "empty" => app.found(1).0,
        "card" => usize::from(app.detail.is_some()),
        "updates" => app.pending.len(),
        "intro" => 0,
        "batch" | "replace" => match &app.dialog {
            Some(Dialog::Install { plans, .. }) => plans.len(),
            _ => 0,
        },
        "apps" => app.installed_shown().len(),
        "oxidize" => app.visible_programs().count(),
        "port" => 0,
        "browse" => app.browsed().0.len(),
        _ => app.index.apps.len(),
    };
    json!({"screen":screen,"language":app.config.language,"locale":app.locale().code(),
        "system":app.system_locale.code(),"query":app.query,"card":app.detail,
        "count":count,"catalog":app.index.generated_at})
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
        self.frame(app.view(), app.theme(), name, size, scale, state(app, screen))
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
            Message::Back => "Back",
            Message::ToggleTech => "ToggleTech",
            Message::ToggleCategories => "ToggleCategories",
            Message::Category(_) => "Category",
            Message::Sort(_) => "Sort",
            Message::FilterSearch(_) => "FilterSearch",
            Message::DesktopOnly(_) => "DesktopOnly",
            Message::More => "More",
            Message::ToggleFeatures => "ToggleFeatures",
            Message::Feature(_) => "Feature",
            Message::Need(_) => "Need",
            Message::ClearNeeds => "ClearNeeds",
            Message::IncludeUnknown(_) => "IncludeUnknown",
            Message::Query(_) => "Query",
            Message::HideProgram(_) => "HideProgram",
            Message::ShowHiddenPrograms => "ShowHiddenPrograms",
            Message::SetLanguage(_) => "SetLanguage",
            Message::Cancel => "Cancel",
            other => return Err(format!("blocked unexpected message {other:?}")),
        };
        self.log(json!({"source":source,"message":kind}))?;
        let task = app.update(message);
        self.drain(app, task)
    }

    pub(super) fn drain(&mut self, app: &Rustyard, task: Task<Message>) -> Result<(), String> {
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
                view.as_widget_mut().update(
                    &mut self.tree,
                    &event,
                    Layout::new(&node),
                    mouse::Cursor::Available(at),
                    &self.renderer,
                    &mut clipboard::Null,
                    &mut Shell::new(&mut messages),
                    &Rectangle::with_size(self.size),
                );
            }
        }
        let count = messages.len();
        for message in messages {
            self.process(app, message, "widget")?;
        }
        Ok(count)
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
