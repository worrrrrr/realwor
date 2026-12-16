//! Promises and microtasks for the Realwor JavaScript runtime.
//!
//! Supported surface:
//! - `new Promise(executor)` (also callable without `new` for convenience)
//! - `Promise.resolve(value)` / `Promise.reject(reason)`
//! - `.then(onFulfilled, onRejected)`, `.catch(onRejected)` and
//!   `.finally(onFinally)` chaining
//! - thenable assimilation for objects with a callable `then` property
//!
//! Callbacks are never invoked synchronously by `.then`/`.catch`/`.finally`.
//! They are queued as microtasks on the owning [`Interpreter`], drained by
//! [`Interpreter::run_microtasks`] at a microtask checkpoint (after script
//! evaluation and after every timer/event task in
//! [`crate::browser::BrowserRuntime`]).
//!
//! Known limitations (documented subset):
//! - `Promise.all`/`Promise.race`/`Promise.allSettled` are not implemented.
//! - `.finally` does not wait for a promise returned by its callback.
//! - A rejected promise with no handler attached at the end of a microtask
//!   checkpoint is reported once through the console capture as
//!   `Unhandled promise rejection: <reason>` and never crashes the process.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use super::interpreter::{get_property, EvalError, Interpreter, Value};

/// Default bound for one `fetch` request when the runtime does not configure a
/// timeout. The `net` client applies this per network operation.
pub const DEFAULT_FETCH_TIMEOUT: Duration = Duration::from_secs(15);

/// Settlement state of a promise.
pub enum PromiseStatus {
    Pending,
    Fulfilled(Value),
    Rejected(Value),
}

/// Shared state behind a [`Value::Promise`].
///
/// The fields are an implementation detail; the type is public only because it
/// appears in the public [`Value`] enum.
pub struct PromiseState {
    status: PromiseStatus,
    reactions: Vec<PromiseReaction>,
}

impl PromiseState {
    /// The rejection reason, when this promise is rejected.
    pub(crate) fn rejection_reason(&self) -> Option<Value> {
        match &self.status {
            PromiseStatus::Rejected(reason) => Some(reason.clone()),
            _ => None,
        }
    }

    /// Whether the promise has not settled yet.
    pub fn is_pending(&self) -> bool {
        matches!(self.status, PromiseStatus::Pending)
    }
}

struct PromiseReaction {
    on_fulfilled: Option<Value>,
    on_rejected: Option<Value>,
    /// Promise settled with the return value (or thrown error) of the handler.
    derived: Rc<RefCell<PromiseState>>,
    kind: ReactionKind,
}

enum ReactionKind {
    Then,
    /// `.finally(callback)`: run the callback, ignore its result, then forward
    /// the original settlement.
    Finally(Value),
}

pub(crate) fn error_value(name: &str, message: impl Into<String>) -> Value {
    let mut map = HashMap::new();
    map.insert("name".to_string(), Value::String(name.to_string()));
    map.insert("message".to_string(), Value::String(message.into()));
    Value::Object(Rc::new(RefCell::new(map)))
}

fn native<F>(function: F) -> Value
where
    F: Fn(&mut Interpreter, Value, Vec<Value>) -> Result<Value, EvalError> + 'static,
{
    Value::NativeFunction(Rc::new(function))
}

pub(crate) fn is_callable(value: &Value) -> bool {
    matches!(value, Value::Function(_) | Value::NativeFunction(_))
}

pub(crate) fn new_state() -> Rc<RefCell<PromiseState>> {
    Rc::new(RefCell::new(PromiseState {
        status: PromiseStatus::Pending,
        reactions: Vec::new(),
    }))
}

fn same_identity(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Object(a), Value::Object(b)) => Rc::ptr_eq(a, b),
        (Value::Array(a), Value::Array(b)) => Rc::ptr_eq(a, b),
        (Value::Function(a), Value::Function(b)) => Rc::ptr_eq(a, b),
        (Value::NativeFunction(a), Value::NativeFunction(b)) => Rc::ptr_eq(a, b),
        (Value::Promise(a), Value::Promise(b)) => Rc::ptr_eq(a, b),
        (Value::DomNode(a), Value::DomNode(b)) => Rc::ptr_eq(a, b),
        _ => false,
    }
}

