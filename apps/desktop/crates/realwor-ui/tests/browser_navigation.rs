//! Browser navigation integration tests driven through `AppState` with a real
//! loopback HTTP server: address-bar loads, link following via resolved hrefs,
//! `location`/anchor-click navigation, history (Back/Forward/Reload/Home),
//! redirects, cookies shared by loader + `fetch`, unsupported schemes and
//! failure handling, and basic form controls.

mod support;

use std::sync::Arc;
use std::time::{Duration, Instant};

use realwor_ui::state::AppState;
use support::{html_response, http_response, BrowserServer, TestDir};

fn test_state(name: &str) -> (TestDir, AppState) {
    let dir = TestDir::new(name);
    let workspace = dir.workspace();
    let state = AppState::new(workspace);
    (dir, state)
}

fn wait_until(
    state: &mut AppState,
    timeout: Duration,
    mut done: impl FnMut(&AppState) -> bool,
) -> bool {
    let start = Instant::now();
    loop {
        state.pump_backend();
        if done(state) {
            return true;
        }
        if start.elapsed() > timeout {
            return false;
        }
        std::thread::sleep(Duration::from_millis(4));
    }
}

fn wait_for_idle(state: &mut AppState) {
    assert!(
        wait_until(state, Duration::from_secs(20), |state| !state
            .browser
            .fetching),
        "browser navigation did not finish: status={:?}",
        state.browser.status
    );
}

fn load_url(state: &mut AppState, url: &str) {
    state.browser.url_input = url.to_owned();
    if let Err(error) = state.start_browser_fetch() {
        panic!("start_browser_fetch({url}) failed: {error}");
    }
    wait_for_idle(state);
}

