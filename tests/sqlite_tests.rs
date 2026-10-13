// oxidized/tests/sqlite_tests.rs — db_open / db_exec / db_query / db_last_insert_id /
// db_close against the real SQLite library, through the real `oxidized` binary.
//
// The library is loaded at runtime (see README). If this machine has none, the
// tests that need it print a SKIP line and pass; on a machine with SQLite they run for real.
use std::fs;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn tmp(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join("ox_sqlite_tests");
    fs::create_dir_all(&d).unwrap();
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    d.join(format!("{}_{n}_{}", std::process::id(), name))
}

fn run_with(src: &str, env: &[(&str, &str)]) -> (bool, String, String) {
    let p = tmp("p.ox");
    fs::write(&p, src).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_oxidized"));
    cmd.arg("run").arg(&p);
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd.output().unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n").trim_end().to_string(),
        String::from_utf8_lossy(&out.stderr).to_string(),
    )
}

fn available() -> bool {
    static A: OnceLock<bool> = OnceLock::new();
    *A.get_or_init(|| {
        let (ok, out, _) = run_with("fn main() { print(is_ok(db_open(\":memory:\"))) }\n", &[]);
        let yes = ok && out == "true";
        if !yes {
            eprintln!("SKIP: no usable SQLite library on this machine (set OXIDIZED_SQLITE_DLL)");
        }
        yes
    })
}

macro_rules! need_sqlite {
    () => {
        if !available() {
            return;
        }
    };
}

fn ok(src: &str) -> String {
    let (success, out, err) = run_with(src, &[]);
    assert!(success, "stderr: {err}");
    out
}

#[test]
fn every_value_type_round_trips_with_its_sqlite_type() {
    need_sqlite!();
    let out = ok(r#"fn main() {
    let db = unwrap(db_open(":memory:"))
    unwrap(db_exec(db, "CREATE TABLE t (i INTEGER, f REAL, s TEXT, b INTEGER, n TEXT)", []))
    print(unwrap(db_exec(db, "INSERT INTO t VALUES (?, ?, ?, ?, ?)", [42, 2.5, "héllo ✓ \"q\" 'x'", true, None])))
    let r = unwrap(db_query(db, "SELECT * FROM t", []))[0]
    print(r["i"])
    print(r["f"])
    print(r["s"])
    print(r["b"])
    print(r["n"])
    print(unwrap(db_query(db, "SELECT 1 AS a, 1.0 AS b, 'x' AS c, NULL AS d", []))[0])
    unwrap(db_close(db))
}"#);
    assert_eq!(out, "1\n42\n2.5\nhéllo ✓ \"q\" 'x'\n1\nNone\n{a: 1, b: 1.0, c: x, d: None}");
}

#[test]
fn queries_return_rows_in_order_as_maps_and_empty_results_are_empty_lists() {
    need_sqlite!();
    let out = ok(r#"fn main() {
    let db = unwrap(db_open(":memory:"))
    unwrap(db_exec(db, "CREATE TABLE t (id INTEGER PRIMARY KEY, name TEXT)", []))
    for n in ["a", "b", "c"] {
        unwrap(db_exec(db, "INSERT INTO t (name) VALUES (?)", [n]))
    }
    print(unwrap(db_last_insert_id(db)))
    let rows = unwrap(db_query(db, "SELECT id, name FROM t WHERE id >= ? ORDER BY id DESC", [2]))
    print(len(rows))
    print(rows[0]["name"] + rows[1]["name"])
    print(len(unwrap(db_query(db, "SELECT * FROM t WHERE id > ?", [100]))))
}"#);
    assert_eq!(out, "3\n2\ncb\n0");
}

#[test]
fn values_are_bound_never_spliced_so_injection_is_inert() {
    need_sqlite!();
    let out = ok(r#"fn main() {
    let db = unwrap(db_open(":memory:"))
    unwrap(db_exec(db, "CREATE TABLE t (name TEXT)", []))
    let evil = "x'); DROP TABLE t;--"
    unwrap(db_exec(db, "INSERT INTO t (name) VALUES (?)", [evil]))
    let rows = unwrap(db_query(db, "SELECT name FROM t", []))
    print(len(rows))
    print(rows[0]["name"] == evil)
    print(len(unwrap(db_query(db, "SELECT * FROM t WHERE name = ?", ["' OR '1'='1"]))))
    print(unwrap(db_query(db, "SELECT count(*) AS n FROM t", []))[0]["n"])
}"#);
    assert_eq!(out, "1\ntrue\n0\n1");
}

