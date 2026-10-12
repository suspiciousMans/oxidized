// Shared in-memory state for parallel handlers (http_serve_pool).
//
// Closures capture by value and the language has no globals, so without a
// primitive, workers could only share files. These three builtins give them a
// process-wide table of named cells, each with its own lock:
//   shared_get(name)            -> the stored value (None if never set)
//   shared_set(name, value)     -> None
//   shared_update(name, f)      -> runs f(current) while holding the cell's lock,
//                                  stores and returns the result: an atomic
//                                  read-modify-write. f must not touch the same
//                                  cell (shared_* on the same name from inside f
//                                  deadlocks). A panic in f leaves the old value.
pub const RUNTIME: &str = r##"
type __OxSharedTable = std::sync::Mutex<std::collections::HashMap<String, std::sync::Arc<std::sync::Mutex<DynamicValue>>>>;

fn __ox_shared_cell(name: &str) -> std::sync::Arc<std::sync::Mutex<DynamicValue>> {
    static TABLE: std::sync::OnceLock<__OxSharedTable> = std::sync::OnceLock::new();
    let table = TABLE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()));
    let mut t = table.lock().unwrap_or_else(|e| e.into_inner());
    std::sync::Arc::clone(
        t.entry(name.to_string())
            .or_insert_with(|| std::sync::Arc::new(std::sync::Mutex::new(DynamicValue::None))),
    )
}

pub fn __ox_shared_get(name: DynamicValue) -> DynamicValue {
    let key = __ox_str_arg(&name, "shared_get");
    let cell = __ox_shared_cell(&key);
    let guard = cell.lock().unwrap_or_else(|e| e.into_inner());
    guard.clone()
}

pub fn __ox_shared_set(name: DynamicValue, value: DynamicValue) -> DynamicValue {
    let key = __ox_str_arg(&name, "shared_set");
    let cell = __ox_shared_cell(&key);
    let mut guard = cell.lock().unwrap_or_else(|e| e.into_inner());
    *guard = value;
    DynamicValue::None
}

pub fn __ox_shared_update(name: DynamicValue, f: DynamicValue) -> DynamicValue {
    let key = __ox_str_arg(&name, "shared_update");
    let func = match f {
        DynamicValue::Function(func) => func,
        other => panic!("type error: shared_update() expects a function, got {:?}", other),
    };
    let cell = __ox_shared_cell(&key);
    let mut guard = cell.lock().unwrap_or_else(|e| e.into_inner());
    let next = func.call(vec![guard.clone()]);
    *guard = next.clone();
    next
}
"##;
