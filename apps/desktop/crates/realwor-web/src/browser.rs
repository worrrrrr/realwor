//! Browser runtime: bind the JavaScript interpreter to the HTML DOM.
//!
//! The runtime exposes a small but real DOM API to scripts:
//! `document.getElementById`, `createElement`, `createTextNode`, `body`,
//! node `textContent`, `id`, `className`, `children`, `getAttribute`,
//! `setAttribute`, `appendChild` and script execution.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use crate::css::Selector;
use crate::dom::{Document, LinkError, NavigationRequest, NodeId, NodeKind};
use crate::js::promise::DEFAULT_FETCH_TIMEOUT;
use crate::js::{EvalError, Interpreter, Value};
use crate::net::{Client, TrustStore};
use crate::url::Url;

pub(crate) type EventMap = HashMap<(NodeId, String), Vec<Value>>;

/// A JS value pointing at a DOM node in a shared document.
#[derive(Debug)]
pub struct DomHandle {
    pub(crate) document: Rc<RefCell<Document>>,
    pub(crate) node: NodeId,
    pub(crate) events: Rc<RefCell<EventMap>>,
}

impl DomHandle {
    pub fn node_id(&self) -> NodeId {
        self.node
    }

    pub fn document(&self) -> Rc<RefCell<Document>> {
        self.document.clone()
    }
}

pub(crate) fn dom_value(
    document: Rc<RefCell<Document>>,
    node: NodeId,
    events: Rc<RefCell<EventMap>>,
) -> Value {
    Value::DomNode(Rc::new(DomHandle {
        document,
        node,
        events,
    }))
}

/// A document plus its JavaScript execution environment.
pub struct BrowserRuntime {
    pub document: Rc<RefCell<Document>>,
    pub js: Interpreter,
    timers: Rc<RefCell<TimerState>>,
    events: Rc<RefCell<EventMap>>,
    location: Rc<RefCell<HashMap<String, Value>>>,
    fetch_client: Client,
}

impl BrowserRuntime {
    /// Create a runtime whose `fetch` validates HTTPS servers against the
    /// bundled Mozilla root program (`webpki-roots`).
    pub fn new(document: Document) -> Self {
        Self::with_trust(document, TrustStore::default())
    }

    /// Create a runtime whose `fetch` validates HTTPS servers against a
    /// caller-supplied trust store (a private CA, or a test CA). Plain HTTP
    /// requests ignore the store. `fetch` gets a fresh cookie jar.
    pub fn with_trust(document: Document, trust: TrustStore) -> Self {
        Self::with_client(document, Client::new(trust, DEFAULT_FETCH_TIMEOUT))
    }

    /// Create a runtime whose `fetch` uses the given HTTP client, sharing its
    /// trust store, timeout, redirect limit and cookie jar.
    ///
    /// This is the seam for sharing cookies with page loading: build the
    /// client from a [`crate::page::PageLoader`] with
    /// [`crate::page::PageLoader::client`], load the page, then create the
    /// runtime with that same client.
    pub fn with_client(document: Document, client: Client) -> Self {
        let document = Rc::new(RefCell::new(document));
        let mut js = Interpreter::new();
        let events = Rc::new(RefCell::new(HashMap::new()));
        let document_object = document_object(document.clone(), events.clone());
        js.define_global("document", document_object);
        // `location` is host-observable: assigning `href` (or calling
        // `assign`/`replace`) queues a navigation request on the document
        // instead of performing any network I/O. The host drains it with
        // [`BrowserRuntime::take_navigation_request`] and loads the target
        // itself (for example with [`crate::page::PageLoader::load_link`]).
        let (location_value, location) = location_object(document.clone(), events.clone());
        js.define_global("location", location_value);
        let timers = Rc::new(RefCell::new(TimerState {
            tasks: Vec::new(),
            next_id: 1,
        }));
        js.define_global("setTimeout", set_timeout_function(timers.clone()));
        js.define_global("clearTimeout", clear_timeout_function(timers.clone()));
        js.define_global("setInterval", set_interval_function(timers.clone()));
        js.define_global("clearInterval", clear_timeout_function(timers.clone()));
        js.install_fetch_with_client(client.clone());
        Self {
            document,
            js,
            timers,
            events,
            location,
            fetch_client: client,
        }
    }

    /// The base URL used for `location` and relative navigation requests.
    pub fn base_url(&self) -> Option<Url> {
        self.document.borrow().base_url().cloned()
    }

    /// Replace the base URL used for relative link/navigation resolution and
    /// refresh the read-only `location` components. Called by a host after it
    /// navigates (typically with a fresh runtime created from the loaded page).
    pub fn set_base_url(&mut self, base_url: Option<Url>) {
        self.document.borrow_mut().set_base_url(base_url.clone());
        let mut location = self.location.borrow_mut();
        set_location_fields(&mut location, base_url.as_ref());
    }

    /// Resolve a URL reference against the runtime's base URL.
    pub fn resolve_url(&self, href: &str) -> Result<String, LinkError> {
        self.document.borrow().resolve_href(href)
    }

    /// Remove and return the oldest navigation request queued by script
    /// (`location.href = ...`, `location.assign(...)`) or by a dispatched click
    /// on an `<a href>`. The engine never fetches the target itself.
    pub fn take_navigation_request(&mut self) -> Option<NavigationRequest> {
        self.document.borrow_mut().take_navigation()
    }

    /// All queued navigation requests, in order, without removing them.
    pub fn navigation_requests(&self) -> Vec<NavigationRequest> {
        self.document.borrow().pending_navigation().to_vec()
    }

    /// Collect form data as successful-control name/value pairs from one
    /// `<form>` (or any subtree), or from the whole document when `form` is
    /// `None`. No request is sent.
    pub fn form_entries(&self, form: Option<NodeId>) -> Vec<(String, String)> {
        let document = self.document.borrow();
        match form {
            Some(form) => document.form_entries(form),
            None => document.all_form_entries(),
        }
    }

    /// Replace the trust store used by the global `fetch` from now on.
    pub fn set_fetch_trust(&mut self, trust: TrustStore) {
        self.fetch_client.set_trust(trust);
        self.install_fetch_client();
    }

    /// Set the per-operation network timeout used by the global `fetch`.
    pub fn set_fetch_timeout(&mut self, timeout: Duration) {
        self.fetch_client.set_timeout(timeout);
        self.install_fetch_client();
    }

    /// Replace the HTTP client used by the global `fetch` from now on,
    /// including its cookie jar.
    pub fn set_fetch_client(&mut self, client: Client) {
        self.fetch_client = client;
        self.install_fetch_client();
    }

    /// A clone of the HTTP client backing `fetch` (shares its cookie jar).
    pub fn client(&self) -> Client {
        self.fetch_client.clone()
    }

    /// The cookie jar shared by `fetch` calls.
    pub fn cookies(&self) -> std::sync::Arc<std::sync::Mutex<crate::cookies::CookieJar>> {
        self.fetch_client.cookie_jar()
    }

    fn install_fetch_client(&mut self) {
        let client = self.fetch_client.clone();
        self.js.install_fetch_with_client(client);
    }

    /// Run every queued promise microtask (and microtasks they enqueue).
    /// `eval`, `run_scripts`, `dispatch_event` and each timer task already run
    /// a checkpoint; this is exposed for host code that drives the interpreter
    /// directly.
    pub fn run_microtasks(&mut self) {
        self.js.run_microtasks();
    }

    /// Evaluate a script. Like [`Interpreter::eval`], this runs a microtask
    /// checkpoint before returning, so promise reactions and their DOM updates
    /// are complete when `eval` returns.
    pub fn eval(&mut self, source: &str) -> Result<Value, EvalError> {
        self.js.eval(source)
    }

    /// Execute all `<script>` elements in document order.
    pub fn run_scripts(&mut self) -> Result<Vec<Value>, EvalError> {
        let scripts: Vec<String> = {
            let document = self.document.borrow();
            document
                .nodes()
                .iter()
                .enumerate()
                .filter_map(|(id, node)| match &node.kind {
                    NodeKind::Element { name, .. } if name == "script" => {
                        Some(document.text_content(id))
                    }
                    _ => None,
                })
                .collect()
        };
        let mut values = Vec::with_capacity(scripts.len());
        for script in scripts {
            values.push(self.js.eval(&script)?);
        }
        Ok(values)
    }

    pub fn output(&self) -> Vec<String> {
        self.js.output()
    }

