#![no_main]

use libfuzzer_sys::fuzz_target;
use rustmation_expr::{Scope, evaluate, render};
use serde_json::Value;

fuzz_target!(|text: &str| {
    let scope = Scope::bare("fuzz", &Value::Null);
    let _ = evaluate(text, &scope);
    let _ = render(text, &scope);
});
