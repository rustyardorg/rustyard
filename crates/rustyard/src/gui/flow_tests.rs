mod basket_tests;
pub(super) mod preview;

use super::*;
use rustyard_core::assets::Format;
use rustyard_core::install::Check;

struct Home(PathBuf);

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn opened(name: &str) -> (Home, Rustyard) {
    let dir = std::env::temp_dir().join(format!("rustyard-gui-flow-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let paths = Paths {
        isolated: true,
        ..Paths::under(dir.clone())
    };
    let mut app = Rustyard::boot_in(paths).0;
    app.walk = None;
    (Home(dir), app)
}

#[test]
fn sidebar_links_fit_on_one_line_in_every_language() {
    let (_home, mut app) = opened("sidebar-links");
    let renderer = visual::software_renderer();
    for language in LanguageChoice::ALL {
        app.config.language = language;
        let t = app.t();
        let (panel, labels) = visual::lay_out(app.sidebar(), chrome::MIN_SIZE, &renderer);
        for label in [t.common_discord(), t.common_star()] {
            let (_, shown) = labels
                .iter()
                .find(|(text, _)| text == label)
                .unwrap_or_else(|| panic!("missing {label} in {language:?}"));
            let text = t.text(label).size(sidebar::FOOTER_LINK_SIZE);
            let (full, _) = visual::lay_out::<Message>(text.into(), iced::Size::INFINITE, &renderer);
            assert_eq!(shown.size(), full.size(), "{label} in {language:?}");
            assert!(shown.is_within(&panel.bounds()), "{label} in {language:?}");
        }
    }
}

#[cfg(windows)]
#[test]
fn launch_blocks_reach_the_right_row_and_the_update_notice_in_the_active_language() {
    use rustyard_core::LaunchTarget;
    let (_home, mut app) = opened("launch-block");
    let blocked = |target: LaunchTarget, code| target.failed(&std::io::Error::from_raw_os_error(code));
    let name = "Кит β Setup.exe";
    for (language, installer, policy, signature) in [
        (
            LanguageChoice::En,
            "the installer",
            "application control policy",
            "digital signature",
        ),
        (
            LanguageChoice::Ru,
            "установщик",
            "Политика контроля приложений",
            "цифровую подпись",
        ),
    ] {
        app.config.language = language;
        let t = app.t();
        let error = blocked(LaunchTarget::Installer(name.into()), 4551);
        let result = Err(error);
        let step = actions::install_step(t, app.index.app("bat").unwrap(), &result);
        let Step::Failed(reason) = &step else { panic!() };
        for word in [installer, name, policy, "4551", "Smart App Control"] {
            assert_eq!(reason.matches(word).count(), 1, "{reason}");
        }
        let apps = [("ripgrep".into(), "ripgrep".into()), ("bat".into(), "bat".into())];
        app.run = Some(Run::new(1, false, false, &apps));
        let _ = app.update(Message::Step(1, 0, Step::Done(None)));
        let _ = app.update(Message::Step(1, 1, step.clone()));
        let rows = &app.run.as_ref().unwrap().rows;
        assert_eq!(rows[0].step, Step::Done(None));
        assert_eq!(rows[1].step, step);
        let _ = app.update(Message::HideRun);
        let _ = app.update(Message::Done {
            run: 1,
            update: false,
            installs: vec![("ripgrep".into(), Ok(receipt("ripgrep", &[]))), ("bat".into(), result)],
            notes: vec![],
            still_open: vec![],
        });
        let notice = &app.notice.take().unwrap().0;
        assert!(notice.ends_with(&format!("bat: {reason}")), "{notice}");
        assert_eq!(notice.matches("4551").count(), 1);

        app.own_update = OwnUpdate::Running;
        app.own_run = Some(own::OwnRun::new_in(t));
        let _ = app.update(Message::SelfUpdated(Err(blocked(LaunchTarget::Update, 577))));
        assert_eq!(app.own_update, OwnUpdate::Idle);
        let (message, true) = app.notice.take().unwrap() else {
            panic!()
        };
        assert!(message.contains(signature) && message.contains("577"), "{message}");
        assert!(!message.contains("Smart App Control"));

        let ordinary = blocked(LaunchTarget::App(name.into()), 5);
        assert_eq!(t.launch_error(&ordinary), ordinary.to_string());
    }
}

#[cfg(windows)]
#[test]
fn the_native_frame_leaves_the_top_row_of_window_buttons_clickable() {
    use chrome::Op;
    use iced::advanced::{Layout, Shell, clipboard, layout, widget::Tree};
    use iced::mouse::{Button, Cursor, Event::*};

    let (_home, mut app) = opened("native-frame");
    let renderer = visual::software_renderer();
    let size = chrome::MIN_SIZE;
    for installed in [false, true] {
        let _ = app.update(Message::NativeFrame(installed));
        let mut view = app.view();
        let mut tree = Tree::new(&view);
        let node = view
            .as_widget_mut()
            .layout(&mut tree, &renderer, &layout::Limits::new(iced::Size::ZERO, size));
        let mut click = |from_right| {
            let cursor = Cursor::Available(iced::Point::new(size.width - from_right, 0.0));
            let mut messages = vec![];
            for event in [ButtonPressed(Button::Left), ButtonReleased(Button::Left)] {
                view.as_widget_mut().update(
                    &mut tree,
                    &iced::Event::Mouse(event),
                    Layout::new(&node),
                    cursor,
                    &renderer,
                    &mut clipboard::Null,
                    &mut Shell::new(&mut messages),
                    &iced::Rectangle::with_size(size),
                );
            }
            messages
        };
        if installed {
            assert!(matches!(click(115.0)[..], [Message::Window(Op::Minimize)]));
            assert!(matches!(click(69.0)[..], [Message::Window(Op::Maximize)]));
            assert!(matches!(click(1.0)[..], [Message::Window(Op::Close)]));
        } else {
            assert!(matches!(click(1.0)[..], [Message::Window(Op::Resize(_))]));
        }
    }
}

fn found(program: &str, id: &str, rel: Relation, note: Option<&str>) -> Found {
    Found {
        incumbent_id: program.into(),
        incumbent: program.into(),
        path: format!("/usr/bin/{program}"),
        commands: vec![program.into()],
        alternatives: vec![(id.into(), rel, note.map(str::to_string))],
        partial: Vec::new(),
    }
}

fn ids(app: &Rustyard, n: usize) -> Vec<String> {
    let os = app.host.platform.os;
    app.index
        .apps
        .iter()
        .filter(|a| a.manifest.kind == Kind::Application && a.supports(os))
        .take(n)
        .map(|a| a.id().to_string())
        .collect()
}

fn plan(id: &str, format: Format) -> Plan {
    Plan {
        id: id.into(),
        name: id.into(),
        version: "1".into(),
        action: Action::Download {
            url: "https://localhost:1/none.zip".into(),
            file_name: "none.zip".into(),
            size: 1,
            format,
            check: Check::default(),
        },
        verification: Verification::PublisherChecksum,
        notes: Vec::new(),
        elevated: false,
    }
}

fn asked(app: &Rustyard) -> Option<&str> {
    match app.dialog.as_ref()? {
        Dialog::Shortcuts | Dialog::ClearHistory => None,
        Dialog::Install { plans, .. } => Some(&plans[0].id),
        Dialog::Replace { choices, .. } => Some(&choices.rows[0].id),
        Dialog::Uninstall(r) => Some(&r.id),
    }
}

fn receipt(id: &str, replaces: &[(&str, NameMode)]) -> Receipt {
    Receipt {
        id: id.into(),
        name: id.into(),
        version: "1".into(),
        method: Method::Managed { format: Format::Zip },
        source: String::new(),
        verification: Verification::PublisherChecksum,
        installed_at: 0,
        files: Vec::new(),
        executables: Vec::new(),
        launch: None,
        gui: false,
        replaces: replaces
            .iter()
            .map(|(command, mode)| replace::Takeover {
                command: command.to_string(),
                mode: *mode,
                program: id.into(),
            })
            .collect(),
        copies: Default::default(),
        sha256: None,
    }
}

fn escape(repeat: bool) -> iced::keyboard::Event {
    use iced::keyboard::key::{Code, Named};
    key_press(Named::Escape, Code::Escape, repeat)
}

fn f1(repeat: bool) -> iced::keyboard::Event {
    use iced::keyboard::key::{Code, Named};
    key_press(Named::F1, Code::F1, repeat)
}

fn key_press(
    named: iced::keyboard::key::Named,
    code: iced::keyboard::key::Code,
    repeat: bool,
) -> iced::keyboard::Event {
    use iced::keyboard::{Event, Key, Location, Modifiers, key};
    Event::KeyPressed {
        key: Key::Named(named),
        modified_key: Key::Named(named),
        physical_key: key::Physical::Code(code),
        location: Location::Standard,
        modifiers: Modifiers::empty(),
        text: None,
        repeat,
    }
}

fn press_escape(app: &mut Rustyard) {
    let message = shortcut(escape(false)).expect("Escape does something");
    let _ = app.update(message);
}

#[test]
fn hiding_a_program_survives_rescans_and_restarts_until_restored() {
    let (_home, mut app) = opened("hidden-programs");
    let id = ids(&app, 1).remove(0);
    let scan = || Message::Scanned(vec![found("grep", &id, Relation::Direct, None)]);
    let _ = app.update(scan());
    let _ = app.update(Message::Pick(id.clone(), true));
    let _ = app.update(Message::HideProgram("grep".into()));
    assert!(app.picked_ids().is_empty());
    assert!(app.suggested().is_empty());
    let _ = app.oxidize_view();
    let _ = app.update(scan());
    assert!(app.swap_rows().is_empty());

    let mut restarted = Rustyard::boot_in(app.paths.clone()).0;
    let mut renamed = found("grep", &id, Relation::Direct, None);
    renamed.incumbent = "GNU grep".into();
    renamed.path = "/opt/bin/grep".into();
    let _ = restarted.update(Message::Scanned(vec![renamed]));
    assert!(restarted.suggested().is_empty());
    let _ = restarted.update(Message::ShowHiddenPrograms);
    assert_eq!(restarted.swap_rows()[0].0, "GNU grep");
    assert!(restarted.picked_ids().is_empty());
    assert!(Config::load(&restarted.paths).hidden_programs.is_empty());
}

#[test]
fn a_shared_alternative_only_replaces_visible_programs() {
    let (_home, mut app) = opened("hidden-shared");
    let id = ids(&app, 1).remove(0);
    let _ = app.update(Message::Scanned(vec![
        found("grep", &id, Relation::Direct, None),
        found("find", &id, Relation::Partial, Some("Only files.")),
    ]));
    let _ = app.update(Message::Pick(id.clone(), true));
    let _ = app.update(Message::HideProgram("grep".into()));
    assert_eq!(app.picked_ids(), [id.as_str()]);
    assert_eq!(app.old_names(&id), ["find"]);
    assert_eq!(app.standing(&id), (Relation::Partial, Some("Only files.".into())));
    assert_eq!(app.swap_rows()[0].0, "find");
    let _ = app.update(Message::HideProgram("find".into()));
    let _ = app.update(Message::ShowHiddenPrograms);
    assert!(app.picked_ids().is_empty());
}

#[test]
fn replace_asks_when_the_old_name_would_be_left_alone() {
    for (rel, note) in [
        (Relation::Direct, Some("Works another way.")),
        (Relation::Partial, None),
    ] {
        let (_home, mut app) = opened("contradiction");
        let id = ids(&app, 1).remove(0);
        app.found = Some(vec![found("find", &id, rel, note)]);
        let _ = app.update(Message::PlansReady(
            Vec::new(),
            vec![Ok(plan(&id, Format::Zip))],
            Intent::Replace,
            None,
        ));
        assert!(
            app.busy.is_empty(),
            "nothing starts before the user has seen the choice"
        );
        let Some(Dialog::Install { choices: Some(c), .. }) = &app.dialog else {
            panic!("the window must ask: {:?}", app.dialog);
        };
        assert_eq!(c.rows[0].choice, Choice::Redirect, "what the button said");
        assert_eq!(c.rows[0].recommended, Choice::Alongside);
        assert!(c.rows[0].note.is_some());
    }
}

#[test]
fn a_plain_direct_replacement_stays_one_click() {
    let (_home, mut app) = opened("one-click");
    let id = ids(&app, 1).remove(0);
    app.found = Some(vec![found("ls", &id, Relation::Direct, None)]);
    let _ = app.update(Message::PlansReady(
        Vec::new(),
        vec![Ok(plan(&id, Format::Zip))],
        Intent::Replace,
        None,
    ));
    assert!(app.dialog.is_none());
    assert_eq!(app.busy.get(&id), Some(&"Installing…"));
}

#[test]
fn pack_selection_rechecks_availability_before_review() {
    let (_home, mut app) = opened("pack-selection");
    let _ = app.update(Message::ShowPack(0));
    assert_eq!(app.picked_tools(), ["ripgrep", "bat", "fd"]);
    let _ = app.update(Message::PickTool("bat".into(), false));
    let _ = app.update(Message::PickTool("uv".into(), true));
    assert_eq!(app.picked_tools(), ["ripgrep", "fd"]);
    app.receipts.push(receipt("ripgrep", &[]));
    assert_eq!(app.picked_tools(), ["fd"]);
    let _ = app.update(Message::Present(vec![present("fd")]));
    assert!(app.picked_tools().is_empty());
    let _ = app.update(Message::PickTool("bat".into(), true));
    assert_eq!(app.picked_tools(), ["bat"]);
    app.plans.insert("bat".into(), Err("unavailable".into()));
    assert!(app.picked_tools().is_empty());
    let _ = app.update(Message::ShowPack(0));
    assert!(app.pack.is_none());
    let _ = app.update(Message::ShowPack(usize::MAX));
    assert!(app.picked_tools().is_empty());
}

#[test]
fn pack_plans_always_require_review_and_preserve_existing_commands() {
    let (_home, mut app) = opened("pack-review");
    app.receipts.push(receipt("bat", &[]));
    let _ = app.update(Message::PlansReady(
        Vec::new(),
        vec![Ok(plan("bat", Format::Zip)), Ok(plan("ripgrep", Format::Zip))],
        Intent::Pack,
        None,
    ));
    assert_eq!(asked(&app), Some("ripgrep"));
    assert!(matches!(
        app.dialog.as_ref(),
        Some(Dialog::Install { plans, choices: None, intent: Intent::Pack, .. }) if plans.len() == 1
    ));
    assert_eq!(app.runs, 0);
    let _ = app.update(Message::Cancel);
    assert!(app.dialog.is_none());
    assert_eq!(app.runs, 0);
}

#[test]
fn pack_review_remembers_a_copy_found_while_planning_until_the_next_scan() {
    let (_home, mut app) = opened("pack-found");
    let _ = app.update(Message::ShowPack(0));
    let bat = app.index.app("bat").unwrap();
    let adopt = install::adopt(bat, &present("bat"), &[]).unwrap();
    assert_eq!(app.pack_status(bat), packs::Status::Available);
    let _ = app.update(Message::PlansReady(
        vec!["bat".into()],
        vec![Ok(adopt)],
        Intent::Pack,
        None,
    ));
    assert!(app.dialog.is_none());
    assert_eq!(app.runs, 0);
    assert_eq!(app.pack_status(app.index.app("bat").unwrap()), packs::Status::Installed);
    assert_eq!(app.picked_tools(), ["ripgrep", "fd"]);
    let _ = app.update(Message::Present(Vec::new()));
    assert_eq!(app.picked_tools(), ["ripgrep", "bat", "fd"]);
}

#[test]
fn confirming_a_pack_skips_newly_discovered_installed_and_pulled_tools() {
    let (_home, mut app) = opened("pack-confirm");
    let ids = ["ripgrep", "bat", "fd"].map(str::to_string).to_vec();
    let plans = ids.iter().map(|id| Ok(plan(id, Format::Zip))).collect();
    let _ = app.update(Message::PlansReady(ids, plans, Intent::Pack, None));
    assert!(matches!(&app.dialog, Some(Dialog::Install { plans, .. }) if plans.len() == 3));
    let _ = app.update(Message::Present(vec![present("ripgrep")]));
    app.receipts.push(receipt("bat", &[]));
    Arc::make_mut(&mut app.index)
        .blocked
        .push(rustyard_core::policy::Block {
            app: "fd".into(),
            versions: vec!["1".into()],
            sha256: Vec::new(),
            reason: "pulled".into(),
            date: "2026-01-01".into(),
        });
    let _ = app.update(Message::Confirm);
    assert!(app.dialog.is_none());
    assert_eq!(app.runs, 0);
    assert!(app.busy.is_empty());
    assert_eq!(app.notice.as_ref().unwrap().0, app.t().pack_nothing_to_install());
}

#[test]
fn a_question_waits_for_the_one_on_screen() {
    let (_home, mut app) = opened("two-questions");
    let two = ids(&app, 2);
    for id in &two {
        let _ = app.update(Message::PlansReady(
            Vec::new(),
            vec![Ok(plan(id, Format::Msi))],
            Intent::Copy,
            None,
        ));
    }
    assert_eq!(asked(&app), Some(two[0].as_str()));
    let _ = app.update(Message::Cancel);
    assert_eq!(asked(&app), Some(two[1].as_str()));
    let _ = app.update(Message::Cancel);
    assert!(app.dialog.is_none());
}

#[test]
fn plans_do_not_change_an_open_uninstall_question() {
    let (_home, mut app) = opened("uninstall-question");
    let two = ids(&app, 2);
    app.receipts = vec![receipt(&two[0], &[])];
    let _ = app.update(Message::AskUninstall(two[0].clone()));
    let _ = app.update(Message::PlansReady(
        Vec::new(),
        vec![Ok(plan(&two[1], Format::Msi))],
        Intent::Copy,
        None,
    ));
    assert!(matches!(&app.dialog, Some(Dialog::Uninstall(r)) if r.id == two[0]));
}

#[test]
fn an_app_already_being_installed_is_not_started_again() {
    let (_home, mut app) = opened("twice");
    let id = ids(&app, 1).remove(0);
    let ready = || Message::PlansReady(Vec::new(), vec![Ok(plan(&id, Format::Zip))], Intent::Copy, None);
    let _ = app.update(ready());
    assert_eq!(app.runs, 1);
    let _ = app.update(ready());
    assert_eq!(app.runs, 1, "one install of an app at a time");
}

#[test]
fn a_new_index_looks_for_replaceable_programs_again() {
    let (_home, mut app) = opened("rescan");
    let index = (*app.index).clone();
    let _ = app.load_icons();
    let without = app.update(Message::Synced(Ok(None))).units();
    let with = app.update(Message::Synced(Ok(Some(index)))).units();
    assert_eq!(with, without + 2, "a new scan and a cleanup of the logos");
}

fn my_apps_view(app: &Rustyard) -> (usize, BTreeSet<String>) {
    use iced::advanced::{Layout, layout, widget::Tree};
    let renderer = visual::software_renderer();
    let mut view = app.installed();
    let mut tree = Tree::new(&view);
    let widget = view.as_widget_mut();
    let limits = layout::Limits::new(iced::Size::ZERO, chrome::MIN_SIZE);
    let node = widget.layout(&mut tree, &renderer, &limits);
    let mut geometry = visual::Geometry::from_tree(&tree, chrome::MIN_SIZE);
    widget.operate(&mut tree, Layout::new(&node), &renderer, &mut geometry);
    let frame = geometry.json();
    let labels = frame["texts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["text"].as_str().unwrap().to_owned());
    (frame["inputs"].as_array().unwrap().len(), labels.collect())
}

fn my_apps_height(app: &Rustyard) -> f32 {
    use iced::advanced::{layout, widget::Tree};
    let mut view = app.installed();
    let mut tree = Tree::new(&view);
    let limits = layout::Limits::new(iced::Size::ZERO, iced::Size::new(app.page_width(), f32::INFINITY));
    view.as_widget_mut()
        .layout(&mut tree, &visual::software_renderer(), &limits)
        .size()
        .height
}

#[test]
fn a_long_install_method_wraps_before_the_row_buttons() {
    let (_home, mut app) = opened("long-install-method");
    let mut row = receipt("ripgrep", &[]);
    row.method = Method::Assisted {
        format: Format::Installer,
    };
    app.receipts = vec![row];
    app.width = 1440.0;
    let one_line = my_apps_height(&app);
    app.width = 1060.0;
    assert!(my_apps_height(&app) > one_line);
}

#[test]
fn path_check_reports_both_copies_and_can_be_repeated() {
    let (_home, mut app) = opened("path-copies");
    let t = app.t();
    let mut rg = receipt("ripgrep", &[]);
    let managed = app.paths.bin.join("rg");
    let first = app.paths.data.join("other").join("rg");
    rg.executables.push(managed.clone());
    app.receipts.push(rg);
    let at = Instant::now();
    app.path_check = library::PathCheck::Checking(at);
    let _ = app.update(Message::PathChecked(
        at,
        Ok(pathenv::PathReport {
            checked: 1,
            conflicts: vec![pathenv::ShadowedCommand {
                command: "rg".into(),
                first: first.clone(),
                managed: managed.clone(),
            }],
        }),
    ));
    let (_, labels) = my_apps_view(&app);
    assert!(labels.contains(&t.library_path_first(first.display())));
    assert!(labels.contains(&t.library_path_managed(managed.display())));
    assert!(labels.contains(t.library_check_again()));
    assert!(labels.contains(t.library_path_shell()));
    assert!(!labels.contains(t.library_path_clear()));

    assert_eq!(app.update(Message::CheckPath).units(), 1);
    assert_eq!(app.update(Message::CheckPath).units(), 0);
    let library::PathCheck::Checking(again) = app.path_check else {
        panic!()
    };
    let _ = app.update(Message::PathChecked(
        again,
        Ok(pathenv::PathReport {
            checked: 1,
            conflicts: Vec::new(),
        }),
    ));
    let (_, labels) = my_apps_view(&app);
    assert!(labels.contains(t.library_path_clear()));
    assert!(!labels.contains(t.library_path_empty()));
    assert!(!labels.contains(&t.library_path_present(app.paths.bin.display())));
    assert!(!labels.contains(&t.library_path_first(first.display())));
}

#[test]
fn path_check_distinguishes_no_available_commands_from_no_conflicts() {
    let (_home, mut app) = opened("path-empty");
    let mut rg = receipt("ripgrep", &[]);
    rg.executables.push(app.paths.bin.join("rg"));
    app.receipts.push(rg);
    let t = app.t();
    let at = Instant::now();
    app.path_check = library::PathCheck::Checking(at);
    let _ = app.update(Message::PathChecked(at, Ok(pathenv::PathReport::default())));
    let (_, labels) = my_apps_view(&app);
    assert!(labels.contains(t.library_path_empty()));
    assert!(labels.contains(t.library_check_again()));
    assert!(!labels.contains(t.library_path_clear()));
    assert!(!labels.contains(t.library_path_shell()));
}

#[test]
fn an_installer_that_kept_the_old_executables_can_still_add_their_directory_to_path() {
    let (_home, mut app) = opened("path-assisted");
    let mut rg = receipt("ripgrep", &[]);
    rg.method = Method::Assisted { format: Format::Msi };
    rg.executables.push(app.paths.bin.join("rg"));
    app.receipts.push(rg);
    let t = app.t();
    let (_, labels) = my_apps_view(&app);
    assert!(labels.contains(t.common_add_to_path()));
    assert!(labels.contains(&t.library_path_missing(app.paths.bin.display())));
    assert!(!labels.contains(t.library_check_path()));
}

#[test]
fn an_incomplete_or_outdated_path_check_never_says_the_commands_are_clear() {
    let (_home, mut app) = opened("path-error");
    let mut rg = receipt("ripgrep", &[]);
    rg.executables.push(app.paths.bin.join("rg"));
    app.receipts.push(rg);
    let t = app.t();
    let at = Instant::now();
    app.path_check = library::PathCheck::Checking(at);
    let _ = app.update(Message::PathChecked(at, Err("unreadable receipt".into())));
    let (_, labels) = my_apps_view(&app);
    assert!(labels.contains(&t.library_path_error("unreadable receipt")));
    assert!(!labels.contains(t.library_path_clear()));
    let _ = app.update(Message::CheckPath);
    let library::PathCheck::Checking(started) = app.path_check else {
        panic!()
    };
    app.refresh_updates();
    let _ = app.update(Message::PathChecked(started, Ok(pathenv::PathReport::default())));
    assert!(matches!(app.path_check, library::PathCheck::Idle));

    let _ = app.update(Message::CheckPath);
    let library::PathCheck::Checking(started) = app.path_check else {
        panic!()
    };
    let _ = app.update(Message::Renamed("ripgrep".into(), Ok(String::new())));
    let _ = app.update(Message::PathChecked(started, Ok(pathenv::PathReport::default())));
    assert!(matches!(app.path_check, library::PathCheck::Idle));
}

fn present(id: &str) -> oxidize::Present {
    oxidize::Present {
        id: id.into(),
        manager: Manager::Cargo,
        package: id.into(),
    }
}

fn suggested_tools(app: &Rustyard) -> Vec<&str> {
    app.missing_tools().into_iter().map(|s| s.app.id()).collect()
}

#[test]
fn checking_a_project_uses_only_regular_files_in_the_selected_folder() {
    use iced::futures::{StreamExt, executor::block_on};
    use iced_runtime::{Action, task::into_stream};
    use std::fs;

    let (home, mut app) = opened("project-folder");
    let folder = home.0.join("Мой проект");
    fs::create_dir_all(folder.join("deno.json")).unwrap();
    fs::write(folder.join("deno.json/justfile"), []).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(folder.join("deno.json/justfile"), folder.join("cliff.toml")).unwrap();
    assert!(project::check(folder.to_str().unwrap()).unwrap().is_empty());
    for file in ["uv.toml", "uv.lock", ".ruff.toml", "justfile.bak"] {
        fs::write(folder.join(file), [0xff]).unwrap();
    }
    let drop = project::dropped(
        iced::Event::Window(iced::window::Event::FileDropped(folder)),
        iced::event::Status::Ignored,
        iced::window::Id::unique(),
    )
    .unwrap();
    let _ = app.update(drop.clone());
    assert!(!app.project_open());
    let _ = app.update(Message::ToggleProject);
    assert!(into_stream(app.update(Message::CheckProject)).is_none());
    assert!(into_stream(app.update(drop)).is_none());
    let mut scan = into_stream(app.update(Message::CheckProject)).unwrap();
    assert!(into_stream(app.update(Message::CheckProject)).is_none());
    let Some(Action::Output(done)) = block_on(scan.next()) else {
        panic!("missing project check");
    };
    let Message::ProjectChecked(_, Some(files)) = &done else {
        panic!("expected project files");
    };
    assert_eq!(
        files.iter().map(|m| (m.id, m.file)).collect::<Vec<_>>(),
        [("uv", "uv.lock"), ("ruff", ".ruff.toml")]
    );
    let _ = app.update(done);
    assert_eq!(app.picked_tools(), ["uv", "ruff"]);
    assert!(app.dialog.is_none());
    assert_eq!(app.runs, 0);
    press_escape(&mut app);
    assert!(!app.project_open());
}

#[test]
fn project_results_recheck_availability_and_ignore_replaced_requests() {
    let (home, mut app) = opened("project-results");
    std::fs::create_dir_all(&home.0).unwrap();
    std::fs::write(home.0.join("uv.lock"), []).unwrap();
    let path = format!("\"{}\"", home.0.display());
    assert_eq!(project::check(&path).unwrap()[0].id, "uv");
    assert!(project::check("relative").is_none());
    assert!(project::check(home.0.join("uv.lock").to_str().unwrap()).is_none());
    assert!(project::check(home.0.join("missing").to_str().unwrap()).is_none());
    let _ = app.update(Message::ToggleProject);
    let _ = app.update(Message::ProjectPath(path.clone()));
    let (old, _) = app.start_project_check().unwrap();
    let _ = app.update(Message::ShowPack(0));
    let _ = app.update(Message::ProjectChecked(old, Some(project::fixture())));
    assert_eq!(app.picked_tools(), ["ripgrep", "bat", "fd"]);
    let _ = app.update(Message::ToggleProject);
    let _ = app.update(Message::ProjectPath(path.clone()));
    let (failed, _) = app.start_project_check().unwrap();
    let _ = app.update(Message::ProjectChecked(failed, None));
    assert!(app.picked_tools().is_empty());
    assert!(app.start_project_check().is_none());
    let _ = app.update(Message::ProjectPath(path));
    let (request, _) = app.start_project_check().unwrap();
    app.receipts.push(receipt("uv", &[]));
    let _ = app.update(Message::ProjectChecked(request, Some(project::fixture())));
    assert_eq!(app.picked_tools(), ["ruff", "just"]);
    let _ = app.update(Message::PickTool("bat".into(), true));
    let _ = app.update(Message::PickTool("just".into(), false));
    assert_eq!(app.picked_tools(), ["ruff"]);
    let _ = app.update(Message::PickTool("just".into(), true));
    let _ = app.update(Message::Present(vec![present("ruff")]));
    assert_eq!(app.picked_tools(), ["just"]);
    app.plans.insert("just".into(), Err("unavailable".into()));
    assert!(app.picked_tools().is_empty());
    assert!(app.dialog.is_none());
    assert_eq!(app.runs, 0);
}

#[test]
fn suggestions_need_a_partial_pack_and_never_repeat_an_installed_tool() {
    let (_home, mut app) = opened("suggest-tools");
    assert!(app.pack_suggestions().is_none());
    app.receipts.push(receipt("ripgrep", &[]));
    assert_eq!(suggested_tools(&app), ["bat", "fd"]);
    let _ = app.update(Message::Present(vec![present("bat")]));
    assert_eq!(suggested_tools(&app), ["fd"]);
    assert!(app.pack_suggestions().is_some());
    app.plans.insert("fd".into(), Err("no suitable release".into()));
    assert!(app.pack_suggestions().is_none());
    app.plans.clear();
    app.receipts.push(receipt("fd", &[]));
    assert!(app.pack_suggestions().is_none());
}

#[test]
fn suggestions_favor_more_shared_tools_and_can_be_hidden_for_the_session() {
    let (_home, mut app) = opened("rank-tools");
    app.receipts = ["ripgrep", "difftastic", "uv", "ruff"]
        .map(|id| receipt(id, &[]))
        .into();
    assert_eq!(suggested_tools(&app), ["pyrefly", "bat", "fd"]);
    let _ = app.update(Message::HideSuggestions);
    let _ = app.update(Message::Nav(Page::Apps));
    let _ = app.update(Message::Nav(Page::Discover));
    assert!(app.pack_suggestions().is_none());
    assert_eq!(app.receipts.len(), 4);
    assert!(app.dialog.is_none());
    assert_eq!(app.runs, 0);
}

#[test]
fn app_history_survives_restart_and_requires_confirmation_to_clear() {
    use iced::futures::{StreamExt, executor::block_on};
    use iced_runtime::{Action, task::into_stream};

    let (_home, mut app) = opened("history");
    let _ = app.update(Message::Nav(Page::Apps));
    let t = app.t();
    assert!(my_apps_view(&app).1.contains(t.library_history()));
    let _ = app.update(Message::ShowHistory);
    assert!(my_apps_view(&app).1.contains(t.library_history_empty()));
    let r = receipt("ripgrep", &[]);
    receipts::save(&app.paths, &r).unwrap();
    install::uninstall(&r, &app.paths, false).unwrap();
    let _ = app.update(Message::Uninstalled(r.id, Ok(String::new())));
    assert!(my_apps_view(&app).1.contains("ripgrep"));

    let mut restarted = Rustyard::boot_in(app.paths.clone()).0;
    restarted.walk = None;
    let _ = restarted.update(Message::Nav(Page::Apps));
    assert!(restarted.receipts.is_empty());
    let _ = restarted.update(Message::ShowHistory);
    assert!(my_apps_view(&restarted).1.contains("ripgrep"));
    let _ = restarted.update(Message::AskClearHistory);
    assert!(matches!(restarted.dialog, Some(Dialog::ClearHistory)));
    let _ = restarted.update(Message::Escape);
    assert!(restarted.dialog.is_none());
    assert_eq!(install::activity::read(&app.paths).unwrap().len(), 1);
    let _ = restarted.update(Message::AskClearHistory);
    let mut clear = into_stream(restarted.update(Message::Confirm)).unwrap();
    let Some(Action::Output(done)) = block_on(clear.next()) else {
        panic!("missing clear result");
    };
    let _ = restarted.update(done);
    let labels = my_apps_view(&restarted).1;
    assert!(labels.contains(t.library_history_empty()));
    assert!(!labels.contains(t.library_history_clear()));
    assert!(install::activity::read(&app.paths).unwrap().is_empty());
    let _ = restarted.update(Message::Escape);
    assert!(restarted.history.is_none());
}

#[test]
fn my_apps_measures_on_demand_and_discards_results_from_old_installations() {
    use iced::futures::{StreamExt, executor::block_on};
    use iced_runtime::{Action, task::into_stream};

    let (_home, mut app) = opened("storage");
    for (id, bytes) in [("bat", 8), ("ripgrep", 17)] {
        let mut r = receipt(id, &[]);
        let dir = app.paths.apps.join(id);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(id), vec![0; bytes]).unwrap();
        r.files.push(dir);
        receipts::save(&app.paths, &r).unwrap();
        app.receipts.push(r);
    }
    let t = app.t();
    assert!(my_apps_view(&app).1.contains(t.library_storage_check()));
    let mut scan = into_stream(app.update(Message::MeasureStorage)).unwrap();
    assert!(into_stream(app.update(Message::MeasureStorage)).is_none());
    assert!(my_apps_view(&app).1.contains(t.library_storage_working()));
    let Some(Action::Output(done)) = block_on(scan.next()) else {
        panic!("missing measurement");
    };
    let _ = app.update(done.clone());
    let labels = my_apps_view(&app).1;
    assert!(labels.contains(&t.library_storage_total(t.library_storage_bytes(25))));
    assert!(labels.contains(&t.library_storage_bytes(8)));
    assert_eq!(app.installed_shown()[0].id, "bat");
    let _ = app.update(Message::LargestFirst(true));
    assert_eq!(app.installed_shown()[0].id, "ripgrep");
    let _ = app.update(Message::FilterInstalled("bat".into()));
    assert_eq!(app.installed_shown().len(), 1);
    assert_eq!(app.installed_shown()[0].id, "bat");
    let _ = app.update(Message::Renamed("bat".into(), Ok(String::new())));
    assert!(my_apps_view(&app).1.contains(t.library_storage_check()));
    let pending = app.storage.start().unwrap();
    let _ = app.update(done);
    assert!(my_apps_view(&app).1.contains(t.library_storage_working()));
    let _ = app.update(Message::StorageMeasured(pending, install::storage::Sizes::default()));
    assert!(my_apps_view(&app).1.contains(t.library_storage_unknown()));
}

#[test]
fn my_apps_keeps_the_filter_editable_after_uninstalling_the_match() {
    let (_home, mut app) = opened("filter-uninstall");
    app.receipts = vec![receipt("ripgrep", &[]), receipt("bat", &[])];
    receipts::save(&app.paths, &app.receipts[1]).unwrap();
    let _ = app.update(Message::FilterInstalled("rip".into()));
    assert_eq!(my_apps_view(&app).0, 1);
    let _ = app.update(Message::Uninstalled("ripgrep".into(), Ok(String::new())));
    let (inputs, labels) = my_apps_view(&app);
    assert_eq!(inputs, 1);
    assert!(labels.contains(&app.t().library_no_match("rip")));
    let _ = app.update(Message::FilterInstalled(String::new()));
    let (inputs, labels) = my_apps_view(&app);
    assert_eq!(inputs, 0);
    assert!(labels.contains("bat"));
}

#[test]
fn my_apps_includes_matches_found_on_this_computer() {
    let (_home, mut app) = opened("filter-here");
    app.receipts = vec![receipt("bat", &[])];
    let _ = app.update(Message::Present(vec![present("bat")]));
    assert_eq!(my_apps_view(&app).0, 0);
    let _ = app.update(Message::Present(vec![present("ripgrep")]));
    assert_eq!(my_apps_view(&app).0, 1);
    let _ = app.update(Message::FilterInstalled("RIP".into()));
    let (inputs, labels) = my_apps_view(&app);
    assert!(labels.contains(app.t().library_also_here()));
    assert!(labels.contains(&app.index.app("ripgrep").unwrap().manifest.name));
    assert!(!labels.contains("bat"));
    assert!(!labels.contains(&app.t().library_no_match("RIP")));
    assert_eq!(inputs, 1);
}

#[test]
fn my_apps_can_filter_apps_found_here_without_receipts() {
    let (_home, mut app) = opened("filter-present");
    let _ = app.update(Message::Present(vec![present("bat"), present("ripgrep")]));
    assert_eq!(my_apps_view(&app).0, 1);
    let _ = app.update(Message::FilterInstalled("missing".into()));
    let (inputs, labels) = my_apps_view(&app);
    assert_eq!(inputs, 1);
    assert!(labels.contains(&app.t().library_no_match("missing")));
    assert!(!labels.contains(app.t().library_empty_title()));
    let _ = app.update(Message::UsePackageManagers(false));
    let (inputs, labels) = my_apps_view(&app);
    assert_eq!(inputs, 1);
    assert!(labels.contains(app.t().library_empty_title()));
}

#[test]
fn an_app_found_here_can_be_managed_until_it_has_a_receipt() {
    let (_home, mut app) = opened("present");
    let id = ids(&app, 1).remove(0);
    let here = rustyard_core::oxidize::Present {
        id: id.clone(),
        manager: Manager::Cargo,
        package: id.clone(),
    };
    let _ = app.update(Message::Planned(id.clone(), Err("made before the scan".into())));
    let _ = app.update(Message::Present(vec![here]));
    assert!(app.plans.is_empty(), "an old plan would install a second copy");
    assert!(app.unmanaged(&id).is_some());

    app.config.star_asked = false;
    let _ = app.update(Message::Done {
        run: 0,
        update: false,
        installs: vec![(id.clone(), Ok(receipt(&id, &[])))],
        notes: Vec::new(),
        still_open: Vec::new(),
    });
    assert!(app.star_offer.is_none(), "Rustyard did not install it");
    assert!(app.notice.as_ref().unwrap().0.starts_with("Rustyard now manages"));

    app.receipts = vec![receipt(&id, &[])];
    assert!(app.unmanaged(&id).is_none(), "Rustyard manages it now");

    let _ = app.update(Message::Uninstalled(id.clone(), Ok(String::new())));
    assert!(app.receipts.is_empty() && app.unmanaged(&id).is_none());
}

#[test]
fn with_package_managers_off_a_copy_found_here_is_not_offered() {
    let (_home, mut app) = opened("present-off");
    let id = ids(&app, 1).remove(0);
    let here = rustyard_core::oxidize::Present {
        id: id.clone(),
        manager: Manager::Cargo,
        package: id.clone(),
    };
    let _ = app.update(Message::Present(vec![here]));
    assert!(app.unmanaged(&id).is_some());
    let app_entry = app.index.app(&id).unwrap().clone();
    assert!(Rustyard::copy_to_manage(&app.config, None, &app.present, &app_entry).is_some());

    let _ = app.update(Message::UsePackageManagers(false));

    assert!(app.unmanaged(&id).is_none(), "Manage is still offered");
    let plan = app.planner()(&app_entry);
    assert!(!plan.is_ok_and(|p| p.adopts()), "it would manage the copy");
    assert!(
        Rustyard::copy_to_manage(&app.config, None, &app.present, &app_entry).is_none(),
        "the planner would ask the package manager about the copy"
    );
    assert_eq!(app.update(Message::Scan).units(), 1, "only the programs are looked for");
    assert_eq!(
        app.update(Message::UsePackageManagers(true)).units(),
        1,
        "turned on again, it asks the package managers"
    );
}

#[test]
fn starting_the_walkthrough_scans_again() {
    let (_home, mut app) = opened("walk-scan");
    app.found = Some(Vec::new());
    let _ = app.update(Message::Onboard(onboard::Act::Open));
    let task = app.update(Message::Onboard(onboard::Act::Start));
    assert_eq!(task.units(), 1);
    assert!(app.found.is_none(), "an old scan is not shown as a new one");
}

#[test]
fn escape_closes_what_is_on_top() {
    let (_home, mut app) = opened("escape");
    let id = ids(&app, 1).remove(0);
    app.receipts = vec![receipt(&id, &[])];
    let _ = app.update(Message::Open(id.clone()));
    let _ = app.update(Message::AskUninstall(id));
    press_escape(&mut app);
    assert!(app.dialog.is_none() && app.busy.is_empty());
    assert!(app.detail.is_some(), "one press closes one thing");
    press_escape(&mut app);
    assert!(app.detail.is_none());
    let _ = app.update(Message::Onboard(onboard::Act::Open));
    press_escape(&mut app);
    assert!(app.walk.is_none());
    assert!(shortcut(escape(true)).is_none(), "a held key closes one thing");
}

#[test]
fn keyboard_shortcuts_follow_the_page_without_dismissing_it() {
    let (_home, mut app) = opened("shortcuts-page");
    let renderer = visual::software_renderer();
    let labels = |app: &Rustyard| {
        visual::lay_out(app.shortcuts(), iced::Size::new(532., 512.), &renderer)
            .1
            .into_iter()
            .map(|(label, _)| label)
            .collect::<Vec<_>>()
    };
    let toggle = shortcut(f1(false)).unwrap();
    assert!(shortcut(f1(true)).is_none());
    let _ = app.update(Message::Query("grep".into()));
    let _ = app.update(Message::ToggleFeatures);
    let _ = app.update(Message::Open("ripgrep".into()));
    let _ = app.update(toggle.clone());
    assert!(matches!(app.dialog, Some(Dialog::Shortcuts)));
    assert!(labels(&app).contains(&app.back_label()));
    assert!(!labels(&app).contains(&app.t().shortcuts_close_filters().to_owned()));
    assert_eq!(app.update(Message::FocusSearch).units(), 0);
    let _ = app.update(Message::Back);
    press_escape(&mut app);
    assert!(app.dialog.is_none());
    assert_eq!(app.detail.as_deref(), Some("ripgrep"));
    press_escape(&mut app);
    let _ = app.update(toggle.clone());
    assert!(labels(&app).contains(&app.t().shortcuts_close_filters().to_owned()));
    let _ = app.update(toggle);
    assert!(app.dialog.is_none() && app.features_open);
    assert_eq!(app.query, "grep");
}

#[test]
fn keyboard_shortcuts_preserve_pending_confirmation_dialogs() {
    let (_home, mut app) = opened("shortcuts-dialog");
    let id = ids(&app, 1).remove(0);
    app.receipts = vec![receipt(&id, &[])];
    let _ = app.update(Message::ToggleShortcuts);
    let _ = app.update(Message::AskUninstall(id.clone()));
    assert!(matches!(app.dialog, Some(Dialog::Shortcuts)));
    let _ = app.update(Message::Cancel);
    assert_eq!(asked(&app), Some(id.as_str()));
    let _ = app.update(Message::ToggleShortcuts);
    assert_eq!(asked(&app), Some(id.as_str()));
    let _ = app.update(Message::Cancel);
    let _ = app.update(Message::Onboard(onboard::Act::Open));
    let _ = app.update(Message::ToggleShortcuts);
    assert!(app.dialog.is_none() && app.walk.is_some());
}

#[test]
fn the_mouse_and_keyboard_go_back_unless_something_covers_the_page() {
    use iced::keyboard::{Event, Key, Location, Modifiers, key};
    use iced::mouse::{Button, Event::ButtonPressed};
    let alt_left = Event::KeyPressed {
        key: Key::Named(key::Named::ArrowLeft),
        modified_key: Key::Named(key::Named::ArrowLeft),
        physical_key: key::Physical::Code(key::Code::ArrowLeft),
        location: Location::Standard,
        modifiers: Modifiers::ALT,
        text: None,
        repeat: false,
    };
    let mouse = |button| {
        mouse_shortcut(
            iced::Event::Mouse(ButtonPressed(button)),
            iced::event::Status::Ignored,
            iced::window::Id::unique(),
        )
    };
    assert!(mouse(Button::Left).is_none());

    let (_home, mut app) = opened("back-shortcuts");
    let id = ids(&app, 1).remove(0);
    for back in [mouse(Button::Back), shortcut(alt_left)] {
        let back = back.expect("it goes back");
        app.receipts = vec![receipt(&id, &[])];
        let _ = app.update(Message::Open(id.clone()));
        let _ = app.update(Message::AskUninstall(id.clone()));
        let _ = app.update(back.clone());
        assert!(app.detail.is_some() && app.dialog.is_some());
        let _ = app.update(Message::Cancel);
        let _ = app.update(back.clone());
        assert!(app.detail.is_none());
        assert_eq!(app.update(back).units(), 0, "a list keeps its place");
    }
}

#[test]
fn the_search_field_is_out_of_reach_under_a_question() {
    let (_home, mut app) = opened("search-under");
    assert!(app.update(Message::FocusSearch).units() > 0);
    let id = ids(&app, 1).remove(0);
    app.receipts = vec![receipt(&id, &[])];
    let task = app.update(Message::AskUninstall(id));
    assert_eq!(task.units(), 1, "the field loses the keyboard");
    assert_eq!(app.update(Message::FocusSearch).units(), 0);
}

#[test]
fn the_walkthrough_can_be_left_while_apps_install() {
    let (_home, mut app) = opened("walk-leave");
    app.config.oxidize_seen = false;
    let _ = app.update(Message::Onboard(onboard::Act::Open));
    let _ = app.update(Message::Onboard(onboard::Act::Go));
    assert!(app.config.oxidize_seen, "it does not open again after this");
    app.busy.insert("eza".into(), "Installing…");
    press_escape(&mut app);
    assert!(app.walk.is_none());
    assert!(app.busy.contains_key("eza"));
}

#[test]
fn pausing_auto_updates_for_an_hour_survives_restart_and_can_be_undone() {
    let (_home, mut app) = opened("pause-auto");
    let id = ids(&app, 1).remove(0);
    app.config.registry_url = "http://offline.invalid/index.json".into();
    app.managed = None;
    app.exe = Some(app.paths.data.join("rustyard"));
    Arc::make_mut(&mut app.index).rustyard = Some(self_update::Release {
        version: "v999.0.0".into(),
        assets: Vec::new(),
    });
    app.config.auto_update.insert(self_update::ID.into());
    let start = rustyard_core::policy::now_secs();
    let _ = app.update(Message::PauseAutoUpdates(true));
    let until = app.config.auto_update_paused_until.unwrap();
    assert!((start + 3600..=rustyard_core::policy::now_secs() + 3600).contains(&until));
    assert_eq!(app.update(Message::AutoUpdate(id.clone(), true)).units(), 0);
    assert!(app.own_release().is_some());
    assert_eq!(app.own_update, OwnUpdate::Idle);

    let mut restarted = Rustyard::boot_in(app.paths.clone()).0;
    assert_eq!(restarted.config.auto_update_paused_until, Some(until));
    assert_eq!(restarted.update(Message::AutoUpdateTimer).units(), 0);
    assert!(restarted.config.auto_update_pause_left().is_some());
    restarted.syncing = true;
    restarted.auto_updated = true;
    let _ = restarted.update(Message::PauseAutoUpdates(false));
    assert!(!restarted.auto_updated);
    let saved = Config::load(&app.paths);
    assert_eq!(saved.auto_update_paused_until, None);
    assert_eq!(saved.auto_update, BTreeSet::from([self_update::ID.into(), id]));
}

#[test]
fn pausing_skips_automatic_plans_but_keeps_manual_and_running_updates() {
    let (_home, mut app) = opened("pause-planning");
    let id = ids(&app, 1).remove(0);
    app.config.auto_update.insert(id.clone());
    app.busy.insert(id.clone(), "Preparing…");
    app.busy.insert("other".into(), "Updating…");
    let _ = app.update(Message::PauseAutoUpdates(true));
    let task = app.update(Message::AutoPlans(vec![id.clone()], vec![Ok(plan(&id, Format::Zip))]));
    assert_eq!(task.units(), 0);
    assert!(!app.busy.contains_key(&id));
    assert_eq!(app.busy["other"], "Updating…");
    assert_eq!(app.update(Message::Install(vec![id], Intent::Update)).units(), 1);
}

#[test]
fn resuming_does_not_run_a_plan_for_an_app_turned_off_during_the_pause() {
    let (_home, mut app) = opened("pause-choice");
    let id = ids(&app, 1).remove(0);
    app.config.auto_update.insert(id.clone());
    app.busy.insert(id.clone(), "Preparing…");
    let _ = app.update(Message::PauseAutoUpdates(true));
    let _ = app.update(Message::AutoUpdate(id.clone(), false));
    let _ = app.update(Message::PauseAutoUpdates(false));
    let task = app.update(Message::AutoPlans(vec![id.clone()], vec![Ok(plan(&id, Format::Zip))]));
    assert_eq!(task.units(), 0);
    assert!(!app.busy.contains_key(&id));
}

#[test]
fn the_pause_label_stays_stable_between_timer_ticks() {
    let (_home, mut app) = opened("pause-label");
    let _ = app.update(Message::PauseAutoUpdates(true));
    let paused = app.t().settings_updates_paused(own::clock(Duration::from_secs(3600)));
    assert_eq!(app.auto_update_control().0, paused);
    app.config.auto_update_paused_until = Some(rustyard_core::policy::now_secs());
    assert_eq!(app.auto_update_control().0, paused);
    let _ = app.update(Message::AutoUpdateTimer);
    assert_eq!(app.auto_update_control().0, app.t().settings_auto_updates());
}

#[test]
fn once_the_pause_expires_an_unchanged_registry_can_start_updates_again() {
    let (_home, mut app) = opened("pause-expires");
    let id = ids(&app, 1).remove(0);
    app.config.registry_url = "http://offline.invalid/index.json".into();
    app.config.auto_update.insert(id.clone());
    app.pending.push(install::Update {
        id: id.clone(),
        name: id.clone(),
        installed: "1".into(),
        latest: "2".into(),
    });
    let _ = app.update(Message::PauseAutoUpdates(true));
    let _ = app.update(Message::Synced(Ok(None)));
    assert!(!app.busy.contains_key(&id));
    app.config.auto_update_paused_until = Some(rustyard_core::policy::now_secs());
    assert_eq!(app.update(Message::AutoUpdateTimer).units(), 1);
    assert!(app.syncing);
    assert_eq!(app.config.auto_update_paused_until, None);
    assert_eq!(app.update(Message::AutoUpdateTimer).units(), 0);
    let _ = app.update(Message::Synced(Ok(None)));
    assert_eq!(app.busy[&id], "Preparing…");
}

#[test]
fn plans_ready_leave_other_apps_marked_as_preparing() {
    let (_home, mut app) = opened("preparing");
    app.busy.insert("bat".into(), "Preparing…");
    app.busy.insert("eza".into(), "Preparing…");
    let _ = app.update(Message::PlansReady(vec!["bat".into()], Vec::new(), Intent::Copy, None));
    assert_eq!(app.busy.keys().collect::<Vec<_>>(), ["eza"]);
    let _ = app.update(Message::AutoPlans(Vec::new(), Vec::new()));
    assert!(app.busy.contains_key("eza"));
}

#[test]
fn an_app_being_updated_cannot_be_removed_at_the_same_time() {
    let (_home, mut app) = opened("remove-busy");
    let id = ids(&app, 1).remove(0);
    app.receipts = vec![receipt(&id, &[])];
    let _ = app.update(Message::AskUninstall(id.clone()));
    app.busy.insert(id.clone(), "Updating…");
    let _ = app.update(Message::Confirm);
    assert_eq!(app.busy.get(&id), Some(&"Updating…"));
    assert!(
        app.notice
            .as_ref()
            .is_some_and(|(m, _)| m.contains("Already in progress"))
    );
}

#[test]
fn an_app_rustyard_stops_managing_leaves_my_apps() {
    let (_home, mut app) = opened("stop-managing");
    let id = ids(&app, 1).remove(0);
    let r = Receipt {
        method: Method::Package {
            manager: Manager::Homebrew,
            package: "--bad".into(),
            installed_by: Some(receipts::InstalledBy::User),
        },
        ..receipt(&id, &[])
    };
    receipts::save(&app.paths, &r).unwrap();
    app.receipts = vec![r.clone()];
    app.busy.insert(id.clone(), "Updating…");
    assert_eq!(
        app.update(Message::StopManaging(id.clone())).units(),
        0,
        "not while it updates"
    );
    app.busy.clear();
    assert!(app.update(Message::StopManaging(id.clone())).units() > 0);
    assert!(app.busy.contains_key(&id));
    let said = install::stop_managing(&r, &app.paths).map_err(|e| e.to_string());
    let _ = app.update(Message::Unmanaged(id.clone(), said));
    assert!(app.receipts.is_empty() && app.busy.is_empty());
    assert_eq!(
        app.unmanaged(&id).map(|p| p.manager),
        Some(Manager::Homebrew),
        "still on this computer, also when no scan has seen it"
    );
    assert!(
        app.notice
            .as_ref()
            .is_some_and(|(m, error)| m.contains("no longer manages") && !error)
    );
}

#[test]
fn a_question_waits_until_the_progress_window_is_closed() {
    let (_home, mut app) = opened("after-run");
    let two = ids(&app, 2);
    let _ = app.run_plans(
        vec![plan(&two[0], Format::Zip)],
        false,
        false,
        Vec::new(),
        actions::RunMode::Watch,
    );
    let _ = app.update(Message::PlansReady(
        Vec::new(),
        vec![Ok(plan(&two[1], Format::Msi))],
        Intent::Copy,
        None,
    ));
    assert!(app.dialog.is_none(), "no question lands under the mouse");
    let _ = app.update(Message::HideRun);
    assert_eq!(asked(&app), Some(two[1].as_str()));
}

#[test]
fn managing_a_copy_stops_when_its_manager_gives_no_answer() {
    let (_home, app) = opened("present-no-answer");
    let id = ids(&app, 1).remove(0);
    let entry = app.index.app(&id).unwrap().clone();
    let here = rustyard_core::oxidize::Present {
        id: id.clone(),
        manager: Manager::Cargo,
        package: id.clone(),
    };

    let stopped = Rustyard::manage_or_stop(&entry, &here, Err(rustyard_core::pkgmgr::TimedOut.into()), &[]);
    let e = stopped.expect("it stops").unwrap_err();
    assert!(e.contains("Cargo gave no answer"), "{e}");
    assert!(!e.contains("no longer installed"), "{e}");
    for manager in [Manager::Cargo, Manager::CargoBinstall] {
        let mut stale = here.clone();
        stale.manager = manager;
        use rustyard_core::pkgmgr::CopyError;
        assert!(Rustyard::manage_or_stop(&entry, &stale, Err(CopyError::OtherSource), &[]).is_none());
        for why in [CopyError::NoCargo, CopyError::Unavailable] {
            let stopped = Rustyard::manage_or_stop(&entry, &stale, Err(why), &[]);
            let e = stopped.expect("keep the known copy").unwrap_err();
            assert!(e.contains("could not list"), "{e}");
        }
    }
    assert!(Rustyard::manage_or_stop(&entry, &here, Ok(false), &[]).is_none());
    assert!(
        Rustyard::manage_or_stop(&entry, &here, Ok(true), &[])
            .expect("it manages")
            .unwrap()
            .adopts()
    );
}

#[test]
fn switching_language_updates_resolved_locale_and_labels() {
    let dir = std::env::temp_dir().join(format!("rustyard-gui-flow-lang-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let paths = Paths {
        isolated: true,
        ..Paths::under(dir.clone())
    };
    let mut app = Rustyard::boot_with_locale(paths, Locale::ZhCn).0;
    app.busy.insert("eza".into(), "Installing…");

    assert_eq!(app.locale(), Locale::ZhCn);
    assert_eq!(app.oxidize_label(), app.t().oxidize_label(app.host.platform.os));
    assert_eq!(app.t().sync_status(app.sync_status), "已缓存");
    assert_eq!(app.busy_label("eza").as_deref(), Some("安装中…"));

    let _ = app.update(Message::SetLanguage(LanguageChoice::Ja));
    assert_eq!(app.locale(), Locale::Ja);
    assert_eq!(app.t().sync_status(app.sync_status), "キャッシュ済み");
    assert_eq!(app.busy_label("eza").as_deref(), Some("インストール中…"));

    let _ = app.update(Message::SetLanguage(LanguageChoice::En));
    assert_eq!(app.locale(), Locale::En);
    assert_eq!(app.t().sync_status(app.sync_status), "cached");
    assert_eq!(app.busy_label("eza").as_deref(), Some("Installing…"));

    let _ = app.update(Message::SetLanguage(LanguageChoice::Uk));
    assert_eq!(app.locale(), Locale::Uk);
    assert_eq!(app.t().language_choice(LanguageChoice::Uk), "Українська");
    assert_eq!(Config::load(&app.paths).language, LanguageChoice::Uk);

    let _ = app.update(Message::SetLanguage(LanguageChoice::System));
    assert_eq!(app.locale(), Locale::ZhCn);
    assert_eq!(app.t().sync_status(app.sync_status), "已缓存");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn russian_switching_keeps_search_and_navigation_and_survives_restart() {
    let (_home, mut app) = opened("russian");
    assert_eq!(app.config.language, LanguageChoice::System);
    let _ = app.update(Message::SetTheme(ThemeChoice::Dark));
    let _ = app.update(Message::Query("ripgrep".into()));
    let _ = app.update(Message::Open("ripgrep".into()));
    let page = app.page;
    let detail = app.detail.clone();
    assert!(detail.is_some());
    for (choice, title) in [
        (LanguageChoice::Ru, "Настройки"),
        (LanguageChoice::En, "Settings"),
        (LanguageChoice::Ru, "Настройки"),
    ] {
        let _ = app.update(Message::SetLanguage(choice));
        assert_eq!(app.t().settings_title(), title);
        assert_eq!(app.page, page);
        assert_eq!(app.detail, detail);
        assert_eq!(app.query, "ripgrep");
        assert_eq!(Config::load(&app.paths).language, choice);
    }
    let mut restarted = Rustyard::boot_with_locale(app.paths.clone(), Locale::Ja).0;
    assert_eq!(restarted.locale(), Locale::Ru);
    assert_eq!(restarted.t().language_choice(LanguageChoice::System), "Как в системе");
    let _ = restarted.update(Message::SetLanguage(LanguageChoice::System));
    assert_eq!(restarted.locale(), Locale::Ja);
    let saved = Config::load(&restarted.paths);
    assert_eq!(saved.language, LanguageChoice::System);
    assert_eq!(saved.theme, ThemeChoice::Dark);
}

#[test]
fn the_batch_dialog_counts_only_downloads_and_keeps_unknown_sizes_visible() {
    use install::PackageJob;
    use rustyard_core::pkgmgr::Manager;
    let (_home, app) = opened("batch-sizes");
    let t = app.t();
    let renderer = visual::software_renderer();
    let labels = |plans| {
        let dialog = Dialog::Install {
            plans,
            intent: Intent::Copy,
            add_path: false,
            choices: None,
            blocked: None,
        };
        visual::lay_out(app.dialog_view(&dialog), iced::Size::new(532., 512.), &renderer)
            .1
            .into_iter()
            .map(|(label, _)| label)
            .collect::<Vec<_>>()
    };
    let download = |bytes| {
        let mut p = plan("a", Format::Zip);
        let Action::Download { size, .. } = &mut p.action else {
            unreachable!()
        };
        *size = bytes;
        p
    };
    let package = |job| Plan {
        action: Action::Package {
            manager: Manager::Cargo,
            package: "b".into(),
            job,
        },
        verification: Verification::PackageManager,
        ..plan("b", Format::Zip)
    };
    let adopt = package(PackageJob::Adopt);
    let known = t.dialog_download_total(t.common_mb(t.decimal(128.0)));
    assert!(labels(vec![download(42_000_000), download(86_000_000)]).contains(&known));
    let mixed = labels(vec![
        download(1_999_999),
        package(PackageJob::Install),
        download(0),
        adopt.clone(),
    ]);
    assert!(mixed.contains(&t.dialog_download_partial(t.common_mb(t.decimal(1.9)), 2)));
    let unknown = labels(vec![download(0), package(PackageJob::Update)]);
    assert!(unknown.contains(&t.dialog_download_unknown(2)));
    assert!(!unknown.contains(&t.dialog_download_total(t.library_storage_bytes(0))));
    let tiny = t.dialog_download_total(t.library_storage_bytes(7));
    assert!(labels(vec![download(7), adopt.clone()]).contains(&tiny));
    assert!(!labels(vec![download(7)]).contains(&tiny));
    assert!(!labels(vec![adopt.clone(), adopt]).contains(&t.dialog_download_unknown(2)));
    let large = u128::from(u64::MAX) * 2;
    assert!(
        labels(vec![download(u64::MAX), download(u64::MAX)])
            .contains(&t.dialog_download_total(t.file_size(large, false)))
    );
}

#[test]
fn russian_batch_confirmation_keeps_all_twenty_one_plans() {
    let (_home, mut app) = opened("russian-batch");
    let _ = app.update(Message::SetLanguage(LanguageChoice::Ru));
    let selected = ids(&app, 21);
    let plans = selected.iter().map(|id| Ok(plan(id, Format::Msi))).collect();
    let _ = app.update(Message::PlansReady(Vec::new(), plans, Intent::Copy, None));
    let Some(Dialog::Install { plans, .. }) = &app.dialog else {
        panic!("expected confirmation")
    };
    assert_eq!(plans.len(), 21);
    assert!(plans.iter().map(|p| &p.id).eq(&selected));
    let renderer = visual::software_renderer();
    let dialog = app.dialog_view(app.dialog.as_ref().unwrap());
    assert!(
        visual::lay_out(dialog, iced::Size::new(532., 512.), &renderer)
            .1
            .iter()
            .any(|(label, _)| label == "К загрузке · 21\u{a0}Б")
    );
    let _ = app.view();
    let _ = app.update(Message::Cancel);
    assert!(app.dialog.is_none() && app.busy.is_empty());
}

fn updated_while_open(app: &mut Rustyard, id: &str) {
    let _ = app.update(Message::Done {
        run: 0,
        update: true,
        installs: vec![(id.into(), Ok(receipt(id, &[])))],
        notes: Vec::new(),
        still_open: vec![StillRunning::new(id, id, "0.9", "1")],
    });
}

#[test]
fn an_app_updated_while_open_offers_to_restart_it() {
    let (_home, mut app) = opened("still-open");
    let id = ids(&app, 1).remove(0);
    updated_while_open(&mut app, &id);
    assert!(app.notice.is_none(), "the card says it: {:?}", app.notice);
    assert_eq!(app.still_open.len(), 1);

    assert_eq!(app.update(Message::RestartApp(id.clone())).units(), 1);
    assert_eq!(app.update(Message::RestartApp(id.clone())).units(), 0, "asked once");

    for (closed, says) in [
        (Ok(Closed::Declined), "did not get permission"),
        (Ok(Closed::Asking), "still open"),
        (Err("no such program".into()), "no such program"),
    ] {
        assert_eq!(app.update(Message::AppClosed(id.clone(), closed)).units(), 0);
        let (msg, error) = app.notice.take().expect("why it was not restarted");
        assert!(msg.contains(says) && error, "{msg}");
        assert!(!app.still_open[0].closing, "it can be tried again");
    }

    assert_eq!(
        app.update(Message::AppClosed(id.clone(), Ok(Closed::Yes))).units(),
        1,
        "the new version opens"
    );
    assert!(app.still_open.is_empty());
}

#[test]
fn a_restart_offer_can_be_closed_and_the_next_update_replaces_it() {
    let (_home, mut app) = opened("still-open-close");
    let id = ids(&app, 1).remove(0);
    updated_while_open(&mut app, &id);
    updated_while_open(&mut app, &id);
    assert_eq!(app.still_open.len(), 1, "one offer for each app");
    let _ = app.update(Message::LeaveOpen(id.clone()));
    assert!(app.still_open.is_empty());
    assert_eq!(app.update(Message::RestartApp(id)).units(), 0);
}

#[test]
fn the_restart_of_rustyard_says_what_it_waits_for() {
    let (_home, mut app) = opened("restart-waits");
    assert_eq!(app.restart_waits_for(), None);
    let two = ids(&app, 2);
    let name = app.index.app(&two[0]).unwrap().manifest.name.clone();
    app.busy.insert(two[0].clone(), "Updating…");
    assert_eq!(
        app.restart_waits_for(),
        Some(format!("You can restart when {name} is done"))
    );
    app.busy.insert(two[1].clone(), "Updating…");
    assert_eq!(
        app.restart_waits_for().as_deref(),
        Some("You can restart when 2 apps are done")
    );
}
