mod actions;
mod alternatives;
mod apps;
mod basket;
mod beyond;
mod chrome;
mod dates;
mod dialog;
mod history;
mod i18n;
mod icons;
mod language_menu;
mod library;
mod needs;
mod onboard;
mod own;
mod packs;
mod pixels;
mod place;
mod progress;
mod project;
mod recommendations;
mod settings;
#[cfg(windows)]
pub mod setup;
mod shortcuts;
mod sidebar;
mod smooth;
mod style;
mod takeover;
mod tool_picker;
#[cfg(test)]
mod visual;

use i18n::{I18n, SyncStatus};
use iced::widget::{
    Column, Space, button, checkbox, column, container, image as img, mouse_area, opaque, rich_text, row, scrollable,
    span, stack, text, text_input, tooltip,
};
use iced::{Alignment, Element, Length, Task, Theme, mouse, theme::Mode};
use place::WindowPlace;
use progress::{Run, Step};
use rustyard_core::config::{Config, LanguageChoice, Locale, ThemeChoice};
use rustyard_core::console::Output;
use rustyard_core::install::{self, Action, Closed, Host, Plan, Progress, StillRunning};
use rustyard_core::manifest::{Kind, Relation};
use rustyard_core::paths::Paths;
use rustyard_core::pkgmgr::{Manager, Task as Job};
use rustyard_core::platform::Os;
use rustyard_core::receipts::{self, Method, Receipt, Verification};
use rustyard_core::registry::{self, App, Index};
use rustyard_core::replace::{self, Mode as NameMode};
use rustyard_core::start_menu::{self, Own};
use rustyard_core::{oxidize, pathenv, search, self_install, self_update, version};
use std::collections::{BTreeSet, HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use style::Tone;
use takeover::{Choice, Choices};

const FILL: Length = Length::Fill;
const SIDEBAR: f32 = 224.0;
const PAGE_WIDTH: f32 = 1136.0;
const PAGE_MARGIN: f32 = 36.0;
const VERSION: &str = env!("CARGO_PKG_VERSION");
const SEARCH: &str = "search";
const PAGE_SCROLL: &str = "page";

fn page_width(width: f32) -> f32 {
    (width - (SIDEBAR + 1.0) - 2.0 * PAGE_MARGIN).min(PAGE_WIDTH)
}

fn to_top() -> Task<Message> {
    iced::widget::operation::snap_to(
        iced::widget::Id::new(PAGE_SCROLL),
        iced::widget::operation::RelativeOffset::START,
    )
}

fn scroll_to(y: f32) -> Task<Message> {
    iced::widget::operation::scroll_to(
        iced::widget::Id::new(PAGE_SCROLL),
        iced::widget::operation::AbsoluteOffset { x: 0.0, y },
    )
}

fn shortcut(event: iced::keyboard::Event) -> Option<Message> {
    use iced::keyboard::{Event, Key};
    let Event::KeyPressed {
        key, modifiers, repeat, ..
    } = event
    else {
        return None;
    };
    match key.as_ref() {
        Key::Named(iced::keyboard::key::Named::F1) if !repeat && modifiers.is_empty() => Some(Message::ToggleShortcuts),
        Key::Named(iced::keyboard::key::Named::Escape) if !repeat => Some(Message::Escape),
        Key::Named(iced::keyboard::key::Named::ArrowLeft) if modifiers.alt() && !repeat => Some(Message::Back),
        Key::Character(shortcuts::BACK) if modifiers.command() && !repeat => Some(Message::Back),
        Key::Character(shortcuts::SLASH) if !modifiers.command() => Some(Message::FocusSearch),
        Key::Character(key) if modifiers.command() && shortcuts::FIND.contains(&key) => Some(Message::FocusSearch),
        _ => None,
    }
}

fn mouse_shortcut(event: iced::Event, _: iced::event::Status, _: iced::window::Id) -> Option<Message> {
    use iced::mouse::{Button, Event::ButtonPressed};
    matches!(event, iced::Event::Mouse(ButtonPressed(Button::Back))).then_some(Message::Back)
}

pub fn run() -> Result<(), String> {
    style::FONTS
        .into_iter()
        .fold(
            iced::application(Rustyard::boot, Rustyard::update, Rustyard::view),
            |app, font| app.font(font),
        )
        .title(|_: &Rustyard| "Rustyard".to_string())
        .default_font(style::UI)
        .theme(Rustyard::window_theme)
        .subscription(Rustyard::subscription)
        .window(chrome::settings(
            Paths::detect().ok().and_then(|p| WindowPlace::load(&p)),
        ))
        .run()
        .map_err(|e| e.to_string())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
    Discover,
    Browse,
    Language,
    Oxidize,
    Apps,
    Basket,
    Settings,
    Port,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Intent {
    Copy,
    Pack,
    Basket,
    Replace,
    Update,
}

impl Intent {
    fn is_selection(self) -> bool {
        matches!(self, Self::Pack | Self::Basket)
    }
}

#[derive(Debug, Clone)]
enum Dialog {
    Shortcuts,
    ClearHistory,
    Install {
        plans: Vec<Plan>,
        intent: Intent,
        add_path: bool,
        choices: Option<Choices>,
        blocked: Option<String>,
    },
    Replace {
        choices: Choices,
        blocked: Option<String>,
    },
    Uninstall(Box<Receipt>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OwnUpdate {
    Idle,
    Running,
    Done,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Leaving {
    Close,
    Restart,
}

#[derive(Debug, Clone)]
struct Found {
    incumbent_id: String,
    incumbent: String,
    path: String,
    commands: Vec<String>,
    alternatives: Vec<(String, Relation, Option<String>)>,
    partial: Vec<String>,
}

struct Searched {
    query: String,
    interpretation: Option<(String, Vec<String>)>,
    need: Vec<String>,
    include_unknown: bool,
    support: search::Support,
    os: Os,
    index: std::sync::Weak<Index>,
    hits: Vec<(usize, Replaces)>,
    also: Vec<(usize, Vec<usize>)>,
    unknown: needs::Unknown,
    words_find: bool,
}

struct Offered {
    text: String,
    category: Option<String>,
    support: search::Support,
    os: Os,
    index: std::sync::Weak<Index>,
    features: Vec<(String, usize)>,
}

struct Browsed {
    index: std::sync::Weak<Index>,
    category: Option<String>,
    desktop_only: bool,
    sort: Sort,
    need: Vec<String>,
    include_unknown: bool,
    support: search::Support,
    os: Os,
    apps: Vec<usize>,
    unknown: needs::Unknown,
}

type Replaces = Option<(String, Relation)>;

#[derive(Debug, Clone)]
enum Message {
    Onboard(onboard::Act),
    Sort(Sort),
    DesktopOnly(bool),
    FilterSearch(SearchFilters),
    ToggleCategories,
    ToggleBeyond,
    Feature(Option<usize>),
    ShowPack(usize),
    PickTool(String, bool),
    ReviewPack,
    More,
    Resized(f32),
    AutoUpdate(String, bool),
    PauseAutoUpdates(bool),
    AutoUpdateTimer,
    AutoPlans(Vec<String>, Vec<Result<Plan, String>>),
    Nav(Page),
    Query(String),
    FocusSearch,
    ToggleShortcuts,
    Escape,
    FilterInstalled(String),
    ShowHistory,
    AskClearHistory,
    HistoryCleared(bool),
    MeasureStorage,
    StorageMeasured(u64, install::storage::Sizes),
    LargestFirst(bool),
    Category(Option<String>),
    Language(String),
    Need(String),
    ClearNeeds,
    IncludeUnknown(bool),
    FullSupport(bool),
    ToggleFeatures,
    FindFeature(String),
    Open(String),
    Back,
    SetBasket(String, bool),
    ClearBasket,
    ReviewBasket,
    ToggleTech,
    Planned(String, Result<Plan, String>),
    Install(Vec<String>, Intent),
    PlansReady(Vec<String>, Vec<Result<Plan, String>>, Intent, Option<String>),
    ReplaceReady(String, Option<String>),
    Choose(usize, Choice),
    Confirm,
    Cancel,
    Step(u64, usize, Step),
    Tick(std::time::Instant),
    HideRun,
    CloseRun,
    Done {
        run: u64,
        update: bool,
        installs: Vec<(String, rustyard_core::Result<Receipt>)>,
        notes: Vec<String>,
        still_open: Vec<StillRunning>,
    },
    Restore(String),
    Renamed(String, Result<String, String>),
    Copy(String),
    SetAddPath(bool),
    AskUninstall(String),
    Uninstalled(String, Result<String, String>),
    StopManaging(String),
    Unmanaged(String, Result<String, String>),
    Launch(String),
    RestartApp(String),
    AppClosed(String, Result<Closed, String>),
    LeaveOpen(String),
    Url(String),
    Sync,
    Recheck,
    Synced(Result<Option<Index>, String>),
    Scan,
    Scanned(Vec<Found>),
    Present(Vec<oxidize::Present>),
    Pick(String, bool),
    HideSuggestions,
    ToggleProject,
    ProjectPath(String),
    CheckProject,
    ProjectChecked(Instant, Option<Vec<project::Match>>),
    HideProgram(String),
    ShowHiddenPrograms,
    SetTheme(ThemeChoice),
    LanguageMenu(language_menu::Action),
    SetLanguage(LanguageChoice),
    UsePackageManagers(bool),
    InstallWith(Option<Manager>),
    StartMenu(bool),
    SkipStartMenu,
    StarRustyard,
    SkipStar,
    InstallSelf,
    SelfInstalled(Result<PathBuf, String>),
    UpdateSelf,
    OwnProgress(Option<install::Progress>),
    SelfUpdated(rustyard_core::Result<String>),
    HomebrewOffer(Option<self_update::Release>),
    ToggleOwnLog,
    Restart,
    Leave(Leaving, WindowPlace),
    StartMenuDone(Result<Own, String>),
    AddPath,
    PathAdded(Result<String, String>),
    CheckPath,
    PathChecked(Instant, library::PathResult),
    SystemTheme(Mode),
    Dismiss,
    Nothing,
    Window(chrome::Op),
    NativeFrame(bool),
    Icons(Vec<(String, img::Handle)>),
    IconsLoaded,
    Progress(String, Progress),
}

impl From<chrome::Op> for Message {
    fn from(op: chrome::Op) -> Self {
        Message::Window(op)
    }
}

struct Rustyard {
    paths: Paths,
    config: Config,
    host: Host,
    index: Arc<Index>,
    receipts: Vec<Receipt>,
    page: Page,
    suggestions_hidden: bool,
    detail: Option<String>,
    basket: BTreeSet<String>,
    query: String,
    searched: std::cell::RefCell<Option<Searched>>,
    offered: std::cell::RefCell<Option<Offered>>,
    browsed: std::cell::RefCell<Option<Browsed>>,
    installed_query: String,
    history: Option<history::Entries>,
    storage: library::Storage,
    category: Option<String>,
    section: String,
    released_at: std::cell::Cell<f32>,
    list_offset: f32,
    system_dark: Option<bool>,
    system_locale: Locale,
    language_menu: Option<language_menu::Menu>,
    busy: HashMap<String, &'static str>,
    progress: HashMap<String, Progress>,
    plans: HashMap<String, Result<Plan, String>>,
    #[cfg(test)]
    local_manifest: Option<Box<App>>,
    dialog: Option<Dialog>,
    waiting: VecDeque<Dialog>,
    show_tech: bool,
    notice: Option<(String, bool)>,
    still_open: Vec<StillOpen>,
    syncing: bool,
    auto_updated: bool,
    pause_left: Option<Duration>,
    sync_status: SyncStatus,
    found: Option<Vec<Found>>,
    present: Vec<oxidize::Present>,
    picked: BTreeSet<String>,
    path_status: Option<String>,
    path_check: library::PathCheck,
    start_menu: Option<Own>,
    own_update: OwnUpdate,
    own_run: Option<own::OwnRun>,
    exe: Option<PathBuf>,
    managed: Option<self_update::Managed>,
    homebrew_offer: Option<self_update::Release>,
    installable: bool,
    icons: HashMap<String, Option<img::Handle>>,
    icon_loads: usize,
    pending: Vec<install::Update>,
    shown: usize,
    width: f32,
    place: Option<WindowPlace>,
    native_frame: bool,
    run: Option<Run>,
    runs: u64,
    now: std::time::Instant,
    star_offer: Option<String>,
    frames: u8,
    walk: Option<onboard::Walk>,
    sort: Sort,
    desktop_only: bool,
    need: Vec<String>,
    include_unknown: bool,
    support: search::Support,
    features_open: bool,
    feature_find: String,
    search_filters: SearchFilters,
    categories_open: bool,
    beyond_open: bool,
    featured: usize,
    pack: Option<tool_picker::Selection>,
}

struct StillOpen {
    app: StillRunning,
    closing: bool,
}

impl StillOpen {
    fn new(app: StillRunning) -> StillOpen {
        StillOpen { app, closing: false }
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct SearchFilters {
    desktop: bool,
    current_os: bool,
}

impl Rustyard {
    fn available_here(&self, app: &App) -> bool {
        app.supports(self.host.platform.os) || matches!(self.plans.get(app.id()), Some(Ok(_)))
    }

    fn matches_search_filters(&self, app: &App) -> bool {
        (!self.search_filters.desktop || app.manifest.gui)
            && (!self.search_filters.current_os || self.available_here(app))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Sort {
    #[default]
    Popular,
    Recent,
    Name,
}

type Listed<'a> = (&'a Found, Relation, Option<&'a str>);

fn stands_in(mut listing: Vec<Listed<'_>>) -> (Relation, Vec<Listed<'_>>) {
    let named = replace::relation(listing.iter().map(|(f, r, _)| (*r, f.commands.as_slice())));
    let rel = named.unwrap_or_else(|| {
        if listing.iter().any(|(_, r, _)| *r == Relation::Direct) {
            Relation::Direct
        } else {
            Relation::Partial
        }
    });
    listing.retain(|(f, r, _)| *r == rel && (named.is_none() || !f.commands.is_empty()));
    (rel, listing)
}

const FEATURE_TIME: Duration = Duration::from_secs(6);

const AMBIENT: std::time::Duration = std::time::Duration::from_millis(33);

fn pulses(gap: Duration, message: fn() -> Message) -> impl iced::futures::Stream<Item = Message> {
    use iced::futures::channel::mpsc::Sender;
    iced::stream::channel(1, async move |mut tx: Sender<Message>| {
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(gap);
                match tx.try_send(message()) {
                    Err(e) if e.is_disconnected() => break,
                    _ => {}
                }
            }
        });
        iced::futures::future::pending::<()>().await;
    })
}

fn ambient_ticks() -> impl iced::futures::Stream<Item = Message> {
    pulses(AMBIENT, || Message::Tick(Instant::now()))
}

fn feature_ticks() -> impl iced::futures::Stream<Item = Message> {
    pulses(FEATURE_TIME, || Message::Feature(None))
}

fn auto_update_ticks() -> impl iced::futures::Stream<Item = Message> {
    pulses(Duration::from_secs(1), || Message::AutoUpdateTimer)
}

const RECHECK: std::time::Duration = std::time::Duration::from_secs(60 * 60);

const PAGE: usize = 24;

fn work<T: Send + 'static>(
    f: impl FnOnce() -> T + Send + 'static,
    to: impl Fn(T) -> Message + Send + 'static,
) -> Task<Message> {
    #[cfg(test)]
    flow_tests::preview::require_live("background work");
    let (tx, rx) = iced::futures::channel::oneshot::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    Task::perform(async move { rx.await.ok() }, move |r| {
        r.map(&to).unwrap_or(Message::Nothing)
    })
}

fn throttled(id: &str, send: impl Fn(Message)) -> impl FnMut(Progress) {
    let id = id.to_string();
    let mut last: Option<Instant> = None;
    move |p| {
        let bytes = matches!(p, Progress::Download { done, total } if done != total);
        if bytes && last.is_some_and(|t| t.elapsed() < Duration::from_millis(100)) {
            return;
        }
        last = bytes.then(Instant::now);
        send(Message::Progress(id.clone(), p));
    }
}

const MOST_RESTART_CARDS: usize = 3;

fn toast<'a>(content: impl Into<Element<'a, Message>>, error: bool, close: Message) -> Element<'a, Message> {
    let cross = text("\u{d7}")
        .size(16)
        .line_height(1.0)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .width(FILL)
        .height(FILL);
    let toast = container(
        row![
            container(content).width(FILL),
            button(cross)
                .width(26)
                .height(26)
                .padding(0)
                .style(style::toast_button)
                .on_press(close)
        ]
        .spacing(12)
        .align_y(Alignment::Center),
    )
    .padding(iced::Padding {
        top: 12.0,
        right: 14.0,
        bottom: 12.0,
        left: 16.0,
    })
    .max_width(420)
    .style(style::toast(error));
    opaque(toast)
}

#[cfg(test)]
fn progress_label(busy: &str, progress: Option<&Progress>) -> String {
    progress_label_in(I18n::en(), busy, progress)
}

fn progress_label_in(t: I18n, busy: &str, progress: Option<&Progress>) -> String {
    let mb = |b: u64| t.decimal(b as f64 / 1e6);
    match progress {
        Some(Progress::Download { done, total }) if *total > 0 && done == total => t.progress_downloaded().into(),
        Some(Progress::Download { done, total }) if *total > 0 => t.progress_downloading_pair(mb(*done), mb(*total)),
        Some(Progress::Download { done, .. }) => t.progress_downloading_done(mb(*done)),
        Some(Progress::Verify) => t.progress_verifying().into(),
        Some(Progress::Extract) => t.progress_unpacking().into(),
        Some(Progress::Install) => t.progress_installing().into(),
        Some(Progress::Failed(_)) => t.progress_failed().into(),
        Some(Progress::Output(Output {
            fraction: Some(done), ..
        })) => {
            let verb = t.busy_action(busy);
            t.progress_fraction(verb.trim_end_matches('…'), format!("{:.0}", done * 100.0))
        }
        Some(Progress::Run(_) | Progress::Output(_)) | None => t.busy_action(busy),
    }
}

fn watch<P: Send + 'static, T: Send + 'static>(
    f: impl FnOnce(&mut dyn FnMut(P)) -> T + Send + 'static,
    report: impl Fn(Option<P>) -> Message + Send + 'static,
    done: impl Fn(T) -> Message + Send + 'static,
) -> Task<Message> {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    enum Event<P, T> {
        Report(Option<P>),
        Done(T),
    }
    let (tx, rx) = iced::futures::channel::mpsc::unbounded();
    let running = Arc::new(AtomicBool::new(true));
    let (ticks, ticking) = (tx.clone(), running.clone());
    std::thread::spawn(move || {
        while ticking.load(Ordering::Relaxed) && ticks.unbounded_send(Event::Report(None)).is_ok() {
            std::thread::sleep(own::TICK);
        }
    });
    std::thread::spawn(move || {
        let reports = tx.clone();
        let out = f(&mut |p| {
            let _ = reports.unbounded_send(Event::Report(Some(p)));
        });
        running.store(false, Ordering::Relaxed);
        let _ = tx.unbounded_send(Event::Done(out));
    });
    Task::run(rx, move |e| match e {
        Event::Report(p) => report(p),
        Event::Done(t) => done(t),
    })
}

fn open_url(url: &str) -> bool {
    if !url.starts_with("https://") {
        return false;
    }
    #[cfg(windows)]
    {
        // EXTERNAL: ShellExecuteW returns more than 32 on success. Unlike `rundll32 url.dll`, it reports a missing or broken association.
        #[link(name = "shell32")]
        unsafe extern "system" {
            fn ShellExecuteW(
                hwnd: *mut std::ffi::c_void,
                op: *const u16,
                file: *const u16,
                params: *const u16,
                dir: *const u16,
                show: i32,
            ) -> isize;
        }
        let wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
        let (op, file) = (wide("open"), wide(url));
        // SAFETY: both strings are NUL-terminated UTF-16 that outlive the call.
        let r = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                op.as_ptr(),
                file.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                1,
            )
        };
        r > 32
    }
    #[cfg(not(windows))]
    {
        // EXTERNAL: xdg-open can run the browser itself and last as long as it does.
        let program = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
        match std::process::Command::new(program).arg(url).spawn() {
            Ok(mut child) => {
                std::thread::spawn(move || child.wait());
                true
            }
            Err(_) => false,
        }
    }
}

fn star_label(label: &str, stars: u64) -> String {
    if stars == 0 {
        label.to_string()
    } else {
        format!("{label} · {}", short_number(stars))
    }
}

fn starred<'a>(label: impl text::IntoFragment<'a>, size: f32, font: iced::Font) -> iced::widget::Row<'a, Message> {
    row![
        text("★").size(size).color(style::ORANGE),
        text(label).size(size).font(font)
    ]
    .spacing(6)
    .align_y(Alignment::Center)
}

