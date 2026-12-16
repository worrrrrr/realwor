//! Tree-walking JavaScript interpreter.
//!
//! This is a small but real runtime: lexical environments, closures, arrow
//! functions with lexical `this`, arithmetic/comparison/assignment, objects,
//! arrays, loops with `break`/`continue`, `try`/`catch`/`throw`, `switch`,
//! `Math`/`JSON`/common array and string methods, and the DOM binding added by
//! [`crate::browser`]. It is not a complete ECMAScript implementation.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::rc::Rc;
use std::time::Duration;

use crate::browser::DomHandle;
use crate::net::{Client, TrustStore};

use super::ast::{
    ArrowBody, AssignmentOp, BinaryOp, Expression, Program, Statement, TemplatePart, UnaryOp,
    UpdateOp, VariableKind,
};
use super::fetch;
use super::lexer::JsError;
use super::parser::parse_program;
use super::promise::{self, PromiseState};

/// Interpreter/runtime error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvalError {
    pub message: String,
}

impl EvalError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for EvalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "JavaScript runtime error: {}", self.message)
    }
}

impl std::error::Error for EvalError {}

impl From<JsError> for EvalError {
    fn from(error: JsError) -> Self {
        Self::new(error.to_string())
    }
}

type EnvRef = Rc<RefCell<Environment>>;
type NativeCall = Rc<dyn Fn(&mut Interpreter, Value, Vec<Value>) -> Result<Value, EvalError>>;

/// A JavaScript value.
#[derive(Clone)]
pub enum Value {
    Undefined,
    Null,
    Boolean(bool),
    Number(f64),
    String(String),
    Array(Rc<RefCell<Vec<Value>>>),
    Object(Rc<RefCell<HashMap<String, Value>>>),
    Function(Rc<FunctionValue>),
    NativeFunction(NativeCall),
    DomNode(Rc<DomHandle>),
    Promise(Rc<RefCell<PromiseState>>),
    PromiseConstructor,
}

impl fmt::Debug for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Undefined => write!(f, "Undefined"),
            Self::Null => write!(f, "Null"),
            Self::Boolean(value) => write!(f, "Boolean({value})"),
            Self::Number(value) => write!(f, "Number({value})"),
            Self::String(value) => write!(f, "String({value:?})"),
            Self::Array(value) => write!(f, "Array({:?})", value.borrow()),
            Self::Object(value) => write!(f, "Object({:?})", value.borrow()),
            Self::Function(function) => write!(
                f,
                "Function({})",
                function.name.as_deref().unwrap_or("anonymous")
            ),
            Self::NativeFunction(_) => write!(f, "NativeFunction"),
            Self::DomNode(handle) => write!(f, "DomNode({})", handle.node_id()),
            Self::Promise(_) => write!(f, "Promise"),
            Self::PromiseConstructor => write!(f, "PromiseConstructor"),
        }
    }
}

impl PartialEq for Value {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Undefined, Self::Undefined) | (Self::Null, Self::Null) => true,
            (Self::Boolean(a), Self::Boolean(b)) => a == b,
            (Self::Number(a), Self::Number(b)) => a == b,
            (Self::String(a), Self::String(b)) => a == b,
            (Self::Array(a), Self::Array(b)) => Rc::ptr_eq(a, b),
            (Self::Object(a), Self::Object(b)) => Rc::ptr_eq(a, b),
            (Self::Function(a), Self::Function(b)) => Rc::ptr_eq(a, b),
            (Self::NativeFunction(a), Self::NativeFunction(b)) => Rc::ptr_eq(a, b),
            (Self::DomNode(a), Self::DomNode(b)) => Rc::ptr_eq(a, b),
            (Self::Promise(a), Self::Promise(b)) => Rc::ptr_eq(a, b),
            (Self::PromiseConstructor, Self::PromiseConstructor) => true,
            _ => false,
        }
    }
}

impl Value {
    pub fn is_truthy(&self) -> bool {
        match self {
            Self::Undefined | Self::Null => false,
            Self::Boolean(value) => *value,
            Self::Number(value) => *value != 0.0 && !value.is_nan(),
            Self::String(value) => !value.is_empty(),
            Self::Array(_) | Self::Object(_) | Self::Function(_) | Self::NativeFunction(_) => true,
            Self::DomNode(_) => true,
            Self::Promise(_) | Self::PromiseConstructor => true,
        }
    }

    pub fn to_number(&self) -> f64 {
        match self {
            Self::Undefined => f64::NAN,
            Self::Null => 0.0,
            Self::Boolean(value) => {
                if *value {
                    1.0
                } else {
                    0.0
                }
            }
            Self::Number(value) => *value,
            Self::String(value) => {
                let trimmed = value.trim();
                if trimmed.is_empty() {
                    0.0
                } else if let Some(hex) = trimmed
                    .strip_prefix("0x")
                    .or_else(|| trimmed.strip_prefix("0X"))
                {
                    u64::from_str_radix(hex, 16)
                        .map(|value| value as f64)
                        .unwrap_or(f64::NAN)
                } else {
                    match trimmed {
                        "Infinity" | "+Infinity" => f64::INFINITY,
                        "-Infinity" => f64::NEG_INFINITY,
                        _ => trimmed.parse::<f64>().unwrap_or(f64::NAN),
                    }
                }
            }
            Self::Array(_)
            | Self::Object(_)
            | Self::Function(_)
            | Self::NativeFunction(_)
            | Self::DomNode(_)
            | Self::Promise(_)
            | Self::PromiseConstructor => f64::NAN,
        }
    }

    pub fn to_display_string(&self) -> String {
        match self {
            Self::Undefined => "undefined".to_string(),
            Self::Null => "null".to_string(),
            Self::Boolean(value) => value.to_string(),
            Self::Number(value) => format_number(*value),
            Self::String(value) => value.clone(),
            Self::Array(values) => values
                .borrow()
                .iter()
                .map(|value| match value {
                    Self::Undefined | Self::Null => String::new(),
                    other => other.to_display_string(),
                })
                .collect::<Vec<_>>()
                .join(","),
            Self::Object(map) => {
                let borrowed = map.borrow();
                match (borrowed.get("name"), borrowed.get("message")) {
                    (Some(Self::String(name)), Some(Self::String(message))) => {
                        format!("{name}: {message}")
                    }
                    _ => "[object Object]".to_string(),
                }
            }
            Self::Function(function) => {
                format!(
                    "function {}",
                    function.name.as_deref().unwrap_or("anonymous")
                )
            }
            Self::NativeFunction(_) => "function () { [native code] }".to_string(),
            Self::DomNode(_) => "[object Node]".to_string(),
            Self::Promise(_) => "[object Promise]".to_string(),
            Self::PromiseConstructor => "function Promise() { [native code] }".to_string(),
        }
    }
}

fn format_number(value: f64) -> String {
    if value.is_nan() {
        return "NaN".to_string();
    }
    if value == f64::INFINITY {
        return "Infinity".to_string();
    }
    if value == f64::NEG_INFINITY {
        return "-Infinity".to_string();
    }
    if value.fract() == 0.0 && value.abs() < 1e21 {
        return format!("{value:.0}");
    }
    value.to_string()
}

fn type_of(value: &Value) -> &'static str {
    match value {
        Value::Undefined => "undefined",
        Value::Null => "object",
        Value::Boolean(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) | Value::Object(_) | Value::DomNode(_) => "object",
        Value::Function(_) | Value::NativeFunction(_) => "function",
        Value::Promise(_) => "object",
        Value::PromiseConstructor => "function",
    }
}

/// A user-defined JavaScript function closure.
#[derive(Clone)]
pub struct FunctionValue {
    pub name: Option<String>,
    pub params: Vec<String>,
    pub body: Vec<Statement>,
    closure: EnvRef,
    /// Arrow functions ignore the call-site receiver and use `captured_this`.
    arrow: bool,
    captured_this: Option<Value>,
}

#[derive(Clone)]
pub struct Environment {
    values: HashMap<String, Value>,
    parent: Option<EnvRef>,
}

impl Environment {
    fn child(parent: Option<EnvRef>) -> EnvRef {
        Rc::new(RefCell::new(Self {
            values: HashMap::new(),
            parent,
        }))
    }

    fn get(env: &EnvRef, name: &str) -> Option<Value> {
        let mut current = Some(env.clone());
        while let Some(scope) = current {
            let (found, parent) = {
                let borrowed = scope.borrow();
                (borrowed.values.get(name).cloned(), borrowed.parent.clone())
            };
            if let Some(value) = found {
                return Some(value);
            }
            current = parent;
        }
        None
    }

    fn set(env: &EnvRef, name: &str, value: Value) {
        let mut current = Some(env.clone());
        while let Some(scope) = current {
            let contains = {
                let borrowed = scope.borrow();
                (borrowed.values.contains_key(name), borrowed.parent.clone())
            };
            if contains.0 {
                scope.borrow_mut().values.insert(name.to_string(), value);
                return;
            }
            current = contains.1;
        }
        env.borrow_mut().values.insert(name.to_string(), value);
    }

    fn define(env: &EnvRef, name: &str, value: Value) {
        env.borrow_mut().values.insert(name.to_string(), value);
    }
}

enum Flow {
    Normal(Value),
    Return(Value),
    Break,
    Continue,
}

/// Tree-walking interpreter with a global environment and captured console output.
pub struct Interpreter {
    global: EnvRef,
    output: Rc<RefCell<Vec<String>>>,
    steps: usize,
    max_steps: usize,
    /// Value of the most recent `throw`, consumed by the nearest `try` handler.
    pending_throw: Option<Value>,
    /// Microtasks queued by promises, drained at microtask checkpoints.
    microtasks: VecDeque<Value>,
    /// Rejected promises waiting to be reported as unhandled at the next
    /// microtask checkpoint.
    unhandled_rejections: Vec<Rc<RefCell<PromiseState>>>,
}

impl Default for Interpreter {
    fn default() -> Self {
        Self::new()
    }
}

impl Interpreter {
    pub fn new() -> Self {
        let global = Environment::child(None);
        let output = Rc::new(RefCell::new(Vec::new()));
        let output_handle = output.clone();
        let log = native(move |_interp, _this, arguments| {
            let line = arguments
                .iter()
                .map(Value::to_display_string)
                .collect::<Vec<_>>()
                .join(" ");
            output_handle.borrow_mut().push(line);
            Ok(Value::Undefined)
        });
        let mut console = HashMap::new();
        console.insert("log".to_string(), log.clone());
        console.insert("warn".to_string(), log.clone());
        console.insert("error".to_string(), log);
        Environment::define(
            &global,
            "console",
            Value::Object(Rc::new(RefCell::new(console))),
        );
        install_math(&global);
        install_json(&global);
        install_object_and_array_globals(&global);
        install_global_functions(&global);
        Environment::define(&global, "Promise", Value::PromiseConstructor);
        Environment::define(&global, "undefined", Value::Undefined);
        Environment::define(&global, "NaN", Value::Number(f64::NAN));
        Environment::define(&global, "Infinity", Value::Number(f64::INFINITY));

        let mut interpreter = Self {
            global,
            output,
            steps: 0,
            max_steps: 1_000_000,
            pending_throw: None,
            microtasks: VecDeque::new(),
            unhandled_rejections: Vec::new(),
        };
        // The browser runtime re-installs `fetch` with its own trust store and
        // timeout. The interpreter default uses the bundled Mozilla roots.
        interpreter.install_fetch(TrustStore::default(), promise::DEFAULT_FETCH_TIMEOUT);
        interpreter
    }

    /// Evaluate source, returning its last expression value.
    ///
    /// A microtask checkpoint runs when evaluation finishes: promise reactions
    /// queued by the script (and by microtasks they enqueue) execute before
    /// `eval` returns, even when the script itself throws. This mirrors a
    /// browser's "run a classic script" task followed by its microtask
    /// checkpoint; timers do not run here.
    pub fn eval(&mut self, source: &str) -> Result<Value, EvalError> {
        self.steps = 0;
        self.pending_throw = None;
        let program = parse_program(source)?;
        let result = self.eval_program(&program);
        let saved_throw = self.pending_throw.take();
        self.run_microtasks();
        if result.is_err() {
            self.pending_throw = saved_throw;
        }
        result
    }

    /// Define a value in the global environment (host-object injection).
    pub fn define_global(&mut self, name: &str, value: Value) {
        Environment::define(&self.global, name, value);
    }

    /// Invoke a JavaScript value (function or native function) from host code.
    ///
    /// This does not run a microtask checkpoint; a host that treats the call as
    /// a task (like a timer or event callback) should call
    /// [`Interpreter::run_microtasks`] afterwards. [`crate::browser::BrowserRuntime`]
    /// does so automatically after every timer and event dispatch.
    pub fn call(&mut self, function: Value, arguments: Vec<Value>) -> Result<Value, EvalError> {
        self.pending_throw = None;
        self.call_value(function, Value::Undefined, arguments)
    }

    /// Install the global `fetch(url, options?)` function using the given trust
    /// store and default timeout, with a fresh private cookie jar. See
    /// [`super::fetch`] for the transport and blocking semantics. To share
    /// cookies or redirect limits with other clients, use
    /// [`Interpreter::install_fetch_with_client`].
    pub fn install_fetch(&mut self, trust: TrustStore, timeout: Duration) {
        self.install_fetch_with_client(Client::new(trust, timeout));
    }

    /// Install the global `fetch(url, options?)` function bound to a
    /// [`Client`]. The client supplies the trust store, default timeout,
    /// redirect limit and cookie jar; clones of the client share its cookies.
    pub fn install_fetch_with_client(&mut self, client: Client) {
        let fetch = fetch::fetch_function(client);
        self.define_global("fetch", fetch);
    }

    /// Queue a JavaScript value to run at the next microtask checkpoint.
    ///
    /// The value is invoked with `this === undefined` and no arguments. Promise
    /// reactions are queued through this same path.
    pub fn enqueue_microtask(&mut self, callback: Value) {
        self.microtasks.push_back(callback);
    }

    /// Number of queued microtasks waiting for the next checkpoint.
    pub fn pending_microtasks(&self) -> usize {
        self.microtasks.len()
    }

