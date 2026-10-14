#!/usr/bin/env python3
"""Adversarial probe runner for oxidized.

    python3 tools/probes/run.py                 # every probe set in this dir
    python3 tools/probes/run.py callees.py ...  # chosen sets

Each set defines PROBES, a list of (name, source, expect), where expect is
  ("out", "exact stdout")       compiles, exits 0, prints exactly this
  ("compile_err", "fragment")   rejected before running, message contains it
  ("runtime_err", "fragment")   compiles, then exits non-zero, stderr contains it
Generated code that rustc rejects always fails a probe (a checker gap).
Uses target/release/oxidized unless OX points elsewhere; build it first.
Expected outputs are worked out by hand from the README, so when a probe
fails, check the language design before blaming the compiler.
"""
import glob, os, re, subprocess, sys, tempfile
from concurrent.futures import ThreadPoolExecutor

HERE = os.path.dirname(os.path.abspath(__file__))
OX = os.environ.get("OX", os.path.join(HERE, "..", "..", "target", "release", "oxidized"))
WORK = os.path.join(tempfile.gettempdir(), "ox_probes")


def run_one(probe):
    name, src, (kind, want) = probe
    path = os.path.join(WORK, name + ".ox")
    with open(path, "w") as f:
        f.write(src)
    try:
        p = subprocess.run([OX, "run", path], capture_output=True, text=True, timeout=60)
    except subprocess.TimeoutExpired:
        return name, False, "TIMEOUT"
    out, err, code = p.stdout, p.stderr, p.returncode
    panicked = "panicked" in err
    short_err = "\n".join(
        l for l in err.splitlines()
        if re.search(r"^error|panicked|oxidized:|type error|error:|^  |-->", l)
        and "remove these parentheses" not in l
    )[:600]
    if "error[E" in err or "error: aborting" in err:
        return name, False, f"rustc rejected the generated code (checker gap / codegen bug)\n{short_err}"
    if kind == "out":
        ok = code == 0 and out == want
        return name, ok, f"exit={code}\n--- want ---\n{want}--- got ---\n{out}--- err ---\n{short_err}"
    if kind == "compile_err":
        ok = code != 0 and not panicked and out == "" and want in err
        return name, ok, f"exit={code} panicked={panicked}\nout={out!r}\nerr={short_err}"
    if kind == "runtime_err":
        ok = code != 0 and want in err
        return name, ok, f"exit={code}\nout={out!r}\nerr={short_err}"
    raise ValueError(f"{name}: unknown expectation {kind!r}")


def load(path):
    ns = {}
    exec(open(path).read(), ns)
    return ns["PROBES"]


def main():
    if not os.path.exists(OX):
        sys.exit(f"no compiler at {OX}: run `cargo build --release` or set OX")
    os.makedirs(WORK, exist_ok=True)
    files = [os.path.join(HERE, a) if not os.path.isabs(a) else a for a in sys.argv[1:]]
    files = files or sorted(f for f in glob.glob(os.path.join(HERE, "*.py")) if not f.endswith("run.py"))
    probes = [p for f in files for p in load(f)]
    names = [p[0] for p in probes]
    dupes = {n for n in names if names.count(n) > 1}
    if dupes:
        sys.exit(f"duplicate probe names: {sorted(dupes)}")
    with ThreadPoolExecutor(max_workers=os.cpu_count() or 4) as ex:
        results = list(ex.map(run_one, probes))
    failed = [r for r in results if not r[1]]
    for name, _, detail in failed:
        print(f"FAIL {name}\n{detail}\n")
    print(f"{len(results) - len(failed)}/{len(results)} passed")
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