#[test]
fn browser_loads_follows_links_and_supports_back_forward_reload_home() {
    let server = BrowserServer::start(|request| match request.path.as_str() {
        "/" => html_response(
            "<html><head><title>Home A</title></head><body><h1>Home A</h1>\
             <a href=\"/next\">Next page</a>\
             <a href=\"mailto:nobody@example.com\">Mail</a></body></html>",
        ),
        "/next" => html_response(
            "<html><head><title>Second B</title></head><body><h1>Second B</h1></body></html>",
        ),
        _ => http_response("404 Not Found", "text/plain", &[], "not found"),
    });
    let (_dir, mut state) = test_state("browser-links");
    // Startup renders the built-in sample page as history entry 0.
    assert_eq!(state.browser.history.len(), 1);
    assert_eq!(state.browser.history_index, 0);
    assert!(state.browser.history[0].html.is_some());
    assert!(state.browser.current_url.is_none());

    load_url(&mut state, &server.url("/"));
    assert_eq!(
        state.browser.current_url.as_deref(),
        Some(server.url("/").as_str())
    );
    assert_eq!(state.browser.history.len(), 2);
    assert_eq!(state.browser.history_index, 1);
    assert_eq!(
        state.browser.snapshot.as_ref().expect("snapshot").title,
        "Home A"
    );
    assert!(state.browser.can_back());
    assert!(!state.browser.can_forward());

    // The links list exposes resolved hrefs; unsupported schemes carry errors.
    let next_url = server.url("/next");
    let link = state
        .browser
        .links
        .iter()
        .find(|link| link.text == "Next page")
        .expect("Next page link");
    assert_eq!(link.url.as_deref(), Some(next_url.as_str()));
    assert!(link.error.is_none());
    assert!(link.is_navigable());
    let mail = state
        .browser
        .links
        .iter()
        .find(|link| link.href.starts_with("mailto:"))
        .expect("mailto link");
    assert!(mail.url.is_none());
    assert!(mail
        .error
        .as_deref()
        .unwrap_or("")
        .to_lowercase()
        .contains("unsupported"));
    // Link layout boxes are exposed for canvas click hit-testing.
    let boxed = state
        .browser
        .hit_targets
        .iter()
        .find(|target| target.node == link.node)
        .expect("link should have a layout box");
    let center_x = boxed.x + boxed.width / 2.0;
    let center_y = boxed.y + boxed.height / 2.0;
    assert_eq!(state.browser.hit_test(center_x, center_y), Some(link.node));

    // Follow the link through the host click path (default activation queues
    // the navigation request; the host drains it and calls load_link).
    let index = state
        .browser
        .links
        .iter()
        .position(|link| link.text == "Next page")
        .expect("next link index");
    state.click_browser_link(index).expect("click link");
    wait_for_idle(&mut state);
    assert_eq!(
        state.browser.current_url.as_deref(),
        Some(next_url.as_str())
    );
    assert_eq!(
        state.browser.snapshot.as_ref().expect("snapshot").title,
        "Second B"
    );
    assert_eq!(state.browser.history.len(), 3);
    assert_eq!(state.browser.history_index, 2);
    assert!(state.browser.can_back());
    assert!(!state.browser.can_forward());

    // Back restores the previous page and keeps the forward entry.
    state.browser_back().expect("back");
    wait_for_idle(&mut state);
    assert_eq!(
        state.browser.current_url.as_deref(),
        Some(server.url("/").as_str())
    );
    assert_eq!(state.browser.history_index, 1);
    assert_eq!(
        state.browser.snapshot.as_ref().expect("snapshot").title,
        "Home A"
    );
    assert!(state.browser.can_back());
    assert!(state.browser.can_forward());

    // Forward returns to /next without adding a history entry.
    state.browser_forward().expect("forward");
    wait_for_idle(&mut state);
    assert_eq!(
        state.browser.current_url.as_deref(),
        Some(next_url.as_str())
    );
    assert_eq!(state.browser.history.len(), 3);
    assert_eq!(state.browser.history_index, 2);

    // Reload re-fetches the current URL and replaces its history entry.
    let before = server.request_count("/next");
    state.browser_reload().expect("reload");
    wait_for_idle(&mut state);
    assert_eq!(server.request_count("/next"), before + 1);
    assert_eq!(state.browser.history.len(), 3);
    assert_eq!(state.browser.history_index, 2);

    // Home renders the built-in sample page as a new inline history entry.
    state.browser_home().expect("home");
    assert!(!state.browser.fetching);
    assert!(state.browser.current_url.is_none());
    assert_eq!(state.browser.history.len(), 4);
    assert_eq!(state.browser.history_index, 3);
    assert!(state.browser.snapshot.is_some());
    assert!(state.browser.can_back());
    assert!(state.browser.can_forward() == false);

    // Back from the inline Home page loads the previous URL entry.
    state.browser_back().expect("back to URL");
    wait_for_idle(&mut state);
    assert_eq!(
        state.browser.current_url.as_deref(),
        Some(next_url.as_str())
    );
    assert_eq!(state.browser.history_index, 2);

    // Two more Backs reach the inline sample entry; the last one is
    // synchronous (no network) and restores the sample page.
    state.browser_back().expect("back to /");
    wait_for_idle(&mut state);
    assert_eq!(
        state.browser.current_url.as_deref(),
        Some(server.url("/").as_str())
    );
    assert_eq!(state.browser.history_index, 1);
    let requests_before_inline = server.requests().len();
    state.browser_back().expect("back to inline sample");
    assert!(!state.browser.fetching);
    assert!(state.browser.current_url.is_none());
    assert_eq!(state.browser.history_index, 0);
    assert!(!state.browser.can_back());
    assert!(state.browser.can_forward());
    assert_eq!(
        state
            .browser
            .snapshot
            .as_ref()
            .expect("sample snapshot")
            .title,
        "built-in sample page"
    );
    assert_eq!(
        server.requests().len(),
        requests_before_inline,
        "loading an inline history entry must not touch the network"
    );

    // Forward from the inline entry fetches / again and restores the handler.
    state.browser_forward().expect("forward to /");
    wait_for_idle(&mut state);
    assert_eq!(
        state.browser.current_url.as_deref(),
        Some(server.url("/").as_str())
    );
    assert_eq!(state.browser.history_index, 1);
}