    /// Run every queued microtask, including microtasks they enqueue, in FIFO
    /// order. Callbacks never run synchronously from promise methods; this is
    /// the only place they are invoked.
    ///
    /// Rejected promises that still have no handler when the queue is empty are
    /// reported once through the console capture as
    /// `Unhandled promise rejection: <reason>`; they never panic or abort.
    pub fn run_microtasks(&mut self) {
        // Guard against a pathological microtask that keeps enqueueing more.
        let mut budget = 100_000usize;
        while let Some(job) = self.microtasks.pop_front() {
            if budget == 0 {
                self.output.borrow_mut().push(
                    "Microtask queue limit exceeded; remaining microtasks were dropped".to_string(),
                );
                self.microtasks.clear();
                break;
            }
            budget -= 1;
            self.pending_throw = None;
            if let Err(error) = self.call_value(job, Value::Undefined, Vec::new()) {
                let message = self
                    .pending_throw
                    .take()
                    .map(|value| value.to_display_string())
                    .unwrap_or(error.message);
                self.output
                    .borrow_mut()
                    .push(format!("Uncaught error in microtask: {message}"));
            }
            self.pending_throw = None;
        }
        self.report_unhandled_rejections();
    }

    fn report_unhandled_rejections(&mut self) {
        let pending = std::mem::take(&mut self.unhandled_rejections);
        for promise in pending {
            let reason = promise.borrow().rejection_reason();
            if let Some(reason) = reason {
                self.output.borrow_mut().push(format!(
                    "Unhandled promise rejection: {}",
                    reason.to_display_string()
                ));
            }
        }
    }

    pub(crate) fn track_unhandled(&mut self, promise: Rc<RefCell<PromiseState>>) {
        self.unhandled_rejections.push(promise);
    }

    pub(crate) fn untrack_unhandled(&mut self, promise: &Rc<RefCell<PromiseState>>) {
        self.unhandled_rejections
            .retain(|candidate| !Rc::ptr_eq(candidate, promise));
    }

    pub(crate) fn take_pending_throw(&mut self) -> Option<Value> {
        self.pending_throw.take()
    }

    pub(crate) fn clear_pending_throw(&mut self) {
        self.pending_throw = None;
    }

    /// Lines written through the built-in `console.log`.
    pub fn output(&self) -> Vec<String> {
        self.output.borrow().clone()
    }

    fn tick(&mut self) -> Result<(), EvalError> {
        self.steps += 1;
        if self.steps > self.max_steps {
            return Err(EvalError::new("execution limit exceeded"));
        }
        Ok(())
    }

    fn eval_program(&mut self, program: &Program) -> Result<Value, EvalError> {
        let env = self.global.clone();
        match self.eval_statements(&program.body, &env)? {
            Flow::Normal(value) | Flow::Return(value) => Ok(value),
            Flow::Break => Err(EvalError::new("illegal break statement")),
            Flow::Continue => Err(EvalError::new("illegal continue statement")),
        }
    }

    fn eval_statements(
        &mut self,
        statements: &[Statement],
        env: &EnvRef,
    ) -> Result<Flow, EvalError> {
        let mut last = Value::Undefined;
        for statement in statements {
            self.tick()?;
            match self.eval_statement(statement, env)? {
                Flow::Normal(value) => last = value,
                other => return Ok(other),
            }
        }
        Ok(Flow::Normal(last))
    }

