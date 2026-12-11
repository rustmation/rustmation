use serde_json::{Value, json};

use super::{MAX_DEPTH, MAX_ENTRIES, MAX_TEXT_BYTES, css, html, xml, yaml};
use crate::{
    BuiltinOptions, MAIN, NodeError, NodeResult, Registry,
    builtin::test_support::{ctx, port},
};

#[test]
fn json_preserves_values_and_rejects_trailing_data() {
    let parse = super::json::parse;
    for (input, value) in [
        ("{\"a\":1,\"a\":2}", json!({"a": 2})),
        (r#"[1,true,"text",null]"#, json!([1, true, "text", null])),
        ("null", Value::Null),
        ("18446744073709551615", json!(u64::MAX)),
        ("1.5", json!(1.5)),
    ] {
        assert_eq!(parse(input).unwrap(), value);
    }
    assert!(parse("").is_err());
    assert!(parse("null true").is_err());
    assert!(parse("{\"private\": }").unwrap_err().contains("line 1"));
}

#[test]
fn yaml_uses_the_core_schema_and_rejects_unrepresentable_documents() {
    let parsed = yaml::parse(
        r#"
plain: yes
octal: 0o12
hex: 0xff
null_value: ~
true_value: TRUE
quoted: 'true'
typed: !!str 123
forced_string: ! 123
tagged_sequence: ! [a]
float: -.25e2
date: 2026-12-10
items: &items [a, b]
'<<': regular
"#,
    )
    .unwrap();
    assert_eq!(
        parsed,
        json!({
            "plain": "yes", "octal": 10, "hex": 255, "null_value": null, "true_value": true,
            "quoted": "true", "typed": "123", "forced_string": "123", "tagged_sequence": ["a"],
            "float": -25.0, "date": "2026-12-10",
            "items": ["a", "b"], "<<": "regular",
        })
    );
    assert_eq!(yaml::parse("# empty\n").unwrap(), Value::Null);
    for invalid in [
        "a: 1\na: 2",
        "true: value",
        "alias: &a 1\ncopy: *a",
        "a: !private secret",
        "value: .inf",
        "value: .NaN",
        "---\na\n---\nb",
    ] {
        assert!(yaml::parse(invalid).is_err(), "{invalid}");
    }
    let error = yaml::parse("PRIVATE: one\nPRIVATE: two").unwrap_err();
    assert!(error.contains("line 2"), "{error}");
    assert!(!error.contains("PRIVATE"));
}

#[test]
fn xml_keeps_namespaces_and_mixed_content() {
    let parsed = xml::parse_tree(r#"<?xml version="1.0" encoding="UTF-8"?>
<r xmlns="urn:root" xmlns:p="urn:prefix" p:id="x" id="y">a &amp; &#x62;<p:child/> tail<![CDATA[<content>]]></r>"#).unwrap();
    assert_eq!(
        parsed,
        json!({
            "type":"element", "name":"r", "namespace":"urn:root",
            "attributes": [
                {"name":"id", "namespace":"urn:prefix", "value":"x"},
                {"name":"id", "namespace":null, "value":"y"}
            ],
            "children":[
                {"type":"text", "value":"a & b"},
                {"type":"element", "name":"child", "namespace":"urn:prefix", "attributes":[], "children":[]},
                {"type":"text", "value":" tail<content>"}
            ]
        })
    );
    for invalid in [
        "<r/><s/>",
        "<r><s></r>",
        "<p:r/>",
        "<r>&unknown;</r>",
        "<!DOCTYPE r><r/>",
        "<?xml version=\"1.0\" encoding=\"latin1\"?><r/>",
        "<?xml version=\"1.1\"?><r/>",
    ] {
        assert!(xml::parse_tree(invalid).is_err(), "{invalid}");
        assert!(xml::parse_values(invalid).is_err(), "{invalid}");
    }
    assert!(xml::parse_values("<?xml\tversion=\"1.0\"?><r/>").is_ok());
}

#[test]
fn xml_values_group_by_namespace_and_preserve_decoded_text() {
    let parsed = xml::parse_values(
        r#"<r xmlns="urn:root" xmlns:a="urn:a" xmlns:b="urn:b" xmlns:c="urn:a"
              id="001" a:id="002">start &amp; <a:x>true</a:x><b:x/><c:x><![CDATA[ <raw> ]]></c:x> end&#33;</r>"#,
    )
    .unwrap();
    assert_eq!(
        parsed,
        json!({
            "{urn:root}r": {
                "@attributes": {"id": "001", "{urn:a}id": "002"},
                "{urn:a}x": ["true", " <raw> "],
                "{urn:b}x": "",
                "#text": "start &  end!"
            }
        })
    );
}

#[test]
fn repeated_xml_namespaces_are_bounded_during_conversion() {
    let text = format!(
        "<r xmlns=\"urn:{}\">{}</r>",
        "x".repeat(65_536),
        "<a/>".repeat(256)
    );
    assert!(text.len() < MAX_TEXT_BYTES);
    for parse in [xml::parse_values as super::ParseFn, xml::parse_tree] {
        assert!(
            parse(&text)
                .unwrap_err()
                .contains("expanded markup text exceeds 16 MiB")
        );
    }
}

#[test]
fn html_recovers_and_keeps_templates_foreign_content_and_scripts() {
    let parsed = html::parse(
        "<title>Hi</title><p>A &amp; B<p>next<script>doSomething()</script>\
         <template><i>inert</i></template><svg><a xlink:href='/url'/></svg>",
    )
    .unwrap();
    let doc = &parsed["children"][0];
    assert_eq!(doc["name"], "html");
    assert_eq!(doc["namespace"], "http://www.w3.org/1999/xhtml");
    assert_eq!(doc["children"][0]["children"][0]["name"], "title");
    let body = &doc["children"][1]["children"];
    assert_eq!(body[0]["children"][0]["value"], "A & B");
    let p = &body[1]["children"];
    assert_eq!(p[1]["children"][0]["value"], "doSomething()");
    assert_eq!(p[2]["children"][0]["name"], "i");
    assert_eq!(p[3]["namespace"], "http://www.w3.org/2000/svg");
    assert_eq!(
        p[3]["children"][0]["attributes"][0]["namespace"],
        "http://www.w3.org/1999/xlink"
    );

    let fostered = html::parse("<table>before<tr><td>x</td></tr></table>").unwrap();
    let body = &fostered["children"][0]["children"][1]["children"];
    assert_eq!(body[0]["value"], "before");
    assert_eq!(body[1]["name"], "table");
}

#[test]
fn css_preserves_order_and_nested_rules() {
    let parsed = css::parse(
        r#"
@import url("a.css");
@media (width > 30em) {
  .card {
    --tone: { dark };
    color: red;
    color: var(--tone) !IMPORTANT;
    a:hover { color: lime }
    @supports (display: grid) { display: grid }
  }
}
@vendor-example foo { syntax: { opaque }; }
@font-face { font-family: sample; src: url(sample.woff2) }
"#,
    )
    .unwrap();
    let rules = &parsed["rules"];
    assert!(rules[0]["block"].is_null());
    let entries = &rules[1]["block"][0]["entries"];
    assert_eq!(entries[0]["value"], "{ dark }");
    assert_eq!(entries[1]["value"], "red");
    assert_eq!(
        entries[2],
        json!({
            "type":"declaration", "name":"color", "value":"var(--tone)", "important":true
        })
    );
    assert_eq!(entries[3]["selector"], "a:hover");
    assert_eq!(entries[4]["block"][0]["name"], "display");
    assert_eq!(rules[2]["block"], " syntax: { opaque }; ");
    assert_eq!(rules[3]["block"][1]["value"], "url(sample.woff2)");
    assert_eq!(css::parse(" /* comment */ ").unwrap(), json!({"rules":[]}));
    for invalid in [
        "a {color: red",
        "a {color: (red}",
        "a {broken}",
        "a {color: red}}",
        "/*/",
        "a {x: 'open",
        "a {x:url(foo\\)}",
    ] {
        assert!(css::parse(invalid).is_err(), "{invalid}");
    }
}

#[test]
fn document_limits_are_checked_during_parsing() {
    for (open, close, parse) in [
        (
            "[",
            "]",
            super::json::parse as fn(&str) -> super::ParseResult,
        ),
        ("[", "]", yaml::parse),
        ("<a>", "</a>", xml::parse_values),
        ("a {", "}", css::parse),
    ] {
        let source = format!(
            "{}{}",
            open.repeat(MAX_DEPTH + 1),
            close.repeat(MAX_DEPTH + 1)
        );
        let error = parse(&source).unwrap_err();
        assert!(error.contains(super::DEPTH_ERROR), "{error}");
    }
    let source = format!(
        "{}{}",
        "<div>".repeat(MAX_DEPTH),
        "</div>".repeat(MAX_DEPTH)
    );
    assert!(
        html::parse(&source)
            .unwrap_err()
            .contains(super::DEPTH_ERROR)
    );
    for (source, parse) in [
        (
            format!("[{}0]", "0,".repeat(MAX_ENTRIES - 1)),
            super::json::parse as fn(&str) -> super::ParseResult,
        ),
        (format!("[{}0]", "0,".repeat(MAX_ENTRIES - 1)), yaml::parse),
        (
            format!("<r>{}</r>", "<e/>".repeat(MAX_ENTRIES)),
            xml::parse_values,
        ),
        ("<img>".repeat(MAX_ENTRIES), html::parse),
        ("a{}".repeat(MAX_ENTRIES + 1), css::parse),
    ] {
        let error = parse(&source).unwrap_err();
        assert!(error.contains(super::ENTRY_ERROR), "{error}");
    }
}

#[tokio::test]
async fn registered_parsers_use_item_expressions_and_keep_item_errors_separate() {
    let registry = Registry::with_builtins(&BuiltinOptions::default());
    for (kind, document) in [
        ("core.parseJson", "\u{feff}[1,2]"),
        ("core.parseYaml", "number: 1"),
        ("core.parseXml", "<a/>"),
        ("core.parseHtml", "<p>text"),
        ("core.parseCss", "a { color: red }"),
    ] {
        let node = registry.get(kind).unwrap();
        let descriptor = node.descriptor();
        assert_eq!(descriptor.category, "Data");
        assert_eq!(descriptor.config_schema["fields"][0]["expression"], true);
        let config = json!({"text":"{{ $json.body }}"});
        let failed = json!({"body": {"already": "parsed"}});
        let mut context = ctx(
            &config,
            vec![
                json!({"body": document}),
                failed.clone(),
                json!({"body": document}),
            ],
        );
        context.collect_item_errors = true;
        let NodeResult::OutputWithErrors { output, errors } = node.execute(context).await.unwrap()
        else {
            panic!("expected successful output and an item error");
        };
        assert_eq!(output[MAIN].len(), 2);
        assert!(output[MAIN][0].get("parsed").is_some());
        assert_eq!(output[MAIN][0], output[MAIN][1]);
        assert_eq!(errors[0].item, failed);
        assert!(errors[0].error.contains("item 1"));
    }
}

#[tokio::test]
async fn registered_xml_parser_defaults_to_mappable_values_and_can_return_the_dom() {
    let registry = Registry::with_builtins(&BuiltinOptions::default());
    let xml = registry.get("core.parseXml").unwrap();
    let field = &xml.descriptor().config_schema["fields"][1];
    assert_eq!(field["name"], "outputFormat");
    assert_eq!(field["default"], "values");
    assert_eq!(field["options"][1]["value"], "tree");

    let body = r#"<order id="042">
      <item><name>Pen</name><quantity>2</quantity></item>
      <item><name>Paper</name><quantity>5</quantity></item>
      <total currency="EUR">12.00</total>
      <notes/>
    </order>"#;
    let config = json!({"text":"{{ $json.body }}"});
    let output = xml
        .execute(ctx(&config, vec![json!({"body": body})]))
        .await
        .unwrap();
    let items = port(output, MAIN);
    assert_eq!(
        items,
        vec![json!({"parsed": {"order": {
            "@attributes": {"id": "042"},
            "item": [{"name": "Pen", "quantity": "2"}, {"name": "Paper", "quantity": "5"}],
            "total": {"@attributes": {"currency": "EUR"}, "#text": "12.00"},
            "notes": ""
        }}})]
    );

    let split = registry.get("core.splitOut").unwrap();
    let output = split
        .execute(ctx(
            &json!({"field": "parsed.order.item", "outputField": "item"}),
            items,
        ))
        .await
        .unwrap();
    assert_eq!(
        port(output, MAIN),
        vec![
            json!({"item": {"name": "Pen", "quantity": "2"}}),
            json!({"item": {"name": "Paper", "quantity": "5"}}),
        ]
    );

    for (format, expected) in [
        ("values", json!({"a": "2"})),
        (
            "tree",
            json!({"type": "element", "name": "a", "namespace": null, "attributes": [],
                   "children": [{"type": "text", "value": "2"}]}),
        ),
    ] {
        let config = json!({"text": "<a>2</a>", "outputFormat": format});
        let output = xml.execute(ctx(&config, vec![json!({})])).await.unwrap();
        assert_eq!(port(output, MAIN), vec![json!({"parsed": expected})]);
    }

    let invalid = json!({"text": "<a/>", "outputFormat": "other"});
    assert!(xml.check_config(&invalid).is_err());
    let error = xml
        .execute(ctx(&invalid, vec![json!({})]))
        .await
        .unwrap_err();
    assert!(matches!(error, NodeError::Config(_)));
}

#[tokio::test]
async fn parser_results_feed_split_out_and_apply_byte_limits() {
    let registry = Registry::with_builtins(&BuiltinOptions::default());
    let node = registry.get("core.parseJson").unwrap();
    let config = json!({"text":"{{ $json.body }}"});
    let output = node
        .execute(ctx(
            &config,
            vec![json!({"body":"[{\"id\":1},{\"id\":2}]"})],
        ))
        .await
        .unwrap();
    let split = registry.get("core.splitOut").unwrap();
    let split = split
        .execute(ctx(&json!({"field":"parsed"}), port(output, MAIN)))
        .await
        .unwrap();
    assert_eq!(
        port(split, MAIN),
        vec![json!({"parsed":{"id":1}}), json!({"parsed":{"id":2}})]
    );

    let over = " ".repeat(MAX_TEXT_BYTES + 1);
    let error = node
        .execute(ctx(&config, vec![json!({"body":over})]))
        .await
        .unwrap_err();
    assert!(matches!(error, NodeError::Execution(message) if message.contains("1 MiB")));

    let at_limit = format!("\"{}\"", "x".repeat(MAX_TEXT_BYTES - 2));
    let error = node
        .execute(ctx(&config, vec![json!({"body":at_limit}); 16]))
        .await
        .unwrap_err();
    assert!(matches!(error, NodeError::Execution(message) if message.contains("16 MiB")));
}