#[test]
fn browser_follows_script_location_and_anchor_click_navigation() {
    let server = BrowserServer::start(|request| match request.path.as_str() {
        "/start" => html_response(
            "<html><head><title>Start</title></head><body>\
             <script>location.href = '/next';</script></body></html>",
        ),
        "/next" => html_response("<html><head><title>Next</title></head><body>next</body></html>"),
        "/clicker" => html_response(
            "<html><head><title>Clicker</title></head><body>\
             <a id=\"go\" href=\"/clicked\">Go</a>\
             <script>document.getElementById('go').click();</script></body></html>",
        ),
        "/clicked" => {
            html_response("<html><head><title>Clicked</title></head><body>clicked</body></html>")
        }
        "/links" => html_response(
            "<html><head><title>Links</title></head><body>\
             <a id=\"target\" href=\"/target\">Target</a></body></html>",
        ),
        "/target" => {
            html_response("<html><head><title>Target</title></head><body>target</body></html>")
        }
        _ => http_response("404 Not Found", "text/plain", &[], "not found"),
    });
    let (_dir, mut state) = test_state("browser-auto");

    // A script assigning location.href navigates after scripts run.
    load_url(&mut state, &server.url("/start"));
    assert_eq!(
        state.browser.current_url.as_deref(),
        Some(server.url("/next").as_str())
    );
    assert_eq!(
        state.browser.snapshot.as_ref().expect("snapshot").title,
        "Next"
    );
    assert_eq!(server.request_count("/start"), 1);
    assert_eq!(server.request_count("/next"), 1);
    // Both pages became history entries.
    assert!(state
        .browser
        .history
        .iter()
        .any(|entry| entry.url.as_deref() == Some(server.url("/start").as_str())));
    assert!(state
        .browser
        .history
        .iter()
        .any(|entry| entry.url.as_deref() == Some(server.url("/next").as_str())));

    // A script calling anchor.click() queues and follows the anchor's href.
    load_url(&mut state, &server.url("/clicker"));
    assert_eq!(
        state.browser.current_url.as_deref(),
        Some(server.url("/clicked").as_str())
    );
    assert_eq!(
        state.browser.snapshot.as_ref().expect("snapshot").title,
        "Clicked"
    );

    // A host-dispatched click on an anchor runs the same default activation.
    load_url(&mut state, &server.url("/links"));
    let node = state
        .browser
        .links
        .iter()
        .find(|link| link.text == "Target")
        .expect("Target link")
        .node;
    state.click_browser_node(node).expect("host click");
    wait_for_idle(&mut state);
    assert_eq!(
        state.browser.current_url.as_deref(),
        Some(server.url("/target").as_str())
    );
    assert_eq!(
        state.browser.snapshot.as_ref().expect("snapshot").title,
        "Target"
    );

    // A host that dispatches an event directly on the live runtime (without
    // the state helpers) still gets its queued navigation followed by the
    // backend pump.
    load_url(&mut state, &server.url("/links"));
    let node = state
        .browser
        .links
        .iter()
        .find(|link| link.text == "Target")
        .expect("Target link")
        .node;
    state
        .browser
        .runtime
        .as_mut()
        .expect("live runtime")
        .dispatch_event(node, "click")
        .expect("direct host click");
    wait_for_idle(&mut state);
    assert_eq!(
        state.browser.current_url.as_deref(),
        Some(server.url("/target").as_str())
    );
}