    fn eval_statement(&mut self, statement: &Statement, env: &EnvRef) -> Result<Flow, EvalError> {
        match statement {
            Statement::Empty => Ok(Flow::Normal(Value::Undefined)),
            Statement::Expression(expression) => {
                Ok(Flow::Normal(self.eval_expression(expression, env)?))
            }
            Statement::Block(statements) => {
                let child = Environment::child(Some(env.clone()));
                self.eval_statements(statements, &child)
            }
            Statement::VariableDeclaration { declarations, .. } => {
                for declaration in declarations {
                    let value = match &declaration.init {
                        Some(expression) => self.eval_expression(expression, env)?,
                        None => Value::Undefined,
                    };
                    Environment::define(env, &declaration.name, value);
                }
                Ok(Flow::Normal(Value::Undefined))
            }
            Statement::If {
                test,
                consequent,
                alternate,
            } => {
                let condition = self.eval_expression(test, env)?.is_truthy();
                if condition {
                    self.eval_statement(consequent, env)
                } else if let Some(alternate) = alternate {
                    self.eval_statement(alternate, env)
                } else {
                    Ok(Flow::Normal(Value::Undefined))
                }
            }
            Statement::While { test, body } => {
                loop {
                    self.tick()?;
                    if !self.eval_expression(test, env)?.is_truthy() {
                        break;
                    }
                    match self.eval_statement(body, env)? {
                        Flow::Normal(_) | Flow::Continue => {}
                        Flow::Break => break,
                        Flow::Return(value) => return Ok(Flow::Return(value)),
                    }
                }
                Ok(Flow::Normal(Value::Undefined))
            }
            Statement::For {
                init,
                test,
                update,
                body,
            } => self.eval_for(init.as_deref(), test.as_ref(), update.as_ref(), body, env),
            Statement::ForOf {
                kind,
                name,
                iterable,
                body,
            } => {
                let value = self.eval_expression(iterable, env)?;
                let items: Vec<Value> = match &value {
                    Value::Array(values) => values.borrow().clone(),
                    Value::String(text) => text
                        .chars()
                        .map(|ch| Value::String(ch.to_string()))
                        .collect(),
                    Value::Undefined | Value::Null => {
                        return Err(EvalError::new("value is not iterable"));
                    }
                    other => {
                        return Err(EvalError::new(format!(
                            "{} is not iterable",
                            other.to_display_string()
                        )));
                    }
                };
                for item in items {
                    self.tick()?;
                    let flow = match kind {
                        Some(_) => {
                            let iteration_env = Environment::child(Some(env.clone()));
                            Environment::define(&iteration_env, name, item);
                            self.eval_statement(body, &iteration_env)?
                        }
                        None => {
                            Environment::set(env, name, item);
                            self.eval_statement(body, env)?
                        }
                    };
                    match flow {
                        Flow::Normal(_) | Flow::Continue => {}
                        Flow::Break => break,
                        Flow::Return(value) => return Ok(Flow::Return(value)),
                    }
                }
                Ok(Flow::Normal(Value::Undefined))
            }
            Statement::ForIn {
                kind,
                name,
                object,
                body,
            } => {
                let value = self.eval_expression(object, env)?;
                let keys: Vec<String> = match &value {
                    Value::Object(map) => {
                        let mut keys: Vec<String> = map.borrow().keys().cloned().collect();
                        keys.sort();
                        keys
                    }
                    Value::Array(values) => (0..values.borrow().len())
                        .map(|index| index.to_string())
                        .collect(),
                    Value::String(text) => (0..text.chars().count())
                        .map(|index| index.to_string())
                        .collect(),
                    Value::Undefined | Value::Null => Vec::new(),
                    other => {
                        return Err(EvalError::new(format!(
                            "for...in target {} is not an object",
                            other.to_display_string()
                        )));
                    }
                };
                for key in keys {
                    self.tick()?;
                    let property = Value::String(key);
                    let flow = match kind {
                        Some(_) => {
                            let iteration_env = Environment::child(Some(env.clone()));
                            Environment::define(&iteration_env, name, property);
                            self.eval_statement(body, &iteration_env)?
                        }
                        None => {
                            Environment::set(env, name, property);
                            self.eval_statement(body, env)?
                        }
                    };
                    match flow {
                        Flow::Normal(_) | Flow::Continue => {}
                        Flow::Break => break,
                        Flow::Return(value) => return Ok(Flow::Return(value)),
                    }
                }
                Ok(Flow::Normal(Value::Undefined))
            }
            Statement::FunctionDeclaration { name, params, body } => {
                let function = Value::Function(Rc::new(FunctionValue {
                    name: Some(name.clone()),
                    params: params.clone(),
                    body: body.clone(),
                    closure: env.clone(),
                    arrow: false,
                    captured_this: None,
                }));
                Environment::define(env, name, function);
                Ok(Flow::Normal(Value::Undefined))
            }
            Statement::Return(expression) => {
                let value = match expression {
                    Some(expression) => self.eval_expression(expression, env)?,
                    None => Value::Undefined,
                };
                Ok(Flow::Return(value))
            }
            Statement::Break => Ok(Flow::Break),
            Statement::Continue => Ok(Flow::Continue),
            Statement::Throw(expression) => {
                let value = self.eval_expression(expression, env)?;
                let message = format!("uncaught exception: {}", value.to_display_string());
                self.pending_throw = Some(value);
                Err(EvalError::new(message))
            }
            Statement::Try {
                block,
                param,
                handler,
                finalizer,
            } => {
                let block_env = Environment::child(Some(env.clone()));
                let mut result = self.eval_statements(block, &block_env);
                if result.is_err() {
                    if let Some(handler_body) = handler {
                        let error = result.err().expect("checked above");
                        let thrown = self
                            .pending_throw
                            .take()
                            .unwrap_or_else(|| Value::String(error.message.clone()));
                        let catch_env = Environment::child(Some(env.clone()));
                        if let Some(param) = param {
                            Environment::define(&catch_env, param, thrown);
                        }
                        result = self.eval_statements(handler_body, &catch_env);
                    }
                }
                if let Some(finalizer_body) = finalizer {
                    let previous_throw = self.pending_throw.take();
                    let finally_env = Environment::child(Some(env.clone()));
                    let finally_result = self.eval_statements(finalizer_body, &finally_env);
                    match finally_result {
                        Err(error) => return Err(error),
                        Ok(Flow::Normal(_)) => {
                            if result.is_err() {
                                self.pending_throw = previous_throw;
                            }
                        }
                        Ok(flow) => return Ok(flow),
                    }
                }
                result
            }
            Statement::Switch {
                discriminant,
                cases,
            } => {
                let target = self.eval_expression(discriminant, env)?;
                let mut start = None;
                for (index, case) in cases.iter().enumerate() {
                    if let Some(test) = &case.test {
                        let value = self.eval_expression(test, env)?;
                        if strict_equal(&target, &value) {
                            start = Some(index);
                            break;
                        }
                    }
                }
                if start.is_none() {
                    start = cases.iter().position(|case| case.test.is_none());
                }
                let Some(start) = start else {
                    return Ok(Flow::Normal(Value::Undefined));
                };
                let switch_env = Environment::child(Some(env.clone()));
                let mut last = Value::Undefined;
                'cases: for case in &cases[start..] {
                    for statement in &case.consequent {
                        self.tick()?;
                        match self.eval_statement(statement, &switch_env)? {
                            Flow::Normal(value) => last = value,
                            Flow::Break => break 'cases,
                            Flow::Continue => return Ok(Flow::Continue),
                            Flow::Return(value) => return Ok(Flow::Return(value)),
                        }
                    }
                }
                Ok(Flow::Normal(last))
            }
        }
    }

    fn eval_for(
        &mut self,
        init: Option<&Statement>,
        test: Option<&Expression>,
        update: Option<&Expression>,
        body: &Statement,
        env: &EnvRef,
    ) -> Result<Flow, EvalError> {
        let mut binding_names: Vec<String> = Vec::new();
        let loop_env = match init {
            None => env.clone(),
            Some(Statement::VariableDeclaration { kind, declarations })
                if *kind != VariableKind::Var =>
            {
                let loop_env = Environment::child(Some(env.clone()));
                for declaration in declarations {
                    let value = match &declaration.init {
                        Some(expression) => self.eval_expression(expression, &loop_env)?,
                        None => Value::Undefined,
                    };
                    Environment::define(&loop_env, &declaration.name, value);
                    binding_names.push(declaration.name.clone());
                }
                loop_env
            }
            Some(init_statement) => {
                self.eval_statement(init_statement, env)?;
                env.clone()
            }
        };

        loop {
            self.tick()?;
            if let Some(test) = test {
                if !self.eval_expression(test, &loop_env)?.is_truthy() {
                    break;
                }
            }
            // `let`/`const` loop bindings get a fresh environment each
            // iteration so closures created in the body capture distinct
            // values (matching ES per-iteration bindings).
            let iteration_env = if binding_names.is_empty() {
                loop_env.clone()
            } else {
                let child = Environment::child(Some(loop_env.clone()));
                for name in &binding_names {
                    let value = Environment::get(&loop_env, name).unwrap_or(Value::Undefined);
                    Environment::define(&child, name, value);
                }
                child
            };
            match self.eval_statement(body, &iteration_env)? {
                Flow::Normal(_) | Flow::Continue => {}
                Flow::Break => break,
                Flow::Return(value) => return Ok(Flow::Return(value)),
            }
            // Run the update in its own copy of the loop bindings so closures
            // created in the body keep the value from their own iteration.
            let update_env = if binding_names.is_empty() {
                iteration_env.clone()
            } else {
                let child = Environment::child(Some(loop_env.clone()));
                for name in &binding_names {
                    let value = Environment::get(&iteration_env, name).unwrap_or(Value::Undefined);
                    Environment::define(&child, name, value);
                }
                child
            };
            if let Some(update) = update {
                self.eval_expression(update, &update_env)?;
            }
            for name in &binding_names {
                let value = Environment::get(&update_env, name).unwrap_or(Value::Undefined);
                Environment::define(&loop_env, name, value);
            }
        }
        Ok(Flow::Normal(Value::Undefined))
    }

    fn member_key(
        &mut self,
        property: &Expression,
        computed: bool,
        env: &EnvRef,
    ) -> Result<String, EvalError> {
        if computed {
            Ok(self.eval_expression(property, env)?.to_display_string())
        } else {
            match property {
                Expression::Identifier(name) => Ok(name.clone()),
                _ => Err(EvalError::new("invalid property access")),
            }
        }
    }

    fn eval_expression(
        &mut self,
        expression: &Expression,
        env: &EnvRef,
    ) -> Result<Value, EvalError> {
        match expression {
            Expression::Number(value) => Ok(Value::Number(*value)),
            Expression::String(value) => Ok(Value::String(value.clone())),
            Expression::Boolean(value) => Ok(Value::Boolean(*value)),
            Expression::Null => Ok(Value::Null),
            Expression::This => Ok(Environment::get(env, "this").unwrap_or(Value::Undefined)),
            Expression::Identifier(name) => Environment::get(env, name)
                .ok_or_else(|| EvalError::new(format!("{name} is not defined"))),
            Expression::Array(elements) => {
                let mut values = Vec::with_capacity(elements.len());
                for element in elements {
                    values.push(self.eval_expression(element, env)?);
                }
                Ok(Value::Array(Rc::new(RefCell::new(values))))
            }
            Expression::Object(properties) => {
                let mut map = HashMap::new();
                for property in properties {
                    let value = self.eval_expression(&property.value, env)?;
                    map.insert(property.key.clone(), value);
                }
                Ok(Value::Object(Rc::new(RefCell::new(map))))
            }
            Expression::Template(parts) => {
                let mut text = String::new();
                for part in parts {
                    match part {
                        TemplatePart::Text(part) => text.push_str(part),
                        TemplatePart::Expression(expression) => {
                            let value = self.eval_expression(expression, env)?;
                            text.push_str(&value.to_display_string());
                        }
                    }
                }
                Ok(Value::String(text))
            }
            Expression::Function { name, params, body } => {
                Ok(Value::Function(Rc::new(FunctionValue {
                    name: name.clone(),
                    params: params.clone(),
                    body: body.clone(),
                    closure: env.clone(),
                    arrow: false,
                    captured_this: None,
                })))
            }
            Expression::Arrow { params, body } => {
                let body = match body {
                    ArrowBody::Block(statements) => statements.clone(),
                    ArrowBody::Expression(expression) => {
                        vec![Statement::Return(Some((**expression).clone()))]
                    }
                };
                let captured_this = Environment::get(env, "this").unwrap_or(Value::Undefined);
                Ok(Value::Function(Rc::new(FunctionValue {
                    name: None,
                    params: params.clone(),
                    body,
                    closure: env.clone(),
                    arrow: true,
                    captured_this: Some(captured_this),
                })))
            }
            Expression::Unary { op, argument } => match op {
                UnaryOp::Delete => self.eval_delete(argument, env),
                UnaryOp::Typeof => {
                    if let Expression::Identifier(name) = argument.as_ref() {
                        match Environment::get(env, name) {
                            Some(value) => Ok(Value::String(type_of(&value).to_string())),
                            None => Ok(Value::String("undefined".to_string())),
                        }
                    } else {
                        let value = self.eval_expression(argument, env)?;
                        Ok(Value::String(type_of(&value).to_string()))
                    }
                }
                _ => {
                    let value = self.eval_expression(argument, env)?;
                    match op {
                        UnaryOp::Not => Ok(Value::Boolean(!value.is_truthy())),
                        UnaryOp::Negate => Ok(Value::Number(-value.to_number())),
                        UnaryOp::Plus => Ok(Value::Number(value.to_number())),
                        UnaryOp::Delete | UnaryOp::Typeof => unreachable!("handled above"),
                    }
                }
            },
            Expression::Update {
                op,
                prefix,
                argument,
            } => {
                let current = self.eval_expression(argument, env)?;
                let old = current.to_number();
                let next = match op {
                    UpdateOp::Increment => old + 1.0,
                    UpdateOp::Decrement => old - 1.0,
                };
                let new_value = Value::Number(next);
                self.assign(argument, new_value.clone(), env)?;
                if *prefix {
                    Ok(new_value)
                } else {
                    Ok(Value::Number(old))
                }
            }
            Expression::Binary { op, left, right } => {
                if matches!(op, BinaryOp::And | BinaryOp::Or) {
                    let left_value = self.eval_expression(left, env)?;
                    if *op == BinaryOp::And {
                        if !left_value.is_truthy() {
                            return Ok(left_value);
                        }
                        return self.eval_expression(right, env);
                    }
                    if left_value.is_truthy() {
                        return Ok(left_value);
                    }
                    return self.eval_expression(right, env);
                }
                let left_value = self.eval_expression(left, env)?;
                let right_value = self.eval_expression(right, env)?;
                apply_binary(*op, left_value, right_value)
            }
            Expression::Assignment { op, target, value } => {
                let right = self.eval_expression(value, env)?;
                let assigned = if *op == AssignmentOp::Assign {
                    right
                } else {
                    let current = self.eval_expression(target, env)?;
                    let binary = assignment_binary(*op);
                    apply_binary(binary, current, right)?
                };
                self.assign(target, assigned.clone(), env)?;
                Ok(assigned)
            }
            Expression::Call { callee, arguments } => {
                let (function, this_arg) = match callee.as_ref() {
                    Expression::Member {
                        object,
                        property,
                        computed,
                    } => {
                        let object_value = self.eval_expression(object, env)?;
                        let key = self.member_key(property, *computed, env)?;
                        let function = get_property(&object_value, &key)?;
                        (function, object_value)
                    }
                    _ => {
                        let function = self.eval_expression(callee, env)?;
                        (function, Value::Undefined)
                    }
                };
                let mut values = Vec::with_capacity(arguments.len());
                for argument in arguments {
                    values.push(self.eval_expression(argument, env)?);
                }
                self.call_value(function, this_arg, values)
            }
            Expression::New { callee, arguments } => {
                let constructor = self.eval_expression(callee, env)?;
                let mut values = Vec::with_capacity(arguments.len());
                for argument in arguments {
                    values.push(self.eval_expression(argument, env)?);
                }
                let this_value = Value::Object(Rc::new(RefCell::new(HashMap::new())));
                let result = self.call_value(constructor, this_value.clone(), values)?;
                match result {
                    Value::Object(_)
                    | Value::Array(_)
                    | Value::Function(_)
                    | Value::NativeFunction(_)
                    | Value::DomNode(_)
                    | Value::Promise(_) => Ok(result),
                    _ => Ok(this_value),
                }
            }
            Expression::Member {
                object,
                property,
                computed,
            } => {
                let object_value = self.eval_expression(object, env)?;
                let key = self.member_key(property, *computed, env)?;
                get_property(&object_value, &key)
            }
        }
    }

    fn eval_delete(&mut self, target: &Expression, env: &EnvRef) -> Result<Value, EvalError> {
        match target {
            Expression::Member {
                object,
                property,
                computed,
            } => {
                let object_value = self.eval_expression(object, env)?;
                let key = self.member_key(property, *computed, env)?;
                let deleted = match object_value {
                    Value::Object(map) => {
                        map.borrow_mut().remove(&key);
                        true
                    }
                    Value::Array(values) => {
                        if let Ok(index) = key.parse::<usize>() {
                            let mut values = values.borrow_mut();
                            if index < values.len() {
                                values[index] = Value::Undefined;
                            }
                        }
                        true
                    }
                    Value::Undefined | Value::Null => {
                        return Err(EvalError::new(format!(
                            "cannot delete property '{key}' of null or undefined"
                        )));
                    }
                    _ => true,
                };
                Ok(Value::Boolean(deleted))
            }
            Expression::Identifier(_) => Ok(Value::Boolean(false)),
            _ => {
                self.eval_expression(target, env)?;
                Ok(Value::Boolean(true))
            }
        }
    }

    fn assign(&mut self, target: &Expression, value: Value, env: &EnvRef) -> Result<(), EvalError> {
        match target {
            Expression::Identifier(name) => {
                Environment::set(env, name, value);
                Ok(())
            }
            Expression::Member {
                object,
                property,
                computed,
            } => {
                let object_value = self.eval_expression(object, env)?;
                let key = self.member_key(property, *computed, env)?;
                match object_value {
                    Value::Array(array) => {
                        if key == "length" {
                            return Err(EvalError::new(
                                "assigning array.length is not supported yet",
                            ));
                        }
                        let index = key
                            .parse::<usize>()
                            .map_err(|_| EvalError::new(format!("invalid array index '{key}'")))?;
                        let mut values = array.borrow_mut();
                        if values.len() <= index {
                            values.resize(index + 1, Value::Undefined);
                        }
                        values[index] = value;
                        Ok(())
                    }
                    Value::Object(object) => {
                        // `location.href = ...` queues a navigation request on
                        // the document and updates the readable href, rather
                        // than performing a fetch.
                        if key == "href" && object.borrow().contains_key("__location__") {
                            let raw = value.to_display_string();
                            let document_handle = object.borrow().get("__document__").cloned();
                            let resolved = match document_handle {
                                Some(Value::DomNode(handle)) => handle
                                    .document()
                                    .borrow_mut()
                                    .queue_navigation(&raw)
                                    .unwrap_or_else(|_| raw.clone()),
                                _ => raw.clone(),
                            };
                            object.borrow_mut().insert(key, Value::String(resolved));
                            return Ok(());
                        }
                        object.borrow_mut().insert(key, value);
                        Ok(())
                    }
                    Value::DomNode(handle) => match key.as_str() {
                        "textContent" => {
                            handle
                                .document()
                                .borrow_mut()
                                .set_text_content(handle.node_id(), &value.to_display_string());
                            Ok(())
                        }
                        "id" => {
                            handle.document().borrow_mut().set_attribute(
                                handle.node_id(),
                                "id",
                                &value.to_display_string(),
                            );
                            Ok(())
                        }
                        "className" => {
                            handle.document().borrow_mut().set_attribute(
                                handle.node_id(),
                                "class",
                                &value.to_display_string(),
                            );
                            Ok(())
                        }
                        "innerHTML" => {
                            handle
                                .document()
                                .borrow_mut()
                                .set_inner_html(handle.node_id(), &value.to_display_string())
                                .map_err(EvalError::new)?;
                            Ok(())
                        }
                        "value" => {
                            let document = handle.document();
                            let node = handle.node_id();
                            if document.borrow().control_value(node).is_none() {
                                return Err(EvalError::new(
                                    "property 'value' is not settable on this DOM node",
                                ));
                            }
                            document
                                .borrow_mut()
                                .set_control_value(node, &value.to_display_string());
                            Ok(())
                        }
                        "checked" => {
                            let document = handle.document();
                            let node = handle.node_id();
                            if document.borrow().element_name(node) != Some("input") {
                                return Err(EvalError::new(
                                    "property 'checked' is only settable on input elements",
                                ));
                            }
                            document
                                .borrow_mut()
                                .set_input_checked(node, value.is_truthy());
                            Ok(())
                        }
                        "selected" => {
                            let document = handle.document();
                            let node = handle.node_id();
                            if document.borrow().element_name(node) != Some("option") {
                                return Err(EvalError::new(
                                    "property 'selected' is only settable on option elements",
                                ));
                            }
                            document
                                .borrow_mut()
                                .set_option_selected(node, value.is_truthy());
                            Ok(())
                        }
                        "selectedIndex" => {
                            let document = handle.document();
                            let node = handle.node_id();
                            if document.borrow().element_name(node) != Some("select") {
                                return Err(EvalError::new(
                                    "property 'selectedIndex' is only settable on select elements",
                                ));
                            }
                            let number = value.to_number();
                            let index = if number.is_finite() {
                                number.trunc() as i32
                            } else {
                                -1
                            };
                            document.borrow_mut().set_selected_index(node, index);
                            Ok(())
                        }
                        "disabled" => {
                            let document = handle.document();
                            let node = handle.node_id();
                            if !document.borrow().is_form_control(node) {
                                return Err(EvalError::new(
                                    "property 'disabled' is only settable on form controls",
                                ));
                            }
                            document.borrow_mut().set_boolean_attribute(
                                node,
                                "disabled",
                                value.is_truthy(),
                            );
                            Ok(())
                        }
                        "name" => {
                            handle.document().borrow_mut().set_attribute(
                                handle.node_id(),
                                "name",
                                &value.to_display_string(),
                            );
                            Ok(())
                        }
                        "type" => {
                            handle.document().borrow_mut().set_attribute(
                                handle.node_id(),
                                "type",
                                &value.to_display_string().to_ascii_lowercase(),
                            );
                            Ok(())
                        }
                        "placeholder" => {
                            handle.document().borrow_mut().set_attribute(
                                handle.node_id(),
                                "placeholder",
                                &value.to_display_string(),
                            );
                            Ok(())
                        }
                        "href" | "src" => {
                            handle.document().borrow_mut().set_attribute(
                                handle.node_id(),
                                &key,
                                &value.to_display_string(),
                            );
                            Ok(())
                        }
                        _ => Err(EvalError::new(format!(
                            "cannot assign property '{key}' on a DOM node"
                        ))),
                    },
                    Value::Undefined | Value::Null => Err(EvalError::new(format!(
                        "cannot set property '{key}' of null or undefined"
                    ))),
                    _ => Err(EvalError::new("cannot assign property on non-object")),
                }
            }
            _ => Err(EvalError::new("invalid assignment target")),
        }
    }

    pub(crate) fn call_value(
        &mut self,
        function: Value,
        this_arg: Value,
        arguments: Vec<Value>,
    ) -> Result<Value, EvalError> {
        match function {
            Value::Function(function_value) => {
                let this_value = if function_value.arrow {
                    function_value
                        .captured_this
                        .clone()
                        .unwrap_or(Value::Undefined)
                } else {
                    this_arg
                };
                let call_env = Environment::child(Some(function_value.closure.clone()));
                Environment::define(&call_env, "this", this_value);
                if let Some(name) = &function_value.name {
                    Environment::define(&call_env, name, Value::Function(function_value.clone()));
                }
                for (index, parameter) in function_value.params.iter().enumerate() {
                    let value = arguments.get(index).cloned().unwrap_or(Value::Undefined);
                    Environment::define(&call_env, parameter, value);
                }
                Environment::define(
                    &call_env,
                    "arguments",
                    Value::Array(Rc::new(RefCell::new(arguments))),
                );
                match self.eval_statements(&function_value.body, &call_env)? {
                    Flow::Normal(value) | Flow::Return(value) => Ok(value),
                    Flow::Break => Err(EvalError::new("illegal break statement")),
                    Flow::Continue => Err(EvalError::new("illegal continue statement")),
                }
            }
            Value::NativeFunction(function) => function(self, this_arg, arguments),
            Value::PromiseConstructor => promise::construct_promise(self, arguments),
            other => Err(EvalError::new(format!(
                "{} is not a function",
                other.to_display_string()
            ))),
        }
    }
}

fn native<F>(function: F) -> Value
where
    F: Fn(&mut Interpreter, Value, Vec<Value>) -> Result<Value, EvalError> + 'static,
{
    Value::NativeFunction(Rc::new(function))
}

fn insert_native<F>(object: &mut HashMap<String, Value>, name: &str, function: F)
where
    F: Fn(&mut Interpreter, Value, Vec<Value>) -> Result<Value, EvalError> + 'static,
{
    object.insert(name.to_string(), native(function));
}

fn unary_number(arguments: &[Value]) -> f64 {
    arguments.first().map(Value::to_number).unwrap_or(f64::NAN)
}

fn math_round(value: f64) -> f64 {
    if !value.is_finite() {
        return value;
    }
    let floor = value.floor();
    if value - floor >= 0.5 {
        floor + 1.0
    } else {
        floor
    }
}

