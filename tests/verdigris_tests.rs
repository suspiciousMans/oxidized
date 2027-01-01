use oxidized::verdigris::lint_source;

fn ids(src: &str) -> Vec<String> {
    lint_source(src, "t.ox")
        .diagnostics
        .iter()
        .map(|d| d.message.split(']').next().unwrap().trim_start_matches('[').to_string())
        .collect()
}

#[test]
fn clean_program_has_no_findings() {
    assert!(ids("fn main() {\n  let x = 1\n  print(x)\n}").is_empty());
}

#[test]
fn unused_variable_and_underscore_exemption() {
    assert_eq!(ids("fn main() {\n  let x = 1\n  let _y = 2\n}"), ["unused-variable"]);
}

#[test]
fn interpolation_counts_as_read() {
    assert!(ids("fn main() {\n  let n = 1\n  print(\"v={n}\")\n}").is_empty());
}

#[test]
fn unreachable_after_return_once() {
    let d = ids("fn f() -> Int {\n  return 1\n  print(1)\n  print(2)\n}\nfn main() { print(f()) }");
    assert_eq!(d, ["unreachable-code"]);
}

#[test]
fn self_assign_shadow_and_constant_condition() {
    let d = ids("fn main() {\n  let a = 1\n  let a = 2\n  a = a\n  if true { print(a) }\n}");
    assert_eq!(d, ["unused-variable", "shadowed-variable", "self-assign", "constant-condition"]);
}

#[test]
fn syntax_errors_yield_nothing() {
    assert!(ids("fn main( {").is_empty());
}

#[test]
fn corpus_is_lint_clean() {
    for entry in std::fs::read_dir("tests/programs").unwrap() {
        let p = entry.unwrap().path();
        if p.extension().is_some_and(|e| e == "ox") {
            let src = std::fs::read_to_string(&p).unwrap();
            let d = lint_source(&src, p.to_str().unwrap()).diagnostics;
            assert!(d.is_empty(), "{}: {:?}", p.display(), d.iter().map(|d| &d.message).collect::<Vec<_>>());
        }
    }
}