#[test]
fn browser_blocks_automatic_navigation_loops() {
    let server = BrowserServer::start(|request| match request.path.as_str() {
        "/self" => html_response(
            "<html><head><title>Self</title></head><body>\
             <script>location.href = '/self';</script></body></html>",
        ),
        "/a" => html_response(
            "<html><head><title>A</title></head><body>\
             <script>location.href = '/b';</script></body></html>",
        ),
        "/b" => html_response(
            "<html><head><title>B</title></head><body>\
             <script>location.href = '/a';</script></body></html>",
        ),
        path if path.starts_with("/chain/") => {
            let next = path
                .trim_start_matches("/chain/")
                .parse::<u32>()
                .unwrap_or(0)
                + 1;
            html_response(&format!(
                "<html><head><title>Chain {next}</title></head><body>\
                 <script>location.href = '/chain/{next}';</script></body></html>"
            ))
        }
        _ => http_response("404 Not Found", "text/plain", &[], "not found"),
    });
    let (_dir, mut state) = test_state("browser-loop");

    // A page that navigates to its own URL is blocked immediately.
    load_url(&mut state, &server.url("/self"));
    assert!(
        state.browser.is_error,
        "self-navigation must be reported: {:?}",
        state.browser.status
    );
    assert!(
        state
            .browser
            .status
            .as_deref()
            .unwrap_or("")
            .to_lowercase()
            .contains("loop"),
        "status: {:?}",
        state.browser.status
    );
    assert_eq!(
        state.browser.current_url.as_deref(),
        Some(server.url("/self").as_str())
    );
    assert_eq!(server.request_count("/self"), 1);
    assert!(state.browser.snapshot.is_some());

    // A two-page ping-pong stops when /a would be revisited.
    load_url(&mut state, &server.url("/a"));
    assert!(
        state
            .browser
            .status
            .as_deref()
            .unwrap_or("")
            .to_lowercase()
            .contains("loop"),
        "status: {:?}",
        state.browser.status
    );
    assert_eq!(
        state.browser.current_url.as_deref(),
        Some(server.url("/b").as_str())
    );
    assert_eq!(server.request_count("/a"), 1);
    assert_eq!(server.request_count("/b"), 1);

    // A chain of unique automatic navigations stops at the cap instead of
    // running forever.
    load_url(&mut state, &server.url("/chain/0"));
    assert!(
        state
            .browser
            .status
            .as_deref()
            .unwrap_or("")
            .to_lowercase()
            .contains("loop"),
        "status: {:?}",
        state.browser.status
    );
    assert_eq!(
        state.browser.current_url.as_deref(),
        Some(server.url("/chain/8").as_str())
    );
    for step in 1..=8 {
        assert_eq!(
            server.request_count(&format!("/chain/{step}")),
            1,
            "chain step {step} should be loaded once"
        );
    }
    assert_eq!(
        server.request_count("/chain/9"),
        0,
        "the automatic navigation cap must stop the chain before /chain/9"
    );
}

#[test]
fn browser_tracks_final_url_after_redirects_and_resolves_relative_links() {
    let server = BrowserServer::start(|request| match request.path.as_str() {
        "/old" => http_response(
            "302 Found",
            "text/plain",
            &[("Location", "/dir/final/page")],
            "",
        ),
        "/dir/final/page" => html_response(
            "<html><head><title>Final</title></head><body>\
             <a href=\"child.html\">Child</a></body></html>",
        ),
        "/dir/final/child.html" => {
            html_response("<html><head><title>Child</title></head><body>child</body></html>")
        }
        _ => http_response("404 Not Found", "text/plain", &[], "not found"),
    });
    let (_dir, mut state) = test_state("browser-redirect");
    load_url(&mut state, &server.url("/old"));
    // The requested URL is remembered for display; the final URL is current.
    assert_eq!(
        state.browser.requested_url.as_deref(),
        Some(server.url("/old").as_str())
    );
    assert_eq!(
        state.browser.current_url.as_deref(),
        Some(server.url("/dir/final/page").as_str())
    );
    assert_eq!(
        state.browser.base_url.as_ref().map(|url| url.as_string()),
        Some(server.url("/dir/final/page"))
    );
    assert_eq!(
        state.browser.snapshot.as_ref().expect("snapshot").title,
        "Final"
    );
    // Relative links resolve against the final URL, not against /old.
    let child = state
        .browser
        .links
        .iter()
        .find(|link| link.text == "Child")
        .expect("Child link");
    assert_eq!(
        child.url.as_deref(),
        Some(server.url("/dir/final/child.html").as_str())
    );
    // History stores the final URL, so Back/Reload fetch it directly.
    let entry = state.browser.history.last().expect("history entry");
    assert_eq!(
        entry.url.as_deref(),
        Some(server.url("/dir/final/page").as_str())
    );
    let index = state
        .browser
        .links
        .iter()
        .position(|link| link.text == "Child")
        .expect("Child link index");
    state.click_browser_link(index).expect("click Child");
    wait_for_idle(&mut state);
    assert_eq!(
        state.browser.current_url.as_deref(),
        Some(server.url("/dir/final/child.html").as_str())
    );
    assert_eq!(
        state.browser.snapshot.as_ref().expect("snapshot").title,
        "Child"
    );
}

