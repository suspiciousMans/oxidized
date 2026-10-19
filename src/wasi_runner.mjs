// oxidized/src/wasi_runner.mjs — embedded (via include_str!) into the
// oxidized binary and written out next to a compiled .wasm module so
// `oxidized run --wasm` has something to execute it with. Node has no CLI
// flag to run a WASI module directly, so this is the smallest host: wire up
// WASI preview1 with inherited stdio/args/env, instantiate, run, forward
// the exit code.
import { readFile } from "node:fs/promises";
import { WASI } from "node:wasi";

const [, , wasmPath, ...programArgs] = process.argv;

const wasi = new WASI({
    version: "preview1",
    args: [wasmPath, ...programArgs],
    env: process.env,
    returnOnExit: true,
    // File builtins: expose the real filesystem. Only absolute paths resolve (WASI has no cwd).
    preopens: { "/": "/" },
});

const wasmBuffer = await readFile(wasmPath);
const { instance } = await WebAssembly.instantiate(wasmBuffer, wasi.getImportObject());
try {
    process.exit(wasi.start(instance));
} catch (e) {
    // A Rust panic compiles to `unreachable`, which surfaces here as a
    // WebAssembly.RuntimeError. Natively a panic exits 101 (its message is
    // already on stderr); a stack overflow shows as an out-of-bounds access.
    if (e instanceof WebAssembly.RuntimeError) {
        if (!/unreachable/.test(e.message)) {
            process.stderr.write(`oxidized: wasm trap: ${e.message}\n`);
        }
        process.exit(101);
    }
    if (e instanceof RangeError && /call stack/i.test(e.message)) {
        process.stderr.write("oxidized: stack overflow (recursion too deep for --wasm; a native run has a much larger stack)\n");
        process.exit(101);
    }
    throw e;
}