fn install_math(global: &EnvRef) {
    let mut math = HashMap::new();
    math.insert("PI".to_string(), Value::Number(std::f64::consts::PI));
    math.insert("E".to_string(), Value::Number(std::f64::consts::E));
    math.insert("LN2".to_string(), Value::Number(std::f64::consts::LN_2));
    math.insert("LN10".to_string(), Value::Number(std::f64::consts::LN_10));
    math.insert("LOG2E".to_string(), Value::Number(std::f64::consts::LOG2_E));
    math.insert(
        "LOG10E".to_string(),
        Value::Number(std::f64::consts::LOG10_E),
    );
    math.insert("SQRT2".to_string(), Value::Number(std::f64::consts::SQRT_2));
    math.insert(
        "SQRT1_2".to_string(),
        Value::Number(std::f64::consts::FRAC_1_SQRT_2),
    );
    insert_native(&mut math, "abs", |_i, _t, args| {
        Ok(Value::Number(unary_number(&args).abs()))
    });
    insert_native(&mut math, "floor", |_i, _t, args| {
        Ok(Value::Number(unary_number(&args).floor()))
    });
    insert_native(&mut math, "ceil", |_i, _t, args| {
        Ok(Value::Number(unary_number(&args).ceil()))
    });
    insert_native(&mut math, "round", |_i, _t, args| {
        Ok(Value::Number(math_round(unary_number(&args))))
    });
    insert_native(&mut math, "trunc", |_i, _t, args| {
        Ok(Value::Number(unary_number(&args).trunc()))
    });
    insert_native(&mut math, "sqrt", |_i, _t, args| {
        Ok(Value::Number(unary_number(&args).sqrt()))
    });
    insert_native(&mut math, "sign", |_i, _t, args| {
        let value = unary_number(&args);
        Ok(Value::Number(if value.is_nan() {
            f64::NAN
        } else if value > 0.0 {
            1.0
        } else if value < 0.0 {
            -1.0
        } else {
            value
        }))
    });
    insert_native(&mut math, "pow", |_i, _t, args| {
        let base = args.first().map(Value::to_number).unwrap_or(f64::NAN);
        let exponent = args.get(1).map(Value::to_number).unwrap_or(f64::NAN);
        Ok(Value::Number(base.powf(exponent)))
    });
    insert_native(&mut math, "min", |_i, _t, args| {
        let values: Vec<f64> = args.iter().map(Value::to_number).collect();
        if values.iter().any(|value| value.is_nan()) {
            return Ok(Value::Number(f64::NAN));
        }
        Ok(Value::Number(
            values.into_iter().fold(f64::INFINITY, f64::min),
        ))
    });
    insert_native(&mut math, "max", |_i, _t, args| {
        let values: Vec<f64> = args.iter().map(Value::to_number).collect();
        if values.iter().any(|value| value.is_nan()) {
            return Ok(Value::Number(f64::NAN));
        }
        Ok(Value::Number(
            values.into_iter().fold(f64::NEG_INFINITY, f64::max),
        ))
    });
    insert_native(&mut math, "log", |_i, _t, args| {
        Ok(Value::Number(unary_number(&args).ln()))
    });
    insert_native(&mut math, "exp", |_i, _t, args| {
        Ok(Value::Number(unary_number(&args).exp()))
    });
    Environment::define(global, "Math", Value::Object(Rc::new(RefCell::new(math))));
}

fn install_json(global: &EnvRef) {
    let mut json = HashMap::new();
    insert_native(&mut json, "stringify", |_i, _t, args| {
        let value = args.first().cloned().unwrap_or(Value::Undefined);
        let mut stack = Vec::new();
        match json_stringify(&value, &mut stack, 0)? {
            Some(text) => Ok(Value::String(text)),
            None => Ok(Value::Undefined),
        }
    });
    insert_native(&mut json, "parse", |_i, _t, args| {
        let Some(text) = args.first() else {
            return Err(EvalError::new("JSON.parse requires a string argument"));
        };
        let text = text.to_display_string();
        json_parse(&text)
    });
    Environment::define(global, "JSON", Value::Object(Rc::new(RefCell::new(json))));
}

fn install_object_and_array_globals(global: &EnvRef) {
    let mut object = HashMap::new();
    insert_native(&mut object, "keys", |_i, _t, args| {
        let keys = object_keys(args.first())
            .into_iter()
            .map(Value::String)
            .collect();
        Ok(Value::Array(Rc::new(RefCell::new(keys))))
    });
    insert_native(&mut object, "values", |_i, _t, args| {
        let values = match args.first() {
            Some(Value::Object(map)) => {
                let mut entries: Vec<(String, Value)> = map
                    .borrow()
                    .iter()
                    .map(|(key, value)| (key.clone(), value.clone()))
                    .collect();
                entries.sort_by(|a, b| a.0.cmp(&b.0));
                entries.into_iter().map(|(_, value)| value).collect()
            }
            Some(Value::Array(array)) => array.borrow().clone(),
            Some(Value::String(text)) => text
                .chars()
                .map(|ch| Value::String(ch.to_string()))
                .collect(),
            _ => Vec::new(),
        };
        Ok(Value::Array(Rc::new(RefCell::new(values))))
    });
    insert_native(&mut object, "entries", |_i, _t, args| {
        let mut entries = Vec::new();
        match args.first() {
            Some(Value::Object(map)) => {
                let mut pairs: Vec<(String, Value)> = map
                    .borrow()
                    .iter()
                    .map(|(key, value)| (key.clone(), value.clone()))
                    .collect();
                pairs.sort_by(|a, b| a.0.cmp(&b.0));
                for (key, value) in pairs {
                    entries.push(Value::Array(Rc::new(RefCell::new(vec![
                        Value::String(key),
                        value,
                    ]))));
                }
            }
            Some(Value::Array(array)) => {
                for (index, value) in array.borrow().iter().enumerate() {
                    entries.push(Value::Array(Rc::new(RefCell::new(vec![
                        Value::String(index.to_string()),
                        value.clone(),
                    ]))));
                }
            }
            _ => {}
        }
        Ok(Value::Array(Rc::new(RefCell::new(entries))))
    });
    Environment::define(
        global,
        "Object",
        Value::Object(Rc::new(RefCell::new(object))),
    );

    let mut array = HashMap::new();
    insert_native(&mut array, "isArray", |_i, _t, args| {
        Ok(Value::Boolean(matches!(
            args.first(),
            Some(Value::Array(_))
        )))
    });
    Environment::define(global, "Array", Value::Object(Rc::new(RefCell::new(array))));
}

fn object_keys(value: Option<&Value>) -> Vec<String> {
    match value {
        Some(Value::Object(map)) => {
            let mut keys: Vec<String> = map.borrow().keys().cloned().collect();
            keys.sort();
            keys
        }
        Some(Value::Array(array)) => (0..array.borrow().len())
            .map(|index| index.to_string())
            .collect(),
        Some(Value::String(text)) => (0..text.chars().count())
            .map(|index| index.to_string())
            .collect(),
        _ => Vec::new(),
    }
}

fn install_global_functions(global: &EnvRef) {
    Environment::define(
        global,
        "parseInt",
        native(|_i, _t, args| Ok(Value::Number(global_parse_int(&args)))),
    );
    Environment::define(
        global,
        "parseFloat",
        native(|_i, _t, args| Ok(Value::Number(global_parse_float(&args)))),
    );
    Environment::define(
        global,
        "Number",
        native(|_i, _t, args| {
            let value = match args.first() {
                None => 0.0,
                Some(value) => value.to_number(),
            };
            Ok(Value::Number(value))
        }),
    );
    Environment::define(
        global,
        "String",
        native(|_i, _t, args| {
            let value = args
                .first()
                .map(Value::to_display_string)
                .unwrap_or_default();
            Ok(Value::String(value))
        }),
    );
    Environment::define(
        global,
        "Boolean",
        native(|_i, _t, args| {
            Ok(Value::Boolean(
                args.first().map(Value::is_truthy).unwrap_or(false),
            ))
        }),
    );
    Environment::define(
        global,
        "isNaN",
        native(|_i, _t, args| Ok(Value::Boolean(unary_number(&args).is_nan()))),
    );
    Environment::define(
        global,
        "isFinite",
        native(|_i, _t, args| Ok(Value::Boolean(unary_number(&args).is_finite()))),
    );
    for name in [
        "Error",
        "TypeError",
        "RangeError",
        "ReferenceError",
        "SyntaxError",
        "URIError",
        "EvalError",
    ] {
        Environment::define(global, name, error_constructor(name));
    }
}

fn error_constructor(name: &'static str) -> Value {
    native(move |_i, _t, args| {
        let message = args
            .first()
            .map(Value::to_display_string)
            .unwrap_or_default();
        let mut map = HashMap::new();
        map.insert("name".to_string(), Value::String(name.to_string()));
        map.insert("message".to_string(), Value::String(message));
        Ok(Value::Object(Rc::new(RefCell::new(map))))
    })
}

fn global_parse_int(arguments: &[Value]) -> f64 {
    let text = arguments
        .first()
        .map(Value::to_display_string)
        .unwrap_or_default();
    let trimmed = text.trim_start();
    let (negative, mut rest) = if let Some(rest) = trimmed.strip_prefix('-') {
        (true, rest)
    } else if let Some(rest) = trimmed.strip_prefix('+') {
        (false, rest)
    } else {
        (false, trimmed)
    };
    let radix_arg = arguments.get(1).map(Value::to_number).unwrap_or(f64::NAN);
    let radix = if radix_arg.is_nan() || radix_arg == 0.0 {
        if rest.starts_with("0x") || rest.starts_with("0X") {
            rest = &rest[2..];
            16
        } else {
            10
        }
    } else {
        let r = radix_arg.trunc();
        if !(2.0..=36.0).contains(&r) {
            return f64::NAN;
        }
        let r = r as i64;
        if r == 16 && (rest.starts_with("0x") || rest.starts_with("0X")) {
            rest = &rest[2..];
        }
        r
    };
    let mut digits = 0usize;
    let mut value = 0.0f64;
    for ch in rest.chars() {
        let Some(digit) = ch.to_digit(36) else {
            break;
        };
        if digit as i64 >= radix {
            break;
        }
        value = value * radix as f64 + digit as f64;
        digits += 1;
    }
    if digits == 0 {
        return f64::NAN;
    }
    if negative {
        -value
    } else {
        value
    }
}

fn global_parse_float(arguments: &[Value]) -> f64 {
    let text = arguments
        .first()
        .map(Value::to_display_string)
        .unwrap_or_default();
    let trimmed = text.trim_start();
    if trimmed.starts_with("Infinity") || trimmed.starts_with("+Infinity") {
        return f64::INFINITY;
    }
    if trimmed.starts_with("-Infinity") {
        return f64::NEG_INFINITY;
    }
    let mut chars: Vec<char> = trimmed.chars().collect();
    while !chars.is_empty() {
        let candidate: String = chars.iter().collect();
        if let Ok(value) = candidate.parse::<f64>() {
            return value;
        }
        chars.pop();
    }
    f64::NAN
}

