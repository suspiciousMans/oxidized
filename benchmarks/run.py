#!/usr/bin/env python3
"""Oxidized benchmark suite — measures transpile, compile, and runtime performance."""

import json
import os
import subprocess
import sys
import tempfile
import time
from pathlib import Path

REPO_ROOT = Path(__file__).parent.parent
OXIDIZED = REPO_ROOT / "target" / "release" / "oxidized"

# Ensure release build exists
if not OXIDIZED.exists():
    print("Building oxidized release binary...")
    subprocess.run(["cargo", "build", "--release"], cwd=REPO_ROOT, check=True)

BENCHMARKS = [
    # (name, source, expected_runtime_ms)
    ("fib_32", """fn fib(n: i32) -> i32 {
    if n < 2 { return n }
    return fib(n - 1) + fib(n - 2)
}
fn main() { print(fib(32)) }""", 500),
    
    ("primes_10k", """fn is_prime(n: i32) -> i32 {
    if n < 2 { return 0 }
    let i = 2
    while i * i <= n {
        if n % i == 0 { return 0 }
        i = i + 1
    }
    return 1
}
fn main() {
    let count = 0
    let n = 2
    while n < 10000 {
        if is_prime(n) == 1 { count = count + 1 }
        n = n + 1
    }
    print(count)
}""", 200),
    
    ("string_concat", """fn main() {
    let s = ""
    let i = 0
    while i < 1000 {
        s = s + "x"
        i = i + 1
    }
    print(len(s))
}""", 100),
    
    ("list_ops", """fn main() {
    let xs = [0]
    let i = 0
    while i < 10000 {
        xs = push(xs, i)
        i = i + 1
    }
    print(len(xs))
}""", 150),

    # Regression guards for by-reference reads and copy-on-write lists: each of
    # these was once O(n) per access / per call (whole-list clones).
    ("list_index_loop", """fn main() {
    let xs = []
    for i in range(0, 100000) { xs = push(xs, i) }
    let total = 0
    for round in range(0, 20) {
        let i = 0
        while i < 100000 {
            total += xs[i]
            i += 1
        }
    }
    print(total)
}""", 1000),
    ("list_pass_by_value_calls", """fn first(xs) { return xs[0] }
fn main() {
    let xs = range(0, 10000)
    let t = 0
    for k in range(0, 20000) { t += first(xs) }
    print(t)
}""", 500),
    ("recursive_list_param", """fn sum_from(xs, i) {
    if i >= len(xs) { return 0 }
    return xs[i] + sum_from(xs, i + 1)
}
fn main() {
    let xs = range(0, 3000)
    let t = 0
    for k in range(0, 20) { t += sum_from(xs, 0) }
    print(t)
}""", 500),

    ("map_100k", """fn main() {
    let m = map_new()
    let i = 0
    while i < 100000 {
        m[i * 7] = i
        i = i + 1
    }
    let hits = 0
    i = 0
    while i < 100000 {
        if map_has(m, i * 7) { hits = hits + 1 }
        i = i + 1
    }
    print(len(m), hits)
}""", 300),
]

def run_benchmark(name: str, source: str, expected_ms: int) -> dict:
    """Run a single benchmark, return metrics."""
    with tempfile.TemporaryDirectory() as tmpdir:
        ox_file = Path(tmpdir) / f"{name}.ox"
        rs_file = Path(tmpdir) / f"{name}.rs"
        bin_file = Path(tmpdir) / name
        
        ox_file.write_text(source)
        
        # 1. Transpile time
        t0 = time.perf_counter()
        result = subprocess.run(
            [str(OXIDIZED), "build", str(ox_file), "-o", str(rs_file)],
            capture_output=True, text=True
        )
        transpile_ms = (time.perf_counter() - t0) * 1000
        
        if result.returncode != 0:
            return {"name": name, "error": f"transpile failed: {result.stderr}"}
        
        # 2. Rust compile time
        t0 = time.perf_counter()
        result = subprocess.run(
            ["rustc", "--edition", "2021", "-O", "-o", str(bin_file), str(rs_file)],
            capture_output=True, text=True
        )
        compile_ms = (time.perf_counter() - t0) * 1000
        
        if result.returncode != 0:
            return {"name": name, "error": f"rustc failed: {result.stderr}"}
        
        # 3. Runtime
        t0 = time.perf_counter()
        result = subprocess.run([str(bin_file)], capture_output=True, text=True)
        runtime_ms = (time.perf_counter() - t0) * 1000
        
        if result.returncode != 0:
            return {"name": name, "error": f"runtime failed: {result.stderr}"}
        
        # 4. Binary size
        size_bytes = os.path.getsize(bin_file)
        
        return {
            "name": name,
            "transpile_ms": round(transpile_ms, 1),
            "compile_ms": round(compile_ms, 1),
            "runtime_ms": round(runtime_ms, 1),
            "size_bytes": size_bytes,
            "output": result.stdout.strip(),
            "expected_ms": expected_ms,
            "status": "ok" if runtime_ms <= expected_ms * 2 else "slow",
        }

def main():
    print("Oxidized Benchmark Suite")
    print("=" * 60)
    
    results = []
    for name, source, expected_ms in BENCHMARKS:
        print(f"\nRunning {name}...", end=" ", flush=True)
        result = run_benchmark(name, source, expected_ms)
        results.append(result)
        
        if "error" in result:
            print(f"ERROR: {result['error']}")
        else:
            status = "✓" if result["status"] == "ok" else "⚠"
            print(f"{status} {result['runtime_ms']}ms (expected <{result['expected_ms']}ms)")
    
    print("\n" + "=" * 60)
    print("Summary:")
    print(f"{'Name':<20} {'Transpile':>10} {'Compile':>10} {'Runtime':>10} {'Size':>10}")
    print("-" * 60)
    
    for r in results:
        if "error" not in r:
            print(f"{r['name']:<20} {r['transpile_ms']:>8.1f}ms {r['compile_ms']:>8.1f}ms "
                  f"{r['runtime_ms']:>8.1f}ms {r['size_bytes']/1024:>8.1f}KB")
    
    # Save results
    output = {"timestamp": time.time(), "results": results}
    output_file = REPO_ROOT / "benchmarks" / "results.json"
    output_file.write_text(json.dumps(output, indent=2))
    print(f"\nResults saved to {output_file}")

    # Fail (for CI) on a benchmark that errored or ran past twice its budget.
    bad = [r["name"] for r in results if "error" in r or r.get("status") != "ok"]
    if bad:
        print(f"FAILED: {', '.join(bad)}")
        sys.exit(1)

if __name__ == "__main__":
    main()
