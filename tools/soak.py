#!/usr/bin/env python3
"""Soak test: mutate the example programs, and flag every mutant the compiler
ACCEPTS but `rustc` then rejects (a checker gap), or that makes the compiler
panic. Mutants the compiler rejects cleanly are fine and ignored.

    cargo build --release && python3 tools/soak.py [seconds] [seed] [extra-corpus-dir ...]
"""
import difflib, glob, os, random, re, subprocess, sys, tempfile, time

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
BIN = os.path.join(ROOT, "target", "release", "oxidized")
SECONDS = int(sys.argv[1]) if len(sys.argv) > 1 else 120
SEED = int(sys.argv[2]) if len(sys.argv) > 2 else int(time.time())

TOKENS = ["..", "(1, 2)", "int", "str", "None", "0", "1", "+", "-", "*", "/", "==", "<", "&&", "||",
          "!", "as", "Int", "String", "(", ")", "{", "}", '"x{y}"', ",", "let", "return", "_", "self", "."]

def pieces(src):
    return re.findall(r"\w+|\s+|.", src, re.S)

def mutate(rng, src):  # returns the mutant
    parts = pieces(src)
    for _ in range(rng.randint(1, 2)):
        i = rng.randrange(len(parts))
        kind = rng.randrange(4)
        if kind == 0:
            parts.pop(i)
        elif kind == 1:
            parts.insert(i, parts[i])
        elif kind == 2:
            j = rng.randrange(len(parts))
            parts[i], parts[j] = parts[j], parts[i]
        else:
            parts[i] = rng.choice(TOKENS)
    return "".join(parts)

def main():
    rng = random.Random(SEED)
    dirs = [os.path.join(ROOT, "examples")] + sys.argv[3:]   # extra corpus directories
    corpus = [open(f).read() for d in dirs for f in glob.glob(os.path.join(d, "*.ox"))]
    work = tempfile.mkdtemp(prefix="ox_soak_")
    ox, rs, meta = (os.path.join(work, n) for n in ("m.ox", "m.rs", "m.rmeta"))
    found, tried, accepted = {}, 0, 0
    bases = {}
    deadline = time.time() + SECONDS
    while time.time() < deadline:
        base = rng.choice(corpus)
        src = mutate(rng, base)
        bases[src] = base
        open(ox, "w").write(src)
        tried += 1
        r = subprocess.run([BIN, "build", ox, "-o", rs], capture_output=True, text=True, timeout=30)
        if r.returncode:
            if "panicked" in r.stderr:
                found.setdefault("COMPILER PANIC: " + r.stderr.strip().splitlines()[-1][:100], src)
            continue
        accepted += 1
        c = subprocess.run(["rustc", "--edition", "2021", "--emit=metadata", "--crate-type", "bin", "-o", meta, rs],
                           capture_output=True, text=True, timeout=60)
        if c.returncode and "`main` function not found" not in c.stderr:
            m = re.search(r"^error(\[E\d+\])?: .*$", c.stderr, re.M)
            key = (m.group(0) if m else c.stderr[:90])[:100]
            if key not in found or len(src) < len(found[key]):
                found[key] = src
    print(f"seed {SEED}: tried {tried}, compiler accepted {accepted}, distinct problems {len(found)}")
    for key, src in found.items():
        print("==", key)
        diff = [l for l in difflib.unified_diff(bases[src].splitlines(), src.splitlines(), "original", "mutant", n=0, lineterm="")]
        print("\n".join(diff[:12]))
    sys.exit(1 if found else 0)

main()
