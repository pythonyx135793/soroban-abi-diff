mod common;

use assert_cmd::Command;
use common::*;
use predicates::prelude::*;
use serde_json::Value;
use soroban_abi_diff::diff::{Severity, diff};
use soroban_abi_diff::spec::{SpecError, parse};
use stellar_xdr::{ScSpecEventDataFormat, ScSpecTypeDef};

fn run(old: &[u8], new: &[u8], args: &[&str]) -> (i32, String, String) {
    let (o, n) = (TempFile::new(old), TempFile::new(new));
    let out = Command::cargo_bin("soroban-abi-diff")
        .unwrap()
        .args([o.path(), n.path()])
        .args(args)
        .output()
        .unwrap();
    (
        out.status.code().unwrap(),
        String::from_utf8(out.stdout).unwrap(),
        String::from_utf8(out.stderr).unwrap(),
    )
}

/// Diffs through the real WASM + XDR parsers and returns `(kind, severity)` pairs.
fn kinds(old: &[u8], new: &[u8]) -> Vec<(&'static str, Severity)> {
    diff(&parse(old).unwrap(), &parse(new).unwrap())
        .changes
        .iter()
        .map(|c| (c.kind, c.severity))
        .collect()
}

use Severity::{Breaking, Compatible};

fn text(old: &[u8], new: &[u8]) -> String {
    run(old, new, &[]).1
}
use ScSpecTypeDef::{Address, I128, U32, U64};

fn base() -> Vec<Func> {
    vec![
        func("transfer", vec![("from", Address), ("amount", I128)], None),
        func("balance", vec![("id", Address)], Some(I128)),
    ]
}

#[test]
fn parses_every_entry_kind() {
    let spec = parse(&wasm(&[
        func("f", vec![], None).entry(),
        structure("S", "", &[("a", U32)]),
        union("U", &[("A", None)]),
        enumeration("E", &[("A", 0)]),
        error_enum("Err", &[("A", 1)]),
        event("Ev", &["ev"], &[], ScSpecEventDataFormat::Map),
    ]))
    .unwrap();
    assert_eq!(spec.functions.len(), 1);
    assert_eq!(spec.structs.len(), 1);
    assert_eq!(spec.unions.len(), 1);
    assert_eq!(spec.enums.len(), 1);
    assert_eq!(spec.errors.len(), 1);
    assert_eq!(spec.events.len(), 1);
}

#[test]
fn reads_spec_split_across_two_sections() {
    let mut m = b"\0asm\x01\0\0\0".to_vec();
    m.extend(custom_section(
        "contractspecv0",
        &spec_bytes(&[func("a", vec![], None).entry()]),
    ));
    m.extend(custom_section(
        "contractspecv0",
        &spec_bytes(&[func("b", vec![], None).entry()]),
    ));
    assert_eq!(parse(&m).unwrap().functions.len(), 2);
}

#[test]
fn identical_contracts_have_no_changes() {
    let w = funcs(&base());
    let (code, out, err) = run(&w, &w, &[]);
    assert_eq!(code, 0);
    assert!(out.ends_with("\nno ABI changes\n"), "{out}");
    assert!(err.is_empty());
    assert_eq!(run(&w, &w, &["--fail-on-breaking"]).0, 0);
}

// Functions

#[test]
fn removed_function_is_breaking() {
    let old = funcs(&base());
    let new = funcs(&base()[1..]);
    assert_eq!(kinds(&old, &new), [("function_removed", Breaking)]);
    assert!(
        text(&old, &new).contains("function transfer(from: Address, amount: i128) -> () removed")
    );
}

#[test]
fn added_function_is_compatible() {
    let old = funcs(&base()[1..]);
    let new = funcs(&base());
    assert_eq!(kinds(&old, &new), [("function_added", Compatible)]);
}

#[test]
fn changed_arity_is_breaking() {
    let old = funcs(&base());
    let mut b = base();
    b[0].inputs.push(("memo", U32));
    let new = funcs(&b);
    assert_eq!(kinds(&old, &new), [("function_arity_changed", Breaking)]);
}