#[test]
fn browser_rejects_unsupported_schemes_and_keeps_previous_page_on_failure() {
    let server = BrowserServer::start(|request| match request.path.as_str() {
        "/good" => html_response(
            "<html><head><title>Good</title></head><body>\
             <a href=\"/next\">Next</a></body></html>",
        ),
        "/links" => html_response(
            "<html><head><title>Links</title></head><body>\
             <a href=\"mailto:ada@example.com\">Mail</a>\
             <a href=\"/next\">Next</a></body></html>",
        ),
        "/next" => html_response("<html><head><title>Next</title></head><body>next</body></html>"),
        _ => http_response("404 Not Found", "text/plain", &[], "missing"),
    });
    let (_dir, mut state) = test_state("browser-errors");
    load_url(&mut state, &server.url("/good"));
    let good_rev = state.browser.snapshot_rev;
    let good_url = state.browser.current_url.clone();
    let good_title = state
        .browser
        .snapshot
        .as_ref()
        .expect("snapshot")
        .title
        .clone();
    let good_history = (state.browser.history.len(), state.browser.history_index);

    // Unsupported address-bar schemes are rejected before any worker starts.
    state.browser.url_input = "ftp://example.com/".to_owned();
    let error = state
        .start_browser_fetch()
        .expect_err("ftp must be rejected");
    assert!(error.contains("http://"), "error: {error}");
    state.browser.url_input = "   ".to_owned();
    assert!(state.start_browser_fetch().is_err());

    // A failed load (404) keeps the previous snapshot, URL and history slot.
    state.browser.url_input = server.url("/missing");
    state.start_browser_fetch().expect("404 attempt starts");
    wait_for_idle(&mut state);
    assert!(state.browser.is_error);
    assert!(
        state
            .browser
            .status
            .as_deref()
            .unwrap_or("")
            .contains("Fetch failed"),
        "status: {:?}",
        state.browser.status
    );
    assert_eq!(
        state.browser.snapshot_rev, good_rev,
        "the previous snapshot must be kept on failure"
    );
    assert_eq!(state.browser.current_url, good_url);
    assert_eq!(
        state.browser.snapshot.as_ref().expect("snapshot").title,
        good_title
    );
    assert_eq!(
        (state.browser.history.len(), state.browser.history_index),
        good_history
    );
    assert!(!state.browser.fetching);

    // A mailto: anchor is listed with its error; clicking it reports the
    // scheme error and never reaches the network or changes the frame.
    load_url(&mut state, &server.url("/links"));
    let rev = state.browser.snapshot_rev;
    let history = (state.browser.history.len(), state.browser.history_index);
    let requests_before = server.requests().len();
    let mail_index = state
        .browser
        .links
        .iter()
        .position(|link| link.href.starts_with("mailto:"))
        .expect("mailto link");
    assert!(state.browser.links[mail_index].url.is_none());
    assert!(state.browser.links[mail_index].error.is_some());
    state
        .click_browser_link(mail_index)
        .expect("clicking the anchor is a host event");
    assert!(state.browser.is_error);
    assert!(
        state
            .browser
            .status
            .as_deref()
            .unwrap_or("")
            .to_lowercase()
            .contains("unsupported"),
        "status: {:?}",
        state.browser.status
    );
    assert_eq!(
        state.browser.snapshot_rev, rev,
        "a rejected scheme must keep the previous snapshot"
    );
    assert_eq!(
        (state.browser.history.len(), state.browser.history_index),
        history
    );
    assert_eq!(
        server.requests().len(),
        requests_before,
        "unsupported schemes must not issue network requests"
    );
    assert_eq!(
        state.browser.current_url.as_deref(),
        Some(server.url("/links").as_str())
    );
}

