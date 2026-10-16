// Regression tests from the hunt5 depth bug check (streams C, D, E).
use std::fs;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn src_file(src: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join("ox_hunt5_tests");
    fs::create_dir_all(&dir).unwrap();
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let path = dir.join(format!("{}_{n}_h5.ox", std::process::id()));
    fs::write(&path, src).unwrap();
    path
}

fn ox(cmd: &str, src: &str) -> (bool, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_oxidized")).arg(cmd).arg(src_file(src)).output().unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn runs_with(src: &str, want: &str) {
    let (ok, out, err) = ox("run", src);
    assert!(ok, "stderr: {}", err.chars().take(800).collect::<String>());
    assert_eq!(out, want);
}

fn rejected_with(src: &str, fragment: &str) {
    let (ok, _, err) = ox("check", src);
    assert!(!ok, "expected a compile error containing {fragment:?}");
    assert!(err.contains(fragment), "error was: {}", err.chars().take(800).collect::<String>());
}

#[test]
fn variant_pattern_against_a_non_enum_value_falls_through() {
    runs_with(
        "fn f(x) {\n    return match x {\n        None() => \"none\",\n        Some(v) => \"some\",\n        _ => \"other\",\n    }\n}\nfn main() {\n    print(f(2))\n    print(f(\"s\"))\n}\n",
        "other\nother\n",
    );
}

#[test]
fn a_trait_name_works_as_a_type_annotation() {
    runs_with(
        "trait Sh { fn area(self) -> Int }\nstruct A { w: Int }\nimpl Sh for A { fn area(self) -> Int { return self.w * 2 } }\nfn f(s: Sh) -> Int { return s.area() }\nfn main() {\n    let s: Sh = A(w: 2)\n    print(f(s))\n}\n",
        "4\n",
    );
}

#[test]
fn a_const_fn_folding_to_inf_or_nan_still_compiles() {
    runs_with(
        "const fn f(x: Float) -> Float { return x / 0.0 }\nconst fn g(x: Float) -> Float { return x / 0.0 - x / 0.0 }\nfn main() {\n    print(f(1.0))\n    print(g(1.0))\n}\n",
        "inf\nNaN\n",
    );
}