    /// Drain scheduled timer callbacks (including timers scheduled by callbacks).
    ///
    /// Microtask checkpoints run before the loop, after every timer callback
    /// (before the next timer is selected) and once more when the loop ends, so
    /// promise reactions always run before the next macrotask. `max_tasks`
    /// counts timer callbacks only; microtasks are drained regardless, and a
    /// script that only queues promise jobs never blocks the loop.
    pub fn run_event_loop(&mut self, max_tasks: usize) -> Result<(), EvalError> {
        self.js.run_microtasks();
        for _ in 0..max_tasks {
            let task = {
                let mut state = self.timers.borrow_mut();
                if state.tasks.is_empty() {
                    break;
                }
                let index = state
                    .tasks
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, task)| task.due)
                    .map(|(index, _)| index)
                    .expect("tasks is non-empty");
                state.tasks.remove(index)
            };
            let now = Instant::now();
            if task.due > now {
                std::thread::sleep(task.due - now);
            }
            let task = task;
            if let Some(interval) = task.repeat {
                self.timers.borrow_mut().tasks.push(TimerTask {
                    id: task.id,
                    due: Instant::now() + interval,
                    repeat: Some(interval),
                    callback: task.callback.clone(),
                    args: task.args.clone(),
                });
            }
            let result = self.js.call(task.callback, task.args);
            // Microtasks run after the callback, before the next timer task.
            self.js.run_microtasks();
            result?;
        }
        self.js.run_microtasks();
        Ok(())
    }

    /// Dispatch an event directly to listeners on a target node, like a host
    /// click on the element. Returns the number of listeners invoked.
    ///
    /// A `click` event also runs the element's default activation behaviour
    /// when no listener calls `event.preventDefault()`: checkboxes toggle,
    /// radios check (and uncheck their group), anchor clicks queue a navigation
    /// request, and option clicks select the option. When the control's
    /// value/checked state changed, `input` and `change` listeners on the same
    /// node are then dispatched (their counts are not included in the return
    /// value). Microtasks run after the whole dispatch task, even if a listener
    /// throws.
    pub fn dispatch_event(&mut self, target: NodeId, event_type: &str) -> Result<usize, EvalError> {
        let dispatch = dispatch_event_listeners(
            &mut self.js,
            target,
            &self.document,
            &self.events,
            event_type,
        );
        let mut first_error = dispatch.as_ref().err().cloned();
        let (count, default_prevented) = match &dispatch {
            Ok(dispatch) => (dispatch.listeners, dispatch.default_prevented),
            Err(_) => (0, true),
        };
        if first_error.is_none() && event_type == "click" && !default_prevented {
            let changed = self.document.borrow_mut().activation_behavior(target);
            if changed {
                for follow_up in ["input", "change"] {
                    if let Err(error) = dispatch_event_listeners(
                        &mut self.js,
                        target,
                        &self.document,
                        &self.events,
                        follow_up,
                    ) {
                        if first_error.is_none() {
                            first_error = Some(error);
                        }
                    }
                }
            }
        }
        // Microtasks run after the dispatch task, even if a listener threw.
        self.js.run_microtasks();
        match first_error {
            Some(error) => Err(error),
            None => Ok(count),
        }
    }
}

/// Outcome of invoking listeners for one event.
pub(crate) struct EventDispatch {
    /// Number of listeners invoked (or attempted, when one threw).
    pub listeners: usize,
    /// Whether a listener called `event.preventDefault()`.
    pub default_prevented: bool,
}

/// Build an event object for `event_type` targeting `target`. It exposes
/// `type`, `target`, `defaultPrevented` and `preventDefault()`.
fn build_event_value(
    document: Rc<RefCell<Document>>,
    events: Rc<RefCell<EventMap>>,
    target: NodeId,
    event_type: &str,
) -> Value {
    let map: Rc<RefCell<HashMap<String, Value>>> =
        Rc::new_cyclic(|weak: &std::rc::Weak<RefCell<HashMap<String, Value>>>| {
            let weak = weak.clone();
            let mut object = HashMap::new();
            object.insert("type".to_string(), Value::String(event_type.to_string()));
            object.insert("target".to_string(), dom_value(document, target, events));
            object.insert("defaultPrevented".to_string(), Value::Boolean(false));
            let prevent = Value::NativeFunction(Rc::new(move |_interp, _this, _arguments| {
                if let Some(map) = weak.upgrade() {
                    map.borrow_mut()
                        .insert("defaultPrevented".to_string(), Value::Boolean(true));
                }
                Ok(Value::Undefined)
            }));
            object.insert("preventDefault".to_string(), prevent);
            RefCell::new(object)
        });
    Value::Object(map)
}

/// Invoke the listeners registered on `target` for `event_type`. This does not
/// run the microtask checkpoint; callers treat the dispatch as one task and
/// call [`Interpreter::run_microtasks`] after any default action.
pub(crate) fn dispatch_event_listeners(
    interp: &mut Interpreter,
    target: NodeId,
    document: &Rc<RefCell<Document>>,
    events: &Rc<RefCell<EventMap>>,
    event_type: &str,
) -> Result<EventDispatch, EvalError> {
    let listeners = events
        .borrow()
        .get(&(target, event_type.to_string()))
        .cloned()
        .unwrap_or_default();
    let event = build_event_value(document.clone(), events.clone(), target, event_type);
    let count = listeners.len();
    let mut outcome: Result<(), EvalError> = Ok(());
    for listener in listeners {
        if let Err(error) = interp.call(listener, vec![event.clone()]) {
            outcome = Err(error);
            break;
        }
    }
    outcome?;
    let default_prevented = match &event {
        Value::Object(map) => matches!(
            map.borrow().get("defaultPrevented"),
            Some(Value::Boolean(true))
        ),
        _ => false,
    };
    Ok(EventDispatch {
        listeners: count,
        default_prevented,
    })
}

/// Run the DOM `click()` method for a node: dispatch `click`, apply the
/// default activation behaviour unless cancelled, dispatch `input`/`change`
/// when a control's state changed, then run the microtask checkpoint.
pub(crate) fn click_node(
    interp: &mut Interpreter,
    handle: &Rc<DomHandle>,
) -> Result<Value, EvalError> {
    let dispatch = dispatch_event_listeners(
        interp,
        handle.node,
        &handle.document,
        &handle.events,
        "click",
    );
    let mut first_error = dispatch.as_ref().err().cloned();
    let default_prevented = match &dispatch {
        Ok(dispatch) => dispatch.default_prevented,
        Err(_) => true,
    };
    if first_error.is_none() && !default_prevented {
        let changed = handle
            .document
            .borrow_mut()
            .activation_behavior(handle.node);
        if changed {
            for follow_up in ["input", "change"] {
                if let Err(error) = dispatch_event_listeners(
                    interp,
                    handle.node,
                    &handle.document,
                    &handle.events,
                    follow_up,
                ) {
                    if first_error.is_none() {
                        first_error = Some(error);
                    }
                }
            }
        }
    }
    interp.run_microtasks();
    match first_error {
        Some(error) => Err(error),
        None => Ok(Value::Undefined),
    }
}

/// Fill the read-only URL components of the `location` object from `base`.
fn set_location_fields(object: &mut HashMap<String, Value>, base: Option<&Url>) {
    let (href, protocol, host, hostname, port, pathname, search, hash, origin) = match base {
        Some(url) => (
            url.as_string(),
            format!("{}:", url.scheme),
            url.host_header(),
            format!(
                "{}{}{}",
                if url.host.contains(':') && !url.host.starts_with('[') {
                    "["
                } else {
                    ""
                },
                url.host,
                if url.host.contains(':') && !url.host.starts_with('[') {
                    "]"
                } else {
                    ""
                }
            ),
            url.port.map(|port| port.to_string()).unwrap_or_default(),
            url.path.clone(),
            url.query
                .as_ref()
                .map(|query| format!("?{query}"))
                .unwrap_or_default(),
            url.fragment
                .as_ref()
                .map(|fragment| format!("#{fragment}"))
                .unwrap_or_default(),
            url.origin(),
        ),
        None => (
            "about:blank".to_string(),
            "about:".to_string(),
            String::new(),
            String::new(),
            String::new(),
            "blank".to_string(),
            String::new(),
            String::new(),
            "null".to_string(),
        ),
    };
    object.insert("href".to_string(), Value::String(href));
    object.insert("protocol".to_string(), Value::String(protocol));
    object.insert("host".to_string(), Value::String(host));
    object.insert("hostname".to_string(), Value::String(hostname));
    object.insert("port".to_string(), Value::String(port));
    object.insert("pathname".to_string(), Value::String(pathname));
    object.insert("search".to_string(), Value::String(search));
    object.insert("hash".to_string(), Value::String(hash));
    object.insert("origin".to_string(), Value::String(origin));
}

