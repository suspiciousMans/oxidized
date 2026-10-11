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
process.exit(wasi.start(instance));