/// Extract the thrown JavaScript value of an error, falling back to a fresh
/// `Error` object built from the evaluator message (for errors raised by the
/// runtime rather than by an explicit `throw`).
fn thrown_value(interp: &mut Interpreter, error: EvalError) -> Value {
    interp
        .take_pending_throw()
        .unwrap_or_else(|| error_value("Error", error.message))
}

/// Move a pending promise into a settled state and schedule its reactions.
fn settle(interp: &mut Interpreter, state: &Rc<RefCell<PromiseState>>, status: PromiseStatus) {
    let (reactions, value, rejected) = {
        let mut inner = state.borrow_mut();
        if !matches!(inner.status, PromiseStatus::Pending) {
            return;
        }
        inner.status = status;
        let (value, rejected) = match &inner.status {
            PromiseStatus::Fulfilled(value) => (value.clone(), false),
            PromiseStatus::Rejected(reason) => (reason.clone(), true),
            PromiseStatus::Pending => unreachable!("status was just assigned"),
        };
        (std::mem::take(&mut inner.reactions), value, rejected)
    };
    if rejected && reactions.is_empty() {
        interp.track_unhandled(state.clone());
    }
    for reaction in reactions {
        schedule_reaction(interp, reaction, value.clone(), rejected);
    }
}

fn schedule_reaction(
    interp: &mut Interpreter,
    reaction: PromiseReaction,
    value: Value,
    rejected: bool,
) {
    let job = native(move |interp, _this, _arguments| {
        run_reaction(interp, &reaction, value.clone(), rejected);
        Ok(Value::Undefined)
    });
    interp.enqueue_microtask(job);
}

fn run_reaction(
    interp: &mut Interpreter,
    reaction: &PromiseReaction,
    value: Value,
    rejected: bool,
) {
    match &reaction.kind {
        ReactionKind::Then => {
            let handler = if rejected {
                &reaction.on_rejected
            } else {
                &reaction.on_fulfilled
            };
            if let Some(handler) = handler.as_ref().filter(|handler| is_callable(handler)) {
                interp.clear_pending_throw();
                let outcome =
                    interp.call_value(handler.clone(), Value::Undefined, vec![value.clone()]);
                match outcome {
                    Ok(result) => {
                        interp.clear_pending_throw();
                        resolve_promise(interp, &reaction.derived, result);
                    }
                    Err(error) => {
                        let thrown = thrown_value(interp, error);
                        reject_promise(interp, &reaction.derived, thrown);
                    }
                }
            } else if rejected {
                reject_promise(interp, &reaction.derived, value);
            } else {
                resolve_promise(interp, &reaction.derived, value);
            }
        }
        ReactionKind::Finally(callback) => {
            interp.clear_pending_throw();
            let outcome = interp.call_value(callback.clone(), Value::Undefined, Vec::new());
            match outcome {
                Ok(_ignored) => {
                    interp.clear_pending_throw();
                    if rejected {
                        reject_promise(interp, &reaction.derived, value);
                    } else {
                        resolve_promise(interp, &reaction.derived, value);
                    }
                }
                Err(error) => {
                    let thrown = thrown_value(interp, error);
                    reject_promise(interp, &reaction.derived, thrown);
                }
            }
        }
    }
}

fn attach_reaction(
    interp: &mut Interpreter,
    state: &Rc<RefCell<PromiseState>>,
    reaction: PromiseReaction,
) {
    // Any reaction marks the upstream promise as handled for unhandled
    // rejection reporting. If the handler propagates the rejection, the
    // derived promise becomes the new unhandled candidate.
    interp.untrack_unhandled(state);
    let settled = {
        let mut inner = state.borrow_mut();
        match &inner.status {
            PromiseStatus::Pending => {
                inner.reactions.push(reaction);
                return;
            }
            PromiseStatus::Fulfilled(value) => (value.clone(), false),
            PromiseStatus::Rejected(reason) => (reason.clone(), true),
        }
    };
    schedule_reaction(interp, reaction, settled.0, settled.1);
}