/// Create the `location` global. `href` assignment (and `assign`/`replace`)
/// queues a navigation request on the shared document and updates `href` to
/// the resolved target when possible. The host owns fetching the target.
fn location_object(
    document: Rc<RefCell<Document>>,
    events: Rc<RefCell<EventMap>>,
) -> (Value, Rc<RefCell<HashMap<String, Value>>>) {
    let location: Rc<RefCell<HashMap<String, Value>>> =
        Rc::new_cyclic(|weak: &std::rc::Weak<RefCell<HashMap<String, Value>>>| {
            let mut object = HashMap::new();
            object.insert("__location__".to_string(), Value::Boolean(true));
            let root = document.borrow().root();
            object.insert(
                "__document__".to_string(),
                dom_value(document.clone(), root, events.clone()),
            );
            {
                let base = document.borrow().base_url().cloned();
                set_location_fields(&mut object, base.as_ref());
            }
            let weak_assign = weak.clone();
            let document_assign = document.clone();
            let assign = Value::NativeFunction(Rc::new(
                move |_interp: &mut Interpreter, _this: Value, arguments: Vec<Value>| {
                    let raw = arguments
                        .first()
                        .map(Value::to_display_string)
                        .unwrap_or_default();
                    let resolved = {
                        let mut document = document_assign.borrow_mut();
                        document
                            .queue_navigation(&raw)
                            .unwrap_or_else(|_| raw.clone())
                    };
                    if let Some(map) = weak_assign.upgrade() {
                        map.borrow_mut()
                            .insert("href".to_string(), Value::String(resolved));
                    }
                    Ok(Value::Undefined)
                },
            ));
            object.insert("assign".to_string(), assign.clone());
            object.insert("replace".to_string(), assign);
            let weak_to_string = weak.clone();
            object.insert(
                "toString".to_string(),
                Value::NativeFunction(Rc::new(
                    move |_interp: &mut Interpreter, _this: Value, _arguments: Vec<Value>| {
                        let href = weak_to_string
                            .upgrade()
                            .and_then(|map| map.borrow().get("href").cloned())
                            .map(|value| Value::String(value.to_display_string()))
                            .unwrap_or(Value::Undefined);
                        Ok(href)
                    },
                )),
            );
            RefCell::new(object)
        });
    (Value::Object(location.clone()), location)
}

struct TimerState {
    tasks: Vec<TimerTask>,
    next_id: u32,
}

struct TimerTask {
    id: u32,
    due: Instant,
    repeat: Option<Duration>,
    callback: Value,
    args: Vec<Value>,
}

fn set_timeout_function(state: Rc<RefCell<TimerState>>) -> Value {
    Value::NativeFunction(Rc::new(
        move |_interp: &mut Interpreter, _this: Value, arguments: Vec<Value>| {
            let Some(callback) = arguments.first().cloned() else {
                return Err(EvalError::new("setTimeout expects a callback"));
            };
            if !matches!(callback, Value::Function(_) | Value::NativeFunction(_)) {
                return Err(EvalError::new("setTimeout callback is not a function"));
            }
            let delay = arguments
                .get(1)
                .map(Value::to_number)
                .filter(|value| value.is_finite())
                .unwrap_or(0.0)
                .max(0.0);
            let extra_args = arguments.iter().skip(2).cloned().collect();
            let mut timers = state.borrow_mut();
            let id = timers.next_id;
            timers.next_id = timers.next_id.wrapping_add(1);
            timers.tasks.push(TimerTask {
                id,
                due: Instant::now() + Duration::from_secs_f64(delay / 1000.0),
                repeat: None,
                callback,
                args: extra_args,
            });
            Ok(Value::Number(id as f64))
        },
    ))
}

fn set_interval_function(state: Rc<RefCell<TimerState>>) -> Value {
    Value::NativeFunction(Rc::new(
        move |_interp: &mut Interpreter, _this: Value, arguments: Vec<Value>| {
            let Some(callback) = arguments.first().cloned() else {
                return Err(EvalError::new("setInterval expects a callback"));
            };
            if !matches!(callback, Value::Function(_) | Value::NativeFunction(_)) {
                return Err(EvalError::new("setInterval callback is not a function"));
            }
            let delay = arguments
                .get(1)
                .map(Value::to_number)
                .filter(|value| value.is_finite())
                .unwrap_or(0.0)
                .max(1.0);
            let interval = Duration::from_secs_f64(delay / 1000.0);
            let extra_args = arguments.iter().skip(2).cloned().collect();
            let mut timers = state.borrow_mut();
            let id = timers.next_id;
            timers.next_id = timers.next_id.wrapping_add(1);
            timers.tasks.push(TimerTask {
                id,
                due: Instant::now() + interval,
                repeat: Some(interval),
                callback,
                args: extra_args,
            });
            Ok(Value::Number(id as f64))
        },
    ))
}

fn clear_timeout_function(state: Rc<RefCell<TimerState>>) -> Value {
    Value::NativeFunction(Rc::new(
        move |_interp: &mut Interpreter, _this: Value, arguments: Vec<Value>| {
            if let Some(id) = arguments.first().map(Value::to_number) {
                let id = id as u32;
                state.borrow_mut().tasks.retain(|task| task.id != id);
            }
            Ok(Value::Undefined)
        },
    ))
}

