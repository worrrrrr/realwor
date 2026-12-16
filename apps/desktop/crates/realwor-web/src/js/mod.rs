//! JavaScript engine for `realwor-web`.
//!
//! Current stages:
//! - lexer: keywords, identifiers, numbers, strings, template literals,
//!   operators and comments
//! - AST: statements and expressions
//! - recursive-descent parser: declarations, control flow (if/while/for/
//!   for...of/for...in/switch/try), functions and arrows, objects, arrays,
//!   template literals and operator precedence
//! - interpreter: lexical environments, closures, `this`, objects/arrays,
//!   `Math`, `JSON`, common array/string methods and DOM bindings
//! - promise: `Promise`/thenable semantics and the microtask machinery
//! - fetch: synchronous HTTP(S) `fetch` on top of the `net` client

pub mod ast;
pub mod fetch;
pub mod interpreter;
pub mod lexer;
pub mod parser;
pub mod promise;

pub use ast::*;
pub use interpreter::{evaluate, EvalError, Interpreter, Value};
pub use lexer::{tokenize, JsError, Keyword, Punctuator, Span, Token, TokenKind};
pub use parser::parse_program;
pub use promise::{PromiseState, PromiseStatus};