fn array_builtin(array: Rc<RefCell<Vec<Value>>>, key: &str) -> Option<Value> {
    let method = match key {
        "push" => native(move |_i, _t, args| {
            let mut values = array.borrow_mut();
            values.extend(args);
            Ok(Value::Number(values.len() as f64))
        }),
        "pop" => {
            native(move |_i, _t, _args| Ok(array.borrow_mut().pop().unwrap_or(Value::Undefined)))
        }
        "shift" => native(move |_i, _t, _args| {
            let mut values = array.borrow_mut();
            if values.is_empty() {
                Ok(Value::Undefined)
            } else {
                Ok(values.remove(0))
            }
        }),
        "unshift" => native(move |_i, _t, args| {
            let mut values = array.borrow_mut();
            for (index, value) in args.into_iter().enumerate() {
                values.insert(index, value);
            }
            Ok(Value::Number(values.len() as f64))
        }),
        "join" => native(move |_i, _t, args| {
            let separator = args
                .first()
                .filter(|value| !matches!(value, Value::Undefined))
                .map(Value::to_display_string)
                .unwrap_or_else(|| ",".to_string());
            let text = array
                .borrow()
                .iter()
                .map(|value| match value {
                    Value::Undefined | Value::Null => String::new(),
                    other => other.to_display_string(),
                })
                .collect::<Vec<_>>()
                .join(&separator);
            Ok(Value::String(text))
        }),
        "slice" => native(move |_i, _t, args| {
            let items = array.borrow().clone();
            let length = items.len();
            let start =
                normalize_slice_index(args.first().map(Value::to_number).unwrap_or(0.0), length);
            let end = match args.get(1) {
                Some(value) if !matches!(value, Value::Undefined) => {
                    normalize_slice_index(value.to_number(), length)
                }
                _ => length,
            };
            let slice = if start < end {
                items[start..end].to_vec()
            } else {
                Vec::new()
            };
            Ok(Value::Array(Rc::new(RefCell::new(slice))))
        }),
        "indexOf" => native(move |_i, _t, args| {
            let items = array.borrow().clone();
            let length = items.len();
            let search = args.first().cloned().unwrap_or(Value::Undefined);
            let from = match args.get(1) {
                Some(value) if !matches!(value, Value::Undefined) => {
                    let from = value.to_number();
                    if from.is_nan() {
                        0
                    } else {
                        let from = from.trunc();
                        if from < 0.0 {
                            (length as f64 + from).max(0.0) as usize
                        } else {
                            (from as usize).min(length)
                        }
                    }
                }
                _ => 0,
            };
            let found = items[from.min(length)..]
                .iter()
                .position(|item| strict_equal(item, &search))
                .map(|index| (index + from) as f64)
                .unwrap_or(-1.0);
            Ok(Value::Number(found))
        }),
        "includes" => native(move |_i, _t, args| {
            let items = array.borrow().clone();
            let search = args.first().cloned().unwrap_or(Value::Undefined);
            Ok(Value::Boolean(
                items.iter().any(|item| same_value_zero(item, &search)),
            ))
        }),
        "concat" => native(move |_i, _t, args| {
            let mut result = array.borrow().clone();
            for argument in args {
                match argument {
                    Value::Array(other) => result.extend(other.borrow().iter().cloned()),
                    other => result.push(other),
                }
            }
            Ok(Value::Array(Rc::new(RefCell::new(result))))
        }),
        "reverse" => native(move |_i, _t, _args| {
            array.borrow_mut().reverse();
            Ok(Value::Array(array.clone()))
        }),
        "toString" => native(move |_i, _t, _args| {
            let text = array
                .borrow()
                .iter()
                .map(|value| match value {
                    Value::Undefined | Value::Null => String::new(),
                    other => other.to_display_string(),
                })
                .collect::<Vec<_>>()
                .join(",");
            Ok(Value::String(text))
        }),
        "forEach" => native(move |interp, _t, args| {
            let items = array.borrow().clone();
            let callback = args.first().cloned().unwrap_or(Value::Undefined);
            for (index, item) in items.into_iter().enumerate() {
                interp.call_value(
                    callback.clone(),
                    Value::Undefined,
                    vec![
                        item,
                        Value::Number(index as f64),
                        Value::Array(array.clone()),
                    ],
                )?;
            }
            Ok(Value::Undefined)
        }),
        "map" => native(move |interp, _t, args| {
            let items = array.borrow().clone();
            let callback = args.first().cloned().unwrap_or(Value::Undefined);
            let mut mapped = Vec::with_capacity(items.len());
            for (index, item) in items.into_iter().enumerate() {
                mapped.push(interp.call_value(
                    callback.clone(),
                    Value::Undefined,
                    vec![
                        item,
                        Value::Number(index as f64),
                        Value::Array(array.clone()),
                    ],
                )?);
            }
            Ok(Value::Array(Rc::new(RefCell::new(mapped))))
        }),
        "filter" => native(move |interp, _t, args| {
            let items = array.borrow().clone();
            let callback = args.first().cloned().unwrap_or(Value::Undefined);
            let mut kept = Vec::new();
            for (index, item) in items.into_iter().enumerate() {
                let keep = interp.call_value(
                    callback.clone(),
                    Value::Undefined,
                    vec![
                        item.clone(),
                        Value::Number(index as f64),
                        Value::Array(array.clone()),
                    ],
                )?;
                if keep.is_truthy() {
                    kept.push(item);
                }
            }
            Ok(Value::Array(Rc::new(RefCell::new(kept))))
        }),
        "reduce" => native(move |interp, _t, args| {
            let items = array.borrow().clone();
            let callback = args.first().cloned().unwrap_or(Value::Undefined);
            let (mut accumulator, start) = if args.len() > 1 {
                (args[1].clone(), 0)
            } else if let Some(first) = items.first() {
                (first.clone(), 1)
            } else {
                return Err(EvalError::new(
                    "Reduce of empty array with no initial value",
                ));
            };
            for (index, item) in items.into_iter().enumerate().skip(start) {
                accumulator = interp.call_value(
                    callback.clone(),
                    Value::Undefined,
                    vec![
                        accumulator,
                        item,
                        Value::Number(index as f64),
                        Value::Array(array.clone()),
                    ],
                )?;
            }
            Ok(accumulator)
        }),
        "find" => native(move |interp, _t, args| {
            let items = array.borrow().clone();
            let callback = args.first().cloned().unwrap_or(Value::Undefined);
            for (index, item) in items.into_iter().enumerate() {
                let found = interp.call_value(
                    callback.clone(),
                    Value::Undefined,
                    vec![
                        item.clone(),
                        Value::Number(index as f64),
                        Value::Array(array.clone()),
                    ],
                )?;
                if found.is_truthy() {
                    return Ok(item);
                }
            }
            Ok(Value::Undefined)
        }),
        "findIndex" => native(move |interp, _t, args| {
            let items = array.borrow().clone();
            let callback = args.first().cloned().unwrap_or(Value::Undefined);
            for (index, item) in items.into_iter().enumerate() {
                let found = interp.call_value(
                    callback.clone(),
                    Value::Undefined,
                    vec![
                        item,
                        Value::Number(index as f64),
                        Value::Array(array.clone()),
                    ],
                )?;
                if found.is_truthy() {
                    return Ok(Value::Number(index as f64));
                }
            }
            Ok(Value::Number(-1.0))
        }),
        "some" => native(move |interp, _t, args| {
            let items = array.borrow().clone();
            let callback = args.first().cloned().unwrap_or(Value::Undefined);
            for (index, item) in items.into_iter().enumerate() {
                let matched = interp.call_value(
                    callback.clone(),
                    Value::Undefined,
                    vec![
                        item,
                        Value::Number(index as f64),
                        Value::Array(array.clone()),
                    ],
                )?;
                if matched.is_truthy() {
                    return Ok(Value::Boolean(true));
                }
            }
            Ok(Value::Boolean(false))
        }),
        "every" => native(move |interp, _t, args| {
            let items = array.borrow().clone();
            let callback = args.first().cloned().unwrap_or(Value::Undefined);
            for (index, item) in items.into_iter().enumerate() {
                let matched = interp.call_value(
                    callback.clone(),
                    Value::Undefined,
                    vec![
                        item,
                        Value::Number(index as f64),
                        Value::Array(array.clone()),
                    ],
                )?;
                if !matched.is_truthy() {
                    return Ok(Value::Boolean(false));
                }
            }
            Ok(Value::Boolean(true))
        }),
        "sort" => native(move |interp, _t, args| {
            let comparator = args
                .first()
                .cloned()
                .filter(|value| !matches!(value, Value::Undefined));
            let items = array.borrow().clone();
            let mut sorted: Vec<Value> = Vec::with_capacity(items.len());
            for item in items {
                let mut position = sorted.len();
                while position > 0 {
                    let ordering =
                        sort_compare(interp, comparator.as_ref(), &sorted[position - 1], &item)?;
                    if ordering > 0 {
                        position -= 1;
                    } else {
                        break;
                    }
                }
                sorted.insert(position, item);
            }
            *array.borrow_mut() = sorted;
            Ok(Value::Array(array.clone()))
        }),
        _ => return None,
    };
    Some(method)
}

fn sort_compare(
    interp: &mut Interpreter,
    comparator: Option<&Value>,
    a: &Value,
    b: &Value,
) -> Result<i8, EvalError> {
    if let Some(comparator) = comparator {
        let result = interp.call_value(
            comparator.clone(),
            Value::Undefined,
            vec![a.clone(), b.clone()],
        )?;
        let number = result.to_number();
        return Ok(if number < 0.0 {
            -1
        } else if number > 0.0 {
            1
        } else {
            0
        });
    }
    match (a, b) {
        (Value::Undefined, Value::Undefined) => Ok(0),
        (Value::Undefined, _) => Ok(1),
        (_, Value::Undefined) => Ok(-1),
        _ => {
            let left = a.to_display_string();
            let right = b.to_display_string();
            Ok(match left.cmp(&right) {
                std::cmp::Ordering::Less => -1,
                std::cmp::Ordering::Equal => 0,
                std::cmp::Ordering::Greater => 1,
            })
        }
    }
}

fn normalize_slice_index(value: f64, length: usize) -> usize {
    if value.is_nan() {
        return 0;
    }
    let value = value.trunc();
    if value < 0.0 {
        let offset = length as f64 + value;
        if offset <= 0.0 {
            0
        } else {
            (offset as usize).min(length)
        }
    } else if value >= length as f64 {
        length
    } else {
        value as usize
    }
}

fn same_value_zero(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Number(a), Value::Number(b)) if a.is_nan() && b.is_nan() => true,
        _ => strict_equal(left, right),
    }
}

fn find_chars(haystack: &[char], needle: &[char], start: usize) -> Option<usize> {
    if needle.is_empty() {
        return Some(start.min(haystack.len()));
    }
    if start > haystack.len() || needle.len() > haystack.len() {
        return None;
    }
    haystack[start..]
        .windows(needle.len())
        .position(|window| window == needle)
        .map(|position| position + start)
}

fn string_from_index(value: f64, length: usize) -> usize {
    if value.is_nan() {
        return 0;
    }
    let value = value.trunc();
    if value <= 0.0 {
        0
    } else if value >= length as f64 {
        length
    } else {
        value as usize
    }
}

fn string_builtin(text: String, key: &str) -> Option<Value> {
    let method = match key {
        "charAt" => native(move |_i, _t, args| {
            let index = unary_number(&args);
            let character = if index.is_finite() && index >= 0.0 {
                text.chars().nth(index.trunc() as usize)
            } else {
                None
            };
            Ok(Value::String(
                character.map(|ch| ch.to_string()).unwrap_or_default(),
            ))
        }),
        "charCodeAt" => native(move |_i, _t, args| {
            let index = unary_number(&args);
            let code = if index.is_finite() && index >= 0.0 {
                text.chars().nth(index.trunc() as usize).map(|ch| ch as u32)
            } else {
                None
            };
            Ok(Value::Number(
                code.map(|code| code as f64).unwrap_or(f64::NAN),
            ))
        }),
        "indexOf" => native(move |_i, _t, args| {
            let haystack: Vec<char> = text.chars().collect();
            let search = args
                .first()
                .map(Value::to_display_string)
                .unwrap_or_else(|| "undefined".to_string());
            let needle: Vec<char> = search.chars().collect();
            let start = string_from_index(
                args.get(1).map(Value::to_number).unwrap_or(0.0),
                haystack.len(),
            );
            Ok(Value::Number(
                find_chars(&haystack, &needle, start)
                    .map(|index| index as f64)
                    .unwrap_or(-1.0),
            ))
        }),
        "includes" => native(move |_i, _t, args| {
            let haystack: Vec<char> = text.chars().collect();
            let search = args
                .first()
                .map(Value::to_display_string)
                .unwrap_or_else(|| "undefined".to_string());
            let needle: Vec<char> = search.chars().collect();
            let start = string_from_index(
                args.get(1).map(Value::to_number).unwrap_or(0.0),
                haystack.len(),
            );
            Ok(Value::Boolean(
                find_chars(&haystack, &needle, start).is_some(),
            ))
        }),
        "startsWith" => native(move |_i, _t, args| {
            let haystack: Vec<char> = text.chars().collect();
            let search = args
                .first()
                .map(Value::to_display_string)
                .unwrap_or_else(|| "undefined".to_string());
            let needle: Vec<char> = search.chars().collect();
            let start = string_from_index(
                args.get(1).map(Value::to_number).unwrap_or(0.0),
                haystack.len(),
            );
            Ok(Value::Boolean(
                start <= haystack.len() && haystack[start..].starts_with(&needle),
            ))
        }),
        "endsWith" => native(move |_i, _t, args| {
            let haystack: Vec<char> = text.chars().collect();
            let search = args
                .first()
                .map(Value::to_display_string)
                .unwrap_or_else(|| "undefined".to_string());
            let needle: Vec<char> = search.chars().collect();
            let end = match args.get(1) {
                Some(value) if !matches!(value, Value::Undefined) => {
                    string_from_index(value.to_number(), haystack.len())
                }
                _ => haystack.len(),
            };
            Ok(Value::Boolean(haystack[..end].ends_with(&needle)))
        }),
        "slice" => native(move |_i, _t, args| {
            let chars: Vec<char> = text.chars().collect();
            let length = chars.len();
            let start =
                normalize_slice_index(args.first().map(Value::to_number).unwrap_or(0.0), length);
            let end = match args.get(1) {
                Some(value) if !matches!(value, Value::Undefined) => {
                    normalize_slice_index(value.to_number(), length)
                }
                _ => length,
            };
            let result: String = if start < end {
                chars[start..end].iter().collect()
            } else {
                String::new()
            };
            Ok(Value::String(result))
        }),
        "substring" => native(move |_i, _t, args| {
            let chars: Vec<char> = text.chars().collect();
            let length = chars.len();
            let start =
                string_from_index(args.first().map(Value::to_number).unwrap_or(0.0), length);
            let end = match args.get(1) {
                Some(value) if !matches!(value, Value::Undefined) => {
                    string_from_index(value.to_number(), length)
                }
                _ => length,
            };
            let (start, end) = if start <= end {
                (start, end)
            } else {
                (end, start)
            };
            Ok(Value::String(chars[start..end].iter().collect()))
        }),
        "substr" => native(move |_i, _t, args| {
            let chars: Vec<char> = text.chars().collect();
            let length = chars.len();
            let start =
                normalize_slice_index(args.first().map(Value::to_number).unwrap_or(0.0), length);
            let count = match args.get(1) {
                Some(value) if !matches!(value, Value::Undefined) => {
                    value.to_number().max(0.0).min((length - start) as f64) as usize
                }
                _ => length - start,
            };
            Ok(Value::String(
                chars[start..(start + count).min(length)].iter().collect(),
            ))
        }),
        "toUpperCase" => {
            let upper = text.to_uppercase();
            native(move |_i, _t, _args| Ok(Value::String(upper.clone())))
        }
        "toLowerCase" => {
            let lower = text.to_lowercase();
            native(move |_i, _t, _args| Ok(Value::String(lower.clone())))
        }
        "trim" => {
            let trimmed = text.trim().to_string();
            native(move |_i, _t, _args| Ok(Value::String(trimmed.clone())))
        }
        "trimStart" => {
            let trimmed = text.trim_start().to_string();
            native(move |_i, _t, _args| Ok(Value::String(trimmed.clone())))
        }
        "trimEnd" => {
            let trimmed = text.trim_end().to_string();
            native(move |_i, _t, _args| Ok(Value::String(trimmed.clone())))
        }
        "split" => native(move |_i, _t, args| {
            let separator = args.first().cloned();
            let limit = match args.get(1) {
                Some(value) if !matches!(value, Value::Undefined) => {
                    let number = value.to_number();
                    if number.is_nan() {
                        usize::MAX
                    } else {
                        number.max(0.0).trunc() as usize
                    }
                }
                _ => usize::MAX,
            };
            let parts: Vec<Value> = match separator {
                None | Some(Value::Undefined) => vec![Value::String(text.clone())],
                Some(separator) => {
                    let separator = separator.to_display_string();
                    if separator.is_empty() {
                        text.chars()
                            .map(|ch| Value::String(ch.to_string()))
                            .collect()
                    } else {
                        text.split(&separator)
                            .map(|part| Value::String(part.to_string()))
                            .collect()
                    }
                }
            };
            let parts: Vec<Value> = parts.into_iter().take(limit).collect();
            Ok(Value::Array(Rc::new(RefCell::new(parts))))
        }),
        "replace" => native(move |_i, _t, args| {
            let search = args
                .first()
                .map(Value::to_display_string)
                .unwrap_or_else(|| "undefined".to_string());
            let replacement = args
                .get(1)
                .map(Value::to_display_string)
                .unwrap_or_else(|| "undefined".to_string());
            let result = match text.find(&search) {
                Some(position) => format!(
                    "{}{}{}",
                    &text[..position],
                    replacement,
                    &text[position + search.len()..]
                ),
                None => text.clone(),
            };
            Ok(Value::String(result))
        }),
        "repeat" => native(move |_i, _t, args| {
            let count = unary_number(&args);
            if !count.is_finite() || count < 0.0 {
                return Err(EvalError::new("Invalid count value"));
            }
            let count = count.trunc() as usize;
            if count > 100_000 {
                return Err(EvalError::new("repeat count is too large"));
            }
            Ok(Value::String(text.repeat(count)))
        }),
        "concat" => native(move |_i, _t, args| {
            let mut result = text.clone();
            for argument in args {
                result.push_str(&argument.to_display_string());
            }
            Ok(Value::String(result))
        }),
        "toString" | "valueOf" => {
            let text = text.clone();
            native(move |_i, _t, _args| Ok(Value::String(text.clone())))
        }
        _ => return None,
    };
    Some(method)
}

