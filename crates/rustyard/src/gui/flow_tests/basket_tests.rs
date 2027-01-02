use super::*;

fn select(app: &mut Rustyard, ids: &[&str]) {
    for &id in ids {
        let _ = app.update(Message::SetBasket(id.into(), true));
    }
}

fn prepared(app: &mut Rustyard, ids: &[&str]) {
    let plans = ids.iter().map(|id| Ok(plan(id, Format::Zip))).collect();
    let ids = ids.iter().map(|&id| id.to_owned()).collect();
    let _ = app.update(Message::PlansReady(ids, plans, Intent::Basket, None));
}

#[test]
fn basket_keeps_distinct_ids_across_search_details_and_pack_changes() {
    let (_home, mut app) = opened("basket-pages");
    let _ = app.update(Message::Query("grep".into()));
    select(&mut app, &["ripgrep", "ripgrep"]);
    let _ = app.update(Message::Nav(Page::Browse));
    app.plans.insert("bat".into(), Ok(plan("bat", Format::Zip)));
    let _ = app.update(Message::Open("bat".into()));
    let (label, action) = app.basket_action(app.index.app("bat").unwrap()).unwrap();
    assert_eq!(label, app.t().basket_add());
    let _ = app.update(action);
    let _ = app.update(Message::Back);
    let _ = app.update(Message::ShowPack(0));
    let _ = app.update(Message::PickTool("bat".into(), false));
    let _ = app.update(Message::Nav(Page::Basket));
    assert_eq!(app.basket_ids(), ["bat", "ripgrep"]);
    let (label, action) = app.basket_action(app.index.app("bat").unwrap()).unwrap();
    assert_eq!(label, app.t().basket_remove());
    let _ = app.update(action);
    assert_eq!(app.basket_ids(), ["ripgrep"]);
    let _ = app.update(Message::ClearBasket);
    assert!(app.basket.is_empty());
    let _ = app.update(Message::ReviewBasket);
    assert_eq!(app.runs, 0);
    assert!(app.busy.is_empty());
}

#[test]
fn basket_skips_installed_busy_missing_and_unavailable_apps() {
    let (_home, mut app) = opened("basket-ineligible");
    let _ = app.update(Message::Present(vec![present("bat")]));
    app.receipts.push(receipt("ripgrep", &[]));
    app.busy.insert("fd".into(), "Installing…");
    app.plans.insert("uv".into(), Err("no download".into()));
    select(&mut app, &["missing", "bat", "ripgrep", "fd", "uv"]);
    assert!(app.basket.is_empty());
    app.busy.clear();
    select(&mut app, &["fd"]);
    let apps = &mut Arc::make_mut(&mut app.index).apps;
    apps.iter_mut().find(|a| a.id() == "fd").unwrap().manifest.kind = Kind::Library;
    assert!(app.basket_ids().is_empty());
    Arc::make_mut(&mut app.index).apps.retain(|a| a.id() != "fd");
    assert!(app.basket_ids().is_empty());
    let _ = app.basket_view();
    let _ = app.update(Message::SetBasket("fd".into(), false));
    assert!(app.basket.is_empty());
}

#[test]
fn basket_always_reviews_verified_downloads_without_taking_over_commands() {
    let (_home, mut app) = opened("basket-confirm");
    app.found = Some(vec![found("grep", "ripgrep", Relation::Partial, None)]);
    select(&mut app, &["ripgrep", "bat"]);
    let _ = app.update(Message::SetBasket("bat".into(), false));
    prepared(&mut app, &["bat", "ripgrep"]);
    assert!(matches!(
        app.dialog.as_ref(),
        Some(Dialog::Install { plans, intent: Intent::Basket, choices: None, .. })
            if plans.len() == 1 && plans[0].id == "ripgrep"
    ));
    let _ = app.update(Message::Cancel);
    assert!(app.dialog.is_none());
    assert_eq!(app.runs, 0);
    assert_eq!(app.basket_ids(), ["ripgrep"]);
    prepared(&mut app, &["ripgrep"]);
    let _ = app.update(Message::Present(vec![present("ripgrep")]));
    let _ = app.update(Message::Confirm);
    assert!(app.dialog.is_none());
    assert_eq!(app.runs, 0);
    assert!(app.basket_ids().is_empty());
}

#[test]
fn clearing_the_basket_during_planning_discards_the_pending_install() {
    let (_home, mut app) = opened("basket-clear");
    select(&mut app, &["ripgrep", "bat"]);
    app.busy.insert("bat".into(), "Preparing…");
    let _ = app.update(Message::ClearBasket);
    prepared(&mut app, &["bat", "ripgrep"]);
    assert!(app.dialog.is_none());
    assert!(app.busy.is_empty());
    assert_eq!(app.runs, 0);
}

#[test]
fn basket_keeps_failed_items_for_retry_and_drops_successes() {
    let (_home, mut app) = opened("basket-retry");
    select(&mut app, &["bat", "ripgrep"]);
    let _ = app.update(Message::Done {
        run: 0,
        update: false,
        installs: vec![
            ("bat".into(), Ok(receipt("bat", &[]))),
            ("ripgrep".into(), Err(rustyard_core::Error::new("failed"))),
        ],
        notes: Vec::new(),
        still_open: Vec::new(),
    });
    assert_eq!(app.basket_ids(), ["ripgrep"]);
    assert_eq!(app.basket.len(), 1);
}
