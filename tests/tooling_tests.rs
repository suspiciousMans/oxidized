// Tests for `oxidized fmt`: idempotence + semantics preservation over the whole corpus,
// run through the real CLI binary.
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn oxidized() -> Command {
    Command::new(env!("CARGO_BIN_EXE_oxidized"))
}

fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("ox_tooling_{name}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

fn ox_files(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "ox"))
        .collect();
    v.sort();
    v
}

fn fmt_stdout(path: &Path) -> String {
    let out = oxidized().arg("fmt").arg(path).output().unwrap();
    assert!(out.status.success(), "fmt {} failed: {}", path.display(), String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap()
}

fn run(path: &Path) -> Output {
    oxidized().arg("run").arg(path).output().unwrap()
}

fn corpus_dirs() -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    vec![root.join("examples"), root.join("examples/modules"), root.join("tests/programs")]
}

#[test]
fn fmt_is_idempotent_on_every_corpus_file() {
    let tmp = scratch("idem");
    let mut n = 0;
    for dir in corpus_dirs() {
        for f in ox_files(&dir) {
            let once = fmt_stdout(&f);
            let p = tmp.join(f.file_name().unwrap());
            fs::write(&p, &once).unwrap();
            let twice = fmt_stdout(&p);
            assert_eq!(once, twice, "not idempotent: {}", f.display());
            let chk = oxidized().arg("fmt").arg("--check").arg(&p).output().unwrap();
            assert!(chk.status.success(), "--check rejects formatted output of {}", f.display());
            n += 1;
        }
    }
    assert!(n >= 60, "expected the whole corpus, saw {n} files");
}

#[test]
fn formatted_programs_behave_identically() {
    // Format a full copy of each corpus dir (so relative `import`s keep working),
    // then run original and formatted through the real CLI and compare.
    let tmp = scratch("sem");
    let mut n = 0;
    for dir in corpus_dirs() {
        let sub = tmp.join(dir.strip_prefix(env!("CARGO_MANIFEST_DIR")).unwrap());
        fs::create_dir_all(&sub).unwrap();
        for f in ox_files(&dir) {
            fs::write(sub.join(f.file_name().unwrap()), fmt_stdout(&f)).unwrap();
        }
    }
    for dir in corpus_dirs() {
        let sub = tmp.join(dir.strip_prefix(env!("CARGO_MANIFEST_DIR")).unwrap());
        for f in ox_files(&dir) {
            let formatted = sub.join(f.file_name().unwrap());
            let a = run(&f);
            let b = run(&formatted);
            assert_eq!(a.stdout, b.stdout, "stdout differs after fmt: {}", f.display());
            assert_eq!(a.status.code(), b.status.code(), "exit code differs after fmt: {}", f.display());
            n += 1;
        }
    }
    assert!(n >= 60, "expected the whole corpus, saw {n} files");
}

#[test]
fn fmt_check_and_write_modes() {
    let tmp = scratch("modes");
    let f = tmp.join("messy.ox");
    fs::write(&f, "fn main(){print( 1+2 )}  # c\n").unwrap();
    let chk = oxidized().args(["fmt", "--check"]).arg(&f).output().unwrap();
    assert_eq!(chk.status.code(), Some(1));
    let w = oxidized().args(["fmt", "--write"]).arg(&f).output().unwrap();
    assert!(w.status.success());
    assert_eq!(fs::read_to_string(&f).unwrap(), "fn main() { print(1 + 2) }  # c\n");
    let chk = oxidized().args(["fmt", "--check"]).arg(&f).output().unwrap();
    assert!(chk.status.success());
}

#[test]
fn fmt_rejects_invalid_programs() {
    let tmp = scratch("bad");
    let f = tmp.join("bad.ox");
    fs::write(&f, "fn main( {").unwrap();
    let out = oxidized().arg("fmt").arg(&f).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
}
