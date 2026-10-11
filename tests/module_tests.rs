// oxidized/tests/module_tests.rs — `import "x.ox" as alias` regressions found by a real audit.
// Every test builds a fresh directory of .ox files and runs the real binary.
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn project(files: &[(&str, &str)]) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join("ox_module_tests").join(format!("{}_{n}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    // `oxidized run` names its compiled binary after the entry file's stem, so every project
    // gets a unique entry name or parallel tests would overwrite each other's executables.
    let entry = entry_of(&dir);
    for (name, src) in files {
        let p = dir.join(name.replace("main.ox", &entry));
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, src.replace("main.ox", &entry)).unwrap();
    }
    dir
}

fn entry_of(dir: &PathBuf) -> String {
    format!("m_{}.ox", dir.file_name().unwrap().to_string_lossy())
}

/// (success, stdout, stderr) of `oxidized <cmd> <dir>/<main>`.
fn ox(cmd: &str, dir: &PathBuf, main: &str) -> (bool, String, String) {
    let main = if main == "main.ox" { entry_of(dir) } else { main.to_string() };
    let out = Command::new(env!("CARGO_BIN_EXE_oxidized")).arg(cmd).arg(dir.join(main)).output().unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).lines().collect::<Vec<_>>().join("/"),
        String::from_utf8_lossy(&out.stderr).to_string(),
    )
}

#[test]
fn the_same_file_under_two_aliases_gives_both_namespaces() {
    let d = project(&[
        ("lib.ox", "fn v() { return 7 }\nstruct P { x: Int }\n"),
        ("main.ox", "import \"lib.ox\" as a\nimport \"lib.ox\" as b\nfn main() {\n    print(a::v() + b::v())\n    print(b::P(x: 3).x)\n}\n"),
    ]);
    let (ok, out, err) = ox("run", &d, "main.ox");
    assert!(ok, "{err}");
    assert_eq!(out, "14/3");
}

#[test]
fn repeating_the_same_alias_for_the_same_file_is_harmless() {
    let d = project(&[
        ("lib.ox", "fn v() { return 7 }\n"),
        ("main.ox", "import \"lib.ox\" as a\nimport \"lib.ox\" as a\nfn main() {\n    print(a::v())\n}\n"),
    ]);
    let (ok, out, err) = ox("run", &d, "main.ox");
    assert!(ok, "{err}");
    assert_eq!(out, "7");
}

#[test]
fn a_module_can_use_another_module_through_its_own_alias() {
    let d = project(&[
        ("c.ox", "fn val() { return 5 }\nstruct Pt { x: Int }\n"),
        ("b.ox", "import \"c.ox\" as c\nfn get() { return c::val() + c::Pt(x: 1).x }\n"),
        ("main.ox", "import \"b.ox\" as b\nfn main() {\n    print(b::get())\n}\n"),
    ]);
    let (ok, out, err) = ox("run", &d, "main.ox");
    assert!(ok, "{err}");
    assert_eq!(out, "6");
}

#[test]
fn nested_alias_modules_do_not_collide_with_the_importers_own_names() {
    let d = project(&[
        ("c.ox", "fn val() { return 5 }\n"),
        ("b.ox", "import \"c.ox\" as c\nfn get() { return c::val() }\n"),
        ("main.ox", "import \"b.ox\" as b\nfn val() { return 100 }\nfn main() {\n    print(val() + b::get())\n}\n"),
    ]);
    let (ok, out, err) = ox("run", &d, "main.ox");
    assert!(ok, "{err}");
    assert_eq!(out, "105");
}

#[test]
fn a_type_error_in_an_imported_file_names_that_file() {
    let d = project(&[
        ("bad.ox", "fn f(a: Int) -> Int {\n    return a\n}\nfn g() -> Int {\n    return f(\"x\")\n}\n"),
        ("main.ox", "import \"bad.ox\"\nfn main() {\n    print(g())\n}\n"),
    ]);
    let (ok, _, err) = ox("check", &d, "main.ox");
    assert!(!ok);
    assert!(err.contains("line 5") && err.contains("bad.ox"), "must point at bad.ox line 5: {err}");
}

#[test]
fn a_type_error_in_the_entry_file_is_not_blamed_on_an_import() {
    let d = project(&[
        ("lib.ox", "fn ok() -> Int { return 1 }\n"),
        ("main.ox", "import \"lib.ox\"\nfn main() {\n    let x: Int = \"s\"\n    print(x)\n}\n"),
    ]);
    let (ok, _, err) = ox("check", &d, "main.ox");
    assert!(!ok);
    assert!(!err.contains("lib.ox"), "the error is in main.ox, but the message says: {err}");
}

#[test]
fn a_missing_import_names_the_line_and_the_importing_file() {
    let d = project(&[("main.ox", "\n\nimport \"nope.ox\"\nfn main() {\n    print(1)\n}\n")]);
    let (ok, _, err) = ox("run", &d, "main.ox");
    assert!(!ok);
    assert!(err.contains("nope.ox") && err.contains("line 3") && err.contains(&entry_of(&d)), "{err}");
}

#[test]
fn an_unknown_name_through_an_alias_gets_a_helpful_message() {
    let d = project(&[
        ("lib.ox", "fn a() { return 1 }\n"),
        ("main.ox", "import \"lib.ox\" as m\nfn main() {\n    print(m::nothere())\n}\n"),
    ]);
    let (ok, _, err) = ox("check", &d, "main.ox");
    assert!(!ok);
    assert!(err.contains("m::nothere") && err.contains("import alias"), "{err}");
}

#[test]
fn an_alias_import_cycle_still_terminates() {
    let d = project(&[
        ("b.ox", "import \"main.ox\" as m\nfn bb() { return 1 }\n"),
        ("main.ox", "import \"b.ox\" as b\nfn main() {\n    print(b::bb())\n}\n"),
    ]);
    let (ok, out, err) = ox("run", &d, "main.ox");
    assert!(ok, "{err}");
    assert_eq!(out, "1");
}

#[test]
fn plain_diamond_imports_are_still_included_once() {
    let d = project(&[
        ("base.ox", "fn base() { return 1 }\n"),
        ("l.ox", "import \"base.ox\"\nfn l() { return base() + 1 }\n"),
        ("r.ox", "import \"base.ox\"\nfn r() { return base() + 2 }\n"),
        ("main.ox", "import \"l.ox\"\nimport \"r.ox\"\nfn main() {\n    print(l() + r())\n}\n"),
    ]);
    let (ok, out, err) = ox("run", &d, "main.ox");
    assert!(ok, "{err}");
    assert_eq!(out, "5");
}

#[test]
fn oxidized_test_works_through_an_alias_import() {
    let d = project(&[
        ("lib.ox", "fn inc(n) { return n + 1 }\n"),
        ("t.ox", "import \"lib.ox\" as l\nfn test_inc() {\n    assert_eq(l::inc(1), 2)\n}\n"),
    ]);
    let (ok, out, err) = ox("test", &d, "t.ox");
    assert!(ok, "{err}");
    assert!(out.contains("1 passed, 0 failed"), "{out}");
}
