use std::{hint::black_box, time::Instant};

use serde_json::{Value, json};
use wormation_expr::{Scope, check_syntax, evaluate, render};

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

    let item = json!({"lines": (0..64).map(|i| json!({"active": i % 2 == 0, "price": i, "qty": 2})).collect::<Vec<_>>()});
    let scope = Scope::bare("benchmark", &Value::Null).item(&item, std::slice::from_ref(&item), 0);
    for (name, expression) in [
        (
            "legacy filter/map/sum",
            "sum(map(filter($json.lines, 'active', true), 'price'))",
        ),
        (
            "equivalent filterBy/mapBy/sum",
            "sum(mapBy(filterBy($json.lines, $value.active), $value.price))",
        ),
        (
            "filterBy/mapBy/sum with arithmetic",
            "sum(mapBy(filterBy($json.lines, $value.active), $value.price * $value.qty))",
        ),
    ] {
        const SAMPLES: u128 = 10_000;
        let started = Instant::now();
        for _ in 0..SAMPLES {
            black_box(check_syntax(black_box(expression))).unwrap();
        }
        let parse = started.elapsed().as_nanos() / SAMPLES;
        let started = Instant::now();
        for _ in 0..SAMPLES {
            black_box(evaluate(black_box(expression), black_box(&scope)).unwrap());
        }
        let total = started.elapsed().as_nanos() / SAMPLES;
        println!(
            "{name}: {total} ns/operation ({parse} ns parse only, ~{} ns evaluate)",
            total.saturating_sub(parse)
        );
    }
}