fn document_object(document: Rc<RefCell<Document>>, events: Rc<RefCell<EventMap>>) -> Value {
    let mut object = HashMap::new();

    let document_for_get = document.clone();
    let events_for_get = events.clone();
    object.insert(
        "getElementById".to_string(),
        Value::NativeFunction(Rc::new(
            move |_interp: &mut Interpreter, _this: Value, arguments: Vec<Value>| {
                let id = arguments
                    .first()
                    .map(Value::to_display_string)
                    .unwrap_or_default();
                let node = document_for_get.borrow().find_by_id(&id);
                Ok(node
                    .map(|node| dom_value(document_for_get.clone(), node, events_for_get.clone()))
                    .unwrap_or(Value::Undefined))
            },
        )),
    );

    let document_for_create = document.clone();
    let events_for_create = events.clone();
    object.insert(
        "createElement".to_string(),
        Value::NativeFunction(Rc::new(
            move |_interp: &mut Interpreter, _this: Value, arguments: Vec<Value>| {
                let name = arguments
                    .first()
                    .map(Value::to_display_string)
                    .unwrap_or_default();
                let node = {
                    let mut document = document_for_create.borrow_mut();
                    document.create_element(&name)
                };
                Ok(dom_value(
                    document_for_create.clone(),
                    node,
                    events_for_create.clone(),
                ))
            },
        )),
    );

    let document_for_text = document.clone();
    let events_for_text = events.clone();
    object.insert(
        "createTextNode".to_string(),
        Value::NativeFunction(Rc::new(
            move |_interp: &mut Interpreter, _this: Value, arguments: Vec<Value>| {
                let text = arguments
                    .first()
                    .map(Value::to_display_string)
                    .unwrap_or_default();
                let node = {
                    let mut document = document_for_text.borrow_mut();
                    document.create_text(&text)
                };
                Ok(dom_value(
                    document_for_text.clone(),
                    node,
                    events_for_text.clone(),
                ))
            },
        )),
    );

    let document_for_query = document.clone();
    let events_for_query = events.clone();
    object.insert(
        "querySelector".to_string(),
        Value::NativeFunction(Rc::new(
            move |_interp: &mut Interpreter, _this: Value, arguments: Vec<Value>| {
                let selector_text = arguments
                    .first()
                    .map(Value::to_display_string)
                    .unwrap_or_default();
                let selector = Selector::parse(&selector_text)
                    .map_err(|_| EvalError::new(format!("invalid selector '{selector_text}'")))?;
                let found = {
                    let document = document_for_query.borrow();
                    document.nodes().iter().enumerate().find_map(|(id, _)| {
                        if selector.matches(&document, id) {
                            Some(id)
                        } else {
                            None
                        }
                    })
                };
                Ok(found
                    .map(|node| {
                        dom_value(document_for_query.clone(), node, events_for_query.clone())
                    })
                    .unwrap_or(Value::Null))
            },
        )),
    );

    let document_for_query_all = document.clone();
    let events_for_query_all = events.clone();
    object.insert(
        "querySelectorAll".to_string(),
        Value::NativeFunction(Rc::new(
            move |_interp: &mut Interpreter, _this: Value, arguments: Vec<Value>| {
                let selector_text = arguments
                    .first()
                    .map(Value::to_display_string)
                    .unwrap_or_default();
                let selector = Selector::parse(&selector_text)
                    .map_err(|_| EvalError::new(format!("invalid selector '{selector_text}'")))?;
                let found: Vec<NodeId> = {
                    let document = document_for_query_all.borrow();
                    document
                        .nodes()
                        .iter()
                        .enumerate()
                        .filter_map(|(id, _)| {
                            if selector.matches(&document, id) {
                                Some(id)
                            } else {
                                None
                            }
                        })
                        .collect()
                };
                let values = found
                    .into_iter()
                    .map(|node| {
                        dom_value(
                            document_for_query_all.clone(),
                            node,
                            events_for_query_all.clone(),
                        )
                    })
                    .collect();
                Ok(Value::Array(Rc::new(RefCell::new(values))))
            },
        )),
    );

    if let Some(body) = document.borrow().find_first("body") {
        object.insert(
            "body".to_string(),
            dom_value(document.clone(), body, events.clone()),
        );
    }

    Value::Object(Rc::new(RefCell::new(object)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::page::PageLoader;
    use crate::test_support::{
        ca_certificate, issue_server_certificate, raw_response, server_config, spawn_http_server,
        spawn_tls_server, trust_for,
    };
    use std::net::{IpAddr, Ipv4Addr, TcpListener};

    #[test]
    fn executes_scripts_that_mutate_the_dom() {
        let document = Document::parse(
            "<body><div id=\"app\">Before</div><script>document.getElementById('app').textContent = 'After';</script></body>",
        )
        .unwrap();
        let mut runtime = BrowserRuntime::new(document);
        runtime.run_scripts().unwrap();
        let app = runtime.document.borrow().find_by_id("app").unwrap();
        assert_eq!(runtime.document.borrow().text_content(app), "After");
    }

    #[test]
    fn creates_appends_and_attributes_nodes() {
        let document = Document::parse("<body><div id=\"root\"></div></body>").unwrap();
        let mut runtime = BrowserRuntime::new(document);
        runtime
            .eval(
                "let p = document.createElement('p'); \
                 p.textContent = 'Hello'; \
                 p.setAttribute('class', 'greeting'); \
                 document.getElementById('root').appendChild(p);",
            )
            .unwrap();
        let root = runtime.document.borrow().find_by_id("root").unwrap();
        assert_eq!(runtime.document.borrow().text_content(root), "Hello");
        let p = runtime.document.borrow().find_first("p").unwrap();
        assert_eq!(
            runtime.document.borrow().attribute(p, "class"),
            Some("greeting")
        );
    }

    #[test]
    fn document_body_and_console_work() {
        let document = Document::parse("<body><p>Hi</p></body>").unwrap();
        let mut runtime = BrowserRuntime::new(document);
        runtime
            .eval("document.body.setAttribute('id', 'main'); console.log('ok');")
            .unwrap();
        let body = runtime.document.borrow().find_first("body").unwrap();
        assert_eq!(
            runtime.document.borrow().attribute(body, "id"),
            Some("main")
        );
        assert_eq!(runtime.output(), vec!["ok".to_string()]);
    }

    #[test]
    fn timers_run_in_the_event_loop_after_scripts() {
        let document = Document::parse("<body></body>").unwrap();
        let mut runtime = BrowserRuntime::new(document);
        runtime
            .eval(
                "function tick() { console.log('timer'); } \
                 setTimeout(tick, 0); \
                 console.log('sync');",
            )
            .unwrap();
        assert_eq!(runtime.output(), vec!["sync".to_string()]);
        runtime.run_event_loop(10).unwrap();
        assert_eq!(
            runtime.output(),
            vec!["sync".to_string(), "timer".to_string()]
        );
    }

    #[test]
    fn clear_timeout_cancels_a_pending_timer() {
        let document = Document::parse("<body></body>").unwrap();
        let mut runtime = BrowserRuntime::new(document);
        runtime
            .eval(
                "function tick() { console.log('should not run'); } \
                 let id = setTimeout(tick, 0); clearTimeout(id);",
            )
            .unwrap();
        runtime.run_event_loop(10).unwrap();
        assert!(runtime.output().is_empty());
    }

    #[test]
    fn event_listeners_are_registered_and_dispatched() {
        let document = Document::parse("<body><button id=\"go\">Go</button></body>").unwrap();
        let mut runtime = BrowserRuntime::new(document);
        runtime
            .eval(
                "function onClick(event) { console.log('click:' + event.type); } \
                 document.getElementById('go').addEventListener('click', onClick);",
            )
            .unwrap();
        let button = runtime.document.borrow().find_by_id("go").unwrap();
        assert_eq!(runtime.dispatch_event(button, "click").unwrap(), 1);
        assert_eq!(runtime.output(), vec!["click:click".to_string()]);

        runtime
            .eval("document.getElementById('go').removeEventListener('click', onClick);")
            .unwrap();
        assert_eq!(runtime.dispatch_event(button, "click").unwrap(), 0);
        assert_eq!(runtime.output(), vec!["click:click".to_string()]);
    }

    #[test]
    fn query_selector_and_query_selector_all_match_the_dom() {
        let document = Document::parse(
            "<body><p class=\"note\">One</p><p class=\"note\">Two</p><div id=\"target\">Target</div></body>",
        )
        .unwrap();
        let mut runtime = BrowserRuntime::new(document);
        runtime
            .eval(
                "let first = document.querySelector('.note'); \
                 console.log(first.textContent); \
                 let all = document.querySelectorAll('p'); \
                 console.log(all.length); \
                 console.log(document.querySelector('#target').textContent);",
            )
            .unwrap();
        assert_eq!(
            runtime.output(),
            vec!["One".to_string(), "2".to_string(), "Target".to_string()]
        );
    }

    #[test]
    fn inner_html_round_trips_fragments() {
        let document = Document::parse("<body><div id=\"root\"></div></body>").unwrap();
        let mut runtime = BrowserRuntime::new(document);
        runtime
            .eval(
                "document.getElementById('root').innerHTML = '<p class=\"x\">Hello</p>'; \
                 console.log(document.getElementById('root').innerHTML);",
            )
            .unwrap();
        assert_eq!(
            runtime.output(),
            vec!["<p class=\"x\">Hello</p>".to_string()]
        );
        let paragraph = runtime.document.borrow().find_first("p").unwrap();
        assert_eq!(runtime.document.borrow().text_content(paragraph), "Hello");
    }

    #[test]
    fn set_interval_repeats_and_can_be_cancelled() {
        let document = Document::parse("<body></body>").unwrap();
        let mut runtime = BrowserRuntime::new(document);
        runtime
            .eval(
                "function tick() { console.log('tick'); } \
                 let id = setInterval(tick, 1);",
            )
            .unwrap();
        runtime.run_event_loop(3).unwrap();
        assert_eq!(
            runtime.output(),
            vec!["tick".to_string(), "tick".to_string(), "tick".to_string()]
        );
        runtime.eval("clearInterval(id);").unwrap();
        let before = runtime.output().len();
        runtime.run_event_loop(10).unwrap();
        assert_eq!(runtime.output().len(), before);
    }

    #[test]
    fn runs_extended_js_syntax_against_the_dom() {
        let document = Document::parse("<body><div id=\"root\"></div></body>").unwrap();
        let mut runtime = BrowserRuntime::new(document);
        runtime
            .eval(
                "const items = [{ label: 'One' }, { label: 'Two' }, { label: 'Three' }]; \
                 const root = document.getElementById('root'); \
                 for (let i = 0; i < items.length; i++) { \
                   if (i === 2) break; \
                   const p = document.createElement('p'); \
                   p.textContent = items[i].label; \
                   p.setAttribute('data-index', String(i)); \
                   root.appendChild(p); \
                 } \
                 const labels = items.slice(0, 2).map(item => item.label.toUpperCase()).join('|'); \
                 console.log(labels);",
            )
            .unwrap();
        let root = runtime.document.borrow().find_by_id("root").unwrap();
        assert_eq!(runtime.document.borrow().text_content(root), "OneTwo");
        let first = runtime.document.borrow().find_first("p").unwrap();
        assert_eq!(
            runtime.document.borrow().attribute(first, "data-index"),
            Some("0")
        );
        assert_eq!(runtime.output(), vec!["ONE|TWO".to_string()]);
    }

    #[test]
    fn arrow_listeners_capture_objects_and_this() {
        let document = Document::parse("<body><button id=\"go\">Go</button></body>").unwrap();
        let mut runtime = BrowserRuntime::new(document);
        runtime
            .eval(
                "const state = { count: 0, label: 'clicks', increment() { this.count++; return this.count; } }; \
                 const button = document.getElementById('go'); \
                 button.addEventListener('click', () => { \
                   const n = state.increment(); \
                   button.textContent = state.label + ':' + n; \
                   console.log('clicked', n); \
                 });",
            )
            .unwrap();
        let button = runtime.document.borrow().find_by_id("go").unwrap();
        assert_eq!(runtime.dispatch_event(button, "click").unwrap(), 1);
        assert_eq!(runtime.dispatch_event(button, "click").unwrap(), 1);
        assert_eq!(runtime.document.borrow().text_content(button), "clicks:2");
        assert_eq!(
            runtime.output(),
            vec!["clicked 1".to_string(), "clicked 2".to_string()]
        );
    }

    #[test]
    fn promise_microtasks_run_before_timers_and_after_each_timer_task() {
        let document = Document::parse("<body></body>").unwrap();
        let mut runtime = BrowserRuntime::new(document);
        runtime
            .eval(
                "Promise.resolve().then(() => { console.log('p1'); }) \
                    .then(() => console.log('p2')); \
                 Promise.resolve().then(() => console.log('other')); \
                 setTimeout(() => { \
                   console.log('timer1'); \
                   Promise.resolve().then(() => console.log('micro-in-timer')); \
                 }, 0); \
                 console.log('sync');",
            )
            .unwrap();
        // After the script's microtask checkpoint: promise jobs ran, timer did not.
        assert_eq!(
            runtime.output(),
            vec![
                "sync".to_string(),
                "p1".to_string(),
                "other".to_string(),
                "p2".to_string()
            ]
        );
        runtime.run_event_loop(10).unwrap();
        assert_eq!(
            runtime.output(),
            vec![
                "sync".to_string(),
                "p1".to_string(),
                "other".to_string(),
                "p2".to_string(),
                "timer1".to_string(),
                "micro-in-timer".to_string()
            ]
        );
    }

    #[test]
    fn promises_resolved_by_timers_run_reactions_before_the_next_timer() {
        let document = Document::parse("<body></body>").unwrap();
        let mut runtime = BrowserRuntime::new(document);
        runtime
            .eval(
                "new Promise(resolve => { setTimeout(() => resolve('later'), 0); }) \
                    .then(v => console.log('resolved:' + v)); \
                 setTimeout(() => console.log('second'), 5);",
            )
            .unwrap();
        assert!(runtime.output().is_empty());
        runtime.run_event_loop(10).unwrap();
        assert_eq!(
            runtime.output(),
            vec!["resolved:later".to_string(), "second".to_string()]
        );
    }

    #[test]
    fn fetch_resolves_response_text_and_runs_dom_callbacks_in_microtasks() {
        let document = Document::parse("<body><div id=\"out\"></div></body>").unwrap();
        let mut runtime = BrowserRuntime::new(document);
        let (address, _requests, server) =
            spawn_http_server(1, Duration::from_secs(5), |request| {
                match request.path.as_str() {
                    "/hello" => raw_response("text/plain", "hello fetch"),
                    _ => raw_response("text/plain", "other"),
                }
            });
        let source = format!(
            "console.log('sync'); \
             fetch('http://{address}/hello') \
               .then(r => {{ \
                 console.log('ok=' + r.ok + ' status=' + r.status); \
                 console.log('url=' + r.url); \
                 return r.text(); \
               }}) \
               .then(text => {{ \
                 document.getElementById('out').textContent = text; \
                 console.log('text=' + text); \
               }});"
        );
        runtime.eval(&source).unwrap();
        let out = runtime.document.borrow().find_by_id("out").unwrap();
        assert_eq!(runtime.document.borrow().text_content(out), "hello fetch");
        assert_eq!(
            runtime.output(),
            vec![
                "sync".to_string(),
                "ok=true status=200".to_string(),
                format!("url=http://{address}/hello"),
                "text=hello fetch".to_string()
            ]
        );
        server.join().unwrap();
    }

    #[test]
    fn fetch_json_parses_the_response_body() {
        let document = Document::parse("<body></body>").unwrap();
        let mut runtime = BrowserRuntime::new(document);
        let (address, _requests, server) = spawn_http_server(1, Duration::from_secs(5), |_| {
            raw_response("application/json", "{\"name\":\"Ada\",\"n\":2}")
        });
        runtime
            .eval(&format!(
                "fetch('http://{address}/data') \
                   .then(r => r.json()) \
                   .then(data => console.log(data.name + ':' + data.n));"
            ))
            .unwrap();
        assert_eq!(runtime.output(), vec!["Ada:2".to_string()]);
        server.join().unwrap();
    }

    #[test]
    fn fetch_resolves_http_error_statuses_with_ok_false() {
        let document = Document::parse("<body></body>").unwrap();
        let mut runtime = BrowserRuntime::new(document);
        let (address, _requests, server) = spawn_http_server(1, Duration::from_secs(5), |_| {
            b"HTTP/1.1 404 Not Found\r\nContent-Type: text/plain\r\nContent-Length: 9\r\nConnection: close\r\n\r\nnot found".to_vec()
        });
        runtime
            .eval(&format!(
                "fetch('http://{address}/missing') \
                   .then(r => {{ console.log('ok=' + r.ok + ' status=' + r.status); return r.text(); }}) \
                   .then(body => console.log('body=' + body));"
            ))
            .unwrap();
        assert_eq!(
            runtime.output(),
            vec![
                "ok=false status=404".to_string(),
                "body=not found".to_string()
            ]
        );
        server.join().unwrap();
    }

    #[test]
    fn fetch_sends_post_method_headers_and_body() {
        let document = Document::parse("<body></body>").unwrap();
        let mut runtime = BrowserRuntime::new(document);
        let (address, _requests, server) =
            spawn_http_server(1, Duration::from_secs(5), |request| {
                let header = request.head.to_ascii_lowercase().contains("x-test: yes");
                let body = String::from_utf8_lossy(&request.body).into_owned();
                raw_response(
                    "text/plain",
                    &format!("{}|{}|{}", request.method, header, body),
                )
            });
        runtime
            .eval(&format!(
                "fetch('http://{address}/echo', {{ \
                   method: 'POST', headers: {{ 'X-Test': 'yes' }}, body: 'payload' \
                 }}).then(r => r.text()).then(text => console.log(text));"
            ))
            .unwrap();
        assert_eq!(runtime.output(), vec!["POST|true|payload".to_string()]);
        server.join().unwrap();
    }

    #[test]
    fn fetch_rejects_network_errors_and_invalid_arguments() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let address = listener.local_addr().unwrap();
        drop(listener);
        let document = Document::parse("<body></body>").unwrap();
        let mut runtime = BrowserRuntime::new(document);
        runtime
            .eval(&format!(
                "fetch('http://{address}/unreachable') \
                   .then(r => console.log('unexpected')) \
                   .catch(e => console.log('network:' + e.name)); \
                 fetch('/relative/path') \
                   .catch(e => console.log('relative:' + e.name)); \
                 fetch('http://127.0.0.1:9/', {{ method: 'BAD METHOD' }}) \
                   .catch(e => console.log('method:' + e.name)); \
                 fetch('http://127.0.0.1:9/', {{ body: 'x' }}) \
                   .catch(e => console.log('body:' + e.name));"
            ))
            .unwrap();
        assert_eq!(
            runtime.output(),
            vec![
                "relative:TypeError".to_string(),
                "method:TypeError".to_string(),
                "body:TypeError".to_string(),
                // The first `fetch` has a `.then` before `.catch`, so its
                // rejection needs one extra microtask hop; the other three
                // attach `.catch` directly to an already-rejected promise.
                "network:TypeError".to_string()
            ]
        );
    }

    #[test]
    fn fetch_https_uses_the_runtime_trust_store() {
        let (ca_params, ca_key, ca_der) = ca_certificate("realwor-web fetch test CA");
        let (chain, key) = issue_server_certificate(
            &ca_params,
            &ca_key,
            &["localhost"],
            &[IpAddr::V4(Ipv4Addr::LOCALHOST)],
        );
        let config = server_config(chain, key);
        let trust = trust_for(&ca_der);
        let (address, _requests, server) =
            spawn_tls_server(config, 1, Duration::from_secs(5), |_| {
                raw_response("text/plain", "hello https")
            });
        let document = Document::parse("<body><div id=\"out\"></div></body>").unwrap();
        let mut runtime = BrowserRuntime::with_trust(document, trust);
        runtime
            .eval(&format!(
                "fetch('https://localhost:{}/secure') \
                   .then(r => r.text()) \
                   .then(text => {{ \
                     console.log(text); \
                     document.getElementById('out').textContent = text; \
                   }});",
                address.port()
            ))
            .unwrap();
        let out = runtime.document.borrow().find_by_id("out").unwrap();
        assert_eq!(runtime.document.borrow().text_content(out), "hello https");
        assert_eq!(runtime.output(), vec!["hello https".to_string()]);
        server.join().unwrap();
    }

    #[test]
    fn fetch_https_rejects_untrusted_self_signed_servers() {
        let (ca_params, ca_key, _ca_der) = ca_certificate("realwor-web fetch test CA");
        let (chain, key) = issue_server_certificate(
            &ca_params,
            &ca_key,
            &["localhost"],
            &[IpAddr::V4(Ipv4Addr::LOCALHOST)],
        );
        let config = server_config(chain, key);
        let (address, _requests, server) =
            spawn_tls_server(config, 1, Duration::from_secs(5), |_| {
                raw_response("text/plain", "should not be trusted")
            });
        // The default runtime trusts only the bundled Mozilla roots.
        let document = Document::parse("<body></body>").unwrap();
        let mut runtime = BrowserRuntime::new(document);
        runtime
            .eval(&format!(
                "fetch('https://localhost:{}/secure') \
                   .then(r => console.log('unexpected')) \
                   .catch(e => console.log('rejected:' + e.name));",
                address.port()
            ))
            .unwrap();
        assert_eq!(runtime.output(), vec!["rejected:TypeError".to_string()]);
        server.join().unwrap();
    }

    #[test]
    fn dispatch_event_drains_microtasks_after_the_listeners() {
        let document = Document::parse("<body><button id=\"go\">Go</button></body>").unwrap();
        let mut runtime = BrowserRuntime::new(document);
        runtime
            .eval(
                "document.getElementById('go').addEventListener('click', () => { \
                   Promise.resolve().then(() => { \
                     document.getElementById('go').textContent = 'done'; \
                     console.log('micro after click'); \
                   }); \
                   console.log('listener'); \
                 });",
            )
            .unwrap();
        let button = runtime.document.borrow().find_by_id("go").unwrap();
        assert_eq!(runtime.dispatch_event(button, "click").unwrap(), 1);
        assert_eq!(runtime.document.borrow().text_content(button), "done");
        assert_eq!(
            runtime.output(),
            vec!["listener".to_string(), "micro after click".to_string()]
        );
    }

    // ---- fetch: redirects, cookies and compression through the HTTP client ----

    fn request_cookie(head: &str) -> Option<String> {
        head.lines().find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("cookie")
                .then(|| value.trim().to_string())
        })
    }

    #[test]
    fn fetch_follows_redirects_stores_cookies_and_reports_the_final_url() {
        let (address, requests, server) = spawn_http_server(3, Duration::from_secs(5), |request| {
            match request.path.as_str() {
                    "/start" => b"HTTP/1.1 302 Found\r\nLocation: /login?x=1\r\nSet-Cookie: sid=abc; Path=/; HttpOnly\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
                    // Relative Location: resolved against /login?x=1 -> /data.
                    "/login?x=1" => b"HTTP/1.1 302 Found\r\nLocation: data\r\nSet-Cookie: hop=2; Path=/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
                    "/data" => raw_response(
                        "text/plain",
                        &format!(
                            "cookie={}",
                            request_cookie(&request.head)
                                .unwrap_or_else(|| "none".to_string())
                        ),
                    ),
                    _ => raw_response("text/plain", "unexpected"),
                }
        });
        let document = Document::parse("<body><div id=\"out\"></div></body>").unwrap();
        let mut runtime = BrowserRuntime::new(document);
        runtime
            .eval(&format!(
                "fetch('http://{address}/start') \
                   .then(r => {{ console.log('url=' + r.url); console.log('status=' + r.status); return r.text(); }}) \
                   .then(text => console.log('body=' + text));"
            ))
            .unwrap();
        assert_eq!(
            runtime.output(),
            vec![
                format!("url=http://{address}/data"),
                "status=200".to_string(),
                "body=cookie=sid=abc; hop=2".to_string()
            ]
        );

        let captured: Vec<_> = (0..3)
            .map(|_| requests.recv_timeout(Duration::from_secs(2)).unwrap())
            .collect();
        server.join().unwrap();
        let paths: Vec<&str> = captured
            .iter()
            .map(|request| request.path.as_str())
            .collect();
        assert_eq!(paths, vec!["/start", "/login?x=1", "/data"]);
        assert!(request_cookie(&captured[0].head).is_none());
        // The cookie set by the first redirect is already sent on the next hop.
        assert_eq!(
            request_cookie(&captured[1].head).as_deref(),
            Some("sid=abc")
        );
        // Both cookies set along the redirect chain are sent to the final URL.
        assert_eq!(
            request_cookie(&captured[2].head).as_deref(),
            Some("sid=abc; hop=2")
        );
    }

    #[test]
    fn fetch_post_following_a_302_redirect_becomes_a_bodyless_get() {
        let (address, requests, server) = spawn_http_server(2, Duration::from_secs(5), |request| {
            match request.path.as_str() {
                    "/submit" => b"HTTP/1.1 302 Found\r\nLocation: /echo\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
                    "/echo" => raw_response(
                        "text/plain",
                        &format!(
                            "{}|{}|{}",
                            request.method,
                            String::from_utf8_lossy(&request.body),
                            request.head.to_ascii_lowercase().contains("x-test:")
                        ),
                    ),
                    _ => raw_response("text/plain", "unexpected"),
                }
        });
        let document = Document::parse("<body></body>").unwrap();
        let mut runtime = BrowserRuntime::new(document);
        runtime
            .eval(&format!(
                "fetch('http://{address}/submit', {{ \
                   method: 'POST', headers: {{ 'X-Test': 'yes' }}, body: 'payload' \
                 }}).then(r => r.text()).then(text => console.log(text));"
            ))
            .unwrap();
        // The body and body-related headers are dropped, but unrelated request
        // headers such as X-Test survive the redirect.
        assert_eq!(runtime.output(), vec!["GET||true".to_string()]);
        let submit = requests.recv_timeout(Duration::from_secs(2)).unwrap();
        let echo = requests.recv_timeout(Duration::from_secs(2)).unwrap();
        server.join().unwrap();
        assert_eq!(submit.path, "/submit");
        assert_eq!(submit.method, "POST");
        assert_eq!(submit.body, b"payload");
        assert_eq!(echo.path, "/echo");
        assert_eq!(echo.method, "GET");
        assert!(echo.body.is_empty());
    }

    #[test]
    fn fetch_shares_the_page_loader_cookie_jar() {
        let html = "<body><div id=\"out\"></div></body>";
        let page_response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nSet-Cookie: pre=1; Path=/\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{html}",
            html.len()
        )
        .into_bytes();
        let (address, requests, server) =
            spawn_http_server(2, Duration::from_secs(5), move |request| {
                match request.path.as_str() {
                    "/page" => page_response.clone(),
                    "/check" => raw_response(
                        "text/plain",
                        &format!(
                            "cookie={}",
                            request_cookie(&request.head).unwrap_or_else(|| "none".to_string())
                        ),
                    ),
                    _ => raw_response("text/plain", "unexpected"),
                }
            });
        let loader = PageLoader::default();
        let page = loader.load_url(&format!("http://{address}/page")).unwrap();
        // A runtime whose fetch client shares the loader's cookie jar.
        let mut runtime = BrowserRuntime::with_client(page.document, loader.client());
        runtime
            .eval(&format!(
                "fetch('http://{address}/check') \
                   .then(r => r.text()) \
                   .then(text => {{ \
                     document.getElementById('out').textContent = text; \
                     console.log(text); \
                   }});"
            ))
            .unwrap();
        assert_eq!(runtime.output(), vec!["cookie=pre=1".to_string()]);
        let out = runtime.document.borrow().find_by_id("out").unwrap();
        assert_eq!(runtime.document.borrow().text_content(out), "cookie=pre=1");
        // The runtime exposes the same jar.
        assert_eq!(
            runtime
                .cookies()
                .lock()
                .unwrap()
                .cookie_header(&crate::url::Url::parse(&format!("http://{address}/")).unwrap())
                .as_deref(),
            Some("pre=1")
        );

        let page_request = requests.recv_timeout(Duration::from_secs(2)).unwrap();
        let check_request = requests.recv_timeout(Duration::from_secs(2)).unwrap();
        server.join().unwrap();
        assert_eq!(page_request.path, "/page");
        assert!(request_cookie(&page_request.head).is_none());
        assert_eq!(check_request.path, "/check");
        assert_eq!(
            request_cookie(&check_request.head).as_deref(),
            Some("pre=1")
        );
    }

    // ---- links, navigation and form controls ----

    #[test]
    fn query_selector_all_anchors_expose_resolved_hrefs() {
        let mut document = Document::parse(
            "<body><a id=\"docs\" href=\"docs/a.html\">Docs</a>\
             <a id=\"abs\" href=\"https://other.example/b?x=1\">Abs</a>\
             <a id=\"mail\" href=\"mailto:x@example.com\">Mail</a>\
             <a>No href</a></body>",
        )
        .unwrap();
        document.set_base_url(Some(
            Url::parse("https://example.com/start/index.html").unwrap(),
        ));
        let mut runtime = BrowserRuntime::new(document);
        runtime
            .eval(
                "const anchors = document.querySelectorAll('a'); \
                 console.log(anchors.length); \
                 console.log(anchors[0].href); \
                 console.log(anchors[1].href); \
                 console.log(anchors[2].href); \
                 console.log(anchors[3].href); \
                 console.log(document.getElementById('docs').href);",
            )
            .unwrap();
        assert_eq!(
            runtime.output(),
            vec![
                "4".to_string(),
                "https://example.com/start/docs/a.html".to_string(),
                "https://other.example/b?x=1".to_string(),
                "mailto:x@example.com".to_string(),
                String::new(),
                "https://example.com/start/docs/a.html".to_string(),
            ]
        );
        let links = runtime.document.borrow().links();
        assert_eq!(links.len(), 3);
        assert_eq!(
            links[0].url(),
            Some("https://example.com/start/docs/a.html")
        );
        assert_eq!(
            links[2].resolved,
            Err(LinkError::UnsupportedScheme("mailto".to_string()))
        );
    }

    #[test]
    fn form_control_properties_read_attributes_and_write_dirty_state() {
        let document = Document::parse(
            "<body><form id=\"f\">\
             <input id=\"name\" name=\"user\" type=\"text\" value=\"Ada\">\
             <input id=\"pw\" name=\"pw\" type=\"password\" value=\"secret\">\
             <input id=\"agree\" name=\"agree\" type=\"checkbox\" checked>\
             <input id=\"news\" name=\"news\" type=\"checkbox\" value=\"yes\">\
             <input id=\"r1\" name=\"color\" type=\"radio\" value=\"red\" checked>\
             <input id=\"r2\" name=\"color\" type=\"radio\" value=\"blue\">\
             <input id=\"submit\" type=\"submit\" value=\"Go\">\
             <textarea id=\"bio\" name=\"bio\">hello</textarea>\
             <select id=\"sel\" name=\"sel\"><option value=\"a\">A</option><option value=\"b\" selected>B</option></select>\
             </form></body>",
        )
        .unwrap();
        let mut runtime = BrowserRuntime::new(document);
        runtime
            .eval(
                "const nameInput = document.getElementById('name'); \
                 console.log(nameInput.value + '|' + nameInput.type + '|' + nameInput.name + '|' + nameInput.disabled); \
                 nameInput.value = 'Grace'; \
                 console.log(nameInput.value + '|' + nameInput.getAttribute('value')); \
                 nameInput.disabled = true; \
                 console.log(nameInput.disabled); \
                 nameInput.disabled = false; \
                 console.log(nameInput.disabled); \
                 const agree = document.getElementById('agree'); \
                 console.log(agree.value + '|' + agree.checked); \
                 agree.checked = false; \
                 console.log(agree.checked); \
                 const news = document.getElementById('news'); \
                 console.log(news.value + '|' + news.checked); \
                 const r1 = document.getElementById('r1'); \
                 const r2 = document.getElementById('r2'); \
                 console.log(r1.checked + '|' + r2.checked); \
                 r2.checked = true; \
                 console.log(r1.checked + '|' + r2.checked); \
                 const pw = document.getElementById('pw'); \
                 console.log(pw.type + '|' + pw.value); \
                 const bio = document.getElementById('bio'); \
                 console.log(bio.value); \
                 bio.value = 'new bio'; \
                 console.log(bio.value + '|' + bio.textContent); \
                 const sel = document.getElementById('sel'); \
                 console.log(sel.value + '|' + sel.selectedIndex + '|' + sel.options.length + '|' + sel.options[1].selected); \
                 sel.value = 'a'; \
                 console.log(sel.value + '|' + sel.selectedIndex + '|' + sel.options[0].selected + '|' + sel.options[1].selected); \
                 sel.selectedIndex = 1; \
                 console.log(sel.value + '|' + sel.selectedIndex); \
                 sel.value = 'missing'; \
                 console.log('[' + sel.value + ']|' + sel.selectedIndex); \
                 const submit = document.getElementById('submit'); \
                 console.log(submit.value + '|' + submit.type); \
                 submit.value = 'Send'; \
                 console.log(submit.value + '|' + submit.getAttribute('value')); \
                 console.log(sel.options[0].text + '|' + sel.options[1].text); \
                 console.log(document.getElementById('f').length);",
            )
            .unwrap();
        assert_eq!(
            runtime.output(),
            vec![
                "Ada|text|user|false".to_string(),
                "Grace|Ada".to_string(),
                "true".to_string(),
                "false".to_string(),
                "on|true".to_string(),
                "false".to_string(),
                "yes|false".to_string(),
                "true|false".to_string(),
                "false|true".to_string(),
                "password|secret".to_string(),
                "hello".to_string(),
                "new bio|new bio".to_string(),
                "b|1|2|true".to_string(),
                "a|0|true|false".to_string(),
                "b|1".to_string(),
                "[]|-1".to_string(),
                "Go|submit".to_string(),
                "Send|Send".to_string(),
                "A|B".to_string(),
                "9".to_string(),
            ]
        );

        // Form data collection uses the live property state, not raw attributes.
        let form = runtime.document.borrow().find_by_id("f").unwrap();
        assert_eq!(
            runtime.form_entries(Some(form)),
            vec![
                ("user".to_string(), "Grace".to_string()),
                ("pw".to_string(), "secret".to_string()),
                ("color".to_string(), "blue".to_string()),
                ("bio".to_string(), "new bio".to_string()),
            ]
        );
        runtime
            .eval("document.getElementById('sel').selectedIndex = 0;")
            .unwrap();
        assert_eq!(
            runtime.form_entries(Some(form)),
            vec![
                ("user".to_string(), "Grace".to_string()),
                ("pw".to_string(), "secret".to_string()),
                ("color".to_string(), "blue".to_string()),
                ("bio".to_string(), "new bio".to_string()),
                ("sel".to_string(), "a".to_string()),
            ]
        );
        assert_eq!(runtime.form_entries(None), runtime.form_entries(Some(form)));
    }

    #[test]
    fn clicks_toggle_controls_and_dispatch_input_and_change_events() {
        let document = Document::parse(
            "<body><form id=\"f\">\
             <input id=\"agree\" type=\"checkbox\">\
             <input id=\"blocked\" type=\"checkbox\">\
             <input id=\"field\" name=\"field\" value=\"start\">\
             <input id=\"radio1\" type=\"radio\" name=\"choice\" value=\"one\">\
             <input id=\"radio2\" type=\"radio\" name=\"choice\" value=\"two\">\
             <button id=\"btn\" type=\"button\">Go</button>\
             </form></body>",
        )
        .unwrap();
        let mut runtime = BrowserRuntime::new(document);
        runtime
            .eval(
                "const agree = document.getElementById('agree'); \
                 const blocked = document.getElementById('blocked'); \
                 const field = document.getElementById('field'); \
                 agree.addEventListener('click', () => { console.log('click'); }); \
                 agree.addEventListener('click', (event) => { console.log('canceled=' + event.defaultPrevented); }); \
                 agree.addEventListener('input', () => { console.log('input:' + agree.checked); }); \
                 agree.addEventListener('change', () => { console.log('change:' + agree.checked); }); \
                 blocked.addEventListener('click', (event) => { event.preventDefault(); console.log('prevented=' + event.defaultPrevented); }); \
                 blocked.addEventListener('input', () => { console.log('blocked input'); }); \
                 field.addEventListener('input', () => { console.log('field:' + field.value); });",
            )
            .unwrap();

        runtime
            .eval("document.getElementById('agree').click();")
            .unwrap();
        let agree = runtime.document.borrow().find_by_id("agree").unwrap();
        assert_eq!(runtime.document.borrow().input_checked(agree), Some(true));
        assert_eq!(
            runtime.output(),
            vec![
                "click".to_string(),
                "canceled=false".to_string(),
                "input:true".to_string(),
                "change:true".to_string(),
            ]
        );

        // A host-dispatched click runs the same default action and events.
        assert_eq!(runtime.dispatch_event(agree, "click").unwrap(), 2);
        assert_eq!(runtime.document.borrow().input_checked(agree), Some(false));
        assert_eq!(
            runtime.output()[4..],
            [
                "click".to_string(),
                "canceled=false".to_string(),
                "input:false".to_string(),
                "change:false".to_string(),
            ]
        );

        // preventDefault suppresses the checkbox toggle and input/change.
        runtime
            .eval("document.getElementById('blocked').click();")
            .unwrap();
        let blocked = runtime.document.borrow().find_by_id("blocked").unwrap();
        assert_eq!(
            runtime.document.borrow().input_checked(blocked),
            Some(false)
        );
        assert_eq!(runtime.output().last().unwrap(), "prevented=true");
        assert!(!runtime.output().iter().any(|line| line == "blocked input"));

        // Dispatching `input` from the host reaches listeners with current state.
        runtime
            .eval("document.getElementById('field').value = 'typed';")
            .unwrap();
        let field = runtime.document.borrow().find_by_id("field").unwrap();
        assert_eq!(runtime.dispatch_event(field, "input").unwrap(), 1);
        assert_eq!(runtime.output().last().unwrap(), "field:typed");

        // Radio clicks check the target and uncheck the rest of the group.
        let radio1 = runtime.document.borrow().find_by_id("radio1").unwrap();
        let radio2 = runtime.document.borrow().find_by_id("radio2").unwrap();
        runtime.dispatch_event(radio2, "click").unwrap();
        assert_eq!(runtime.document.borrow().input_checked(radio2), Some(true));
        assert_eq!(runtime.document.borrow().input_checked(radio1), Some(false));
        runtime.dispatch_event(radio1, "click").unwrap();
        assert_eq!(runtime.document.borrow().input_checked(radio1), Some(true));
        assert_eq!(runtime.document.borrow().input_checked(radio2), Some(false));
    }

    #[test]
    fn location_assignment_and_anchor_clicks_queue_navigation_requests() {
        let mut document = Document::parse(
            "<body><a id=\"next\" href=\"/next?x=1\">Next</a><button id=\"go\">Go</button></body>",
        )
        .unwrap();
        document.set_base_url(Some(
            Url::parse("https://example.com/start/index.html").unwrap(),
        ));
        let mut runtime = BrowserRuntime::new(document);
        runtime
            .eval(
                "console.log(location.href); \
                 console.log(location.protocol + '|' + location.host + '|' + location.pathname + '|' + location.search + '|' + location.hash); \
                 location.href = '/next?x=1'; \
                 console.log(location.href); \
                 location.assign('https://other.example/p'); \
                 console.log(location.href); \
                 location.replace('relative.html'); \
                 console.log(location.href);",
            )
            .unwrap();
        assert_eq!(
            runtime.output(),
            vec![
                "https://example.com/start/index.html".to_string(),
                "https:|example.com|/start/index.html||".to_string(),
                "https://example.com/next?x=1".to_string(),
                "https://other.example/p".to_string(),
                "https://example.com/start/relative.html".to_string(),
            ]
        );
        let first = runtime.take_navigation_request().unwrap();
        assert_eq!(first.href, "/next?x=1");
        assert_eq!(first.url(), Some("https://example.com/next?x=1"));
        let second = runtime.take_navigation_request().unwrap();
        assert_eq!(second.href, "https://other.example/p");
        assert_eq!(second.url(), Some("https://other.example/p"));
        let third = runtime.take_navigation_request().unwrap();
        assert_eq!(third.href, "relative.html");
        assert_eq!(third.url(), Some("https://example.com/start/relative.html"));
        assert!(runtime.take_navigation_request().is_none());

        // Unsupported schemes stay readable but are reported as failures.
        runtime
            .eval("location.href = 'mailto:ada@example.com'; console.log(location.href);")
            .unwrap();
        assert_eq!(runtime.output().last().unwrap(), "mailto:ada@example.com");
        let failed = runtime.take_navigation_request().unwrap();
        assert_eq!(failed.href, "mailto:ada@example.com");
        assert_eq!(
            failed.resolved,
            Err(LinkError::UnsupportedScheme("mailto".to_string()))
        );

        // Clicking an anchor (host-dispatched) queues its href.
        runtime
            .eval(
                "document.getElementById('next').addEventListener('click', () => console.log('link-clicked'));",
            )
            .unwrap();
        let next = runtime.document.borrow().find_by_id("next").unwrap();
        assert_eq!(runtime.dispatch_event(next, "click").unwrap(), 1);
        assert_eq!(runtime.output().last().unwrap(), "link-clicked");
        let request = runtime.take_navigation_request().unwrap();
        assert_eq!(request.href, "/next?x=1");
        assert_eq!(request.url(), Some("https://example.com/next?x=1"));

        // Updating the base URL refreshes the readable location components.
        runtime.set_base_url(Some(
            Url::parse("https://other.example/dir/page.html?q=2#h").unwrap(),
        ));
        runtime
            .eval(
                "console.log(location.href + '|' + location.host + '|' + location.search + '|' + location.hash);",
            )
            .unwrap();
        assert_eq!(
            runtime.output().last().unwrap(),
            "https://other.example/dir/page.html?q=2#h|other.example|?q=2|#h"
        );

        // No base URL: location reads about:blank and relative targets fail.
        let mut blank = BrowserRuntime::new(Document::parse("<body></body>").unwrap());
        blank
            .eval(
                "console.log(location.href); \
                 location.href = 'next.html'; \
                 console.log(location.href);",
            )
            .unwrap();
        assert_eq!(
            blank.output(),
            vec!["about:blank".to_string(), "next.html".to_string()]
        );
        let request = blank.take_navigation_request().unwrap();
        assert_eq!(request.href, "next.html");
        assert_eq!(request.resolved, Err(LinkError::MissingBase));
    }

    #[test]
    fn control_property_writes_reject_non_control_nodes() {
        let document = Document::parse(
            "<body><div id=\"box\"></div><input id=\"text\"><button id=\"go\">Go</button></body>",
        )
        .unwrap();
        let mut runtime = BrowserRuntime::new(document);
        let error = runtime
            .eval("document.getElementById('box').value = 'x';")
            .unwrap_err();
        assert!(error.message.contains("value"), "{}", error.message);
        assert!(runtime
            .eval("document.getElementById('box').checked = true;")
            .is_err());
        assert!(runtime
            .eval("document.getElementById('box').disabled = true;")
            .is_err());
        assert!(runtime
            .eval("document.getElementById('box').selected = true;")
            .is_err());
        assert!(runtime
            .eval("document.getElementById('text').selectedIndex = 1;")
            .is_err());
        // `checked` on a non-checkable input is readable and a harmless no-op.
        runtime
            .eval(
                "const text = document.getElementById('text'); \
                 text.checked = true; \
                 console.log(text.checked); \
                 const go = document.getElementById('go'); \
                 go.type = 'submit'; \
                 console.log(go.type);",
            )
            .unwrap();
        assert_eq!(
            runtime.output(),
            vec!["false".to_string(), "submit".to_string()]
        );
    }
}