#[test]
fn changed_param_type_is_breaking() {
    let old = funcs(&base());
    let mut b = base();
    b[0].inputs[1].1 = U64;
    assert_eq!(
        kinds(&old, &funcs(&b)),
        [("function_param_type_changed", Breaking)]
    );
}

#[test]
fn changed_return_type_is_breaking() {
    let old = funcs(&base());
    let mut b = base();
    b[1].output = Some(U64);
    assert_eq!(
        kinds(&old, &funcs(&b)),
        [("function_return_changed", Breaking)]
    );
    b[1].output = None;
    assert_eq!(
        kinds(&old, &funcs(&b)),
        [("function_return_changed", Breaking)]
    );
}

#[test]
fn nested_types_are_compared() {
    let old = funcs(&[func("f", vec![("x", vec_of(udt("Token")))], None)]);
    let new = funcs(&[func("f", vec![("x", vec_of(udt("Asset")))], None)]);
    assert_eq!(
        kinds(&old, &new),
        [("function_param_type_changed", Breaking)]
    );
    assert!(text(&old, &new).contains("from Vec<Token> to Vec<Asset>"));
}

#[test]
fn renamed_param_is_compatible() {
    let old = funcs(&base());
    let mut b = base();
    b[0].inputs[1].0 = "value";
    assert_eq!(
        kinds(&old, &funcs(&b)),
        [("function_param_renamed", Compatible)]
    );
}

// Structs

#[test]
fn struct_added_and_removed() {
    let none = wasm(&[]);
    let s = wasm(&[structure("Config", "", &[("admin", Address)])]);
    assert_eq!(kinds(&none, &s), [("struct_added", Compatible)]);
    assert_eq!(kinds(&s, &none), [("struct_removed", Breaking)]);
}

#[test]
fn struct_field_changes_are_breaking() {
    let old = wasm(&[structure(
        "Config",
        "",
        &[("admin", Address), ("fee", U32), ("gone", U32)],
    )]);
    let new = wasm(&[structure(
        "Config",
        "",
        &[("fee", U64), ("admin", Address), ("extra", U32)],
    )]);
    let k = kinds(&old, &new);
    assert!(k.contains(&("struct_field_removed", Breaking)), "{k:?}");
    assert!(k.contains(&("struct_field_added", Breaking)), "{k:?}");
    assert!(
        k.contains(&("struct_field_type_changed", Breaking)),
        "{k:?}"
    );
    assert!(
        k.contains(&("struct_field_order_changed", Breaking)),
        "{k:?}"
    );
    assert_eq!(k.len(), 4);
}

#[test]
fn tuple_struct_fields_compared_by_position() {
    let old = wasm(&[structure("Pair", "", &[("0", U32), ("1", Address)])]);
    let new = wasm(&[structure("Pair", "", &[("0", Address), ("1", U32)])]);
    assert_eq!(
        kinds(&old, &new),
        [
            ("struct_field_type_changed", Breaking),
            ("struct_field_type_changed", Breaking)
        ]
    );
    let longer = wasm(&[structure(
        "Pair",
        "",
        &[("0", U32), ("1", Address), ("2", U32)],
    )]);
    assert_eq!(
        kinds(&old, &longer),
        [("struct_field_count_changed", Breaking)]
    );
}

// Unions

#[test]
fn union_changes() {
    let none = wasm(&[]);
    let old = wasm(&[union(
        "Action",
        &[
            ("Mint", Some(vec![Address, I128])),
            ("Burn", Some(vec![I128])),
            ("Pause", None),
        ],
    )]);
    let new = wasm(&[union(
        "Action",
        &[
            ("Mint", Some(vec![Address, U32])),
            ("Pause", Some(vec![])),
            ("Freeze", None),
        ],
    )]);
    assert_eq!(kinds(&none, &old), [("union_added", Compatible)]);
    assert_eq!(kinds(&old, &none), [("union_removed", Breaking)]);
    let k = kinds(&old, &new);
    assert!(k.contains(&("union_case_removed", Breaking)), "{k:?}");
    assert!(k.contains(&("union_case_added", Compatible)), "{k:?}");
    assert_eq!(
        k.iter().filter(|c| c.0 == "union_case_changed").count(),
        2,
        "{k:?}"
    );
    assert!(
        text(&old, &new)
            .contains("case changed from `Mint(Address, i128)` to `Mint(Address, u32)`")
    );
}