#[test]
fn errors_carry_sqlites_own_message() {
    need_sqlite!();
    let out = ok(r#"fn main() {
    let db = unwrap(db_open(":memory:"))
    unwrap(db_exec(db, "CREATE TABLE u (id INTEGER PRIMARY KEY, name TEXT UNIQUE)", []))
    unwrap(db_exec(db, "INSERT INTO u (name) VALUES (?)", ["ann"]))
    let dup = db_exec(db, "INSERT INTO u (name) VALUES (?)", ["ann"])
    print(is_err(dup))
    print(contains(unwrap_err(dup), "UNIQUE"))
    let bad = db_exec(db, "SELEC 1", [])
    print(contains(unwrap_err(bad), "syntax error"))
    let missing = db_query(db, "SELECT * FROM nope", [])
    print(contains(unwrap_err(missing), "no such table"))
    print(unwrap(db_query(db, "SELECT count(*) AS n FROM u", []))[0]["n"])
}"#);
    assert_eq!(out, "true\ntrue\ntrue\ntrue\n1");
}

#[test]
fn transactions_commit_and_roll_back() {
    need_sqlite!();
    let out = ok(r#"fn count(db) {
    return unwrap(db_query(db, "SELECT count(*) AS n FROM t", []))[0]["n"]
}
fn main() {
    let db = unwrap(db_open(":memory:"))
    unwrap(db_exec(db, "CREATE TABLE t (x INTEGER)", []))
    unwrap(db_exec(db, "BEGIN", []))
    unwrap(db_exec(db, "INSERT INTO t VALUES (?)", [1]))
    unwrap(db_exec(db, "ROLLBACK", []))
    print(count(db))
    unwrap(db_exec(db, "BEGIN", []))
    unwrap(db_exec(db, "INSERT INTO t VALUES (?)", [2]))
    unwrap(db_exec(db, "COMMIT", []))
    print(count(db))
}"#);
    assert_eq!(out, "0\n1");
}

#[test]
fn a_file_database_persists_across_separate_runs() {
    need_sqlite!();
    let f = tmp("persist.db");
    let path = f.display().to_string().replace('\\', "/");
    let write = format!(
        "fn main() {{\n    let db = unwrap(db_open(\"{path}\"))\n    unwrap(db_exec(db, \"CREATE TABLE IF NOT EXISTS t (x TEXT)\", []))\n    unwrap(db_exec(db, \"INSERT INTO t VALUES (?)\", [\"kept\"]))\n    unwrap(db_close(db))\n}}\n"
    );
    let read = format!(
        "fn main() {{\n    let db = unwrap(db_open(\"{path}\"))\n    print(unwrap(db_query(db, \"SELECT x FROM t\", []))[0][\"x\"])\n}}\n"
    );
    ok(&write);
    assert_eq!(ok(&read), "kept");
    ok(&write);
    assert!(f.exists());
    let _ = fs::remove_file(&f);
}

#[test]
fn bad_handles_after_close_and_non_ints_are_errs_not_crashes() {
    need_sqlite!();
    let out = ok(r#"fn main() {
    let db = unwrap(db_open(":memory:"))
    unwrap(db_close(db))
    print(contains(unwrap_err(db_exec(db, "SELECT 1", [])), "closed"))
    print(is_err(db_query(db, "SELECT 1", [])))
    print(is_err(db_close(db)))
    print(is_err(db_exec(99, "SELECT 1", [])))
    print(is_err(db_exec(0, "SELECT 1", [])))
    print(is_err(db_exec("nope", "SELECT 1", [])))
    print(is_err(db_last_insert_id(db)))
}"#);
    assert_eq!(out, "true\ntrue\ntrue\ntrue\ntrue\ntrue\ntrue");
}