fn scrolled<'a, M: 'a>(content: impl Into<Element<'a, M>>) -> scrollable::Scrollable<'a, M> {
    let bar = scrollable::Scrollbar::new()
        .width(style::SCROLLBAR_WIDTH)
        .scroller_width(style::SCROLLBAR_WIDTH)
        .margin(2);
    scrollable(content)
        .direction(scrollable::Direction::Vertical(bar))
        .style(style::scrollbar)
}

fn short_number(n: u64) -> String {
    if n >= 1000 {
        format!("{:.1}k", n as f64 / 1000.0).replace(".0k", "k")
    } else {
        n.to_string()
    }
}

fn muted<'a>(t: I18n, s: impl text::IntoFragment<'a>) -> text::Text<'a> {
    t.text(s).style(|t: &Theme| text::Style {
        color: Some(style::muted(t)),
    })
}

fn faint<'a>(t: I18n, s: impl text::IntoFragment<'a>) -> text::Text<'a> {
    t.text(s).style(|t: &Theme| text::Style {
        color: Some(style::faint(t)),
    })
}

fn pill<'a>(t: I18n, label: impl text::IntoFragment<'a>, tone: Tone) -> Element<'a, Message> {
    container(text(label).size(11).font(t.semibold_font()))
        .padding([1, 7])
        .style(style::pill(tone))
        .into()
}