/// Reject a promise with `reason` (no-op when it already settled).
pub(crate) fn reject_promise(
    interp: &mut Interpreter,
    state: &Rc<RefCell<PromiseState>>,
    reason: Value,
) {
    settle(interp, state, PromiseStatus::Rejected(reason));
}

/// Resolve a promise with `value`, adopting promises and thenables.
pub(crate) fn resolve_promise(
    interp: &mut Interpreter,
    state: &Rc<RefCell<PromiseState>>,
    value: Value,
) {
    if !matches!(state.borrow().status, PromiseStatus::Pending) {
        return;
    }
    if let Value::Promise(other) = &value {
        if Rc::ptr_eq(other, state) {
            reject_promise(
                interp,
                state,
                error_value("TypeError", "Chaining cycle detected for promise"),
            );
            return;
        }
        // Adopt the other promise: settle `state` exactly with its outcome.
        let reaction = PromiseReaction {
            on_fulfilled: None,
            on_rejected: None,
            derived: state.clone(),
            kind: ReactionKind::Then,
        };
        attach_reaction(interp, other, reaction);
        return;
    }

    // Thenable assimilation: any object with a callable `then` property.
    let then = match &value {
        Value::Object(_) | Value::Array(_) | Value::Function(_) | Value::DomNode(_) => {
            get_property(&value, "then").ok().filter(is_callable)
        }
        _ => None,
    };
    if let Some(then) = then {
        // Like the specification, call the thenable's `then` method in its own
        // microtask rather than synchronously inside resolve.
        let target = state.clone();
        let job = native(move |interp, _this, _arguments| {
            assimilate_thenable(interp, &target, &value, &then);
            Ok(Value::Undefined)
        });
        interp.enqueue_microtask(job);
        return;
    }

    settle(interp, state, PromiseStatus::Fulfilled(value));
}

/// Run one thenable-assimilation job: call `thenable.then(resolve, reject)`.
fn assimilate_thenable(
    interp: &mut Interpreter,
    target: &Rc<RefCell<PromiseState>>,
    thenable: &Value,
    then: &Value,
) {
    if !matches!(target.borrow().status, PromiseStatus::Pending) {
        return;
    }
    let already = Rc::new(Cell::new(false));

    let resolve_target = target.clone();
    let resolve_guard = already.clone();
    let resolve_thenable = thenable.clone();
    let resolve_fn = native(move |interp, _this, arguments| {
        if resolve_guard.replace(true) {
            return Ok(Value::Undefined);
        }
        let argument = arguments.first().cloned().unwrap_or(Value::Undefined);
        if same_identity(&resolve_thenable, &argument) {
            reject_promise(
                interp,
                &resolve_target,
                error_value("TypeError", "Chaining cycle detected for promise"),
            );
        } else {
            resolve_promise(interp, &resolve_target, argument);
        }
        Ok(Value::Undefined)
    });

    let reject_target = target.clone();
    let reject_guard = already.clone();
    let reject_fn = native(move |interp, _this, arguments| {
        if reject_guard.replace(true) {
            return Ok(Value::Undefined);
        }
        reject_promise(
            interp,
            &reject_target,
            arguments.first().cloned().unwrap_or(Value::Undefined),
        );
        Ok(Value::Undefined)
    });

    interp.clear_pending_throw();
    let outcome = interp.call_value(then.clone(), thenable.clone(), vec![resolve_fn, reject_fn]);
    if let Err(error) = outcome {
        if !already.replace(true) {
            let thrown = thrown_value(interp, error);
            reject_promise(interp, target, thrown);
        } else {
            // A thenable that resolved and then threw: the throw is ignored.
            interp.take_pending_throw();
        }
    }
}

fn then_implementation(
    interp: &mut Interpreter,
    state: &Rc<RefCell<PromiseState>>,
    on_fulfilled: Option<Value>,
    on_rejected: Option<Value>,
) -> Value {
    let derived = new_state();
    let reaction = PromiseReaction {
        on_fulfilled: on_fulfilled.filter(is_callable),
        on_rejected: on_rejected.filter(is_callable),
        derived: derived.clone(),
        kind: ReactionKind::Then,
    };
    attach_reaction(interp, state, reaction);
    Value::Promise(derived)
}