#[test]
fn an_aliased_module_call_is_not_a_composite_value() {
    let dir = std::env::temp_dir().join(format!("ox_hunt5_mod_{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("lib.ox"), "fn one() -> Int { return 1 }\n").unwrap();
    fs::write(
        dir.join("main.ox"),
        "import \"lib.ox\" as g\nfn two() -> Int { return g::one() + 1 }\nfn takes(n: Int) -> Int { return n }\nfn main() {\n    let n: Int = g::one()\n    print(n)\n    print(takes(g::one()))\n    print(two())\n}\n",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_oxidized")).arg("run").arg(dir.join("main.ox")).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "1\n1\n2\n");
}

#[test]
fn an_int_stored_in_a_float_slot_is_widened() {
    runs_with(
        "struct S { f: Float }\nenum E { A(Float), B(Int) }\nfn main() {\n    let s = S(f: 3)\n    print(s.f / 2.0)\n    s.f = 5\n    print(s.f / 2.0)\n    let e = E::A(3)\n    match e { E::A(x) => print(x / 2.0), _ => print(0) }\n}\n",
        "1.5\n2.5\n1.5\n",
    );
}

#[test]
fn a_method_calling_a_mutator_from_another_impl_block_mutates() {
    runs_with(
        "struct C { n: Int }\nimpl C { fn bump(self) { self.n += 1 } }\ntrait T { fn bump2(self) }\nimpl T for C { fn bump2(self) { self.bump()\n self.bump() } }\nfn main() {\n    let c = C(n: 1)\n    c.bump()\n    c.bump2()\n    print(c.n)\n}\n",
        "4\n",
    );
}

#[test]
fn a_field_write_inside_a_match_arm_mutates_the_receiver() {
    runs_with(
        "struct C { n: Int, xs: List }\nimpl C {\n    fn set(self, v) {\n        match v {\n            1 => { self.n += 4 },\n            _ => { self.xs[0] = v },\n        }\n    }\n}\nfn main() {\n    let c = C(n: 1, xs: [0])\n    c.set(1)\n    c.set(9)\n    print(c.n)\n    print(c.xs[0])\n}\n",
        "5\n9\n",
    );
}

#[test]
fn assigning_to_self_is_rejected() {
    rejected_with("struct C { n: Int }\nimpl C { fn reset(self) { self = C(n: 0) } }\nfn main() { let c = C(n: 5)\n c.reset() }\n", "cannot assign to `self`");
}

#[test]
fn floats_print_with_their_real_digits() {
    runs_with(
        "fn main() {\n    print(1e-10)\n    print(2.0000000001)\n    print(3.0)\n    print(0.1 + 0.2)\n    print(\"{1e-12}\")\n}\n",
        "0.0000000001\n2.0000000001\n3.0\n0.30000000000000004\n0.000000000001\n",
    );
}

#[test]
fn checked_div_reports_overflow_instead_of_panicking() {
    runs_with(
        "fn main() {\n    print(checked_div(-9223372036854775807 - 1, -1))\n    print(checked_div(7, 2))\n    print(checked_div(1, 0))\n}\n",
        "Err(integer overflow in /)\nOk(3)\nErr(division by zero)\n",
    );
}

#[test]
fn string_building_and_scanning_is_linear() {
    // 400k appends, then a 6k-char scan. Appending by value copied the whole
    // string each time (minutes); indexing used to collect every character
    // into a Vec per call (a 16k scan took 13 s, a 40k one over a minute).
    let t = std::time::Instant::now();
    runs_with(
        "fn main() {\n    let s = \"\"\n    for i in range(0, 400000) { s += \"ab\" }\n    let n = 0\n    for i in range(0, 6000) { if s[i] == \"a\" { n += 1 } }\n    print(len(s), n, len(slice(s, 10, 20)))\n}\n",
        "800000 3000 10\n",
    );
    assert!(t.elapsed().as_secs() < 20, "took {:?}", t.elapsed());
}

#[test]
fn growing_a_container_through_a_place_is_linear_and_keeps_aliases_intact() {
    runs_with(
        "struct B { xs: List, m: Map }\nimpl B { fn add(self, v) {\n    self.xs = push(self.xs, v)\n    self.m = map_set(self.m, v, v)\n} }\nfn main() {\n    let b = B(xs: [], m: {})\n    let alias = b\n    for i in range(0, 30000) { b.add(i) }\n    print(len(b.xs), len(b.m), len(alias.xs))\n    let g = [[1], [2]]\n    let h = g\n    for i in range(0, 30000) { g[0] = push(g[0], i) }\n    print(len(g[0]), len(h[0]))\n    let log = []\n    let add = fn(v) { log = push(log, v)\n return len(log) }\n    let last = 0\n    for i in range(0, 30000) { last = add(i) }\n    print(last, len(log))\n}\n",
        "30000 30000 0\n30001 1\n30000 0\n",
    );
}

#[test]
fn concurrent_runs_of_same_named_files_do_not_clobber_each_other() {
    let mk = |tag: &str| {
        let dir = std::env::temp_dir().join(format!("ox_hunt5_{tag}_{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("main.ox"), format!("fn main() {{\n    let s = 0\n    for i in range(0, 3000000) {{ s += 1 }}\n    print(\"{tag}\", s)\n}}\n")).unwrap();
        dir.join("main.ox")
    };
    let (a, b) = (mk("alpha"), mk("beta"));
    let spawn = |p: &std::path::Path| Command::new(env!("CARGO_BIN_EXE_oxidized")).arg("run").arg(p).output().unwrap();
    let (ta, tb) = (a.clone(), b.clone());
    let h1 = std::thread::spawn(move || spawn(&ta));
    let spawn = |p: &std::path::Path| Command::new(env!("CARGO_BIN_EXE_oxidized")).arg("run").arg(p).output().unwrap();
    let ob = spawn(&tb);
    let oa = h1.join().unwrap();
    assert_eq!(String::from_utf8_lossy(&oa.stdout), "alpha 3000000\n");
    assert_eq!(String::from_utf8_lossy(&ob.stdout), "beta 3000000\n");
}