const HINT_DELAY: Duration = Duration::from_millis(350);

fn hint<'a>(
    t: I18n,
    content: impl Into<Element<'a, Message>>,
    note: impl text::IntoFragment<'a>,
    position: tooltip::Position,
) -> Element<'a, Message> {
    let note = container(t.text(note).size(12)).padding([7, 10]).style(style::hint);
    tooltip(content, note, position).gap(6).delay(HINT_DELAY).into()
}

fn unofficial<'a>(t: I18n, app: &App) -> Element<'a, Message> {
    let tag = pill(t, t.common_unofficial(), Tone::Warn);
    match app.unofficial_note() {
        Some(note) => hint(t, tag, note, tooltip::Position::Bottom),
        None => tag,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Place {
    Card,
    Page,
}

fn trust_marks<'a>(t: I18n, app: &App, place: Place) -> [Option<Element<'a, Message>>; 2] {
    let unproven = || {
        app.unverified_build_note()
            .map(|note| (t.common_unverified_build(), Tone::Warn, note))
            .or_else(|| {
                app.large_repo_note()
                    .map(|note| (t.common_large_repo(), Tone::Neutral, note))
            })
    };
    let build = match (app.verified_build_note(), place) {
        (Some(note), _) => Some((t.common_verified_build(), Tone::Patina, note)),
        (None, Place::Page) => unproven(),
        (None, Place::Card) => None,
    };
    let advisories = app
        .advisories_note()
        .filter(|_| place == Place::Page)
        .map(|note| (t.common_vulnerable_deps(), Tone::Warn, note));
    [build, advisories]
        .map(|mark| mark.map(|(label, tone, note)| hint(t, pill(t, label, tone), note, tooltip::Position::Bottom)))
}

fn partly_rust<'a>(t: I18n, app: &App) -> Element<'a, Message> {
    pill(
        t,
        t.common_partly_rust_pct(app.language(), app.meta.rust_percent),
        Tone::Rust,
    )
}

fn badge<'a>(t: I18n, label: impl text::IntoFragment<'a>, tone: Tone) -> Element<'a, Message> {
    text(label)
        .size(12)
        .font(t.semibold_font())
        .style(move |t: &Theme| text::Style {
            color: Some(style::tone(t, tone)),
        })
        .into()
}

fn verification_tone(v: Verification) -> Tone {
    match v {
        Verification::PackageManager | Verification::SourceCommit => Tone::Neutral,
        v if v.is_verified() => Tone::Patina,
        _ => Tone::Warn,
    }
}

fn fit<'a>(t: I18n, rel: Relation) -> Element<'a, Message> {
    let direct = rel == Relation::Direct;
    let meaning = t.relation_meaning(rel);
    let tag = row![
        container(Space::new())
            .width(7)
            .height(7)
            .style(style::relation_dot(direct)),
        text(t.relation(rel))
            .size(12.5)
            .font(t.medium_font())
            .style(move |t: &Theme| text::Style {
                color: Some(style::relation(t, direct)),
            }),
    ]
    .spacing(6)
    .align_y(Alignment::Center);
    hint(t, tag, meaning, tooltip::Position::Right)
}

fn monogram<'a>(name: &str, size: f32) -> Element<'a, Message> {
    let letter: String = name
        .chars()
        .find(|c| c.is_alphanumeric())
        .map(|c| c.to_uppercase().collect())
        .unwrap_or_default();
    container(text(letter).size(size * 0.46).font(style::SEMIBOLD))
        .width(size)
        .height(size)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .style(style::tile)
        .into()
}

fn group_title<'a>(t: I18n, s: &str) -> text::Text<'a> {
    text(s.to_string())
        .size(22)
        .font(t.semibold_font())
        .line_height(1.2)
        .style(|t: &Theme| text::Style {
            color: Some(style::heading(t)),
        })
}

fn caps<'a>(t: I18n, s: &str) -> text::Text<'a> {
    faint(t, t.uppercase(s)).size(12.5).font(t.semibold_font())
}

fn hairline<'a>() -> Element<'a, Message> {
    container(Space::new())
        .width(FILL)
        .height(1)
        .style(style::divider)
        .into()
}

fn soft_line<'a>() -> Element<'a, Message> {
    container(Space::new()).width(FILL).height(1).style(style::rule).into()
}

fn list<'a>(rows: Vec<Element<'a, Message>>, pad: impl Into<iced::Padding> + Copy) -> Element<'a, Message> {
    let mut col = column![];
    for (i, r) in rows.into_iter().enumerate() {
        if i > 0 {
            col = col.push(soft_line());
        }
        col = col.push(container(r).padding(pad).width(FILL));
    }
    container(col).padding([2, 10]).width(FILL).style(style::card).into()
}

fn decode(png: &[u8]) -> img::Handle {
    let rgba = image::load_from_memory(png).map(|i| i.to_rgba8()).unwrap_or_default();
    let (w, h) = rgba.dimensions();
    img::Handle::from_rgba(w, h, rgba.into_raw())
}

static LOGO: std::sync::LazyLock<img::Handle> =
    std::sync::LazyLock::new(|| decode(include_bytes!("../../assets/logo-256.png")));

// EXTERNAL: the Rust logo is from rust-lang/rust-artwork under CC-BY 4.0, which asks for credit and a note of changes: every pixel takes the tint.
fn rust_logo(tint: iced::Color) -> img::Handle {
    let mut rgba = image::load_from_memory(include_bytes!("../../assets/rust-logo.png"))
        .map(|i| i.to_rgba8())
        .unwrap_or_default();
    let [r, g, b, _] = tint.into_rgba8();
    for px in rgba.pixels_mut() {
        px.0 = [r, g, b, px.0[3]];
    }
    let (w, h) = rgba.dimensions();
    img::Handle::from_rgba(w, h, rgba.into_raw())
}

