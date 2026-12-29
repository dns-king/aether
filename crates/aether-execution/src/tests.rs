use super::*;
use aether_core::Config;
use aether_inference::Cancellation;
use serde_json::{Value, json};
fn cfg() -> Config {
    Config::load(None, |_| None, &[], false).unwrap().0
}
fn local(s: &str) -> Execution {
    run(
        TaskRequest {
            input: s,
            structured: s.starts_with('{'),
            deterministic_only: true,
        },
        &cfg(),
        &Cancellation::default(),
        &mut |_, _| panic!("unexpected generation"),
    )
}
#[test]
fn arithmetic() {
    for (input, v) in [
        ("Evaluate 1+2*3", json!(7)),
        ("Calculate -(10-4)/3.", json!(-2)),
        ("Compute 12 times 8 minus 4.", json!(92)),
        ("Calculate 0.1 + 0.2", json!(0.3)),
        ("Calculate 3 / 2", json!(1.5)),
        ("Evaluate 9/3/3", json!(1)),
    ] {
        let r = local(input);
        assert_eq!(r.output, Some(v));
        assert_eq!(r.trace.calls, 0);
        assert_eq!(r.trace.generated_tokens, Some(0));
    }
    for expr in [
        "1/0",
        "9223372036854775807+1",
        "1+",
        "3.4.6",
        "2**4",
        "sqrt(4)",
        "2(4)",
        "3 ^ 3",
        "1; rm",
        "-",
        "1 + 2x",
    ] {
        assert_ne!(local(&format!("Compute {expr}")).status, Status::Completed);
    }
    assert!(arithmetic::Expression::parse(&"-".repeat(200)).is_err());
    assert!(arithmetic::Expression::parse(&"2+".repeat(5000)).is_err());
    assert_eq!(
        local("Compute 3 / 2. Return only the integer.").status,
        Status::Failed
    );
}
#[test]
fn stats() {
    use tools::Summary;
    let a = Summary::compute(&[2., 4., 4., 4., 5., 5., 7., 9.]).unwrap();
    assert_eq!(
        (
            a.mean,
            a.median,
            a.population_variance,
            a.population_std_dev
        ),
        (5., 4.5, 4., 2.)
    );
    assert!((a.sample_variance.unwrap() - 32. / 7.).abs() < 1e-12);
    let s = Summary::compute(&[1.]).unwrap();
    assert!(s.sample_variance.is_none());
    assert_eq!(s.population_variance, 0.);
    let s = Summary::compute(&[1e12 + 1., 1e12 + 2., 1e12 + 3.]).unwrap();
    assert_eq!(s.sample_variance, Some(1.));
    for v in [
        &[][..],
        &[f64::INFINITY],
        &[f64::NAN],
        &[f64::MAX, f64::MAX],
    ] {
        assert!(Summary::compute(v).is_err());
    }
    assert_eq!(local("Find the median of [9,0,1]").output, Some(json!(1.)));
}
#[test]
fn fields() {
    assert_eq!(
        local("Asset ID: PX-900. Floor: B4. Return only the asset ID.").output,
        Some(json!("PX-900"))
    );
    assert_eq!(
        local(
            "Station 3: A, day.\nStation 31: BC-9, night.\nReturn the dispatch code for station 31."
        )
        .output,
        Some(json!("BC-9"))
    );
    assert_eq!(
        local(r#"Select code,flag from {"code":"001","flag":false,"n":4}"#).output,
        Some(json!({"code":"001","flag":false}))
    );
    assert_eq!(local(r#"{"task":{"op":"table","rows":[{"id":1,"ready":false},{"id":10,"ready":true}],"key_field":"id","key":1,"value_field":"ready"},"contract":"boolean"}"#).output,Some(Value::Bool(false)));
    for s in [
        r#"{"task":{"op":"lookup","key":"a","entries":{"a":1,"a":2}}}"#,
        r#"{"task":{"op":"construct","fields":{"x":1}},"contract":"integer"}"#,
        r#"{"task":{"op":"construct","fields":{"x":[]}}}"#,
        r#"{"task":{"op":"table","rows":[{"id":1,"ready":false},{"id":1,"ready":true}],"key_field":"id","key":1,"value_field":"ready"}}"#,
        r#"Lookup a from {"aa":"value"}"#,
        "Badge: A. Badge: B. Return only the badge.",
        "{bad json",
        "Owner: Ben. Return only the pass.",
    ] {
        assert_eq!(local(s).status, Status::Rejected, "{s}");
    }
}
#[test]
fn boundaries() {
    let mut c = cfg();
    for s in [
        "Explain why 37 times 6 plus 5 equals 227.",
        "Write a Rust program that calculates the mean of five numbers.",
        "What is the temperature of the city named Reading?",
        "Compose a poem about 3 + 4",
    ] {
        let q = TaskRequest::text(s);
        let a = route(q, &c);
        assert_eq!(a.policy, Policy::Direct);
        assert_eq!(json!(a), json!(route(q, &c)));
        assert_eq!(local(s).status, Status::Rejected);
    }
    assert_eq!(
        route(TaskRequest::text("Calculate the mean of them"), &c).policy,
        Policy::Clarify
    );
    assert_eq!(
        route(
            TaskRequest::text(r#"{"fixture_id":"hidden","expected":3}"#),
            &c
        )
        .policy,
        Policy::Direct
    );
    let q = TaskRequest::text("Compute 123 + 9 and explain it");
    let r = run(q, &c, &Cancellation::default(), &mut |p, _| {
        assert!(p.contains("132"));
        anyhow::bail!("unavailable")
    });
    assert_eq!(r.status, Status::Partial);
    assert_eq!(r.output.unwrap()["result"], 132);
    assert_eq!(r.trace.calls, 0);
    assert!(!json!(r.trace).to_string().contains(q.input));
    let stop = Cancellation::default();
    stop.cancel();
    assert_eq!(
        run(q, &c, &stop, &mut |_, _| unreachable!()).status,
        Status::Cancelled
    );
    c.execution.session_tokens = Some(1);
    assert_eq!(
        run(q, &c, &Cancellation::default(), &mut |_, _| unreachable!()).status,
        Status::Rejected
    );
    c.execution.session_tokens = None;
    c.graph.max_intermediate_bytes = 1;
    assert_eq!(
        run(q, &c, &Cancellation::default(), &mut |_, _| unreachable!()).status,
        Status::Rejected
    );
    c.graph.max_input_bytes = 1;
    assert_eq!(route(q, &c).policy, Policy::Rejected);
}

#[test]
fn key_value_and_json_extraction_are_distinct() {
    assert_eq!(
        local("Extract pairs from rack=N4;item=007").output,
        Some(json!({"rack":"N4","item":"007"}))
    );
    assert_eq!(
        local(r#"Extract pairs from {"pairs":7}"#).output,
        Some(json!(7))
    );
    assert_eq!(
        local("Extract pairs from rack=1;rack=2").status,
        Status::Rejected
    );
}

#[test]
fn variance_with_large_offset_is_order_independent() {
    let a = 1e16;
    for input in [[a, a + 2.], [a + 2., a]] {
        let s = tools::Summary::compute(&input).unwrap();
        assert_eq!(s.population_variance, 1.);
        assert_eq!(s.sample_variance, Some(2.));
        assert_eq!(s.population_std_dev, 1.);
    }
}
#[test]
fn structured_integer_range_is_exact() {
    for v in ["18446744073709551617", "-9223372036854775809"] {
        let obj = format!(r#"{{"key":{v}}}"#);
        for op in [
            "Lookup key from",
            "Construct JSON",
            "Extract key from",
            "Select key from",
        ] {
            assert_eq!(local(&format!("{op} {obj}")).status, Status::Rejected);
        }
        assert_eq!(
            local(&format!(
                r#"{{"task":{{"op":"construct","fields":{obj}}}}}"#
            ))
            .status,
            Status::Rejected
        );
    }
    assert_eq!(local(r#"Construct JSON {"id":18446744073709551615,"min":-9223372036854775808,"text":"\"18446744073709551617","decimal":1.5e-2}"#).output,Some(json!({"id":u64::MAX,"min":i64::MIN,"text":"\"18446744073709551617","decimal":0.015})));
}
#[test]
fn arithmetic_guard_counts_pending_operators() {
    let expr = "1+".repeat(1023) + "1";
    assert_eq!(arithmetic::Expression::parse(&expr).unwrap().cost(), 2047);
    assert!(arithmetic::Expression::parse(&(expr + "+1")).is_err());
}

#[test]
fn restricted_product_and_mean_phrases() {
    for (prompt, answer) in [
        ("Find the product of -11 and 2.5", json!(-27.5)),
        ("WHAT is product of  13 AND -6?", json!(-78)),
        (
            "Calculate the product of 7 and 2. Return only the integer.",
            json!(14),
        ),
        ("Compute arithmetic mean of [-3, 2, 7]", json!(2.0)),
        ("Find the arithmetic mean of [1, 4]", json!(2.5)),
    ] {
        assert_eq!(local(prompt).output, Some(answer));
    }
    for s in [
        "What is the product of 1 and 2 and 3?",
        "Find product of 1 and 2+3",
        "Explain the product of 12 and 3",
        "What is the product of steel and carbon?",
        "Find the product of 2 and 3 kg",
    ] {
        assert_ne!(
            route(TaskRequest::text(s), &cfg()).policy,
            Policy::Deterministic
        );
    }
    for s in [
        "Compute product of 6 and 5 and explain it",
        "Find the arithmetic mean of [1,2] and explain it",
    ] {
        assert_eq!(route(TaskRequest::text(s), &cfg()).policy, Policy::Hybrid);
    }
}
#[test]
fn instruction_first_preserves_identifier_and_rejects_conflicts() {
    for s in [
        "Return the batch ID only. Floor: 9; Batch ID: mP-07.",
        "RETURN ONLY THE batch id.\nBatch ID: mP-07.",
    ] {
        assert_eq!(local(s).output, Some(json!("mP-07")));
    }
    for s in [
        "Return the badge only. Badge: A. Badge: B.",
        "Return only the badge. Badge ID: A.",
        "Return the badge only. Badge: A. Explain it.",
    ] {
        assert_eq!(local(s).status, Status::Rejected);
    }
}
#[test]
fn clarify_only_bare_choice_questions() {
    for s in [
        "Which one should we pick?",
        "What can I select?",
        "Which do I choose?",
    ] {
        let d = route(TaskRequest::text(s), &cfg());
        assert_eq!(d.policy, Policy::Clarify);
        assert_eq!(d.expected_calls, 0);
    }
    for s in [
        "What should I choose for a trip: rail or bus?",
        "Which tool should we pick for drawing?",
    ] {
        assert_eq!(route(TaskRequest::text(s), &cfg()).policy, Policy::Direct);
    }
}
#[test]
fn plain_scalar_display_preserves_precision_and_typed_json() {
    let v = local("Calculate the mean of [7, 11, 15]").output.unwrap();
    assert_eq!(display(&v), "11");
    assert_eq!(v.to_string(), "11.0");
    assert_eq!(display(&json!(-4.0)), "-4");
    assert_eq!(display(&json!(0.125)), "0.125");
    assert_eq!(display(&json!("009.0")), "009.0");
    assert_eq!(display(&json!({"a":3.0})), r#"{"a":3.0}"#);
    assert_eq!(display(&json!(u64::MAX)), u64::MAX.to_string());
}
