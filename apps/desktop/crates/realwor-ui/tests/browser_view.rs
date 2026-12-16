//! Headless view test for the Browser tab's navigation controls: the real
//! `RealworApp` is driven through `egui_kittest` / AccessKit while the pages
//! come from a real loopback HTTP server.

mod support;

use std::time::Duration;

use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use realwor_ui::RealworApp;
use support::{html_response, http_response, BrowserServer, TestDir};

fn step_until(
    harness: &mut Harness<'static, RealworApp>,
    max_steps: usize,
    mut condition: impl FnMut(&RealworApp) -> bool,
) {
    for _ in 0..max_steps {
        harness.step();
        if condition(harness.state()) {
            return;
        }
        std::thread::sleep(Duration::from_millis(4));
    }
    let state = harness.state().state();
    panic!(
        "condition not reached within {max_steps} steps: fetching={} current_url={:?} status={:?}",
        state.browser.fetching, state.browser.current_url, state.browser.status
    );
}

#[test]
fn browser_tab_loads_links_and_navigates_with_toolbar_buttons() {
    let server = BrowserServer::start(|request| match request.path.as_str() {
        "/" => html_response(
            "<html><head><title>View Home</title></head><body>\
             <h1>View Home</h1><a href=\"/next\">Next page</a></body></html>",
        ),
        "/next" => html_response(
            "<html><head><title>View Next</title></head><body><h1>View Next</h1></body></html>",
        ),
        _ => http_response("404 Not Found", "text/plain", &[], "not found"),
    });
    let home_url = server.url("/");
    let next_url = server.url("/next");

    let dir = TestDir::new("browser-view");
    let workspace = dir.workspace();
    let mut harness = Harness::builder()
        .with_size(egui::vec2(1440.0, 900.0))
        .with_max_steps(120)
        .allow_missing_glyphs()
        .build_eframe(move |cc| RealworApp::new(cc, workspace));
    harness.run();

    // Open the Browser tab and check the new address-bar/toolbar widgets.
    harness.get_by_label("Browser").click();
    harness.run();
    assert_eq!(
        harness
            .state()
            .state()
            .active_tab()
            .map(|tab| tab.kind.clone()),
        Some(realwor_ui::state::TabKind::Browser)
    );
    for label in ["Back", "Forward", "Reload", "Home", "Load"] {
        harness.get_by_label(label);
    }
    // The legacy URL action label and the HTML renderer remain available.
    harness.get_by_label("Fetch & render");
    harness.get_by_label("Render HTML");
    harness.get_by_label("realwor-web snapshot");
    // Side panels for resolved links and form controls exist from the start.
    harness.get_by_label("PAGE LINKS");
    harness.get_by_label("FORM CONTROLS");

    // Type the server URL into the state-backed address field (the same field
    // the TextEdit edits) and press the real Load button.
    harness.state_mut().state_mut().browser.url_input = home_url.clone();
    harness.step();
    harness.get_by_label("Load").click();
    step_until(&mut harness, 1000, |app| {
        !app.state().browser.fetching
            && app.state().browser.current_url.as_deref() == Some(home_url.as_str())
    });
    {
        let state = harness.state().state();
        assert!(
            !state.browser.is_error,
            "status: {:?}",
            state.browser.status
        );
        assert_eq!(
            state.browser.snapshot.as_ref().expect("snapshot").title,
            "View Home"
        );
        assert_eq!(state.browser.history.len(), 2);
        assert_eq!(state.browser.history_index, 1);
    }
    // The resolved href is shown in the Page links list and is clickable.
    harness.get_by_label("Next page");
    harness.get_by_label(&next_url);

    // Click the link in the links list; the default anchor activation queues
    // navigation and the host loads /next.
    harness.get_by_label("Next page").click();
    step_until(&mut harness, 1000, |app| {
        !app.state().browser.fetching
            && app.state().browser.current_url.as_deref() == Some(next_url.as_str())
    });
    {
        let state = harness.state().state();
        assert_eq!(
            state.browser.snapshot.as_ref().expect("snapshot").title,
            "View Next"
        );
        assert_eq!(state.browser.history.len(), 3);
        assert_eq!(state.browser.history_index, 2);
    }

    // Toolbar Back returns to /, Forward returns to /next.
    harness.get_by_label("Back").click();
    step_until(&mut harness, 1000, |app| {
        !app.state().browser.fetching
            && app.state().browser.current_url.as_deref() == Some(home_url.as_str())
    });
    assert_eq!(
        harness.state().state().browser.history_index,
        1,
        "Back must keep the forward history entry"
    );
    harness.get_by_label("Forward").click();
    step_until(&mut harness, 1000, |app| {
        !app.state().browser.fetching
            && app.state().browser.current_url.as_deref() == Some(next_url.as_str())
    });

    // Toolbar Reload re-fetches the current URL and keeps the history size.
    let before = server.request_count("/next");
    harness.get_by_label("Reload").click();
    step_until(&mut harness, 1000, |app| {
        !app.state().browser.fetching && server.request_count("/next") > before
    });
    {
        let state = harness.state().state();
        assert_eq!(state.browser.history.len(), 3);
        assert_eq!(state.browser.history_index, 2);
        assert_eq!(
            state.browser.current_url.as_deref(),
            Some(next_url.as_str())
        );
    }

    // Toolbar Home renders the inline sample page (no URL, new history entry).
    harness.get_by_label("Home").click();
    step_until(&mut harness, 200, |app| {
        app.state().browser.current_url.is_none()
            && app.state().browser.history.len() == 4
            && !app.state().browser.fetching
    });
    {
        let state = harness.state().state();
        assert_eq!(state.browser.history_index, 3);
        assert_eq!(
            state
                .browser
                .snapshot
                .as_ref()
                .expect("sample snapshot")
                .title,
            "built-in sample page"
        );
    }

    // Back from the inline Home page reaches the /next URL entry again.
    harness.get_by_label("Back").click();
    step_until(&mut harness, 1000, |app| {
        !app.state().browser.fetching
            && app.state().browser.current_url.as_deref() == Some(next_url.as_str())
    });
}