#[test]
fn browser_shares_cookies_between_page_loads_and_script_fetch() {
    let server = BrowserServer::start(|request| match request.path.as_str() {
        "/set" => http_response(
            "200 OK",
            "text/html; charset=utf-8",
            &[("Set-Cookie", "sid=abc123; Path=/; HttpOnly")],
            "<html><head><title>Set</title></head><body>\
             <a href=\"/check\">Check cookie</a></body></html>",
        ),
        "/check" => {
            let seen = request.cookie.clone().unwrap_or_else(|| "none".to_owned());
            html_response(&format!(
                "<html><head><title>Check</title></head><body>\
                 <p id=\"seen\">cookie:{seen}</p></body></html>"
            ))
        }
        "/fetch" => html_response(
            r#"<html><head><title>Fetch</title></head><body>
               <div id="out">pending</div>
               <script>
                 fetch(location.origin + '/check')
                   .then(r => r.text())
                   .then(text => { document.getElementById('out').textContent = text; });
               </script></body></html>"#,
        ),
        _ => http_response("404 Not Found", "text/plain", &[], "not found"),
    });
    let (_dir, mut state) = test_state("browser-cookies");
    load_url(&mut state, &server.url("/set"));
    // The live runtime and the tab share the same cookie jar; the loader the
    // worker used was built from that jar too.
    {
        let runtime = state.browser.runtime.as_ref().expect("runtime");
        assert!(
            Arc::ptr_eq(&runtime.cookies(), &state.browser.cookies),
            "BrowserRuntime and the tab must share one cookie jar"
        );
    }

    // Following a link sends the cookie stored by the /set document.
    let index = state
        .browser
        .links
        .iter()
        .position(|link| link.text == "Check cookie")
        .expect("Check cookie link");
    state.click_browser_link(index).expect("click link");
    wait_for_idle(&mut state);
    assert_eq!(
        server.cookie_for("/check").as_deref(),
        Some("sid=abc123"),
        "page load must send the shared cookie"
    );
    let seen = {
        let runtime = state.browser.runtime.as_ref().expect("runtime");
        let document = runtime.document.borrow();
        let node = document.find_by_id("seen").expect("#seen");
        document.text_content(node)
    };
    assert_eq!(seen, "cookie:sid=abc123");

    // A page's fetch('/check') uses the same jar, so /check sees the cookie.
    load_url(&mut state, &server.url("/fetch"));
    assert_eq!(
        server.cookie_for("/check").as_deref(),
        Some("sid=abc123"),
        "script fetch must send the shared cookie"
    );
    let out = {
        let runtime = state.browser.runtime.as_ref().expect("runtime");
        let document = runtime.document.borrow();
        let node = document.find_by_id("out").expect("#out");
        document.text_content(node)
    };
    assert!(
        out.contains("cookie:sid=abc123"),
        "script fetch should have filled #out, got: {out:?}"
    );
}