#[test]
fn parameter_mistakes_are_reported_clearly() {
    need_sqlite!();
    let out = ok(r#"fn main() {
    let db = unwrap(db_open(":memory:"))
    unwrap(db_exec(db, "CREATE TABLE t (a, b)", []))
    print(contains(unwrap_err(db_exec(db, "INSERT INTO t VALUES (?, ?)", [1])), "2 parameter(s) but 1"))
    print(contains(unwrap_err(db_exec(db, "INSERT INTO t VALUES (?, ?)", [1, 2, 3])), "2 parameter(s) but 3"))
    print(contains(unwrap_err(db_exec(db, "INSERT INTO t VALUES (1, 2)", [5])), "0 parameter(s) but 1"))
    print(contains(unwrap_err(db_exec(db, "INSERT INTO t VALUES (?, ?)", [])), "none were given"))
    print(contains(unwrap_err(db_exec(db, "INSERT INTO t VALUES (?, ?)", "x")), "must be a List"))
    print(contains(unwrap_err(db_exec(db, "INSERT INTO t VALUES (?, ?)", [1, {"k": 1}])), "parameter 2"))
    print(unwrap(db_query(db, "SELECT count(*) AS n FROM t", []))[0]["n"])
}"#);
    assert_eq!(out, "true\ntrue\ntrue\ntrue\ntrue\ntrue\n0");
}

#[test]
fn scripts_run_without_params_but_queries_take_exactly_one_statement() {
    need_sqlite!();
    let out = ok(r#"fn main() {
    let db = unwrap(db_open(":memory:"))
    print(unwrap(db_exec(db, "CREATE TABLE a (x); INSERT INTO a VALUES (1); INSERT INTO a VALUES (2);  -- done", [])))
    print(unwrap(db_query(db, "SELECT count(*) AS n FROM a;", []))[0]["n"])
    print(contains(unwrap_err(db_query(db, "SELECT 1; SELECT 2", [])), "exactly one"))
    print(contains(unwrap_err(db_exec(db, "INSERT INTO a VALUES (?); INSERT INTO a VALUES (3)", [9])), "single statement"))
    print(unwrap(db_query(db, "SELECT count(*) AS n FROM a", []))[0]["n"])
}"#);
    assert_eq!(out, "2\n2\ntrue\ntrue\n2");
}

#[test]
fn blobs_come_back_as_hex_text_and_nul_bytes_in_sql_are_rejected() {
    need_sqlite!();
    let out = ok(r#"fn main() {
    let db = unwrap(db_open(":memory:"))
    print(unwrap(db_query(db, "SELECT x'cafe00' AS b", []))[0]["b"])
    print(is_err(db_query(db, "SELECT 1" + chr(0) + "2", [])))
}"#);
    assert_eq!(out, "cafe00\ntrue");
}

#[test]
fn separate_in_memory_databases_are_isolated() {
    need_sqlite!();
    let out = ok(r#"fn main() {
    let a = unwrap(db_open(":memory:"))
    let b = unwrap(db_open(":memory:"))
    unwrap(db_exec(a, "CREATE TABLE only_in_a (x)", []))
    print(is_ok(db_query(a, "SELECT * FROM only_in_a", [])))
    print(is_err(db_query(b, "SELECT * FROM only_in_a", [])))
    print(a != b)
}"#);
    assert_eq!(out, "true\ntrue\ntrue");
}

#[test]
#[cfg(windows)] // needs the Windows-only sqlite DLL loader / taskkill
fn a_missing_library_is_a_clean_err_that_says_how_to_fix_it() {
    // Does not need SQLite installed: the override points at a file that does not exist.
    let (success, out, err) = run_with(
        "fn main() {\n    let r = db_open(\":memory:\")\n    print(is_err(r))\n    print(contains(unwrap_err(r), \"OXIDIZED_SQLITE_DLL\"))\n}\n",
        &[("OXIDIZED_SQLITE_DLL", "C:/definitely/not/here/sqlite3.dll")],
    );
    assert!(success, "a missing DLL must not crash the program: {err}");
    assert_eq!(out, "true\ntrue");
}

#[test]
fn programs_that_never_touch_the_database_are_unaffected_by_a_missing_library() {
    let (success, out, err) = run_with(
        "fn main() {\n    print(1 + 1)\n}\n",
        &[("OXIDIZED_SQLITE_DLL", "C:/definitely/not/here/sqlite3.dll")],
    );
    assert!(success, "{err}");
    assert_eq!(out, "2");
}

#[test]
fn db_builtins_are_arity_checked() {
    let p = tmp("arity.ox");
    fs::write(&p, "fn main() {\n    let db = db_open(\"x\", 1)\n}\n").unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_oxidized")).arg("check").arg(&p).output().unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("db_open"));
}