static RUST_LOGO: std::sync::LazyLock<img::Handle> = std::sync::LazyLock::new(|| rust_logo(style::ORANGE));

fn logo<'a, M>(size: f32) -> Element<'a, M> {
    img::Image::new(LOGO.clone()).width(size).height(size).into()
}

const RUST_ANYTHING: &str = "https://github.com/erkamyaman/rust-anything";
const CONTRIBUTING: &str = "https://github.com/rustyardorg/rustyard/blob/main/CONTRIBUTING.md";
const REPO: &str = "https://github.com/rustyardorg/rustyard";
// EXTERNAL: Discord invites can expire. This address forwards to the current one.
const DISCORD: &str = "https://rustyard.store/discord/";

fn star<'a>(t: I18n, label: impl text::IntoFragment<'a>, repository: &str) -> iced::widget::Button<'a, Message> {
    button(starred(label, 13.0, t.ui_font()))
        .padding([6, 14])
        .style(style::secondary)
        .on_press(Message::Url(repository.to_string()))
}

const FEATURED: [&str; 4] = rustyard_core::registry::FEATURED;

type ButtonStyle = fn(&Theme, button::Status) -> button::Style;

fn small<'a>(t: I18n, label: impl text::IntoFragment<'a>, style: ButtonStyle) -> iced::widget::Button<'a, Message> {
    button(
        text(label)
            .size(13)
            .font(t.medium_font())
            .align_x(Alignment::Center)
            .align_y(Alignment::Center),
    )
    .height(30)
    .padding([0, 12])
    .style(style)
}

fn panel<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(content)
        .padding([16, 18])
        .width(FILL)
        .style(style::card)
        .into()
}

fn empty<'a>(t: I18n, title: &'a str, body: &'a str, action: Option<(&'a str, Message)>) -> Element<'a, Message> {
    let mut c = column![
        text(title)
            .size(17)
            .font(t.semibold_font())
            .style(|t: &Theme| text::Style {
                color: Some(style::heading(t)),
            }),
        muted(t, body).size(14.5).align_x(Alignment::Center),
    ]
    .spacing(6)
    .max_width(460)
    .align_x(Alignment::Center);
    if let Some((label, msg)) = action {
        c = c.push(Space::new().height(12)).push(
            button(
                text(label)
                    .size(14)
                    .font(t.medium_font())
                    .height(FILL)
                    .align_y(Alignment::Center),
            )
            .height(38)
            .padding([0, 18])
            .style(style::primary)
            .on_press(msg),
        );
    }
    container(c)
        .width(FILL)
        .padding([48, 24])
        .center_x(FILL)
        .style(style::card)
        .into()
}

fn group<'a>(rows: Vec<Element<'a, Message>>) -> Element<'a, Message> {
    list(rows, [14, 8])
}

fn title<'a>(t: I18n, s: impl text::IntoFragment<'a>) -> text::Text<'a> {
    text(s).size(36).font(t.semibold_font()).line_height(1.1)
}

fn heading<'a>(
    t: I18n,
    title_: impl text::IntoFragment<'a>,
    subtitle: impl text::IntoFragment<'a>,
) -> Element<'a, Message> {
    column![title(t, title_), muted(t, subtitle).size(14.5)]
        .spacing(6)
        .into()
}

impl Rustyard {
    fn boot() -> (Self, Task<Message>) {
        let paths = Paths::detect().unwrap_or_else(|_| Paths::under(std::env::temp_dir().join("rustyard")));
        Self::boot_with_locale(paths, i18n::detect_system_locale())
    }

    #[cfg(test)]
    fn boot_in(paths: Paths) -> (Self, Task<Message>) {
        Self::boot_with_locale(paths, Locale::En)
    }

    fn boot_with_locale(paths: Paths, system_locale: Locale) -> (Self, Task<Message>) {
        let (mut config, notice) = Config::load_noting(&paths);
        if config.auto_update_pause_left().is_none() {
            config.auto_update_paused_until = None;
        }
        let host = Host::detect().unwrap_or_else(|| {
            let platform = rustyard_core::platform::Platform {
                os: Os::Linux,
                arch: rustyard_core::platform::Arch::X86_64,
            };
            Host::with_managers(platform, Vec::new())
        });
        let managers = host.clone();
        std::thread::spawn(move || {
            managers.managers();
        });
        let index = Arc::new(registry::load(&paths, &config.registry_url));
        let receipts = receipts::load_all(&paths);
        let pending = install::updates(&index, &receipts);
        let own = cfg!(windows).then(|| start_menu::own_state(&paths));
        let own = match own {
            Some(Own::Broken) if start_menu::add_own(&paths).is_ok() => Some(Own::Here),
            o => o,
        };
        let exe = self_update::this_program();
        if let Some(exe) = &exe {
            self_update::clean_up(exe);
        }
        let managed = exe.as_deref().and_then(self_update::managed_elsewhere);
        let installable = cfg!(windows)
            && exe
                .as_deref()
                .is_some_and(|e| !self_install::is_installed_copy(&paths, e))
            && managed.is_none();
        let place = WindowPlace::load(&paths);
        let mut state = Self::initial_state(paths, config, system_locale, host, index, receipts, place);
        state.installable = installable;
        state.start_menu = own;
        state.exe = exe;
        state.managed = managed;
        state.notice = notice.map(|n| (n, true));
        state.pending = pending;
        if !state.config.oxidize_seen {
            state.walk = Some(onboard::Walk::new());
        }
        let replaced = state.receipts.iter().any(|r| !r.replaces.is_empty());
        let paths = state.paths.clone();
        let tasks = Task::batch([
            if replaced || replace::behind(&state.paths) {
                work(move || drop(replace::sync(&paths)), |()| Message::Nothing).discard()
            } else {
                Task::none()
            },
            iced::system::theme().map(Message::SystemTheme),
            Task::done(Message::Recheck),
            Task::done(Message::Scan),
            state.load_icons(),
            place::restore(place).map(Message::NativeFrame),
        ]);
        (state, tasks)
    }

    fn initial_state(
        paths: Paths,
        config: Config,
        system_locale: Locale,
        host: Host,
        index: Arc<Index>,
        receipts: Vec<Receipt>,
        place: Option<WindowPlace>,
    ) -> Self {
        Rustyard {
            installable: false,
            start_menu: None,
            own_update: OwnUpdate::Idle,
            own_run: None,
            exe: None,
            managed: None,
            homebrew_offer: None,
            paths,
            pause_left: config.auto_update_pause_left(),
            config,
            host,
            index,
            receipts,
            page: Page::Discover,
            suggestions_hidden: false,
            detail: None,
            basket: BTreeSet::new(),
            language_menu: None,
            query: String::new(),
            searched: std::cell::RefCell::new(None),
            offered: std::cell::RefCell::new(None),
            browsed: std::cell::RefCell::new(None),
            installed_query: String::new(),
            history: None,
            storage: library::Storage::default(),
            category: None,
            section: String::new(),
            released_at: std::cell::Cell::new(0.0),
            list_offset: 0.0,
            system_dark: None,
            system_locale,
            busy: HashMap::new(),
            progress: HashMap::new(),
            plans: HashMap::new(),
            #[cfg(test)]
            local_manifest: None,
            dialog: None,
            waiting: VecDeque::new(),
            show_tech: false,
            notice: None,
            still_open: Vec::new(),
            syncing: false,
            auto_updated: false,
            sync_status: SyncStatus::Cached,
            found: None,
            present: Vec::new(),
            picked: BTreeSet::new(),
            path_status: None,
            path_check: library::PathCheck::Idle,
            icons: HashMap::new(),
            icon_loads: 0,
            pending: Vec::new(),
            shown: PAGE,
            width: place.map_or(chrome::SIZE, |p| p.normal_size).width,
            place,
            native_frame: false,
            run: None,
            runs: 0,
            now: std::time::Instant::now(),
            star_offer: None,
            frames: 0,
            walk: None,
            sort: Sort::Popular,
            desktop_only: false,
            need: Vec::new(),
            include_unknown: false,
            support: search::Support::Any,
            features_open: false,
            feature_find: String::new(),
            search_filters: SearchFilters::default(),
            categories_open: false,
            beyond_open: false,
            featured: 0,
            pack: None,
        }
    }

    fn subscription(&self) -> iced::Subscription<Message> {
        let moving = self.run.as_ref().is_some_and(|r| !r.hidden && r.moving())
            || self.frames < 2
            || self.walk.as_ref().is_some_and(|w| !w.settled());
        let ambient = !moving && self.walk.is_some();
        iced::Subscription::batch([
            iced::system::theme_changes().map(Message::SystemTheme),
            iced::window::resize_events().map(|(_, size)| Message::Resized(size.width)),
            iced::window::close_requests().map(|_| Message::Window(chrome::Op::Close)),
            if self.language_menu.is_some() && !self.modal() {
                iced::event::listen_with(|event, _, _| language_menu::shortcut(event))
            } else {
                iced::keyboard::listen().filter_map(shortcut)
            },
            iced::event::listen_with(mouse_shortcut),
            if self.features_an_app() && self.project_open() {
                iced::event::listen_with(project::dropped)
            } else {
                iced::Subscription::none()
            },
            if self.config.auto_update_paused_until.is_some() {
                iced::Subscription::run(auto_update_ticks)
            } else {
                iced::Subscription::none()
            },
            if moving {
                iced::window::frames().map(Message::Tick)
            } else if ambient {
                iced::Subscription::run(ambient_ticks)
            } else {
                iced::Subscription::none()
            },
            if self.features_an_app() {
                iced::Subscription::run(feature_ticks)
            } else {
                iced::Subscription::none()
            },
        ])
    }