#[test]
fn browser_exposes_form_controls_and_dispatches_form_events() {
    let server = BrowserServer::start(|request| match request.path.as_str() {
        "/form" => html_response(
            r#"<html><head><title>Form</title></head><body>
               <form id="f">
                 <input id="name" name="name" value="Ada">
                 <input id="agree" name="agree" type="checkbox">
                 <select id="color" name="color">
                   <option value="red">Red</option>
                   <option value="blue">Blue</option>
                 </select>
                 <textarea id="bio" name="bio">hello</textarea>
                 <button id="send" type="button">Send</button>
               </form>
               <div id="out">idle</div>
               <script>
                 document.getElementById('agree').addEventListener('change', () => {
                   document.getElementById('out').textContent = 'agree:' + document.getElementById('agree').checked;
                 });
                 document.getElementById('send').addEventListener('click', () => {
                   document.getElementById('out').textContent = 'sent:' + document.getElementById('name').value;
                 });
               </script>
             </body></html>"#,
        ),
        _ => http_response("404 Not Found", "text/plain", &[], "not found"),
    });
    let (_dir, mut state) = test_state("browser-forms");
    load_url(&mut state, &server.url("/form"));

    let entries_now = state.browser.form_entries.clone();
    assert!(
        entries_now.contains(&("name".to_owned(), "Ada".to_owned())),
        "form entries: {entries_now:?}"
    );
    assert!(
        entries_now.contains(&("color".to_owned(), "red".to_owned())),
        "form entries: {entries_now:?}"
    );
    assert!(
        entries_now.contains(&("bio".to_owned(), "hello".to_owned())),
        "form entries: {entries_now:?}"
    );
    assert!(
        !entries_now.iter().any(|(name, _)| name == "agree"),
        "an unchecked checkbox is not a successful control: {entries_now:?}"
    );
    assert!(state
        .browser
        .controls
        .iter()
        .any(|control| control.kind == "button" && control.label == "Send"));

    // Editing a text control from the panel path updates the DOM value and the
    // form data, and re-renders the frame without navigating.
    let name_node = state
        .browser
        .controls
        .iter()
        .find(|control| control.name == "name")
        .expect("name control")
        .node;
    state
        .set_browser_control_value(name_node, "Grace")
        .expect("set text value");
    let entries_now = state.browser.form_entries.clone();
    assert!(
        entries_now.contains(&("name".to_owned(), "Grace".to_owned())),
        "form entries after edit: {entries_now:?}"
    );

    // Clicking a checkbox toggles it, dispatches input/change, and runs the
    // page's change listener.
    let agree_node = state
        .browser
        .controls
        .iter()
        .find(|control| control.name == "agree")
        .expect("agree control")
        .node;
    state
        .click_browser_node(agree_node)
        .expect("click checkbox");
    let entries_now = state.browser.form_entries.clone();
    assert!(
        entries_now.contains(&("agree".to_owned(), "on".to_owned())),
        "form entries after checking: {entries_now:?}"
    );
    let agree_checked = state
        .browser
        .controls
        .iter()
        .find(|control| control.name == "agree")
        .expect("agree control")
        .checked;
    assert_eq!(agree_checked, Some(true));

    // Clicking the button runs the page's click listener; the DOM text update
    // is shown by re-rendering the current document from the live runtime.
    let before_rev = state.browser.snapshot_rev;
    let send_node = state
        .browser
        .controls
        .iter()
        .find(|control| control.kind == "button" && control.label == "Send")
        .expect("send control")
        .node;
    state.click_browser_node(send_node).expect("click button");
    assert!(
        state.browser.snapshot_rev > before_rev,
        "host events with no navigation should re-render the current DOM"
    );
    let out = {
        let runtime = state.browser.runtime.as_ref().expect("runtime");
        let document = runtime.document.borrow();
        let node = document.find_by_id("out").expect("#out");
        document.text_content(node)
    };
    assert_eq!(out, "sent:Grace");
    assert!(
        !state.browser.is_error,
        "status: {:?}",
        state.browser.status
    );
}