pub(crate) fn get_property(object: &Value, key: &str) -> Result<Value, EvalError> {
    match object {
        Value::Undefined | Value::Null => Err(EvalError::new(format!(
            "cannot read property '{key}' of null or undefined"
        ))),
        Value::Array(values) => {
            if key == "length" {
                return Ok(Value::Number(values.borrow().len() as f64));
            }
            if let Some(method) = array_builtin(values.clone(), key) {
                return Ok(method);
            }
            if let Ok(index) = key.parse::<usize>() {
                return Ok(values
                    .borrow()
                    .get(index)
                    .cloned()
                    .unwrap_or(Value::Undefined));
            }
            Ok(Value::Undefined)
        }
        Value::String(text) => {
            if key == "length" {
                return Ok(Value::Number(text.chars().count() as f64));
            }
            if let Some(method) = string_builtin(text.clone(), key) {
                return Ok(method);
            }
            if let Ok(index) = key.parse::<usize>() {
                return Ok(text
                    .chars()
                    .nth(index)
                    .map(|ch| Value::String(ch.to_string()))
                    .unwrap_or(Value::Undefined));
            }
            Ok(Value::Undefined)
        }
        Value::Object(values) => {
            if let Some(value) = values.borrow().get(key).cloned() {
                return Ok(value);
            }
            if key == "hasOwnProperty" {
                let map = values.clone();
                return Ok(native(move |_i, _t, args| {
                    let name = args
                        .first()
                        .map(Value::to_display_string)
                        .unwrap_or_default();
                    Ok(Value::Boolean(map.borrow().contains_key(&name)))
                }));
            }
            if key == "toString" {
                let map = values.clone();
                return Ok(native(move |_i, _t, _args| {
                    let text = {
                        let borrowed = map.borrow();
                        match (borrowed.get("name"), borrowed.get("message")) {
                            (Some(Value::String(name)), Some(Value::String(message))) => {
                                format!("{name}: {message}")
                            }
                            _ => "[object Object]".to_string(),
                        }
                    };
                    Ok(Value::String(text))
                }));
            }
            Ok(Value::Undefined)
        }
        Value::DomNode(handle) => dom_property(handle, key),
        Value::Function(function) => Ok(match key {
            "name" => Value::String(function.name.clone().unwrap_or_default()),
            "length" => Value::Number(function.params.len() as f64),
            _ => Value::Undefined,
        }),
        Value::Promise(state) => Ok(promise::promise_property(state, key)),
        Value::PromiseConstructor => Ok(promise::constructor_property(key)),
        _ => Ok(Value::Undefined),
    }
}

fn dom_property(handle: &Rc<DomHandle>, key: &str) -> Result<Value, EvalError> {
    match key {
        "textContent" => Ok(Value::String(
            handle.document().borrow().text_content(handle.node_id()),
        )),
        "innerHTML" => Ok(Value::String(
            handle.document().borrow().inner_html(handle.node_id()),
        )),
        "id" => Ok(handle
            .document()
            .borrow()
            .attribute(handle.node_id(), "id")
            .map(|value| Value::String(value.to_string()))
            .unwrap_or(Value::Null)),
        "className" => Ok(handle
            .document()
            .borrow()
            .attribute(handle.node_id(), "class")
            .map(|value| Value::String(value.to_string()))
            .unwrap_or(Value::Null)),
        "tagName" => Ok(handle
            .document()
            .borrow()
            .element_name(handle.node_id())
            .map(|name| Value::String(name.to_ascii_uppercase()))
            .unwrap_or(Value::Undefined)),
        "children" => {
            let children: Vec<Value> = {
                let document = handle.document();
                let borrowed = document.borrow();
                borrowed
                    .children(handle.node_id())
                    .iter()
                    .map(|&node| {
                        crate::browser::dom_value(document.clone(), node, handle.events.clone())
                    })
                    .collect()
            };
            Ok(Value::Array(Rc::new(RefCell::new(children))))
        }
        "appendChild" => Ok(native({
            let handle = handle.clone();
            move |_interp, _this, arguments| {
                let Some(Value::DomNode(child)) = arguments.first() else {
                    return Err(EvalError::new("appendChild expects a DOM node"));
                };
                let result = {
                    let document_rc = handle.document();
                    let mut document = document_rc.borrow_mut();
                    document.append_child(handle.node_id(), child.node_id())
                };
                result.map_err(EvalError::new)?;
                Ok(arguments[0].clone())
            }
        })),
        "setAttribute" => Ok(native({
            let handle = handle.clone();
            move |_interp, _this, arguments| {
                let name = arguments
                    .first()
                    .map(Value::to_display_string)
                    .unwrap_or_default();
                let value = arguments
                    .get(1)
                    .map(Value::to_display_string)
                    .unwrap_or_default();
                handle
                    .document()
                    .borrow_mut()
                    .set_attribute(handle.node_id(), &name, &value);
                Ok(Value::Undefined)
            }
        })),
        "getAttribute" => Ok(native({
            let handle = handle.clone();
            move |_interp, _this, arguments| {
                let name = arguments
                    .first()
                    .map(Value::to_display_string)
                    .unwrap_or_default();
                let value = handle
                    .document()
                    .borrow()
                    .attribute(handle.node_id(), &name)
                    .map(|value| Value::String(value.to_string()))
                    .unwrap_or(Value::Null);
                Ok(value)
            }
        })),
        "addEventListener" => Ok(native({
            let handle = handle.clone();
            move |_interp, _this, arguments| {
                let event_type = arguments
                    .first()
                    .map(Value::to_display_string)
                    .unwrap_or_default();
                let Some(callback) = arguments.get(1).cloned() else {
                    return Err(EvalError::new("addEventListener expects a callback"));
                };
                if !matches!(callback, Value::Function(_) | Value::NativeFunction(_)) {
                    return Err(EvalError::new("event listener is not a function"));
                }
                handle
                    .events
                    .borrow_mut()
                    .entry((handle.node_id(), event_type))
                    .or_default()
                    .push(callback);
                Ok(Value::Undefined)
            }
        })),
        "removeEventListener" => Ok(native({
            let handle = handle.clone();
            move |_interp, _this, arguments| {
                let event_type = arguments
                    .first()
                    .map(Value::to_display_string)
                    .unwrap_or_default();
                let Some(callback) = arguments.get(1).cloned() else {
                    return Ok(Value::Undefined);
                };
                let key = (handle.node_id(), event_type);
                let mut events = handle.events.borrow_mut();
                if let Some(listeners) = events.get_mut(&key) {
                    listeners.retain(|listener| listener != &callback);
                    if listeners.is_empty() {
                        events.remove(&key);
                    }
                }
                Ok(Value::Undefined)
            }
        })),
        "value" => {
            let document = handle.document();
            let borrowed = document.borrow();
            Ok(borrowed
                .control_value(handle.node_id())
                .map(Value::String)
                .unwrap_or(Value::Undefined))
        }
        "checked" => {
            let document = handle.document();
            let borrowed = document.borrow();
            Ok(match borrowed.input_checked(handle.node_id()) {
                Some(checked) => Value::Boolean(checked),
                None if borrowed.element_name(handle.node_id()) == Some("input") => {
                    Value::Boolean(false)
                }
                None => Value::Undefined,
            })
        }
        "selected" => {
            let document = handle.document();
            let borrowed = document.borrow();
            Ok(match borrowed.option_selected(handle.node_id()) {
                Some(selected) => Value::Boolean(selected),
                None => Value::Undefined,
            })
        }
        "selectedIndex" => {
            let document = handle.document();
            let borrowed = document.borrow();
            Ok(
                if borrowed.element_name(handle.node_id()) == Some("select") {
                    Value::Number(borrowed.selected_index(handle.node_id()) as f64)
                } else {
                    Value::Undefined
                },
            )
        }
        "disabled" => {
            let document = handle.document();
            let borrowed = document.borrow();
            Ok(if borrowed.is_form_control(handle.node_id()) {
                Value::Boolean(borrowed.has_attribute(handle.node_id(), "disabled"))
            } else {
                Value::Undefined
            })
        }
        "name" => {
            let document = handle.document();
            let borrowed = document.borrow();
            Ok(if borrowed.element_name(handle.node_id()).is_some() {
                Value::String(
                    borrowed
                        .attribute(handle.node_id(), "name")
                        .unwrap_or("")
                        .to_string(),
                )
            } else {
                Value::Undefined
            })
        }
        "placeholder" => {
            let document = handle.document();
            let borrowed = document.borrow();
            Ok(if borrowed.element_name(handle.node_id()).is_some() {
                Value::String(
                    borrowed
                        .attribute(handle.node_id(), "placeholder")
                        .unwrap_or("")
                        .to_string(),
                )
            } else {
                Value::Undefined
            })
        }
        "type" => {
            let document = handle.document();
            let borrowed = document.borrow();
            Ok(match borrowed.control_type(handle.node_id()) {
                Some(kind) => Value::String(kind),
                None => borrowed
                    .attribute(handle.node_id(), "type")
                    .map(|value| Value::String(value.to_string()))
                    .unwrap_or(Value::Undefined),
            })
        }
        "href" => {
            let document = handle.document();
            let borrowed = document.borrow();
            Ok(match borrowed.href_for(handle.node_id()) {
                Some(href) => Value::String(href),
                None => match borrowed.element_name(handle.node_id()) {
                    Some("a" | "area" | "link") => Value::String(String::new()),
                    _ => Value::Undefined,
                },
            })
        }
        "text" => {
            let document = handle.document();
            let borrowed = document.borrow();
            Ok(
                if borrowed.element_name(handle.node_id()) == Some("option") {
                    Value::String(borrowed.text_content(handle.node_id()).trim().to_string())
                } else {
                    Value::Undefined
                },
            )
        }
        "options" => {
            let document = handle.document();
            let options: Vec<Value> = {
                let borrowed = document.borrow();
                if borrowed.element_name(handle.node_id()) != Some("select") {
                    return Ok(Value::Undefined);
                }
                borrowed
                    .option_nodes(handle.node_id())
                    .into_iter()
                    .map(|node| {
                        crate::browser::dom_value(document.clone(), node, handle.events.clone())
                    })
                    .collect()
            };
            Ok(Value::Array(Rc::new(RefCell::new(options))))
        }
        "elements" => {
            let document = handle.document();
            let elements: Vec<Value> = {
                let borrowed = document.borrow();
                if borrowed.element_name(handle.node_id()) != Some("form") {
                    return Ok(Value::Undefined);
                }
                borrowed
                    .form_controls(handle.node_id())
                    .into_iter()
                    .map(|node| {
                        crate::browser::dom_value(document.clone(), node, handle.events.clone())
                    })
                    .collect()
            };
            Ok(Value::Array(Rc::new(RefCell::new(elements))))
        }
        "length" => {
            let document = handle.document();
            let borrowed = document.borrow();
            Ok(match borrowed.element_name(handle.node_id()) {
                Some("select") => {
                    Value::Number(borrowed.option_nodes(handle.node_id()).len() as f64)
                }
                Some("form") => {
                    Value::Number(borrowed.form_controls(handle.node_id()).len() as f64)
                }
                _ => Value::Undefined,
            })
        }
        "form" => {
            let document = handle.document();
            let form = document.borrow().nearest_ancestor(handle.node_id(), "form");
            Ok(form
                .map(|node| {
                    crate::browser::dom_value(document.clone(), node, handle.events.clone())
                })
                .unwrap_or(Value::Null))
        }
        "click" => Ok(native({
            let handle = handle.clone();
            move |interp, _this, _arguments| {
                crate::browser::click_node(interp, &handle)?;
                Ok(Value::Undefined)
            }
        })),
        "focus" | "blur" => Ok(native(|_interp, _this, _arguments| Ok(Value::Undefined))),
        _ => Ok(Value::Undefined),
    }
}

fn json_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{0008}' => out.push_str("\\b"),
            '\u{000c}' => out.push_str("\\f"),
            character if (character as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", character as u32))
            }
            character => out.push(character),
        }
    }
    out.push('"');
    out
}

fn json_stringify(
    value: &Value,
    stack: &mut Vec<usize>,
    depth: usize,
) -> Result<Option<String>, EvalError> {
    if depth > 512 {
        return Err(EvalError::new(
            "JSON.stringify: maximum nesting depth exceeded",
        ));
    }
    Ok(match value {
        Value::Undefined | Value::Function(_) | Value::NativeFunction(_) => None,
        Value::Null => Some("null".to_string()),
        Value::Boolean(value) => Some(value.to_string()),
        Value::Number(value) => {
            if value.is_finite() {
                Some(format_number(*value))
            } else {
                Some("null".to_string())
            }
        }
        Value::String(text) => Some(json_escape(text)),
        Value::Array(values) => {
            let pointer = Rc::as_ptr(values) as usize;
            if stack.contains(&pointer) {
                return Err(EvalError::new("JSON.stringify: cyclic object value"));
            }
            stack.push(pointer);
            let mut parts = Vec::new();
            {
                let borrowed = values.borrow();
                for item in borrowed.iter() {
                    parts.push(
                        json_stringify(item, stack, depth + 1)?
                            .unwrap_or_else(|| "null".to_string()),
                    );
                }
            }
            stack.pop();
            Some(format!("[{}]", parts.join(",")))
        }
        Value::Object(map) => {
            let pointer = Rc::as_ptr(map) as usize;
            if stack.contains(&pointer) {
                return Err(EvalError::new("JSON.stringify: cyclic object value"));
            }
            stack.push(pointer);
            let mut parts = Vec::new();
            {
                let borrowed = map.borrow();
                // `Value::Object` is a HashMap, so use a deterministic key
                // order (sorted) rather than insertion order.
                let mut keys: Vec<&String> = borrowed.keys().collect();
                keys.sort();
                for key in keys {
                    let item = borrowed.get(key).expect("key came from the map");
                    if let Some(serialized) = json_stringify(item, stack, depth + 1)? {
                        parts.push(format!("{}:{}", json_escape(key), serialized));
                    }
                }
            }
            stack.pop();
            Some(format!("{{{}}}", parts.join(",")))
        }
        Value::DomNode(_) => Some("{}".to_string()),
        Value::Promise(_) | Value::PromiseConstructor => Some("{}".to_string()),
    })
}