// Enums and error enums

#[test]
fn enum_changes() {
    let none = wasm(&[]);
    let old = wasm(&[enumeration("Status", &[("Active", 0), ("Paused", 1)])]);
    let new = wasm(&[enumeration(
        "Status",
        &[("Active", 0), ("Paused", 2), ("Closed", 3)],
    )]);
    assert_eq!(kinds(&none, &old), [("enum_added", Compatible)]);
    assert_eq!(kinds(&old, &none), [("enum_removed", Breaking)]);
    assert_eq!(
        kinds(&old, &new),
        [
            ("enum_case_added", Compatible),
            ("enum_value_changed", Breaking)
        ]
    );
    assert_eq!(
        kinds(&new, &old),
        [
            ("enum_case_removed", Breaking),
            ("enum_value_changed", Breaking)
        ]
    );
}

#[test]
fn error_enum_changes() {
    let none = wasm(&[]);
    let old = wasm(&[error_enum("Error", &[("Unauthorized", 1), ("NoFunds", 2)])]);
    let new = wasm(&[error_enum(
        "Error",
        &[("Unauthorized", 1), ("NoFunds", 3), ("Paused", 4)],
    )]);
    assert_eq!(kinds(&none, &old), [("error_enum_added", Compatible)]);
    assert_eq!(kinds(&old, &none), [("error_enum_removed", Breaking)]);
    assert_eq!(
        kinds(&old, &new),
        [
            ("error_enum_case_added", Compatible),
            ("error_enum_value_changed", Breaking)
        ]
    );
    assert_eq!(
        kinds(&new, &old),
        [
            ("error_enum_case_removed", Breaking),
            ("error_enum_value_changed", Breaking)
        ]
    );
}

// Events

#[test]
fn event_changes() {
    let none = wasm(&[]);
    let old = wasm(&[event(
        "Transfer",
        &["transfer"],
        &[("from", Address, true), ("amount", I128, false)],
        ScSpecEventDataFormat::SingleValue,
    )]);
    let new = wasm(&[event(
        "Transfer",
        &["transfer", "v2"],
        &[("from", Address, false), ("amount", U64, false)],
        ScSpecEventDataFormat::Map,
    )]);
    assert_eq!(kinds(&none, &old), [("event_added", Compatible)]);
    assert_eq!(kinds(&old, &none), [("event_removed", Breaking)]);
    let k = kinds(&old, &new);
    for kind in [
        "event_prefix_topics_changed",
        "event_data_format_changed",
        "event_param_location_changed",
        "event_param_type_changed",
    ] {
        assert!(k.contains(&(kind, Breaking)), "{kind} missing in {k:?}");
    }
    let renamed = wasm(&[event(
        "Transfer",
        &["transfer"],
        &[("sender", Address, true), ("amount", I128, false)],
        ScSpecEventDataFormat::SingleValue,
    )]);
    assert_eq!(kinds(&old, &renamed), [("event_param_renamed", Compatible)]);
    let shorter = wasm(&[event(
        "Transfer",
        &["transfer"],
        &[("from", Address, true)],
        ScSpecEventDataFormat::SingleValue,
    )]);
    assert_eq!(
        kinds(&old, &shorter),
        [("event_param_count_changed", Breaking)]
    );
}

// Docs

#[test]
fn doc_changes_only_with_include_docs() {
    let old = funcs(&[func("f", vec![], None).doc("old")]);
    let new = funcs(&[func("f", vec![], None).doc("new")]);
    assert!(run(&old, &new, &[]).1.ends_with("no ABI changes\n"));
    let (_, out, _) = run(&old, &new, &["--include-docs"]);
    assert!(out.contains("Docs:\n  - function `f` doc changed"), "{out}");
    assert!(out.contains("0 breaking changes, 0 compatible changes, 1 doc change"));
    assert_eq!(
        run(&old, &new, &["--include-docs", "--fail-on-breaking"]).0,
        0
    );
}

#[test]
fn struct_doc_changes_detected() {
    let old = wasm(&[structure("S", "before", &[("a", U32)])]);
    let new = wasm(&[structure("S", "after", &[("a", U32)])]);
    assert_eq!(kinds(&old, &new), [("doc_changed", Severity::Doc)]);
}