    fn features_an_app(&self) -> bool {
        self.page == Page::Discover
            && self.detail.is_none()
            && self.query.trim().is_empty()
            && self.walk.is_none()
            && self.dialog.is_none()
            && self.run.as_ref().is_none_or(|r| r.hidden)
    }

    fn dark(&self) -> Option<bool> {
        match self.config.theme {
            ThemeChoice::System => self.system_dark,
            ThemeChoice::Dark => Some(true),
            ThemeChoice::Light => Some(false),
        }
    }

    fn theme(&self) -> Theme {
        style::theme(self.dark().unwrap_or(false))
    }

    // EXTERNAL: iced draws its own theme in the system's mode while this is `None`. The system reports its mode a few frames after the window opens.
    fn window_theme(&self) -> Option<Theme> {
        self.dark().map(style::theme)
    }

    fn load_icons(&mut self) -> Task<Message> {
        #[cfg(test)]
        flow_tests::preview::require_live("icon downloads");
        let mut apps: Vec<&App> = self.index.every_app().collect();
        apps.sort_by_key(|a| std::cmp::Reverse(a.meta.stars));
        let mut urls = Vec::new();
        for url in apps.into_iter().filter_map(|a| a.meta.icon.as_ref()) {
            if !self.icons.contains_key(url) {
                self.icons.insert(url.clone(), None);
                urls.push(url.clone());
            }
        }
        if urls.is_empty() {
            return Task::none();
        }
        self.icon_loads += 1;
        let paths = self.paths.clone();
        let (tx, rx) = iced::futures::channel::mpsc::unbounded();
        std::thread::spawn(move || {
            icons::load(&paths, &urls, |group| drop(tx.unbounded_send(Message::Icons(group))));
            let _ = tx.unbounded_send(Message::IconsLoaded);
        });
        Task::run(rx, |m| m)
    }

    fn load_missing_icons(&mut self) -> Task<Message> {
        if self.icon_loads == 0 {
            self.icons.retain(|_, logo| logo.is_some());
        }
        self.load_icons()
    }

    fn remove_unused_icons(&self) -> Task<Message> {
        let urls: Vec<String> = self.index.every_app().filter_map(|a| a.meta.icon.clone()).collect();
        let paths = self.paths.clone();
        work(move || icons::remove_unused(&paths, &urls), |()| Message::Nothing).discard()
    }

    fn framed<'a>(&self, id: &str, name: &str, size: f32) -> Element<'a, Message> {
        let radius = (size * 0.25).round();
        container(self.tile(id, name, size - 2.0))
            .padding(1)
            .style(style::frame(radius))
            .into()
    }

    fn tile<'a>(&self, id: &str, name: &str, size: f32) -> Element<'a, Message> {
        let logo = self.index.app(id).and_then(|a| a.meta.icon.as_ref());
        match logo.and_then(|url| self.icons.get(url)?.as_ref()) {
            Some(h) => img(h.clone())
                .width(size)
                .height(size)
                .border_radius(size * 0.18)
                .into(),
            None => monogram(name, size),
        }
    }

    fn page_width(&self) -> f32 {
        page_width(self.width)
    }

    fn receipt(&self, id: &str) -> Option<&Receipt> {
        self.receipts.iter().find(|r| r.id == id)
    }

    fn unmanaged(&self, id: &str) -> Option<&oxidize::Present> {
        let allowed = self.config.use_package_managers;
        self.present
            .iter()
            .find(|p| allowed && p.id == id && self.receipt(id).is_none())
    }

    fn locale(&self) -> Locale {
        self.config.language.resolve(self.system_locale)
    }

    fn t(&self) -> I18n {
        I18n::new(self.locale())
    }

    fn busy_label(&self, id: &str) -> Option<String> {
        let busy = self.busy.get(id)?;
        Some(progress_label_in(self.t(), busy, self.progress.get(id)))
    }

    fn updates(&self) -> &[install::Update] {
        &self.pending
    }

    fn refresh_updates(&mut self) {
        self.path_check = library::PathCheck::Idle;
        self.pending = install::updates(&self.index, &self.receipts);
    }

    fn visible_programs(&self) -> impl Iterator<Item = &Found> + Clone {
        self.found
            .iter()
            .flatten()
            .filter(|f| !self.config.hidden_programs.contains(&f.incumbent_id))
    }

    fn keep_visible_picks(&mut self) {
        self.picked = self
            .visible_programs()
            .flat_map(|f| &f.alternatives)
            .filter(|(id, ..)| self.picked.contains(id))
            .map(|(id, ..)| id.clone())
            .collect();
    }

    fn old_names(&self, id: &str) -> Vec<String> {
        let found = self.visible_programs().filter_map(|f| {
            let (_, rel, _) = f.alternatives.iter().find(|(a, ..)| a == id)?;
            Some((*rel, f.commands.as_slice()))
        });
        replace::names(found)
    }

    fn standing(&self, id: &str) -> (Relation, Option<String>) {
        let listing = self.visible_programs().filter_map(|f| {
            let (_, rel, note) = f.alternatives.iter().find(|(a, ..)| a == id)?;
            Some((f, *rel, note.as_deref()))
        });
        let (rel, old) = stands_in(listing.collect());
        (rel, old.iter().find_map(|(.., note)| note.map(str::to_string)))
    }

    fn takeover_row(&self, id: &str, name: &str, installed: bool) -> takeover::Row {
        let (rel, note) = self.standing(id);
        takeover::Row::new(id, name, self.old_names(id), rel, note, installed)
    }