struct JsonParser {
    chars: Vec<char>,
    pos: usize,
}

impl JsonParser {
    fn error(&self, message: impl Into<String>) -> EvalError {
        EvalError::new(format!(
            "JSON.parse: {} at position {}",
            message.into(),
            self.pos
        ))
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn next(&mut self) -> Option<char> {
        let ch = self.peek()?;
        self.pos += 1;
        Some(ch)
    }

    fn skip_whitespace(&mut self) {
        while matches!(
            self.peek(),
            Some(' ') | Some('\t') | Some('\n') | Some('\r')
        ) {
            self.pos += 1;
        }
    }

    fn expect_literal(&mut self, literal: &str) -> Result<(), EvalError> {
        for expected in literal.chars() {
            if self.next() != Some(expected) {
                return Err(self.error(format!("expected '{literal}'")));
            }
        }
        Ok(())
    }

    fn parse_value(&mut self, depth: usize) -> Result<Value, EvalError> {
        if depth > 512 {
            return Err(self.error("maximum nesting depth exceeded"));
        }
        self.skip_whitespace();
        match self.peek() {
            Some('{') => self.parse_object(depth),
            Some('[') => self.parse_array(depth),
            Some('"') => Ok(Value::String(self.parse_string()?)),
            Some('t') => {
                self.expect_literal("true")?;
                Ok(Value::Boolean(true))
            }
            Some('f') => {
                self.expect_literal("false")?;
                Ok(Value::Boolean(false))
            }
            Some('n') => {
                self.expect_literal("null")?;
                Ok(Value::Null)
            }
            Some(ch) if ch == '-' || ch.is_ascii_digit() => self.parse_number(),
            _ => Err(self.error("unexpected token")),
        }
    }

    fn parse_string(&mut self) -> Result<String, EvalError> {
        if self.next() != Some('"') {
            return Err(self.error("expected string"));
        }
        let mut out = String::new();
        loop {
            let Some(ch) = self.next() else {
                return Err(self.error("unterminated string"));
            };
            match ch {
                '"' => return Ok(out),
                '\\' => {
                    let Some(escaped) = self.next() else {
                        return Err(self.error("unterminated escape sequence"));
                    };
                    match escaped {
                        '"' => out.push('"'),
                        '\\' => out.push('\\'),
                        '/' => out.push('/'),
                        'b' => out.push('\u{0008}'),
                        'f' => out.push('\u{000c}'),
                        'n' => out.push('\n'),
                        'r' => out.push('\r'),
                        't' => out.push('\t'),
                        'u' => {
                            let Some(high) = parse_hex4(&self.chars, &mut self.pos) else {
                                return Err(self.error("invalid unicode escape"));
                            };
                            let code = if (0xD800..=0xDBFF).contains(&high) {
                                let save = self.pos;
                                let mut paired = None;
                                if self.chars.get(self.pos) == Some(&'\\')
                                    && self.chars.get(self.pos + 1) == Some(&'u')
                                {
                                    self.pos += 2;
                                    if let Some(low) = parse_hex4(&self.chars, &mut self.pos) {
                                        if (0xDC00..=0xDFFF).contains(&low) {
                                            paired = Some(
                                                0x10000 + ((high - 0xD800) << 10) + (low - 0xDC00),
                                            );
                                        }
                                    }
                                }
                                match paired {
                                    Some(code) => code,
                                    None => {
                                        self.pos = save;
                                        0xFFFD
                                    }
                                }
                            } else if (0xDC00..=0xDFFF).contains(&high) {
                                0xFFFD
                            } else {
                                high
                            };
                            out.push(char::from_u32(code).unwrap_or('\u{FFFD}'));
                        }
                        other => {
                            return Err(self.error(format!("invalid escape '\\{other}'")));
                        }
                    }
                }
                character if (character as u32) < 0x20 => {
                    return Err(self.error("control character in string"));
                }
                character => out.push(character),
            }
        }
    }

    fn parse_number(&mut self) -> Result<Value, EvalError> {
        let start = self.pos;
        if self.peek() == Some('-') {
            self.pos += 1;
        }
        let integer_start = self.pos;
        while matches!(self.peek(), Some(ch) if ch.is_ascii_digit()) {
            self.pos += 1;
        }
        if self.pos == integer_start {
            return Err(self.error("invalid number"));
        }
        if self.peek() == Some('.') {
            self.pos += 1;
            let fraction_start = self.pos;
            while matches!(self.peek(), Some(ch) if ch.is_ascii_digit()) {
                self.pos += 1;
            }
            if self.pos == fraction_start {
                return Err(self.error("invalid number"));
            }
        }
        if matches!(self.peek(), Some('e') | Some('E')) {
            self.pos += 1;
            if matches!(self.peek(), Some('+') | Some('-')) {
                self.pos += 1;
            }
            let exponent_start = self.pos;
            while matches!(self.peek(), Some(ch) if ch.is_ascii_digit()) {
                self.pos += 1;
            }
            if self.pos == exponent_start {
                return Err(self.error("invalid number"));
            }
        }
        let text: String = self.chars[start..self.pos].iter().collect();
        let value = text
            .parse::<f64>()
            .map_err(|_| self.error("invalid number"))?;
        Ok(Value::Number(value))
    }

    fn parse_array(&mut self, depth: usize) -> Result<Value, EvalError> {
        self.pos += 1; // '['
        let mut items = Vec::new();
        self.skip_whitespace();
        if self.peek() == Some(']') {
            self.pos += 1;
            return Ok(Value::Array(Rc::new(RefCell::new(items))));
        }
        loop {
            items.push(self.parse_value(depth + 1)?);
            self.skip_whitespace();
            match self.peek() {
                Some(',') => {
                    self.pos += 1;
                }
                Some(']') => {
                    self.pos += 1;
                    return Ok(Value::Array(Rc::new(RefCell::new(items))));
                }
                _ => return Err(self.error("expected ',' or ']'")),
            }
        }
    }

    fn parse_object(&mut self, depth: usize) -> Result<Value, EvalError> {
        self.pos += 1; // '{'
        let mut map = HashMap::new();
        self.skip_whitespace();
        if self.peek() == Some('}') {
            self.pos += 1;
            return Ok(Value::Object(Rc::new(RefCell::new(map))));
        }
        loop {
            self.skip_whitespace();
            if self.peek() != Some('"') {
                return Err(self.error("expected string key"));
            }
            let key = self.parse_string()?;
            self.skip_whitespace();
            if self.next() != Some(':') {
                return Err(self.error("expected ':'"));
            }
            let value = self.parse_value(depth + 1)?;
            map.insert(key, value);
            self.skip_whitespace();
            match self.peek() {
                Some(',') => {
                    self.pos += 1;
                }
                Some('}') => {
                    self.pos += 1;
                    return Ok(Value::Object(Rc::new(RefCell::new(map))));
                }
                _ => return Err(self.error("expected ',' or '}'")),
            }
        }
    }
}

fn parse_hex4(chars: &[char], pos: &mut usize) -> Option<u32> {
    if *pos + 4 > chars.len() {
        return None;
    }
    let mut value = 0u32;
    for ch in &chars[*pos..*pos + 4] {
        let digit = ch.to_digit(16)?;
        value = value * 16 + digit;
    }
    *pos += 4;
    Some(value)
}

pub(crate) fn json_parse(text: &str) -> Result<Value, EvalError> {
    let mut parser = JsonParser {
        chars: text.chars().collect(),
        pos: 0,
    };
    let value = parser.parse_value(0)?;
    parser.skip_whitespace();
    if parser.pos != parser.chars.len() {
        return Err(parser.error("unexpected trailing characters"));
    }
    Ok(value)
}

fn apply_binary(op: BinaryOp, left: Value, right: Value) -> Result<Value, EvalError> {
    Ok(match op {
        BinaryOp::Add => {
            if matches!(left, Value::String(_)) || matches!(right, Value::String(_)) {
                Value::String(format!(
                    "{}{}",
                    left.to_display_string(),
                    right.to_display_string()
                ))
            } else {
                Value::Number(left.to_number() + right.to_number())
            }
        }
        BinaryOp::Subtract => Value::Number(left.to_number() - right.to_number()),
        BinaryOp::Multiply => Value::Number(left.to_number() * right.to_number()),
        BinaryOp::Divide => Value::Number(left.to_number() / right.to_number()),
        BinaryOp::Remainder => Value::Number(left.to_number() % right.to_number()),
        BinaryOp::Equal => Value::Boolean(loose_equal(&left, &right)),
        BinaryOp::NotEqual => Value::Boolean(!loose_equal(&left, &right)),
        BinaryOp::StrictEqual => Value::Boolean(strict_equal(&left, &right)),
        BinaryOp::StrictNotEqual => Value::Boolean(!strict_equal(&left, &right)),
        BinaryOp::Less => Value::Boolean(compare_values(&left, &right) < 0),
        BinaryOp::LessEqual => Value::Boolean(compare_values(&left, &right) <= 0),
        BinaryOp::Greater => Value::Boolean(compare_values(&left, &right) > 0),
        BinaryOp::GreaterEqual => Value::Boolean(compare_values(&left, &right) >= 0),
        BinaryOp::In => {
            let key = left.to_display_string();
            match right {
                Value::Object(map) => Value::Boolean(map.borrow().contains_key(&key)),
                Value::Array(values) => {
                    if key == "length" {
                        Value::Boolean(true)
                    } else if let Ok(index) = key.parse::<usize>() {
                        Value::Boolean(index < values.borrow().len())
                    } else {
                        Value::Boolean(false)
                    }
                }
                _ => {
                    return Err(EvalError::new(
                        "right-hand side of 'in' should be an object",
                    ));
                }
            }
        }
        BinaryOp::And | BinaryOp::Or => unreachable!("short-circuit handled by evaluator"),
    })
}

fn assignment_binary(op: AssignmentOp) -> BinaryOp {
    match op {
        AssignmentOp::Assign => BinaryOp::Add,
        AssignmentOp::AddAssign => BinaryOp::Add,
        AssignmentOp::SubtractAssign => BinaryOp::Subtract,
        AssignmentOp::MultiplyAssign => BinaryOp::Multiply,
        AssignmentOp::DivideAssign => BinaryOp::Divide,
        AssignmentOp::RemainderAssign => BinaryOp::Remainder,
    }
}

fn strict_equal(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Undefined, Value::Undefined) | (Value::Null, Value::Null) => true,
        (Value::Boolean(a), Value::Boolean(b)) => a == b,
        (Value::Number(a), Value::Number(b)) => a == b,
        (Value::String(a), Value::String(b)) => a == b,
        (Value::Array(a), Value::Array(b)) => Rc::ptr_eq(a, b),
        (Value::Object(a), Value::Object(b)) => Rc::ptr_eq(a, b),
        (Value::Function(a), Value::Function(b)) => Rc::ptr_eq(a, b),
        (Value::NativeFunction(a), Value::NativeFunction(b)) => Rc::ptr_eq(a, b),
        (Value::DomNode(a), Value::DomNode(b)) => Rc::ptr_eq(a, b),
        (Value::Promise(a), Value::Promise(b)) => Rc::ptr_eq(a, b),
        (Value::PromiseConstructor, Value::PromiseConstructor) => true,
        _ => false,
    }
}

fn loose_equal(left: &Value, right: &Value) -> bool {
    if strict_equal(left, right) {
        return true;
    }
    match (left, right) {
        (Value::Null, Value::Undefined) | (Value::Undefined, Value::Null) => true,
        (Value::Boolean(_), _) | (_, Value::Boolean(_)) => left.to_number() == right.to_number(),
        (Value::Number(_), Value::String(_)) | (Value::String(_), Value::Number(_)) => {
            left.to_number() == right.to_number()
        }
        _ => false,
    }
}

fn compare_values(left: &Value, right: &Value) -> i8 {
    match (left, right) {
        (Value::String(a), Value::String(b)) => match a.cmp(b) {
            std::cmp::Ordering::Less => -1,
            std::cmp::Ordering::Equal => 0,
            std::cmp::Ordering::Greater => 1,
        },
        _ => {
            let left = left.to_number();
            let right = right.to_number();
            if left < right {
                -1
            } else if left > right {
                1
            } else {
                0
            }
        }
    }
}