// Output formats

#[test]
fn json_output() {
    let old = funcs(&base());
    let mut b = base();
    b.remove(0);
    b.push(func("pause", vec![], None));
    let (_, out, _) = run(&old, &funcs(&b), &["--format", "json"]);
    let v: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["summary"]["breaking"], 1);
    assert_eq!(v["summary"]["compatible"], 1);
    assert!(v["summary"].get("doc").is_none());
    assert_eq!(v["changes"][0]["kind"], "function_removed");
    assert_eq!(v["changes"][0]["severity"], "breaking");
    assert_eq!(v["changes"][0]["item"], "transfer");
    assert_eq!(v["changes"][1]["kind"], "function_added");
}

#[test]
fn markdown_output() {
    let old = funcs(&base());
    let new = funcs(&base()[1..]);
    let (_, out, _) = run(&old, &new, &["--format", "markdown"]);
    assert!(out.starts_with("## ABI diff: `"), "{out}");
    assert!(out.contains("1 breaking change, 0 compatible changes"));
    assert!(out.contains("### Breaking\n\n- function transfer(from: Address, amount: i128) -> () removed (`function_removed`)"));

    let w = funcs(&base());
    assert!(
        run(&w, &w, &["--format", "markdown"])
            .1
            .ends_with("No ABI changes.\n")
    );
}

#[test]
fn text_summary_counts() {
    let old = funcs(&base());
    let mut b = base();
    b.remove(0);
    b.push(func("pause", vec![], None));
    let out = run(&old, &funcs(&b), &[]).1;
    assert!(out.contains("\nBreaking:\n"), "{out}");
    assert!(out.contains("\nCompatible:\n"), "{out}");
    assert!(
        out.ends_with("1 breaking change, 1 compatible change\n"),
        "{out}"
    );
}

// Exit codes

#[test]
fn fail_on_breaking_exit_code() {
    let old = funcs(&base());
    let broken = funcs(&base()[1..]);
    assert_eq!(run(&old, &broken, &[]).0, 0);
    assert_eq!(run(&old, &broken, &["--fail-on-breaking"]).0, 2);

    let mut b = base();
    b.push(func("pause", vec![], None));
    assert_eq!(run(&old, &funcs(&b), &["--fail-on-breaking"]).0, 0);
}

// Error paths

#[test]
fn invalid_wasm_is_an_error() {
    let (code, _, err) = run(b"not wasm at all", &funcs(&base()), &[]);
    assert_eq!(code, 1);
    assert!(err.contains("not a valid WASM module"), "{err}");
    assert!(matches!(parse(b"\0asm"), Err(SpecError::InvalidWasm(_))));
}

#[test]
fn missing_spec_section_is_an_error() {
    let plain = b"\0asm\x01\0\0\0".to_vec();
    let (code, _, err) = run(&funcs(&base()), &plain, &[]);
    assert_eq!(code, 1);
    assert!(err.contains("no contractspecv0 section"), "{err}");
}

#[test]
fn corrupt_spec_section_is_an_error() {
    let mut m = b"\0asm\x01\0\0\0".to_vec();
    m.extend(custom_section("contractspecv0", &[0, 0, 0, 99, 1, 2]));
    let (code, _, err) = run(&m, &funcs(&base()), &[]);
    assert_eq!(code, 1);
    assert!(err.contains("invalid contractspecv0 section"), "{err}");
}

#[test]
fn missing_file_is_an_error() {
    Command::cargo_bin("soroban-abi-diff")
        .unwrap()
        .args(["/nonexistent/old.wasm", "/nonexistent/new.wasm"])
        .assert()
        .code(1)
        .stderr(predicate::str::contains("/nonexistent/old.wasm"));
}

#[test]
fn usage_errors_exit_1_and_help_exits_0() {
    Command::cargo_bin("soroban-abi-diff")
        .unwrap()
        .assert()
        .code(1);
    Command::cargo_bin("soroban-abi-diff")
        .unwrap()
        .arg("--help")
        .assert()
        .success()
        .stdout(predicate::str::contains("--fail-on-breaking"));
}
