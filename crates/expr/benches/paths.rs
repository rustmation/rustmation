use std::{hint::black_box, time::Instant};

use rustmation_expr::{Scope, render};
use serde_json::{Value, json};

fn main() {
    const ITERATIONS: u128 = 1_000_000;
    let item = json!({"user": {"age": 42}});
    let scope = Scope::bare("benchmark", &Value::Null).item(&item, std::slice::from_ref(&item), 0);
    let started = Instant::now();
    for _ in 0..ITERATIONS {
        black_box(render(black_box("{{ $json.user.age }}"), black_box(&scope)).unwrap());
    }
    println!(
        "simple path: {} ns/operation ({ITERATIONS} evaluations)",
        started.elapsed().as_nanos() / ITERATIONS
    );
}