/// Convenience helper: evaluate a program with a fresh interpreter.
pub fn evaluate(source: &str) -> Result<Value, EvalError> {
    Interpreter::new().eval(source)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn number(source: &str) -> f64 {
        match Interpreter::new().eval(source).unwrap() {
            Value::Number(value) => value,
            other => panic!("expected number, got {other:?}"),
        }
    }

    fn string(source: &str) -> String {
        match Interpreter::new().eval(source).unwrap() {
            Value::String(value) => value,
            other => panic!("expected string, got {other:?}"),
        }
    }

    fn boolean(source: &str) -> bool {
        match Interpreter::new().eval(source).unwrap() {
            Value::Boolean(value) => value,
            other => panic!("expected boolean, got {other:?}"),
        }
    }

    #[test]
    fn evaluates_arithmetic_variables_and_control_flow() {
        assert_eq!(number("1 + 2 * 3"), 7.0);
        assert_eq!(number("let x = 0; while (x < 3) { x = x + 1; } x"), 3.0);
        assert_eq!(number("let a = 2; a += 3; a * 2"), 10.0);
    }

    #[test]
    fn supports_functions_closures_and_recursion() {
        assert_eq!(
            number("function fib(n) { if (n < 2) { return n; } return fib(n - 1) + fib(n - 2); } fib(10)"),
            55.0
        );
        assert_eq!(
            number("function outer(x) { function inner(y) { return x + y; } return inner(2); } outer(3)"),
            5.0
        );
    }

    #[test]
    fn supports_arrays_strings_and_members() {
        assert_eq!(number("let a = [1, 2, 3]; a[1] + a.length"), 5.0);
        assert_eq!(number("'abc'.length + 'hello'.length"), 8.0);
        assert_eq!(
            Interpreter::new().eval("'a' + 'b'").unwrap(),
            Value::String("ab".to_string())
        );
    }

    #[test]
    fn console_log_captures_output() {
        let mut interpreter = Interpreter::new();
        let result = interpreter.eval("console.log('hello', 1 + 2);");
        assert_eq!(result, Ok(Value::Undefined));
        assert_eq!(interpreter.output(), vec!["hello 3".to_string()]);
    }

    #[test]
    fn reports_runtime_errors() {
        assert!(Interpreter::new().eval("missing + 1").is_err());
        assert!(Interpreter::new().eval("let x = 1; x()").is_err());
        assert!(Interpreter::new().eval("null.value").is_err());
    }

    #[test]
    fn supports_for_loops_break_continue_and_updates() {
        assert_eq!(
            number("let sum = 0; for (let i = 0; i < 5; i++) { sum += i; } sum"),
            10.0
        );
        assert_eq!(
            number("let sum = 0; for (let i = 0; i < 10; i++) { if (i === 3) continue; if (i === 6) break; sum += i; } sum"),
            12.0
        );
        assert_eq!(number("let i = 0; while (i < 3) { i++; } i"), 3.0);
        assert_eq!(
            number("let sum = 0; let i = 0; for (; i < 4; i += 1) { sum += i; } sum"),
            6.0
        );
    }

    #[test]
    fn for_loop_bindings_are_captured_per_iteration() {
        assert_eq!(
            number(
                "let fns = []; for (let i = 0; i < 3; i++) { fns.push(function () { return i; }); } \
                 fns[0]() + fns[1]() + fns[2]()"
            ),
            3.0
        );
        assert_eq!(
            number("let fns = []; for (let i = 0; i < 3; i++) { fns.push(() => i * 2); } fns[0]() + fns[2]()"),
            4.0
        );
    }

    #[test]
    fn supports_for_of_and_for_in() {
        assert_eq!(
            number("let total = 0; for (const value of [1, 2, 3]) { total += value; } total"),
            6.0
        );
        assert_eq!(
            string("let out = ''; for (const ch of 'abc') { out += ch; } out"),
            "abc"
        );
        assert_eq!(
            number("let total = 0; for (let i = 0; i < 3; i++) { for (const x of [1, 2]) { total += x; } } total"),
            9.0
        );
        assert_eq!(
            string("let keys = []; let obj = { b: 2, a: 1 }; for (const k in obj) { keys.push(k); } keys.join(',')"),
            "a,b"
        );
        assert_eq!(
            number("let total = 0; for (const key in { a: 1, b: 2 }) { total += 1; } total"),
            2.0
        );
        assert_eq!(
            number("let count = 0; for (const key in [10, 20]) { count += 1; } count"),
            2.0
        );
    }

    #[test]
    fn supports_object_literals_members_and_delete() {
        assert_eq!(
            number("let o = { a: 1, 'b': 2, c: 3 }; o.a + o['b'] + o.c"),
            6.0
        );
        assert_eq!(number("let x = 5; let o = { x }; o.x * 2"), 10.0);
        assert_eq!(
            number("let o = { a: 1 }; o.b = 4; o['c'] = 5; o.a += 10; o.a + o.b + o.c"),
            20.0
        );
        assert_eq!(
            boolean("let o = { a: 1, b: 2 }; delete o.a; 'a' in o"),
            false
        );
        assert_eq!(
            boolean("let o = { a: 1, b: 2 }; delete o.a; 'b' in o"),
            true
        );
        assert_eq!(
            number("let o = { a: 1, b: 2 }; delete o.a; Object.keys(o).length"),
            1.0
        );
        assert_eq!(
            string("let o = { add(a, b) { return a + b; }, value: 10 }; o.add(o.value, 5) + ''"),
            "15"
        );
    }

    #[test]
    fn supports_function_expressions_arrows_and_this() {
        assert_eq!(
            number("let square = function (x) { return x * x; }; square(6)"),
            36.0
        );
        assert_eq!(
            number("let fact = function fact(n) { if (n <= 1) return 1; return n * fact(n - 1); }; fact(5)"),
            120.0
        );
        assert_eq!(number("const add = (a, b) => a + b; add(2, 3)"), 5.0);
        assert_eq!(number("const double = x => x * 2; double(21)"), 42.0);
        assert_eq!(number("const zero = () => 7; zero()"), 7.0);
        assert_eq!(
            number("const sub = (a, b) => { return a - b; }; sub(10, 4)"),
            6.0
        );
        assert_eq!(
            number(
                "function makeCounter(start) { let count = start; return function () { count++; return count; }; } \
                 let counter = makeCounter(10); counter(); counter()"
            ),
            12.0
        );
        assert_eq!(
            number("let o = { value: 7, getValue() { return this.value; } }; o.getValue()"),
            7.0
        );
        assert_eq!(
            number("let o = { value: 7, getValue() { let read = () => this.value; return read(); } }; o.getValue()"),
            7.0
        );
        assert_eq!(
            string("let o = { name: 'real', greet() { return 'hi ' + this.name; } }; o.greet()"),
            "hi real"
        );
    }

    #[test]
    fn supports_math_json_and_common_methods() {
        assert_eq!(
            number("Math.abs(-3) + Math.floor(2.9) + Math.ceil(2.1) + Math.round(2.5) + Math.min(4, 2, 8) + Math.max(4, 2, 8)"),
            3.0 + 2.0 + 3.0 + 3.0 + 2.0 + 8.0
        );
        assert_eq!(number("Math.round(-2.5) + Math.round(2.4)"), 0.0);
        assert_eq!(number("Math.max()"), f64::NEG_INFINITY);
        assert_eq!(
            string("JSON.stringify({ b: [1, true, null], a: 'x' })"),
            "{\"a\":\"x\",\"b\":[1,true,null]}"
        );
        assert_eq!(
            string("JSON.stringify({ top: undefined, a: function () {}, keep: 1 })"),
            "{\"keep\":1}"
        );
        assert_eq!(
            Interpreter::new()
                .eval("JSON.stringify(undefined)")
                .unwrap(),
            Value::Undefined
        );
        assert_eq!(
            string("JSON.parse('{\"a\":1,\"b\":[true,null,\"x\"]}').b[2]"),
            "x"
        );
        assert_eq!(
            number("let o = JSON.parse('{\"nested\":{\"value\":4}}'); o.nested.value"),
            4.0
        );
        assert_eq!(
            string("[1, 2, 3].map(x => x * 2).filter(x => x > 2).join('-')"),
            "4-6"
        );
        assert_eq!(number("[1, 2, 3, 4].reduce((acc, x) => acc + x, 0)"), 10.0);
        assert_eq!(
            number("let sum = 0; [1, 2, 3].forEach(x => { sum += x; }); sum"),
            6.0
        );
        assert_eq!(
            string("'  Hello World  '.trim().toLowerCase().split(' ').join('_')"),
            "hello_world"
        );
        assert_eq!(
            number("'abcdef'.indexOf('cd') + 'abcdef'.includes('ef') * 1 + 'abcdef'.slice(1, 3).length"),
            2.0 + 1.0 + 2.0
        );
        assert_eq!(string("'ab'.repeat(3)"), "ababab");
        assert_eq!(string("'hello'.replace('l', 'L')"), "heLlo");
        assert_eq!(string("['c', 'a', 'b'].sort().join('')"), "abc");
        assert_eq!(string("[3, 1, 2].sort((a, b) => a - b).join('')"), "123");
        assert_eq!(
            number("parseInt('42px') + parseInt('0x10') + parseFloat('3.5x')"),
            42.0 + 16.0 + 3.5
        );
    }

    #[test]
    fn supports_template_literals() {
        assert_eq!(
            string(r#"let name = 'world'; `hello ${name}!`"#),
            "hello world!"
        );
        assert_eq!(
            string("`${1 + 2} + ${'x'} = ${[1, 2].join('-')}`"),
            "3 + x = 1-2"
        );
        assert_eq!(
            string("let items = [1, 2, 3]; `${items.map(x => x * 2).join(',')}`"),
            "2,4,6"
        );
        assert_eq!(string(r#"let x = `a \` b \${c}`; x"#), "a ` b ${c}");
        assert_eq!(
            string(r#"let who = 'world'; `a ${`hello ${who}`} b`"#),
            "a hello world b"
        );
        assert_eq!(string("`line1\nline2`"), "line1\nline2");
    }

    #[test]
    fn supports_try_catch_throw_and_switch() {
        assert_eq!(
            string("let out = ''; try { throw 'boom'; out = 'no'; } catch (e) { out = 'caught:' + e; } out"),
            "caught:boom"
        );
        assert_eq!(
            number("let o = { code: 42 }; let result = 0; try { throw o; } catch (e) { result = e.code; } result"),
            42.0
        );
        assert_eq!(
            number("let x = 0; try { missing(); } catch (e) { x = 1; } x"),
            1.0
        );
        assert_eq!(
            string("let log = ''; function f() { try { return 'try'; } finally { log += 'finally'; } } let r = f(); r + ':' + log"),
            "try:finally"
        );
        assert_eq!(
            string("let log = ''; try { try { throw 'inner'; } finally { log += 'f'; } } catch (e) { log += 'c:' + e; } log"),
            "fc:inner"
        );
        assert_eq!(
            string("let out = ''; switch (2) { case 1: out = 'one'; break; case 2: out += 'two'; case 3: out += 'three'; break; default: out = 'other'; } out"),
            "twothree"
        );
        assert_eq!(
            string("let out = ''; switch ('x') { case 'y': out = 'y'; break; default: out = 'default'; } out"),
            "default"
        );
        assert_eq!(
            number("let total = 0; for (let i = 0; i < 4; i++) { switch (i) { case 1: continue; case 2: break; default: total += i; } total += 10; } total"),
            (0.0 + 10.0) + (3.0 + 10.0) + 10.0
        );
        let mut interpreter = Interpreter::new();
        assert!(interpreter.eval("throw 'uncaught';").is_err());
        assert!(interpreter.eval("let ok = 1;").is_ok());
        assert_eq!(
            string("function Person(name) { this.name = name; } let p = new Person('Ada'); p.name"),
            "Ada"
        );
        assert_eq!(
            string("try { throw new Error('boom'); } catch (e) { e.name + ':' + e.message }"),
            "Error:boom"
        );
        assert_eq!(
            string("let e = new TypeError('bad'); String(e) + '|' + e.toString()"),
            "TypeError: bad|TypeError: bad"
        );
    }

    #[test]
    fn supports_typeof_delete_and_in_operators() {
        assert_eq!(string("typeof 1"), "number");
        assert_eq!(string("typeof 'a'"), "string");
        assert_eq!(string("typeof missingVariable"), "undefined");
        assert_eq!(string("typeof null"), "object");
        assert_eq!(string("typeof [1]"), "object");
        assert_eq!(string("typeof function () {}"), "function");
        assert_eq!(string("typeof (() => 1)"), "function");
        assert_eq!(
            boolean("let o = { x: 1 }; delete o.x; o.hasOwnProperty('x')"),
            false
        );
        assert_eq!(boolean("'x' in { x: 1, y: 2 }"), true);
    }

    fn output_of(source: &str) -> Vec<String> {
        let mut interpreter = Interpreter::new();
        interpreter.eval(source).unwrap();
        interpreter.output()
    }

    #[test]
    fn promise_reactions_run_as_microtasks_after_the_script() {
        let output = output_of(
            "console.log('sync'); \
             Promise.resolve(1).then(v => console.log('then:' + v)); \
             console.log('after');",
        );
        assert_eq!(output, vec!["sync", "after", "then:1"]);

        // Chained reactions are queued behind reactions already waiting.
        let output = output_of(
            "Promise.resolve().then(() => { console.log('a'); }).then(() => console.log('b')); \
             Promise.resolve().then(() => console.log('c'));",
        );
        assert_eq!(output, vec!["a", "c", "b"]);
    }

    #[test]
    fn promise_constructor_then_chaining_and_catch_work() {
        let output = output_of(
            "new Promise((resolve, reject) => { resolve('ok'); }) \
                .then(v => v + '!') \
                .then(v => console.log('resolved:' + v)); \
             Promise.reject(new Error('boom')).catch(e => console.log('caught:' + e.message)); \
             Promise.reject('plain').then(() => console.log('unexpected')) \
                .catch(e => console.log('passthrough:' + e));",
        );
        assert_eq!(
            output,
            vec!["caught:boom", "resolved:ok!", "passthrough:plain"]
        );

        let output = output_of(
            "new Promise((resolve, reject) => { reject(new Error('no')); }) \
                .catch(e => console.log('rejected:' + e.message));",
        );
        assert_eq!(output, vec!["rejected:no"]);
    }

    #[test]
    fn promise_handlers_that_throw_reject_the_derived_promise() {
        let output = output_of(
            "Promise.resolve().then(() => { throw new Error('bad'); }) \
                .catch(e => console.log('error:' + e.message)); \
             Promise.resolve().then(() => { throw 'oops'; }) \
                .catch(e => console.log('value:' + e));",
        );
        assert_eq!(output, vec!["error:bad", "value:oops"]);
    }

    #[test]
    fn promise_finally_forwards_settlement_and_runs_cleanup() {
        let output = output_of(
            "Promise.resolve('value').finally(() => console.log('cleanup')) \
                .then(v => console.log('after:' + v)); \
             Promise.reject('reason').finally(() => console.log('cleanup2')) \
                .catch(e => console.log('caught:' + e));",
        );
        assert_eq!(
            output,
            vec!["cleanup", "cleanup2", "after:value", "caught:reason"]
        );
    }

    #[test]
    fn promise_resolves_thenables_and_ignores_late_calls() {
        let output = output_of(
            "Promise.resolve({ then(resolve) { resolve(42); } }) \
                .then(v => console.log('thenable:' + v)); \
             Promise.resolve({ then(resolve, reject) { reject('nope'); } }) \
                .catch(e => console.log('thenable-reject:' + e)); \
             new Promise(resolve => { resolve('first'); resolve('second'); }) \
                .then(v => console.log('first-wins:' + v));",
        );
        assert_eq!(
            output,
            // The thenable's `then` runs in its own microtask, so the already
            // fulfilled third promise's reaction runs first.
            vec!["first-wins:first", "thenable:42", "thenable-reject:nope"]
        );
    }

    #[test]
    fn pending_promises_do_not_block_script_completion_and_report_unhandled_rejections() {
        let output = output_of(
            "new Promise(() => {}).then(() => console.log('never')); \
             console.log('done');",
        );
        assert_eq!(output, vec!["done"]);

        let output = output_of("Promise.reject('boom');");
        assert_eq!(output, vec!["Unhandled promise rejection: boom"]);

        // Attaching a handler before the checkpoint suppresses the report.
        let output = output_of(
            "let p = Promise.reject('handled'); \
             p.catch(e => console.log('caught:' + e));",
        );
        assert_eq!(output, vec!["caught:handled"]);
    }

    #[test]
    fn microtasks_drain_even_when_the_script_throws() {
        let mut interpreter = Interpreter::new();
        let result = interpreter
            .eval("Promise.resolve().then(() => console.log('micro')); throw new Error('boom');");
        assert!(result.is_err());
        assert_eq!(interpreter.output(), vec!["micro"]);
    }
}
