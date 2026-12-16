//! Small deterministic demo of the JavaScript interpreter.
//!
//! Run with:
//!   cargo run --manifest-path apps/desktop/Cargo.toml --example js_eval

use realwor_web::js::Interpreter;

fn main() {
    let mut interpreter = Interpreter::new();
    let result = interpreter
        .eval(
            r#"
function fib(n) {
  if (n < 2) { return n; }
  return fib(n - 1) + fib(n - 2);
}
console.log("fib(10) =", fib(10));
fib(10)
"#,
        )
        .expect("demo script should run");

    for line in interpreter.output() {
        println!("{line}");
    }
    println!("result = {}", result.to_display_string());
}