fn finally_implementation(
    interp: &mut Interpreter,
    state: &Rc<RefCell<PromiseState>>,
    callback: Option<Value>,
) -> Value {
    let derived = new_state();
    let kind = match callback.filter(is_callable) {
        Some(callback) => ReactionKind::Finally(callback),
        None => ReactionKind::Then,
    };
    let reaction = PromiseReaction {
        on_fulfilled: None,
        on_rejected: None,
        derived: derived.clone(),
        kind,
    };
    attach_reaction(interp, state, reaction);
    Value::Promise(derived)
}

/// Property lookup on a promise instance (`.then`, `.catch`, `.finally`).
pub(crate) fn promise_property(state: &Rc<RefCell<PromiseState>>, key: &str) -> Value {
    match key {
        "then" => {
            let state = state.clone();
            native(move |interp, _this, arguments| {
                let on_fulfilled = arguments.first().cloned();
                let on_rejected = arguments.get(1).cloned();
                Ok(then_implementation(
                    interp,
                    &state,
                    on_fulfilled,
                    on_rejected,
                ))
            })
        }
        "catch" => {
            let state = state.clone();
            native(move |interp, _this, arguments| {
                let on_rejected = arguments.first().cloned();
                Ok(then_implementation(interp, &state, None, on_rejected))
            })
        }
        "finally" => {
            let state = state.clone();
            native(move |interp, _this, arguments| {
                let callback = arguments.first().cloned();
                Ok(finally_implementation(interp, &state, callback))
            })
        }
        "toString" | "valueOf" => {
            native(|_interp, _this, _arguments| Ok(Value::String("[object Promise]".to_string())))
        }
        _ => Value::Undefined,
    }
}

/// Property lookup on the global `Promise` constructor object.
pub(crate) fn constructor_property(key: &str) -> Value {
    match key {
        "resolve" => native(|interp, _this, arguments| {
            let value = arguments.first().cloned().unwrap_or(Value::Undefined);
            if let Value::Promise(existing) = &value {
                return Ok(Value::Promise(existing.clone()));
            }
            let state = new_state();
            resolve_promise(interp, &state, value);
            Ok(Value::Promise(state))
        }),
        "reject" => native(|interp, _this, arguments| {
            let state = new_state();
            reject_promise(
                interp,
                &state,
                arguments.first().cloned().unwrap_or(Value::Undefined),
            );
            Ok(Value::Promise(state))
        }),
        "name" => Value::String("Promise".to_string()),
        "toString" => native(|_interp, _this, _arguments| {
            Ok(Value::String(
                "function Promise() { [native code] }".to_string(),
            ))
        }),
        _ => Value::Undefined,
    }
}

/// `new Promise(executor)` (also accepts a plain call).
pub(crate) fn construct_promise(
    interp: &mut Interpreter,
    arguments: Vec<Value>,
) -> Result<Value, EvalError> {
    let Some(executor) = arguments.into_iter().next().filter(is_callable) else {
        return Err(EvalError::new(
            "Promise constructor requires an executor function",
        ));
    };
    let state = new_state();
    let already = Rc::new(Cell::new(false));

    let resolve_target = state.clone();
    let resolve_guard = already.clone();
    let resolve = native(move |interp, _this, arguments| {
        if resolve_guard.replace(true) {
            return Ok(Value::Undefined);
        }
        resolve_promise(
            interp,
            &resolve_target,
            arguments.first().cloned().unwrap_or(Value::Undefined),
        );
        Ok(Value::Undefined)
    });

    let reject_target = state.clone();
    let reject_guard = already.clone();
    let reject = native(move |interp, _this, arguments| {
        if reject_guard.replace(true) {
            return Ok(Value::Undefined);
        }
        reject_promise(
            interp,
            &reject_target,
            arguments.first().cloned().unwrap_or(Value::Undefined),
        );
        Ok(Value::Undefined)
    });

    interp.clear_pending_throw();
    let outcome = interp.call_value(executor, Value::Undefined, vec![resolve, reject]);
    if let Err(error) = outcome {
        if !already.replace(true) {
            let thrown = thrown_value(interp, error);
            reject_promise(interp, &state, thrown);
        } else {
            interp.take_pending_throw();
        }
    }
    Ok(Value::Promise(state))
}