    fn oxidize_label(&self) -> &'static str {
        self.t().oxidize_label(self.host.platform.os)
    }

    fn replaceable(&self, app: &App) -> bool {
        !self.old_names(app.id()).is_empty()
            && self
                .receipt(app.id())
                .is_none_or(|r| r.replaces.is_empty() && replace::can_take_over(r, app))
    }

    fn own_release(&self) -> Option<&self_update::Release> {
        let latest = self_update::available(&self.index, VERSION).filter(|_| self.own_update != OwnUpdate::Done)?;
        if self.by_homebrew() {
            self.homebrew_offer.as_ref()
        } else {
            Some(latest)
        }
    }

    fn by_homebrew(&self) -> bool {
        self.own_managed()
            .and_then(self_update::Managed::homebrew_package)
            .is_some()
    }

    fn own_managed(&self) -> Option<&self_update::Managed> {
        self.managed.as_ref()
    }

    fn star_ask(&self) -> Option<Element<'_, Message>> {
        let name = self.star_offer.as_deref()?;
        let t = self.t();
        Some(panel(
            row![
                muted(t, t.star_ask_body(name)).size(13).width(FILL),
                button(t.text(t.common_not_now()).size(13))
                    .padding([6, 14])
                    .style(style::secondary)
                    .on_press(Message::SkipStar),
                button(starred(t.common_star_rustyard(), 13.0, t.semibold_font()))
                    .padding([6, 14])
                    .style(style::primary)
                    .on_press(Message::StarRustyard),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        ))
    }

    fn body(&self) -> (Element<'_, Message>, bool) {
        let content = match &self.detail {
            Some(id) => self.detail_view(id),
            None => match self.page {
                Page::Discover => self.discover(),
                Page::Browse => self.browse(),
                Page::Language => self.language_view(),
                Page::Apps => self.installed(),
                Page::Basket => self.basket_view(),
                Page::Oxidize => self.oxidize_view(),
                Page::Settings => self.settings(),
                Page::Port => self.port_view(),
            },
        };
        let content = match self.star_ask() {
            Some(ask) => column![ask, content].spacing(16).into(),
            None => content,
        };
        let bar = self.oxidize_bar();
        let bar_shown = bar.is_some();
        let page = container(container(content).width(FILL).max_width(PAGE_WIDTH))
            .padding(iced::Padding {
                top: 12.0,
                right: PAGE_MARGIN,
                bottom: 64.0,
                left: PAGE_MARGIN,
            })
            .center_x(FILL);
        let main = smooth::smooth(scrolled(page).id(iced::widget::Id::new(PAGE_SCROLL)).height(FILL))
            .released_at(&self.released_at);
        let divider = container(Space::new()).width(1).height(FILL).style(style::divider);
        let strip = container(chrome::strip(true));
        (
            row![
                self.sidebar(),
                divider,
                column![column![strip, self.back_bar()], main, bar]
            ]
            .into(),
            bar_shown,
        )
    }

    fn toasts(&self) -> Vec<Element<'_, Message>> {
        let t = self.t();
        let said = self.notice.iter().map(|(msg, error)| {
            let words = t.text(msg.as_str()).size(13.5).wrapping(text::Wrapping::WordOrGlyph);
            toast(words, *error, Message::Dismiss)
        });
        let open = self.still_open.iter().take(MOST_RESTART_CARDS).map(|s| {
            let StillRunning { id, name, old, new, .. } = &s.app;
            let words = if s.app.admin {
                t.actions_still_open_admin(name, old, new)
            } else {
                t.actions_still_open(name, old, new)
            };
            let label = if s.closing {
                t.actions_restarting().into()
            } else {
                t.actions_restart_app(name)
            };
            let restart = button(text(label).size(13).font(t.semibold_font()))
                .padding([7, 14])
                .style(style::toast_button)
                .on_press_maybe((!s.closing).then(|| Message::RestartApp(id.clone())));
            toast(
                column![t.text(words).size(13.5), restart].spacing(10),
                false,
                Message::LeaveOpen(id.clone()),
            )
        });
        said.chain(open).collect()
    }

    fn view(&self) -> Element<'_, Message> {
        let (base, bar_shown) = match &self.walk {
            Some(walk) => (opaque(self.walk_view(walk)), false),
            None => self.body(),
        };
        let mut layers = stack![base].width(FILL).height(FILL);
        if let Some(menu) = &self.language_menu {
            layers = layers.push(menu.view(self.t(), self.config.language));
        }
        let toasts = self.toasts();
        if !toasts.is_empty() {
            let toast = Column::with_children(toasts).spacing(10).align_x(Alignment::End);
            let toast = container(toast)
                .width(FILL)
                .height(FILL)
                .align_x(Alignment::End)
                .align_y(Alignment::End)
                .padding(iced::Padding {
                    top: 24.0,
                    right: 28.0,
                    bottom: if bar_shown { 88.0 } else { 24.0 },
                    left: 24.0,
                });
            layers = layers.push(toast);
        }
        let modal = match (&self.dialog, &self.run) {
            (Some(d), _) => Some(self.dialog_view(d)),
            (None, Some(r)) if !r.hidden => Some(self.run_view(r)),
            _ => None,
        };
        if let Some(modal) = modal {
            if matches!(self.dialog, Some(Dialog::Shortcuts)) {
                layers = layers.push(Element::new(shortcuts::BlockInput));
            }
            let dialog = container(modal).padding(24).max_width(580).style(style::panel);
            #[cfg(test)]
            let dialog = dialog.id(visual::DIALOG);
            layers = layers.push(opaque(
                container(dialog)
                    .width(FILL)
                    .height(FILL)
                    .align_x(Alignment::Center)
                    .align_y(Alignment::Center)
                    .style(style::backdrop),
            ));
        }
        if self.native_frame {
            layers.into()
        } else {
            chrome::frame(layers.into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opened() -> Rustyard {
        let dir = std::env::temp_dir().join(format!("rustyard-gui-test-{}", std::process::id()));
        Rustyard::boot_in(Paths::under(dir)).0
    }

    #[test]
    fn oxidize_opens_on_first_start_and_stays_closed_once_skipped() {
        let dir = std::env::temp_dir().join(format!("rustyard-gui-oxidize-test-{}", std::process::id()));
        let mut app = Rustyard::boot_in(Paths::under(dir)).0;
        app.config.oxidize_seen = false;
        let _ = app.update(Message::Onboard(onboard::Act::Open));
        assert!(app.walk.is_some());
        let _ = app.update(Message::Onboard(onboard::Act::Start));
        assert_eq!(app.walk.as_ref().map(|w| w.stage), Some(onboard::Stage::Scan));
        let _ = app.view();
        let _ = app.update(Message::Onboard(onboard::Act::Skip));
        assert!(app.walk.is_none());
        assert!(app.config.oxidize_seen);
        assert!(
            Config::load(&app.paths).oxidize_seen,
            "saved, so it does not open again"
        );
    }

    #[test]
    fn a_category_opens_its_page_and_browse_shows_them_all() {
        let mut app = opened();
        app.query = "grep".into();
        let _ = app.update(Message::Category(Some("terminal".into())));
        assert_eq!(app.page, Page::Browse);
        assert!(app.query.is_empty(), "a category page is not a search");
        assert_eq!(app.category.as_deref(), Some("terminal"));
        let _ = app.update(Message::Nav(Page::Browse));
        assert!(app.category.is_none());
    }

    #[test]
    fn only_an_uncovered_discover_page_changes_the_featured_app() {
        let mut app = opened();
        app.walk = None;
        assert!(app.features_an_app());
        app.dialog = Some(Dialog::Uninstall(Box::new(receipt("bat"))));
        assert!(!app.features_an_app());
        app.dialog = None;
        let _ = app.update(Message::Query("grep".into()));
        assert!(!app.features_an_app());
        let _ = app.update(Message::Nav(Page::Settings));
        assert!(!app.features_an_app());
        let _ = app.update(Message::Nav(Page::Discover));
        assert!(app.features_an_app());
        let id = app.index.apps[0].id().to_string();
        let _ = app.update(Message::Open(id));
        assert!(!app.features_an_app());
    }

    #[test]
    fn going_back_returns_to_the_place_the_list_was_left() {
        let mut app = opened();
        app.walk = None;
        let ids: Vec<String> = app.index.apps.iter().take(2).map(|a| a.id().to_string()).collect();
        app.released_at.set(1234.0);
        let _ = app.update(Message::Open(ids[0].clone()));
        app.released_at.set(50.0);
        let _ = app.update(Message::Open(ids[1].clone()));
        assert_eq!(app.list_offset, 1234.0);
        assert_eq!(app.update(Message::Back).units(), 1);
    }

    #[test]
    fn a_search_starts_at_the_top_of_the_results() {
        let mut app = opened();
        assert_eq!(app.update(Message::Query("grep".into())).units(), 1);
        let _ = app.update(Message::Nav(Page::Browse));
        assert_eq!(app.update(Message::ToggleCategories).units(), 1);
    }

    #[test]
    fn the_featured_app_moves_on_and_wraps_around() {
        let mut app = opened();
        let n = app.featured_apps().len();
        if n == 0 {
            return;
        }
        for _ in 0..n {
            let _ = app.update(Message::Feature(None));
        }
        assert_eq!(app.featured, 0);
        let _ = app.update(Message::Feature(Some(n + 1)));
        assert_eq!(app.featured, 1 % n);
        assert_eq!(app.update(Message::Feature(None)).units(), 0);
    }

    #[test]
    fn star_buttons_show_how_many_starred_already() {
        assert_eq!(star_label("Star", 71_234), "Star · 71.2k");
        assert_eq!(star_label("Star", 136_000), "Star · 136k");
        assert_eq!(star_label("Star", 512), "Star · 512");
        assert_eq!(star_label("Star", 0), "Star");
    }

    #[test]
    fn looks_for_updates_again_while_open() {
        let mut app = opened();
        let task = app.update(Message::Recheck);
        assert!(app.syncing);
        assert_eq!(task.units(), 2, "this check and the wait for the next one");
        let task = app.update(Message::Recheck);
        assert_eq!(task.units(), 1, "only the wait for the next one");
    }

    #[test]
    fn an_hourly_check_without_news_does_not_repeat_automatic_updates() {
        let mut app = opened();
        let _ = app.update(Message::Synced(Ok(None)));
        assert!(app.auto_updated);
        let _ = app.update(Message::Recheck);
        assert!(app.auto_updated);
        let _ = app.update(Message::Synced(Ok(None)));
        let _ = app.update(Message::Sync);
        assert!(!app.auto_updated);
    }

    #[test]
    fn a_homebrew_copy_is_offered_only_what_homebrew_has() {
        let mut app = opened();
        app.managed = self_update::managed_elsewhere(std::path::Path::new("/home/a/.cargo/bin/rustyard"));
        app.managed.as_mut().unwrap().package = Some((Manager::HomebrewCask, "rustyardorg/tap/rustyard"));
        let release = |v: &str| self_update::Release {
            version: v.into(),
            assets: Vec::new(),
        };
        Arc::make_mut(&mut app.index).rustyard = Some(release("v999.0.2"));
        assert!(app.own_release().is_none(), "nothing until Homebrew is asked");
        let _ = app.update(Message::HomebrewOffer(Some(release("999.0.1"))));
        assert_eq!(app.own_release().unwrap().version, "999.0.1");
        let _ = app.update(Message::HomebrewOffer(None));
        assert!(app.own_release().is_none());
    }

    #[test]
    fn a_release_published_while_open_is_offered() {
        let mut app = opened();
        Arc::make_mut(&mut app.index).rustyard = None;
        assert!(app.own_release().is_none());
        let mut index = (*app.index).clone();
        index.rustyard = Some(self_update::Release {
            version: "v999.0.0".into(),
            assets: Vec::new(),
        });
        let _ = app.update(Message::Synced(Ok(Some(index))));
        assert_eq!(app.own_release().unwrap().version, "v999.0.0");
    }

    fn receipt(id: &str) -> Receipt {
        Receipt {
            id: id.into(),
            name: id.into(),
            version: "1".into(),
            method: Method::Managed {
                format: rustyard_core::assets::Format::Zip,
            },
            source: String::new(),
            verification: Verification::Unverified,
            installed_at: 0,
            files: Vec::new(),
            executables: Vec::new(),
            launch: None,
            gui: false,
            replaces: Vec::new(),
            copies: Default::default(),
            sha256: None,
        }
    }

    fn installed(id: &str) -> Message {
        Message::Done {
            run: 0,
            update: false,
            installs: vec![(id.into(), Ok(receipt(id)))],
            notes: Vec::new(),
            still_open: Vec::new(),
        }
    }

    #[test]
    fn asks_for_a_star_once_after_the_first_new_app() {
        let mut app = opened();
        app.config.star_asked = false;
        app.receipts = vec![receipt("bat")];
        let _ = app.update(installed("bat"));
        assert!(app.star_offer.is_none(), "an update is not a first install");

        let _ = app.update(installed("ripgrep"));
        assert_eq!(app.star_offer.as_deref(), Some("ripgrep"));
        let _ = app.update(Message::SkipStar);
        assert!(app.star_offer.is_none() && app.config.star_asked);
        assert!(Config::load(&app.paths).star_asked);

        let _ = app.update(installed("fd"));
        assert!(app.star_offer.is_none());
    }

    #[test]
    fn a_new_index_keeps_an_open_app_page_filled_in() {
        let mut app = opened();
        let id = app.index.apps[0].id().to_string();
        let _ = app.update(Message::Open(id.clone()));
        let _ = app.update(Message::Planned(id, Err("old".into())));
        app.icons.clear();
        let before = app.load_icons().units();
        app.icons.clear();
        let index = (*app.index).clone();
        let task = app.update(Message::Synced(Ok(Some(index))));
        assert_eq!(
            task.units(),
            before + 3,
            "logos, their cleanup, a new plan for the open page and a new scan"
        );
    }

    fn press(c: &str, modifiers: iced::keyboard::Modifiers) -> iced::keyboard::Event {
        use iced::keyboard::{Event, Key, Location, key::Code, key::Physical};
        Event::KeyPressed {
            key: Key::Character(c.into()),
            modified_key: Key::Character(c.into()),
            physical_key: Physical::Code(Code::Slash),
            location: Location::Standard,
            modifiers,
            text: None,
            repeat: false,
        }
    }

    #[test]
    fn slash_and_command_f_go_to_the_search_field() {
        use iced::keyboard::Modifiers;
        assert!(matches!(
            shortcut(press("/", Modifiers::empty())),
            Some(Message::FocusSearch)
        ));
        assert!(matches!(
            shortcut(press("f", Modifiers::COMMAND)),
            Some(Message::FocusSearch)
        ));
        assert!(matches!(
            shortcut(press("k", Modifiers::COMMAND)),
            Some(Message::FocusSearch)
        ));
        assert!(shortcut(press("f", Modifiers::empty())).is_none());
    }

    #[test]
    fn search_filters_combine_and_clear_without_losing_the_query() {
        let mut app = opened();
        let mut candidate = app.index.apps[0].clone();
        let os = app.host.platform.os;
        candidate.meta.platforms.clear();
        candidate.manifest.gui = false;
        let _ = app.update(Message::Query("editor".into()));
        assert!(app.matches_search_filters(&candidate));
        let _ = app.update(Message::More);
        let _ = app.update(Message::FilterSearch(SearchFilters {
            desktop: true,
            current_os: true,
        }));
        assert_eq!(app.shown, PAGE);
        candidate.manifest.gui = true;
        assert!(!app.matches_search_filters(&candidate));
        let id = candidate.id().to_owned();
        app.plans.insert(id.clone(), Err("no package".into()));
        assert!(!app.matches_search_filters(&candidate));
        let plan = Plan {
            id: id.clone(),
            name: candidate.manifest.name.clone(),
            version: "1".into(),
            action: Action::Package {
                manager: Manager::Cargo,
                package: id.clone(),
                job: install::PackageJob::Install,
            },
            verification: Verification::PackageManager,
            notes: vec![],
            elevated: false,
        };
        app.plans.insert(id.clone(), Ok(plan));
        assert!(app.matches_search_filters(&candidate));
        app.plans.remove(&id);
        candidate.meta.platforms.push(os);
        assert!(app.matches_search_filters(&candidate));
        candidate.manifest.gui = false;
        assert!(!app.matches_search_filters(&candidate));
        let _ = app.update(Message::FilterSearch(SearchFilters::default()));
        assert!(app.matches_search_filters(&candidate));
        assert_eq!(app.query, "editor");
    }

    #[test]
    fn installed_narrows_to_the_names_typed() {
        let mut app = opened();
        app.receipts = vec![receipt("zed"), receipt("ripgrep"), receipt("bat")];
        let names = |app: &Rustyard| app.installed_shown().iter().map(|r| r.id.clone()).collect::<Vec<_>>();
        assert_eq!(names(&app), ["bat", "ripgrep", "zed"]);
        let _ = app.update(Message::FilterInstalled("RIP".into()));
        assert_eq!(names(&app), ["ripgrep"]);
    }

    #[test]
    fn discover_lists_one_category_when_one_is_picked() {
        let mut app = opened();
        let index = app.index.clone();
        let Some(category) = index.apps.iter().find_map(|a| a.manifest.category.clone()) else {
            return;
        };
        let _ = app.update(Message::More);
        let _ = app.update(Message::Category(Some(category.clone())));
        assert_eq!(app.shown, PAGE, "a new list starts at its first page");
        let listed: Vec<&App> = index.apps.iter().filter(|a| app.in_category(a)).collect();
        assert!(!listed.is_empty());
        assert!(
            listed
                .iter()
                .all(|a| a.manifest.category.as_deref() == Some(category.as_str()))
        );
        let _ = app.update(Message::Category(None));
        assert!(index.apps.iter().all(|a| app.in_category(a)));
    }

    #[test]
    fn a_card_shows_the_last_bytes_of_a_download_that_waits() {
        let sent = std::cell::RefCell::new(Vec::new());
        let mut card = throttled("eza", |m| {
            if let Message::Progress(id, p) = m {
                sent.borrow_mut().push((id, progress_label("Updating…", Some(&p))));
            }
        });
        for done in [1_000_000, 1_500_000, 2_000_000] {
            card(Progress::Download { done, total: 2_000_000 });
        }
        let labels: Vec<_> = sent.borrow().iter().map(|(_, l)| l.clone()).collect();
        assert_eq!(labels, ["Downloading 1.0 / 2.0 MB", "Downloaded"]);
        assert!(sent.borrow().iter().all(|(id, _)| id == "eza"));
    }

    #[test]
    fn a_card_shows_how_far_a_package_manager_is() {
        let said = |fraction| {
            Progress::Output(Output {
                fraction,
                ..Output::default()
            })
        };
        assert_eq!(progress_label("Updating…", Some(&said(Some(0.45)))), "Updating 45%");
        assert_eq!(progress_label("Updating…", Some(&said(None))), "Updating…");
    }

    #[test]
    fn every_page_can_be_drawn() {
        let mut app = opened();
        let first = app.index.apps[0].id().to_string();
        app.found = Some(vec![Found {
            incumbent_id: "grep".into(),
            incumbent: "grep".into(),
            path: "/usr/bin/grep".into(),
            commands: vec!["grep".into()],
            alternatives: vec![(first.clone(), Relation::Direct, Some("A note.".into()))],
            partial: Vec::new(),
        }]);
        app.picked.insert(first);
        app.width = 640.0;
        for page in [
            Page::Discover,
            Page::Browse,
            Page::Language,
            Page::Apps,
            Page::Oxidize,
            Page::Settings,
            Page::Port,
        ] {
            let _ = app.update(Message::Nav(page));
            let _ = app.view();
        }
        assert!(app.oxidize_bar().is_none(), "the bar belongs to Oxidize");
        let _ = app.update(Message::Nav(Page::Oxidize));
        assert!(app.oxidize_bar().is_some());
        let id = app.index.apps[0].id().to_string();
        let _ = app.update(Message::Open(id));
        let _ = app.view();
        app.notice = Some(("Installed.".into(), false));
        let _ = app.view();
    }

    fn replacing_two(menu: &[&str]) -> (Rustyard, String) {
        let mut app = opened();
        let os = app.host.platform.os;
        let runs = |a: &&App| a.manifest.kind == Kind::Application && a.supports(os);
        let id = app.index.apps.iter().find(runs).unwrap().id().to_string();
        let found = |name: &str, commands: &[&str], rel, note: Option<&str>| Found {
            incumbent_id: name.into(),
            incumbent: name.into(),
            path: format!("/usr/bin/{name}"),
            commands: commands.iter().map(|c| c.to_string()).collect(),
            alternatives: vec![(id.clone(), rel, note.map(str::to_string))],
            partial: Vec::new(),
        };
        app.found = Some(vec![
            found("UniGetUI", menu, Relation::Direct, None),
            found("winget", &["winget"], Relation::Partial, Some("Only installs.")),
        ]);
        (app, id)
    }

    #[test]
    fn a_program_without_a_command_does_not_make_the_label_direct() {
        let (app, id) = replacing_two(&[]);
        assert_eq!(app.old_names(&id), ["winget"]);
        assert_eq!(app.standing(&id), (Relation::Partial, Some("Only installs.".into())));
        assert_eq!(app.takeover_row(&id, "x", false).recommended, Choice::Alongside);
        let rows = app.swap_rows();
        assert_eq!(rows.len(), 1);
        let (old, _, rel, caveat) = &rows[0];
        assert_eq!((old.as_str(), *rel, *caveat), ("winget", Relation::Partial, true));
        assert!(app.replace_all(&rows).is_empty());
    }

    #[test]
    fn direct_programs_with_commands_decide_the_label() {
        let (app, id) = replacing_two(&["unigetui"]);
        assert_eq!(app.old_names(&id), ["unigetui"]);
        assert_eq!(app.standing(&id), (Relation::Direct, None));
        assert_eq!(app.takeover_row(&id, "x", false).recommended, Choice::Redirect);
        let rows = app.swap_rows();
        let (old, _, rel, caveat) = &rows[0];
        assert_eq!((old.as_str(), *rel, *caveat), ("UniGetUI", Relation::Direct, false));
        assert_eq!(app.replace_all(&rows), [id]);
    }

    #[test]
    fn programs_without_commands_are_still_named_direct_first() {
        let (mut app, id) = replacing_two(&[]);
        app.found.as_mut().unwrap()[1].commands.clear();
        assert!(app.old_names(&id).is_empty());
        let rows = app.swap_rows();
        let (old, _, rel, caveat) = &rows[0];
        assert_eq!((old.as_str(), *rel, *caveat), ("UniGetUI", Relation::Direct, false));
        assert!(app.replace_all(&rows).is_empty(), "there is no name to take over");
        app.found.as_mut().unwrap().remove(0);
        assert_eq!(app.swap_rows()[0].2, Relation::Partial);
    }

    #[test]
    fn a_row_covers_only_the_programs_its_app_was_suggested_for() {
        let mut app = opened();
        let os = app.host.platform.os;
        let runs = |a: &&App| a.manifest.kind == Kind::Application && a.supports(os);
        let mut ids = app.index.apps.iter().filter(runs).map(|a| a.id().to_string());
        let (first, second) = (ids.next().unwrap(), ids.next().unwrap());
        drop(ids);
        let found = |name: &str, alternatives: &[(&String, Relation)]| Found {
            incumbent_id: name.into(),
            incumbent: name.into(),
            path: format!("/usr/bin/{name}"),
            commands: vec![name.into()],
            alternatives: alternatives
                .iter()
                .map(|(id, rel)| (id.to_string(), *rel, None))
                .collect(),
            partial: Vec::new(),
        };
        app.found = Some(vec![
            found("grep", &[(&first, Relation::Direct), (&second, Relation::Direct)]),
            found("winget", &[(&second, Relation::Partial)]),
        ]);
        let rows = app.swap_rows();
        let seen: Vec<_> = rows
            .iter()
            .map(|(old, a, rel, _)| (old.as_str(), a.id(), *rel))
            .collect();
        assert_eq!(
            seen,
            [
                ("grep", first.as_str(), Relation::Direct),
                ("winget", second.as_str(), Relation::Partial),
            ]
        );
        assert_eq!(app.replace_all(&rows), [first]);
    }

    #[test]
    fn replace_all_does_not_take_over_a_program_it_only_partly_replaces() {
        let mut app = opened();
        let os = app.host.platform.os;
        let runs = |a: &&App| a.manifest.kind == Kind::Application && a.supports(os);
        let mut ids = app.index.apps.iter().filter(runs).map(|a| a.id().to_string());
        let (first, second) = (ids.next().unwrap(), ids.next().unwrap());
        drop(ids);
        let found = |name: &str, commands: &[&str], alternatives: &[(&String, Relation)]| Found {
            incumbent_id: name.into(),
            incumbent: name.into(),
            path: format!("/usr/bin/{name}"),
            commands: commands.iter().map(|c| c.to_string()).collect(),
            alternatives: alternatives
                .iter()
                .map(|(id, rel)| (id.to_string(), *rel, None))
                .collect(),
            partial: Vec::new(),
        };
        app.found = Some(vec![
            found("UniGetUI", &[], &[(&second, Relation::Direct)]),
            found(
                "winget",
                &["winget"],
                &[(&first, Relation::Direct), (&second, Relation::Partial)],
            ),
        ]);
        let rows = app.swap_rows();
        let (old, a, rel, _) = &rows[0];
        assert_eq!(
            (old.as_str(), a.id(), *rel),
            ("UniGetUI", second.as_str(), Relation::Direct)
        );
        assert_eq!(app.old_names(&second), ["winget"]);
        assert_eq!(app.replace_all(&rows), [first]);
    }

    #[test]
    fn logos_are_loaded_once_per_url() {
        let mut app = opened();
        let urls: std::collections::HashSet<_> = app.index.every_app().filter_map(|a| a.meta.icon.clone()).collect();
        assert_eq!(app.icons.len(), urls.len());
        app.icons.clear();
        assert_eq!(app.load_icons().units(), 1);
        assert_eq!(app.icons.len(), urls.len(), "one entry for each distinct logo");
        assert_eq!(app.load_icons().units(), 0);
    }

    #[test]
    fn a_logo_missed_while_offline_is_asked_for_after_the_next_check() {
        let mut app = opened();
        app.auto_updated = true;
        assert_eq!(app.update(Message::Synced(Ok(None))).units(), 0, "still loading");
        let _ = app.update(Message::IconsLoaded);
        assert_eq!(app.update(Message::Synced(Err("offline".into()))).units(), 0);
        assert_eq!(app.update(Message::Synced(Ok(None))).units(), 1);
        for logo in app.icons.values_mut() {
            *logo = Some(LOGO.clone());
        }
        let _ = app.update(Message::IconsLoaded);
        assert_eq!(app.update(Message::Synced(Ok(None))).units(), 0, "all are here");
    }

    #[test]
    fn a_failed_automatic_update_plan_is_shown() {
        let mut app = opened();
        let _ = app.update(Message::AutoPlans(
            Vec::new(),
            vec![Err("Foo: the release was pulled".into())],
        ));
        let (msg, error) = app.notice.clone().expect("a notice about the failed update");
        assert!(msg.contains("Foo: the release was pulled"), "{msg}");
        assert!(error);
    }

    #[test]
    fn a_pulled_app_is_refused_with_its_date_as_the_window_writes_it() {
        let mut app = opened();
        let id = app.index.apps[0].id().to_string();
        Arc::make_mut(&mut app.index)
            .blocked
            .push(rustyard_core::policy::Block {
                app: id.clone(),
                versions: Vec::new(),
                sha256: Vec::new(),
                reason: "Compromised.".into(),
                date: "2026-12-17".into(),
            });
        let error = app.planner()(app.index.app(&id).unwrap()).unwrap_err();
        assert!(
            error.ends_with("was pulled from Rustyard on Dec 17, 2026: Compromised."),
            "{error}"
        );
    }

    #[test]
    fn a_failed_plan_notice_has_no_double_period() {
        let msg =
            auto_update_notice(&["Foo: Foo was installed with Homebrew, which is not available on this computer."]);
        assert!(!msg.contains(".."), "{msg}");
    }

    #[test]
    fn no_plans_no_notice() {
        let mut app = opened();
        let _ = app.update(Message::AutoPlans(Vec::new(), vec![]));
        assert!(app.notice.is_none());
    }

    fn auto_update_notice(errs: &[&str]) -> String {
        let mut app = opened();
        let _ = app.update(Message::AutoPlans(
            Vec::new(),
            errs.iter().map(|e| Err(e.to_string())).collect(),
        ));
        app.notice.clone().expect("notice").0
    }

    #[test]
    fn a_pulled_reason_keeps_its_own_ending() {
        for reason in [
            "Compromised.\n",
            "Do not install this!",
            "Is this malware? Yes.",
            "Why was this listed?",
        ] {
            let e = format!("Foo: Foo v1.4.0 was pulled from Rustyard on 2026-12-17: {reason}");
            let msg = auto_update_notice(&[&e]);
            assert!(
                !msg.contains('\n') && !msg.contains("!.") && !msg.contains("?.") && !msg.ends_with(".."),
                "{msg:?}"
            );
            assert!(msg.ends_with(['.', '!', '?']), "{msg:?}");
        }
    }

    #[test]
    fn dots_inside_an_error_are_kept() {
        let msg = auto_update_notice(&["Foo: Foo 1.2.3 failed: see https://example.com/a.b."]);
        assert!(msg.contains("Foo 1.2.3 failed: see https://example.com/a.b"), "{msg}");
    }

    #[test]
    fn every_page_renders_in_all_supported_locales() {
        let mut app = opened();
        let first = app.index.apps[0].id().to_string();
        app.found = Some(vec![Found {
            incumbent_id: "grep".into(),
            incumbent: "grep".into(),
            path: "/usr/bin/grep".into(),
            commands: vec!["grep".into()],
            alternatives: vec![(first.clone(), Relation::Direct, Some("A note.".into()))],
            partial: Vec::new(),
        }]);
        app.picked.insert(first.clone());
        for locale in Locale::ALL {
            app.system_locale = locale;
            app.config.language = LanguageChoice::System;
            app.walk = None;
            for page in [
                Page::Discover,
                Page::Browse,
                Page::Apps,
                Page::Oxidize,
                Page::Settings,
                Page::Port,
            ] {
                let _ = app.update(Message::Nav(page));
                let _ = app.view();
            }
            let _ = app.update(Message::Open(first.clone()));
            let _ = app.view();
            app.detail = None;
            app.walk = Some(onboard::Walk::new());
            let _ = app.view();
        }
    }
}

#[cfg(test)]
mod flow_tests;
#[cfg(test)]
mod notice_tests;
