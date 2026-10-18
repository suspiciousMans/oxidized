// oxidized/src/transpiler.rs — AST → Rust text.

use crate::ast::*;
use std::collections::{HashMap, HashSet};

pub(crate) fn rust_type_for(ann: &TypeAnn) -> String {
    match ann {
        TypeAnn::Name(name) => match name.as_str() {
            "i32" => "i32".into(),
            "i64" => "i64".into(),
            "f32" => "f32".into(),
            "f64" => "f64".into(),
            "String" | "string" => "String".into(),
            "bool" => "bool".into(),
            "Int" => "i64".into(),
            "Float" => "f64".into(),
            "List" => "Vec<DynamicValue>".into(),
            // Any other name (e.g. a struct type) isn't a distinct Rust
            // type at the transpiler level — struct values are just
            // DynamicValue::Struct at runtime — so treat it as dynamic
            // rather than emitting a nonexistent Rust type name.
            _ => "DynamicValue".into(),
        },
        // `Box<T>` is indirection at the declaration level only: a struct
        // value's fields already live behind a heap `Vec` (see
        // `DynamicValue::Struct`), so a boxed field needs no extra Rust
        // pointer to keep the generated type finite-sized, and the boxed
        // and unboxed forms generate identical code.
        TypeAnn::Boxed(_) => "DynamicValue".into(),
        // Generic types also compile to dynamic at the runtime level
        // (e.g., Pair<Int, String> and Pair are both structs at runtime)
        TypeAnn::Generic { .. } => "DynamicValue".into(),
        // A tuple value is a `DynamicValue::Tuple` at runtime.
        TypeAnn::Tuple(_) => "DynamicValue".into(),
    }
}

/// Turns a resolved function name into a valid Rust identifier for
/// generated *syntax* (a `fn` declaration or a call expression) — as
/// opposed to a runtime string value (a struct/enum name, which stays
/// exactly as resolved, since it's only ever a `DynamicValue` payload, not
/// a Rust identifier). Two name shapes need this: a qualified function
/// from an `import ... as alias`-aliased module (`alias::name`, produced by
/// `pipeline::qualify_stmts`) and a struct method's mangled name built from
/// one (`alias::Struct_method`) — both contain `::`, which is illegal
/// inside a plain identifier. An unqualified name is returned unchanged.
fn rust_ident(name: &str) -> String {
    name.replace("::", "__")
}

/// Names of the free functions the runtime header defines (`max`, `len`,
/// `print`, ...). A user function with one of these names can't keep it in
/// the generated Rust — both would be defined in the same scope — so it is
/// emitted under `{name}__user` instead; see `user_fn_ident`.
fn runtime_fn_names() -> &'static HashSet<String> {
    static NAMES: std::sync::OnceLock<HashSet<String>> = std::sync::OnceLock::new();
    NAMES.get_or_init(|| {
        runtime_header()
            .lines()
            .filter_map(|l| {
                let rest = l.strip_prefix("pub fn ").or_else(|| l.strip_prefix("fn "))?;
                Some(rest.split('(').next()?.trim().to_string())
            })
            .collect()
    })
}

/// The Rust identifier for a call to / declaration of the user function
/// `name`: renamed when it would clash with a runtime function, unless it is
/// a `fn native` (those must keep the host's exact name).
fn user_fn_ident(name: &str, ctx: &Ctx) -> String {
    let base = rust_ident(name);
    // The user's `main` is emitted as `main__user`; the real `fn main` is a
    // generated wrapper that gives it a large stack (see `MAIN_WRAPPER`).
    if base == "main" && !ctx.native_fns.contains(name) {
        "main__user".to_string()
    } else if runtime_fn_names().contains(&base) && !ctx.native_fns.contains(name) {
        format!("{base}__user")
    } else {
        base
    }
}

pub fn runtime_header() -> String {
    r##"
// Borrowing reads: `xs[i]`, `o.items[i].name` and `len(xs)` look through a
// chain of places by reference, so only the final element is ever cloned
// (reading by value used to clone the whole list on every access).
pub fn __ox_fld<'a>(v: &'a DynamicValue, name: &str) -> &'a DynamicValue {
    match v {
        DynamicValue::Struct(struct_name, fields) => fields
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v)
            .unwrap_or_else(|| panic!("no field `{}` on struct `{}`", name, struct_name)),
        // `m.key` on a Map reads `m["key"]` (how http_serve delivers a `Request`).
        DynamicValue::Map(m) => m
            .get(&DynamicValue::Str(name.to_string()))
            .unwrap_or_else(|| panic!("no key `{}` in map", name)),
        other => panic!("type error: cannot access field `{}` on {:?}", name, other),
    }
}
/// An index as a `usize` that is out of every range when it is negative or too
/// big for the target: `i as usize` wraps (to 0 for 2^32 on wasm32), so an
/// out-of-range Int silently addressed an element.
pub fn __ox_uidx(i: i64) -> usize {
    if i < 0 || (i as u64) > usize::MAX as u64 { usize::MAX } else { i as usize }
}
pub fn __ox_idx<'a>(v: &'a DynamicValue, key: DynamicValue) -> std::borrow::Cow<'a, DynamicValue> {
    match v {
        DynamicValue::Map(entries) => std::borrow::Cow::Borrowed(
            entries
                .get(&key)
                .unwrap_or_else(|| panic!("no entry for key {:?}", key)),
        ),
        DynamicValue::List(items) | DynamicValue::Tuple(items) => {
            let i = key.as_i64();
            if __ox_uidx(i) >= items.len() {
                panic!("index {} out of bounds (len {})", i, items.len());
            }
            std::borrow::Cow::Borrowed(&items[__ox_uidx(i)])
        }
        other => std::borrow::Cow::Owned(other.index(key.as_i64())),
    }
}
pub fn __ox_len(v: &DynamicValue) -> DynamicValue {
    match v {
        DynamicValue::List(items) | DynamicValue::Tuple(items) => DynamicValue::Int(items.len() as i64),
        DynamicValue::Str(s) => DynamicValue::Int(s.chars().count() as i64),
        DynamicValue::Map(entries) => DynamicValue::Int(entries.len() as i64),
        other => panic!("type error: len() expects a List, String, or Map, got {:?}", other),
    }
}

// Mutable access to one element / field, for `xs[i] = v` and `o.p.x = v`.
pub fn __ox_vec_index_mut(items: &mut Vec<DynamicValue>, i: DynamicValue) -> &mut DynamicValue {
    let i = i.as_i64();
    let len = items.len();
    if __ox_uidx(i) >= len {
        panic!("index {} out of bounds (len {})", i, len);
    }
    &mut items[__ox_uidx(i)]
}
pub fn __ox_index_mut(v: &mut DynamicValue, i: DynamicValue) -> &mut DynamicValue {
    match v {
        // `m[key] = v` inserts the key when it is missing.
        DynamicValue::Map(entries) => {
            entries.entry_mut(i)
        }
        DynamicValue::List(items) => __ox_vec_index_mut(items, i),
        DynamicValue::Str(_) => panic!("type error: a String can't be assigned into by index"),
        DynamicValue::Tuple(_) => panic!("type error: a tuple can't be assigned into by index"),
        other => panic!("type error: cannot index into {:?}", other),
    }
}
pub fn __ox_field_mut<'a>(v: &'a mut DynamicValue, name: &str) -> &'a mut DynamicValue {
    match v {
        DynamicValue::Struct(struct_name, fields) => match fields.iter_mut().find(|(n, _)| n == name) {
            Some(entry) => &mut entry.1,
            None => panic!("no field `{}` on struct `{}`", name, struct_name),
        },
        other => panic!("type error: cannot access field `{}` on {:?}", name, other),
    }
}

// Stack guard: the generated `main` runs the program on a big-stack thread and
// records where that stack starts; every user function entry calls
// `__ox_stack_check`, so unbounded recursion becomes a readable panic (exit
// code 101) rather than a native stack-overflow abort. Base 0 (wasm, or the
// thread could not be created) disables the check.
const __OX_STACK_BUDGET: usize = (1 << 30) - (32 << 20);
thread_local! { static __OX_STACK_BASE: std::cell::Cell<usize> = std::cell::Cell::new(0); }
pub fn __ox_set_stack_base() {
    let marker = 0u8;
    __OX_STACK_BASE.with(|b| b.set(&marker as *const u8 as usize));
}
#[inline]
pub fn __ox_stack_check() {
    let base = __OX_STACK_BASE.with(|b| b.get());
    if base != 0 {
        let marker = 0u8;
        let here = &marker as *const u8 as usize;
        if base.wrapping_sub(here) > __OX_STACK_BUDGET {
            panic!("recursion limit exceeded: the call stack is full (unbounded recursion?)");
        }
    }
}

// Compile-time proof that values can cross threads: if a non-thread-safe field is
// ever added to DynamicValue, every generated program stops compiling here.
#[allow(dead_code)]
const _: fn() = || { fn assert_send_sync<T: Send + Sync>() {} assert_send_sync::<DynamicValue>(); };

// A shared, lockable cell for variables a closure captures and mutates. It keeps
// the `borrow()` / `borrow_mut()` spelling the generated code already uses, but is
// an `Arc<Mutex<T>>` so closures (and the values holding them) are Send + Sync.
// A panic in one thread must not poison the cell for the others.
pub struct OxCell<T>(std::sync::Arc<std::sync::Mutex<T>>);
impl<T> Clone for OxCell<T> {
    fn clone(&self) -> Self { OxCell(self.0.clone()) }
}
impl<T> OxCell<T> {
    pub fn new(v: T) -> Self { OxCell(std::sync::Arc::new(std::sync::Mutex::new(v))) }
    pub fn borrow(&self) -> std::sync::MutexGuard<'_, T> { self.0.lock().unwrap_or_else(|e| e.into_inner()) }
    pub fn borrow_mut(&self) -> std::sync::MutexGuard<'_, T> { self.0.lock().unwrap_or_else(|e| e.into_inner()) }
}

// A first-class function value: Rc gives cheap Clone regardless of the
// underlying closure's own Cloneness (dyn Fn can't derive it), and the
// manual Debug/PartialEq/PartialOrd impls below let DynamicValue keep
// deriving all three despite wrapping a trait object that implements none
// of them itself.
#[derive(Clone)]
pub struct OxFn(std::sync::Arc<dyn Fn(Vec<DynamicValue>) -> DynamicValue + Send + Sync>);

impl OxFn {
    pub fn new(f: impl Fn(Vec<DynamicValue>) -> DynamicValue + Send + Sync + 'static) -> Self {
        OxFn(std::sync::Arc::new(f))
    }
    pub fn call(&self, args: Vec<DynamicValue>) -> DynamicValue {
        (self.0)(args)
    }
}

impl std::fmt::Debug for OxFn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "<function>")
    }
}

impl PartialEq for OxFn {
    fn eq(&self, _other: &Self) -> bool {
        false
    }
}

impl PartialOrd for OxFn {
    fn partial_cmp(&self, _other: &Self) -> Option<std::cmp::Ordering> {
        None
    }
}

// A List's elements, shared copy-on-write: cloning a list (which every
// by-value use of a variable, argument or struct field does) is O(1), and the
// first mutation of a shared list copies it. Derefs to `Vec<DynamicValue>`.
#[derive(Clone, Debug, PartialEq, PartialOrd)]
pub struct OxList(std::sync::Arc<Vec<DynamicValue>>);
impl OxList {
    pub fn into_vec(self) -> Vec<DynamicValue> {
        match std::sync::Arc::try_unwrap(self.0) {
            Ok(v) => v,
            Err(shared) => (*shared).clone(),
        }
    }
}
impl std::iter::FromIterator<DynamicValue> for OxList {
    fn from_iter<I: IntoIterator<Item = DynamicValue>>(iter: I) -> Self {
        OxList(std::sync::Arc::new(iter.into_iter().collect()))
    }
}
impl From<Vec<DynamicValue>> for OxList {
    fn from(v: Vec<DynamicValue>) -> Self {
        OxList(std::sync::Arc::new(v))
    }
}
impl std::ops::Deref for OxList {
    type Target = Vec<DynamicValue>;
    fn deref(&self) -> &Vec<DynamicValue> {
        &self.0
    }
}
impl std::ops::DerefMut for OxList {
    fn deref_mut(&mut self) -> &mut Vec<DynamicValue> {
        std::sync::Arc::make_mut(&mut self.0)
    }
}

// A Map's entries: a hash-indexed, insertion-ordered table shared
// copy-on-write (cloning a map is O(1); the first write to a shared map
// copies it), like `OxList`. `entries` keeps insertion order (a removed
// entry leaves a `None` hole that the next rebuild squeezes out); `table` is
// an open-addressing index (linear probing, 0 = empty, n = entry n-1) keyed
// by a hash of the *canonical* key form, see `__ox_hash_into`/`__ox_key_eq`.
#[derive(Clone, Debug)]
pub struct OxMap(std::sync::Arc<OxMapData>);
#[derive(Clone, Debug, Default)]
pub struct OxMapData {
    entries: Vec<Option<(u64, DynamicValue, DynamicValue)>>,
    table: Vec<u32>,
    live: usize,
}
// Float keys: NaN is rejected; a float with an integral value (including
// -0.0) is the same key as the equal Int; any other float is its exact bits.
// (Map keys do NOT use `==`'s 1e-9 tolerance: it cannot back a hash.)
fn __ox_float_key(f: f64) -> Result<i64, u64> {
    if f.is_nan() {
        panic!("type error: NaN can't be used as a map key");
    }
    if f.fract() == 0.0 && f.abs() < 9.0e18 {
        Ok(f as i64)
    } else {
        Err(f.to_bits())
    }
}
fn __ox_hash_into(v: &DynamicValue, h: &mut std::collections::hash_map::DefaultHasher) {
    use std::hash::Hash;
    match v {
        DynamicValue::Int(i) => { 0u8.hash(h); i.hash(h); }
        DynamicValue::Float(f) => match __ox_float_key(*f) {
            Ok(i) => { 0u8.hash(h); i.hash(h); }
            Err(bits) => { 1u8.hash(h); bits.hash(h); }
        },
        DynamicValue::Str(s) => { 2u8.hash(h); s.hash(h); }
        DynamicValue::Bool(b) => { 3u8.hash(h); b.hash(h); }
        DynamicValue::None => { 4u8.hash(h); }
        DynamicValue::List(items) | DynamicValue::Tuple(items) => {
            (if matches!(v, DynamicValue::List(_)) { 5u8 } else { 6u8 }).hash(h);
            items.len().hash(h);
            for x in items.iter() { __ox_hash_into(x, h); }
        }
        DynamicValue::Struct(n, fields) => {
            7u8.hash(h);
            n.hash(h);
            for (fname, x) in fields.iter() { fname.hash(h); __ox_hash_into(x, h); }
        }
        DynamicValue::Enum(n, variant, payload) => {
            8u8.hash(h);
            n.hash(h);
            variant.hash(h);
            payload.len().hash(h);
            for x in payload.iter() { __ox_hash_into(x, h); }
        }
        DynamicValue::Map(_) | DynamicValue::Function(_) => panic!("type error: a Map or Function can't be used as a map key"),
    }
}
fn __ox_hash_key(v: &DynamicValue) -> u64 {
    use std::hash::Hasher;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    __ox_hash_into(v, &mut h);
    h.finish()
}
fn __ox_key_eq(a: &DynamicValue, b: &DynamicValue) -> bool {
    type V = DynamicValue;
    match (a, b) {
        (V::Int(x), V::Int(y)) => x == y,
        (V::Float(x), V::Float(y)) => __ox_float_key(*x) == __ox_float_key(*y),
        (V::Int(x), V::Float(y)) | (V::Float(y), V::Int(x)) => __ox_float_key(*y) == Ok(*x),
        (V::Str(x), V::Str(y)) => x == y,
        (V::Bool(x), V::Bool(y)) => x == y,
        (V::None, V::None) => true,
        (V::List(x), V::List(y)) | (V::Tuple(x), V::Tuple(y)) => {
            x.len() == y.len() && x.iter().zip(y.iter()).all(|(p, q)| __ox_key_eq(p, q))
        }
        (V::Struct(an, af), V::Struct(bn, bf)) => {
            an == bn && af.len() == bf.len()
                && af.iter().zip(bf.iter()).all(|((n1, x), (n2, y))| n1 == n2 && __ox_key_eq(x, y))
        }
        (V::Enum(an, av, ap), V::Enum(bn, bv, bp)) => {
            an == bn && av == bv && ap.len() == bp.len() && ap.iter().zip(bp.iter()).all(|(x, y)| __ox_key_eq(x, y))
        }
        _ => false,
    }
}
impl OxMapData {
    fn find(&self, h: u64, key: &DynamicValue) -> Option<usize> {
        if self.table.is_empty() {
            return None;
        }
        let mask = self.table.len() - 1;
        let mut i = (h as usize) & mask;
        loop {
            let slot = self.table[i];
            if slot == 0 {
                return None;
            }
            if let Some((eh, k, _)) = &self.entries[(slot - 1) as usize] {
                if *eh == h && __ox_key_eq(k, key) {
                    return Some((slot - 1) as usize);
                }
            }
            i = (i + 1) & mask;
        }
    }
    fn rebuild(&mut self, want: usize) {
        self.entries.retain(|e| e.is_some());
        let mut cap = 8;
        while cap < want * 4 {
            cap *= 2;
        }
        self.table = vec![0; cap];
        let mask = cap - 1;
        for (idx, e) in self.entries.iter().enumerate() {
            if let Some((h, _, _)) = e {
                let mut i = (*h as usize) & mask;
                while self.table[i] != 0 {
                    i = (i + 1) & mask;
                }
                self.table[i] = (idx + 1) as u32;
            }
        }
    }
    fn push_new(&mut self, h: u64, key: DynamicValue, val: DynamicValue) -> usize {
        if (self.entries.len() + 1) * 2 > self.table.len() {
            self.rebuild(self.live + 1);
        }
        let mask = self.table.len() - 1;
        let mut i = (h as usize) & mask;
        while self.table[i] != 0 {
            i = (i + 1) & mask;
        }
        self.entries.push(Some((h, key, val)));
        self.table[i] = self.entries.len() as u32;
        self.live += 1;
        self.entries.len() - 1
    }
}
impl OxMap {
    pub fn new() -> OxMap {
        OxMap(std::sync::Arc::new(OxMapData::default()))
    }
    pub fn len(&self) -> usize {
        self.0.live
    }
    pub fn get(&self, key: &DynamicValue) -> Option<&DynamicValue> {
        let h = __ox_hash_key(key);
        self.0.find(h, key).map(|i| &self.0.entries[i].as_ref().unwrap().2)
    }
    pub fn contains(&self, key: &DynamicValue) -> bool {
        self.0.find(__ox_hash_key(key), key).is_some()
    }
    pub fn insert(&mut self, key: DynamicValue, val: DynamicValue) {
        *self.entry_mut(key) = val;
    }
    /// The value slot for `key`, inserting `None` first when it is missing.
    pub fn entry_mut(&mut self, key: DynamicValue) -> &mut DynamicValue {
        let h = __ox_hash_key(&key);
        let data = std::sync::Arc::make_mut(&mut self.0);
        let idx = match data.find(h, &key) {
            Some(i) => i,
            None => data.push_new(h, key, DynamicValue::None),
        };
        &mut data.entries[idx].as_mut().unwrap().2
    }
    pub fn remove(&mut self, key: &DynamicValue) {
        let h = __ox_hash_key(key);
        if self.0.find(h, key).is_none() {
            return;
        }
        let data = std::sync::Arc::make_mut(&mut self.0);
        if let Some(i) = data.find(h, key) {
            data.entries[i] = None;
            data.live -= 1;
            if data.live == 0 {
                data.entries.clear();
                data.table.clear();
            }
        }
    }
    pub fn iter(&self) -> impl Iterator<Item = (&DynamicValue, &DynamicValue)> {
        self.0.entries.iter().filter_map(|e| e.as_ref().map(|(_, k, v)| (k, v)))
    }
    pub fn into_pairs(self) -> Vec<(DynamicValue, DynamicValue)> {
        let data = match std::sync::Arc::try_unwrap(self.0) {
            Ok(d) => d,
            Err(shared) => (*shared).clone(),
        };
        data.entries.into_iter().flatten().map(|(_, k, v)| (k, v)).collect()
    }
}
impl PartialEq for OxMap {
    fn eq(&self, other: &Self) -> bool {
        // Maps are equal when they bind the same keys to equal values, whatever
        // order the keys were inserted in (printing and iteration keep it).
        std::sync::Arc::ptr_eq(&self.0, &other.0)
            || (self.len() == other.len() && self.iter().all(|(k, v)| other.get(k).is_some_and(|ov| ov == v)))
    }
}
impl PartialOrd for OxMap {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        self.iter().collect::<Vec<_>>().partial_cmp(&other.iter().collect::<Vec<_>>())
    }
}

#[derive(Clone, Debug)]
pub enum DynamicValue {
    Int(i64),
    Float(f64),
    Str(String),
    Bool(bool),
    List(OxList),
    // A fixed-size positional group: `(1, "a")`. Unlike `List` it prints in
    // parentheses and is only ever indexed, destructured or matched.
    Tuple(OxList),
    // Vec<(field name, value)>, not a HashMap, so this still derives
    // PartialOrd (needed for </>/<=/>= between DynamicValues elsewhere)
    // and preserves declaration order for Debug/to_string output.
    Struct(String, Vec<(String, DynamicValue)>),
    // (enum type name, variant name, positional payload) — mirrors
    // `Struct`'s shape; `match` (see `emit_match`) dispatches on the
    // variant-name string at runtime.
    Enum(String, String, Vec<DynamicValue>),
    // A hash-indexed, insertion-ordered map (see `OxMap`).
    Map(OxMap),
    Function(OxFn),
    None,
}

impl std::ops::Add for DynamicValue {
    type Output = DynamicValue;
    fn add(self, other: DynamicValue) -> DynamicValue {
        match (self, other) {
            (DynamicValue::Int(a), DynamicValue::Int(b)) => DynamicValue::Int(a + b),
            (DynamicValue::Float(a), DynamicValue::Float(b)) => DynamicValue::Float(a + b),
            (DynamicValue::Str(a), DynamicValue::Str(b)) => DynamicValue::Str(a + &b),
            (l, r) => {
                let (lk, rk) = (l.kind_name(), r.kind_name());
                __ox_dispatch_op("__add__", l, Some(r)).unwrap_or_else(|| panic!("type error in +: cannot apply it to {} and {}", lk, rk))
            }
        }
    }
}

impl std::ops::Sub for DynamicValue {
    type Output = DynamicValue;
    fn sub(self, other: DynamicValue) -> DynamicValue {
        match (self, other) {
            (DynamicValue::Int(a), DynamicValue::Int(b)) => DynamicValue::Int(a - b),
            (DynamicValue::Float(a), DynamicValue::Float(b)) => DynamicValue::Float(a - b),
            (l, r) => {
                let (lk, rk) = (l.kind_name(), r.kind_name());
                __ox_dispatch_op("__sub__", l, Some(r)).unwrap_or_else(|| panic!("type error in -: cannot apply it to {} and {}", lk, rk))
            }
        }
    }
}

impl std::ops::Mul for DynamicValue {
    type Output = DynamicValue;
    fn mul(self, other: DynamicValue) -> DynamicValue {
        match (self, other) {
            (DynamicValue::Int(a), DynamicValue::Int(b)) => DynamicValue::Int(a * b),
            (DynamicValue::Float(a), DynamicValue::Float(b)) => DynamicValue::Float(a * b),
            (l, r) => {
                let (lk, rk) = (l.kind_name(), r.kind_name());
                __ox_dispatch_op("__mul__", l, Some(r)).unwrap_or_else(|| panic!("type error in *: cannot apply it to {} and {}", lk, rk))
            }
        }
    }
}

impl std::ops::Div for DynamicValue {
    type Output = DynamicValue;
    fn div(self, other: DynamicValue) -> DynamicValue {
        match (self, other) {
            (DynamicValue::Int(a), DynamicValue::Int(b)) => DynamicValue::Int(a / b),
            (DynamicValue::Float(a), DynamicValue::Float(b)) => DynamicValue::Float(a / b),
            (l, r) => {
                let (lk, rk) = (l.kind_name(), r.kind_name());
                __ox_dispatch_op("__div__", l, Some(r)).unwrap_or_else(|| panic!("type error in /: cannot apply it to {} and {}", lk, rk))
            }
        }
    }
}

impl std::ops::Rem for DynamicValue {
    type Output = DynamicValue;
    fn rem(self, other: DynamicValue) -> DynamicValue {
        match (self, other) {
            (DynamicValue::Int(a), DynamicValue::Int(b)) => DynamicValue::Int(a % b),
            (DynamicValue::Float(a), DynamicValue::Float(b)) => DynamicValue::Float(a % b),
            (l, r) => panic!("type error in %: cannot apply it to {} and {}", l.kind_name(), r.kind_name()),
        }
    }
}

impl std::ops::Neg for DynamicValue {
    type Output = DynamicValue;
    fn neg(self) -> DynamicValue {
        match self {
            DynamicValue::Int(a) => DynamicValue::Int(-a),
            DynamicValue::Float(a) => DynamicValue::Float(-a),
            other => __ox_dispatch_op("__neg__", other, None).unwrap_or_else(|| panic!("type error in unary -")),
        }
    }
}

impl PartialEq for DynamicValue {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (DynamicValue::Int(a), DynamicValue::Int(b)) => a == b,
            // `==` first (infinities: `inf - inf` is NaN), then the tolerance.
            (DynamicValue::Float(a), DynamicValue::Float(b)) => a == b || (a - b).abs() < 1e-9,
            // `<` already compares Int with Float numerically; `==` must agree.
            (DynamicValue::Int(a), DynamicValue::Float(b)) | (DynamicValue::Float(b), DynamicValue::Int(a)) => {
                let a = *a as f64;
                a == *b || (a - b).abs() < 1e-9
            }
            (DynamicValue::Str(a), DynamicValue::Str(b)) => a == b,
            (DynamicValue::Bool(a), DynamicValue::Bool(b)) => a == b,
            (DynamicValue::List(a), DynamicValue::List(b)) => a == b,
            (DynamicValue::Tuple(a), DynamicValue::Tuple(b)) => a == b,
            (DynamicValue::Struct(an, af), DynamicValue::Struct(bn, bf)) => {
                // A struct that defines `__eq__` decides for itself; any other
                // struct is equal when every field is.
                if an == bn {
                    if let Some(answer) = __ox_dispatch_op("__eq__", self.clone(), Some(other.clone())) {
                        return answer.is_truthy();
                    }
                }
                an == bn && af == bf
            }
            (DynamicValue::Enum(an, av, ap), DynamicValue::Enum(bn, bv, bp)) => an == bn && av == bv && ap == bp,
            (DynamicValue::Map(a), DynamicValue::Map(b)) => a == b,
            (DynamicValue::None, DynamicValue::None) => true,
            _ => false,
        }
    }
}

impl PartialOrd for DynamicValue {
    // `<`, `<=`, `>` and `>=` on two Ints are the hottest comparisons in
    // loops; answer them without building an `Ordering`.
    #[inline]
    fn lt(&self, other: &Self) -> bool {
        match (self, other) {
            (DynamicValue::Int(a), DynamicValue::Int(b)) => a < b,
            _ => self.partial_cmp(other).is_some_and(|o| o.is_lt()),
        }
    }
    #[inline]
    fn le(&self, other: &Self) -> bool {
        match (self, other) {
            (DynamicValue::Int(a), DynamicValue::Int(b)) => a <= b,
            _ => self.partial_cmp(other).is_some_and(|o| o.is_le()),
        }
    }
    #[inline]
    fn gt(&self, other: &Self) -> bool {
        match (self, other) {
            (DynamicValue::Int(a), DynamicValue::Int(b)) => a > b,
            _ => self.partial_cmp(other).is_some_and(|o| o.is_gt()),
        }
    }
    #[inline]
    fn ge(&self, other: &Self) -> bool {
        match (self, other) {
            (DynamicValue::Int(a), DynamicValue::Int(b)) => a >= b,
            _ => self.partial_cmp(other).is_some_and(|o| o.is_ge()),
        }
    }
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        type V = DynamicValue;
        // Values of different kinds (other than Int with Float), different
        // structs or different enums have no order: `1 < "x"` used to be
        // `true` by an internal ranking of kinds, while `sort([1, "a"])`
        // panicked. Both are a type error now, as `+` on them is.
        fn unordered(a: &DynamicValue, b: &DynamicValue) -> ! {
            panic!("type error: cannot order {} and {} with < > <= >=", a.kind_name(), b.kind_name())
        }
        match (self, other) {
            (V::Int(a), V::Int(b)) => a.partial_cmp(b),
            (V::Float(a), V::Float(b)) => a.partial_cmp(b),
            // Int and Float compare by value, as `==` does.
            (V::Int(a), V::Float(b)) => (*a as f64).partial_cmp(b),
            (V::Float(a), V::Int(b)) => a.partial_cmp(&(*b as f64)),
            (V::Str(a), V::Str(b)) => a.partial_cmp(b),
            (V::Bool(a), V::Bool(b)) => a.partial_cmp(b),
            (V::List(a), V::List(b)) | (V::Tuple(a), V::Tuple(b)) => a.partial_cmp(b),
            (V::Struct(an, af), V::Struct(bn, bf)) => {
                // A struct that defines `__lt__` orders by it: less when
                // `self < other`, greater when `other < self`, else equal.
                // That one method gives `<`, `>`, `<=` and `>=`.
                if an == bn {
                    if let Some(less) = __ox_dispatch_op("__lt__", self.clone(), Some(other.clone())) {
                        if less.is_truthy() {
                            return Some(std::cmp::Ordering::Less);
                        }
                        let greater = __ox_dispatch_op("__lt__", other.clone(), Some(self.clone()))
                            .is_some_and(|g| g.is_truthy());
                        return Some(if greater { std::cmp::Ordering::Greater } else { std::cmp::Ordering::Equal });
                    }
                }
                if an != bn {
                    unordered(self, other);
                }
                af.partial_cmp(bf)
            }
            (V::Enum(an, av, ap), V::Enum(bn, bv, bp)) => {
                if an != bn {
                    unordered(self, other);
                }
                // Variants order as declared (`Red < Green < Blue`), then by
                // payload; `__ox_variant_index` is generated per program.
                match (__ox_variant_index(an, av), __ox_variant_index(bn, bv)) {
                    (Some(ai), Some(bi)) => (ai, ap).partial_cmp(&(bi, bp)),
                    _ => (av, ap).partial_cmp(&(bv, bp)),
                }
            }
            (V::Map(a), V::Map(b)) => a.partial_cmp(b),
            (V::Function(a), V::Function(b)) => a.partial_cmp(b),
            (V::None, V::None) => Some(std::cmp::Ordering::Equal),
            _ => unordered(self, other),
        }
    }
}

impl DynamicValue {
    pub fn list(items: Vec<DynamicValue>) -> DynamicValue {
        DynamicValue::List(items.into())
    }

    pub fn tuple(items: Vec<DynamicValue>) -> DynamicValue {
        DynamicValue::Tuple(items.into())
    }

    pub fn is_truthy(&self) -> bool {
        match self {
            DynamicValue::Bool(b) => *b,
            DynamicValue::None => false,
            _ => true,
        }
    }

    pub fn to_string(&self) -> String {
        match self {
            DynamicValue::Int(n) => n.to_string(),
            DynamicValue::Float(n) => {
                // The shortest digits that read back as the same value, with
                // `.0` added to a whole number (`3.0`). The `==` tolerance
                // must not leak in here: `1e-10` is not `0.0`.
                let s = format!("{}", n);
                if n.is_finite() && !s.contains('.') { format!("{s}.0") } else { s }
            }
            DynamicValue::Str(s) => s.clone(),
            DynamicValue::Bool(b) => {
                if *b { "true".into() } else { "false".into() }
            }
            DynamicValue::None => "None".into(),
            DynamicValue::List(items) => {
                let parts: Vec<String> = items.iter().map(|v| v.to_string()).collect();
                format!("[{}]", parts.join(", "))
            }
            DynamicValue::Tuple(items) => {
                let parts: Vec<String> = items.iter().map(|v| v.to_string()).collect();
                if items.len() == 1 {
                    format!("({},)", parts[0])
                } else {
                    format!("({})", parts.join(", "))
                }
            }
            DynamicValue::Struct(name, fields) => {
                let parts: Vec<String> = fields
                    .iter()
                    .map(|(k, v)| format!("{}: {}", k, v.to_string()))
                    .collect();
                format!("{} {{ {} }}", name, parts.join(", "))
            }
            DynamicValue::Enum(_, variant, payload) => {
                if payload.is_empty() {
                    variant.clone()
                } else {
                    let parts: Vec<String> = payload.iter().map(|v| v.to_string()).collect();
                    format!("{}({})", variant, parts.join(", "))
                }
            }
            DynamicValue::Map(entries) => {
                let parts: Vec<String> = entries
                    .iter()
                    .map(|(k, v)| format!("{}: {}", k.to_string(), v.to_string()))
                    .collect();
                format!("{{{}}}", parts.join(", "))
            }
            DynamicValue::Function(_) => "<function>".into(),
        }
    }

    /// A short name for the kind of value, for error messages.
    pub fn kind_name(&self) -> String {
        match self {
            DynamicValue::Int(_) => "Int".into(),
            DynamicValue::Float(_) => "Float".into(),
            DynamicValue::Str(_) => "String".into(),
            DynamicValue::Bool(_) => "Bool".into(),
            DynamicValue::List(_) => "List".into(),
            DynamicValue::Tuple(_) => "Tuple".into(),
            DynamicValue::Struct(n, _) => n.clone(),
            DynamicValue::Enum(n, _, _) => n.clone(),
            DynamicValue::Map(_) => "Map".into(),
            DynamicValue::Function(_) => "Function".into(),
            DynamicValue::None => "None".into(),
        }
    }

    pub fn enum_variant_name(&self) -> &str {
        match self {
            DynamicValue::Enum(_, variant, _) => variant.as_str(),
            // `None` (end of a chain, a missing lookup, `Option::None()`)
            // matches a `None()` pattern and no other variant, so it falls
            // through to a `_` arm instead of panicking.
            DynamicValue::None => "None",
            // Any other value (an Int from `find(..)`, a String, ...) is not
            // a variant of anything, so a variant pattern simply doesn't
            // match it and matching moves on to the next arm.
            _ => "",
        }
    }

    pub fn enum_payload(&self) -> &Vec<DynamicValue> {
        match self {
            DynamicValue::Enum(_, _, payload) => payload,
            other => panic!("type error: expected an enum value, got {:?}", other),
        }
    }

    pub fn as_i64(&self) -> i64 {
        match self {
            DynamicValue::Int(n) => *n,
            _ => panic!("type error: expected Int, got {:?}", self),
        }
    }

    pub fn as_f64(&self) -> f64 {
        match self {
            DynamicValue::Float(n) => *n,
            DynamicValue::Int(n) => *n as f64,
            _ => panic!("type error: expected Float, got {:?}", self),
        }
    }

    pub fn as_bool(&self) -> bool {
        match self {
            DynamicValue::Bool(b) => *b,
            _ => panic!("type error: expected Bool, got {:?}", self),
        }
    }

    pub fn as_string(&self) -> String {
        match self {
            DynamicValue::Str(s) => s.clone(),
            _ => panic!("type error: expected Str, got {:?}", self),
        }
    }

    pub fn index(&self, i: i64) -> DynamicValue {
        match self {
            DynamicValue::List(items) | DynamicValue::Tuple(items) => items
                .get(__ox_uidx(i))
                .cloned()
                .unwrap_or_else(|| panic!("index {} out of bounds (len {})", i, items.len())),
            DynamicValue::Str(s) => {
                // ASCII (the common case) indexes by byte; otherwise walk the
                // characters without collecting them into a Vec.
                // Only the prefix up to `i` has to be ASCII for byte `i` to be
                // character `i`.
                let bytes = s.as_bytes();
                let u = __ox_uidx(i);
                let found = if u < bytes.len() && bytes[..=u].is_ascii() {
                    Some(s[u..u + 1].to_string())
                } else {
                    (u != usize::MAX).then_some(u).and_then(|i| s.chars().nth(i)).map(|c| c.to_string())
                };
                found.map(DynamicValue::Str).unwrap_or_else(|| {
                    panic!("index {} out of bounds (len {})", i, s.chars().count())
                })
            }
            other => panic!("type error: cannot index into {:?}", other),
        }
    }

    /// `target[key]` where the key may be any value: a Map is looked up by
    /// key, anything else is indexed by an Int.
    pub fn index_any(&self, key: DynamicValue) -> DynamicValue {
        match self {
            DynamicValue::Map(entries) => entries
                .get(&key)
                .cloned()
                .unwrap_or_else(|| panic!("no entry for key {:?}", key)),
            _ => self.index(key.as_i64()),
        }
    }

    pub fn tuple_items(&self) -> &Vec<DynamicValue> {
        match self {
            DynamicValue::Tuple(items) => items,
            other => panic!("type error: expected a tuple, got {:?}", other),
        }
    }

    pub fn is_struct_named(&self, name: &str) -> bool {
        matches!(self, DynamicValue::Struct(n, _) if n == name)
    }

    pub fn has_payload_len(&self, n: usize) -> bool {
        match self {
            DynamicValue::Enum(_, _, payload) => payload.len() == n,
            DynamicValue::None => n == 0,
            _ => false,
        }
    }

    pub fn is_tuple_of(&self, n: usize) -> bool {
        matches!(self, DynamicValue::Tuple(items) if items.len() == n)
    }

    pub fn into_list(self) -> Vec<DynamicValue> {
        match self {
            DynamicValue::List(items) => items.into_vec(),
            other => panic!("type error: expected List, got {:?}", other),
        }
    }

    pub fn field(&self, name: &str) -> DynamicValue {
        match self {
            DynamicValue::Struct(struct_name, fields) => fields
                .iter()
                .find(|(n, _)| n == name)
                .map(|(_, v)| v.clone())
                .unwrap_or_else(|| panic!("no field `{}` on struct `{}`", name, struct_name)),
            DynamicValue::Map(m) => m
                .get(&DynamicValue::Str(name.to_string()))
                .cloned()
                .unwrap_or_else(|| panic!("no key `{}` in map", name)),
            other => panic!("type error: cannot access field `{}` on {:?}", name, other),
        }
    }

    /// An Int becomes the Float of the same value; anything else is unchanged.
    /// Used where a Float is declared (struct fields, enum payloads) so that
    /// `S(f: 3)` and `s.f = 3` hold `3.0`, as arguments and returns already do.
    pub fn widen_int(self) -> DynamicValue {
        match self {
            DynamicValue::Int(n) => DynamicValue::Float(n as f64),
            other => other,
        }
    }

    /// Widens the Ints inside a value to Floats where `spec` says a Float is
    /// declared: `F` a Float, `-` leave alone, `L<spec>` every list element,
    /// `T(<spec>,<spec>..)` each tuple position. Used for annotated `let`s
    /// (`let xs: List<Float> = [1, 2]`).
    pub fn widen_by(self, spec: &str) -> DynamicValue {
        fn end_of(b: &[u8], i: usize) -> usize {
            match b[i] {
                b'L' => end_of(b, i + 1),
                b'T' => {
                    let mut j = i + 2;
                    loop {
                        j = end_of(b, j);
                        if b[j] == b')' {
                            return j + 1;
                        }
                        j += 1;
                    }
                }
                _ => i + 1,
            }
        }
        fn go(v: DynamicValue, b: &[u8], i: usize) -> DynamicValue {
            match (b[i], v) {
                (b'F', DynamicValue::Int(n)) => DynamicValue::Float(n as f64),
                (b'L', DynamicValue::List(items)) => {
                    DynamicValue::list(items.iter().map(|x| go(x.clone(), b, i + 1)).collect())
                }
                (b'T', DynamicValue::Tuple(items)) => {
                    let mut j = i + 2;
                    let mut out = Vec::with_capacity(items.len());
                    for x in items.iter() {
                        out.push(go(x.clone(), b, j));
                        j = end_of(b, j);
                        if b[j] == b',' {
                            j += 1;
                        }
                    }
                    DynamicValue::tuple(out)
                }
                (_, other) => other,
            }
        }
        go(self, spec.as_bytes(), 0)
    }

    pub fn set_field(&mut self, name: &str, value: DynamicValue) {
        match self {
            DynamicValue::Struct(struct_name, fields) => match fields.iter_mut().find(|(n, _)| n == name) {
                Some(entry) => {
                    entry.1 = if __ox_is_float_field(struct_name, name) { value.widen_int() } else { value }
                }
                None => panic!("no field `{}` on struct `{}`", name, struct_name),
            },
            other => panic!("type error: cannot set field `{}` on {:?}", name, other),
        }
    }

    /// Runtime side of `expr as Type`. `ty` is a Rust type string as
    /// produced by `rust_type_for`; anything that isn't a primitive or
    /// `List` (a struct or generic type param) passes through unchanged.
    pub fn cast_to(&self, ty: &str) -> DynamicValue {
        fn fail<T>(v: &DynamicValue, ty: &str) -> T {
            panic!("cannot cast {} to {}", v.to_string(), ty)
        }
        match ty {
            "i32" | "i64" => DynamicValue::Int(match self {
                DynamicValue::Int(n) => *n,
                DynamicValue::Float(f) => *f as i64,
                DynamicValue::Bool(b) => *b as i64,
                DynamicValue::Str(s) => s.trim().parse().unwrap_or_else(|_| fail(self, ty)),
                _ => fail(self, ty),
            }),
            "f32" | "f64" => DynamicValue::Float(match self {
                DynamicValue::Int(n) => *n as f64,
                DynamicValue::Float(f) => *f,
                DynamicValue::Bool(b) => *b as i64 as f64,
                DynamicValue::Str(s) => s.trim().parse().unwrap_or_else(|_| fail(self, ty)),
                _ => fail(self, ty),
            }),
            "String" => DynamicValue::Str(self.to_string()),
            "bool" => DynamicValue::Bool(match self {
                DynamicValue::Bool(b) => *b,
                DynamicValue::Int(n) => *n != 0,
                DynamicValue::Float(f) => *f != 0.0,
                DynamicValue::Str(s) if s == "true" => true,
                DynamicValue::Str(s) if s == "false" => false,
                _ => fail(self, ty),
            }),
            "Vec<DynamicValue>" => match self {
                DynamicValue::List(_) => self.clone(),
                _ => fail(self, ty),
            },
            _ => self.clone(),
        }
    }

    pub fn call_fn(&self, args: Vec<DynamicValue>) -> DynamicValue {
        match self {
            DynamicValue::Function(f) => f.call(args),
            other => panic!("type error: expected a function, got {:?}", other),
        }
    }
}

pub fn print(val: DynamicValue) {
    println!("{}", val.to_string());
}

pub fn assert_expr(cond: bool, msg: String) {
    assert!(cond, "{}", msg);
}

pub fn range(a: DynamicValue, b: DynamicValue) -> DynamicValue {
    DynamicValue::List((a.as_i64()..b.as_i64()).map(DynamicValue::Int).collect())
}

pub fn tuple_arity(val: DynamicValue, n: i64) -> DynamicValue {
    match &val {
        DynamicValue::Tuple(items) if items.len() as i64 == n => DynamicValue::None,
        DynamicValue::Tuple(items) => panic!("type error: expected a tuple of {} element(s), got one with {}", n, items.len()),
        other => panic!("type error: expected a tuple of {} element(s), got {:?}", n, other),
    }
}

pub fn len(val: DynamicValue) -> DynamicValue {
    match val {
        DynamicValue::List(items) | DynamicValue::Tuple(items) => DynamicValue::Int(items.len() as i64),
        DynamicValue::Str(s) => DynamicValue::Int(s.chars().count() as i64),
        DynamicValue::Map(entries) => DynamicValue::Int(entries.len() as i64),
        other => panic!("type error: len() expects a List, String, or Map, got {:?}", other),
    }
}

// WASI/CLI builtins: expose std::env::args and stdin::read_line as first-class
// functions so oxidized programs can access them.
/// The program's command line. Under `oxidized run` the first element is the
/// `.ox` file that was run (passed in `OXIDIZED_PROGRAM`), not the temporary
/// binary in the build cache; a built binary run directly reports its own path.
pub fn __ox_args() -> DynamicValue {
    let mut args: Vec<DynamicValue> = std::env::args()
        .map(DynamicValue::Str)
        .collect();
    if let Ok(name) = std::env::var("OXIDIZED_PROGRAM") {
        if !name.is_empty() && !args.is_empty() {
            args[0] = DynamicValue::Str(name);
        }
    }
    DynamicValue::list(args)
}

pub fn __ox_read_line() -> DynamicValue {
    use std::io::BufRead;
    let stdin = std::io::stdin();
    let mut line = String::new();
    match stdin.lock().read_line(&mut line) {
        // 0 bytes read means end of input: `None`, so a program can tell it
        // apart from an empty line (`""`) and stop looping.
        Ok(0) => DynamicValue::None,
        Ok(_) => DynamicValue::Str(line.trim_end_matches(['\n', '\r']).to_string()),
        Err(e) => panic!("type error: read_line() failed: {}", e),
    }
}

// Functional-style push: returns a new list with `val` appended, rather
// than mutating `list` in place — fits the language's existing
// reassign-via-`let`/`=` idiom (e.g. `xs = push(xs, 4)`) without needing
// to thread `&mut` references through call codegen for one builtin.
pub fn push(list: DynamicValue, val: DynamicValue) -> DynamicValue {
    match list {
        DynamicValue::List(mut items) => {
            items.push(val);
            DynamicValue::List(items)
        }
        other => panic!("type error: push() expects a List, got {:?}", other),
    }
}

pub fn slice(val: DynamicValue, start: DynamicValue, end: DynamicValue) -> DynamicValue {
    let s = __ox_uidx(start.as_i64().max(0));
    let e = __ox_uidx(end.as_i64().max(0)).max(s);
    match val {
        DynamicValue::Str(str_val) => {
            if str_val.is_ascii() {
                let e = e.min(str_val.len());
                let s = s.min(e);
                DynamicValue::Str(str_val[s..e].to_string())
            } else {
                // Take characters s..e without collecting the whole string.
                DynamicValue::Str(str_val.chars().skip(s).take(e - s).collect())
            }
        }
        DynamicValue::List(items) => {
            let e = e.min(items.len());
            let s = s.min(e);
            DynamicValue::list(items[s..e].to_vec())
        }
        other => panic!("type error: slice() expects a List or String, got {:?}", other),
    }
}

pub fn map_new() -> DynamicValue {
    DynamicValue::Map(OxMap::new())
}

// Functional-style, like `push`: returns a new map with `key` bound to
// `val` (overwriting `key`'s old binding, if any) rather than mutating `m`
// in place.
pub fn map_set(m: DynamicValue, key: DynamicValue, val: DynamicValue) -> DynamicValue {
    match m {
        DynamicValue::Map(mut entries) => {
            entries.insert(key, val);
            DynamicValue::Map(entries)
        }
        other => panic!("type error: map_set() expects a Map, got {:?}", other),
    }
}

pub fn map_get(m: DynamicValue, key: DynamicValue) -> DynamicValue {
    match m {
        DynamicValue::Map(entries) => entries
            .get(&key)
            .cloned()
            .unwrap_or_else(|| panic!("map_get(): no entry for key {:?}", key)),
        other => panic!("type error: map_get() expects a Map, got {:?}", other),
    }
}

pub fn map_has(m: DynamicValue, key: DynamicValue) -> DynamicValue {
    match m {
        DynamicValue::Map(entries) => DynamicValue::Bool(entries.contains(&key)),
        other => panic!("type error: map_has() expects a Map, got {:?}", other),
    }
}

// Functional-style, like `push`/`map_set`: returns a new map with `key`
// (and its value) removed, a no-op if `key` isn't present.
pub fn map_remove(m: DynamicValue, key: DynamicValue) -> DynamicValue {
    match m {
        DynamicValue::Map(mut entries) => {
            entries.remove(&key);
            DynamicValue::Map(entries)
        }
        other => panic!("type error: map_remove() expects a Map, got {:?}", other),
    }
}

pub fn map_keys(m: DynamicValue) -> DynamicValue {
    match m {
        DynamicValue::Map(entries) => DynamicValue::List(entries.iter().map(|(k, _)| k.clone()).collect()),
        other => panic!("type error: map_keys() expects a Map, got {:?}", other),
    }
}

pub fn map_values(m: DynamicValue) -> DynamicValue {
    match m {
        DynamicValue::Map(entries) => DynamicValue::List(entries.iter().map(|(_, v)| v.clone()).collect()),
        other => panic!("type error: map_values() expects a Map, got {:?}", other),
    }
}

fn __ox_cmp(a: &DynamicValue, b: &DynamicValue) -> std::cmp::Ordering {
    use std::cmp::Ordering::Equal;
    match (a, b) {
        (DynamicValue::Int(x), DynamicValue::Int(y)) => x.cmp(y),
        (DynamicValue::Str(x), DynamicValue::Str(y)) => x.cmp(y),
        (DynamicValue::Bool(x), DynamicValue::Bool(y)) => x.cmp(y),
        (DynamicValue::Float(_), DynamicValue::Float(_) | DynamicValue::Int(_))
        | (DynamicValue::Int(_), DynamicValue::Float(_)) => a.as_f64().partial_cmp(&b.as_f64()).unwrap_or(Equal),
        // Structs of one type order by their `__lt__` (or field by field without one).
        (DynamicValue::Struct(x, _), DynamicValue::Struct(y, _)) if x == y => a.partial_cmp(b).unwrap_or(Equal),
        // Lists and tuples order element by element, and one enum's values
        // by declaration order, as `<` does.
        (DynamicValue::List(_), DynamicValue::List(_)) | (DynamicValue::Tuple(_), DynamicValue::Tuple(_)) => {
            a.partial_cmp(b).unwrap_or(Equal)
        }
        (DynamicValue::Enum(x, ..), DynamicValue::Enum(y, ..)) if x == y => a.partial_cmp(b).unwrap_or(Equal),
        _ => panic!("sort(): can't order {:?} against {:?}", a, b),
    }
}

/// A new list with the elements in ascending order (Ints and Floats together,
/// Strings, or Bools); stable. Panics on mixed or unorderable elements.
pub fn sort(list: DynamicValue) -> DynamicValue {
    match list {
        DynamicValue::List(mut items) => {
            items.sort_by(|a, b| __ox_cmp(a, b));
            DynamicValue::List(items)
        }
        other => panic!("type error: sort() expects a List, got {:?}", other),
    }
}

/// `sort_by(list, cmp)`: `cmp(a, b)` returns a negative Int when `a` comes
/// first, zero when they tie and a positive Int when `b` comes first.
pub fn sort_by(list: DynamicValue, cmp: DynamicValue) -> DynamicValue {
    match list {
        DynamicValue::List(mut items) => {
            items.sort_by(|a, b| cmp.call_fn(vec![a.clone(), b.clone()]).as_i64().cmp(&0));
            DynamicValue::List(items)
        }
        other => panic!("type error: sort_by() expects a List, got {:?}", other),
    }
}

pub fn reverse(val: DynamicValue) -> DynamicValue {
    match val {
        DynamicValue::List(mut items) => {
            items.reverse();
            DynamicValue::List(items)
        }
        DynamicValue::Str(s) => DynamicValue::Str(s.chars().rev().collect()),
        other => panic!("type error: reverse() expects a List or String, got {:?}", other),
    }
}

/// The sum of a list of numbers; `0` for an empty list. Ints and Floats may
/// be mixed (the total becomes a Float, as with `min`/`max`); anything else
/// is added with `+`, so overloaded `__add__` structs work too.
pub fn sum(list: DynamicValue) -> DynamicValue {
    match list {
        DynamicValue::List(items) => {
            let mut it = items.into_vec().into_iter();
            match it.next() {
                None => DynamicValue::Int(0),
                Some(first) => it.fold(first, |acc, x| match (acc, x) {
                    (DynamicValue::Int(a), DynamicValue::Float(b)) => DynamicValue::Float(a as f64 + b),
                    (DynamicValue::Float(a), DynamicValue::Int(b)) => DynamicValue::Float(a + b as f64),
                    (acc, x) => acc + x,
                }),
            }
        }
        other => panic!("type error: sum() expects a List, got {:?}", other),
    }
}

/// A String's characters, as a list of one-character Strings.
pub fn chars(s: DynamicValue) -> DynamicValue {
    DynamicValue::List(s.as_string().chars().map(|c| DynamicValue::Str(c.to_string())).collect())
}

/// The Unicode code point of a one-character String.
pub fn ord(s: DynamicValue) -> DynamicValue {
    let s = s.as_string();
    let mut it = s.chars();
    match (it.next(), it.next()) {
        (Some(c), None) => DynamicValue::Int(c as i64),
        _ => panic!("ord() expects a one-character String, got {:?}", s),
    }
}

/// The one-character String for a Unicode code point.
pub fn chr(n: DynamicValue) -> DynamicValue {
    let n = n.as_i64();
    match if (0..=0x10FFFF).contains(&n) { std::char::from_u32(n as u32) } else { None } {
        Some(c) => DynamicValue::Str(c.to_string()),
        None => panic!("chr(): {} is not a valid code point", n),
    }
}

/// The position of the first element of a list (or substring of a String)
/// equal to `needle`, or -1.
pub fn index_of(hay: DynamicValue, needle: DynamicValue) -> DynamicValue {
    match hay {
        DynamicValue::List(items) => DynamicValue::Int(items.iter().position(|x| *x == needle).map_or(-1, |p| p as i64)),
        DynamicValue::Str(s) => {
            let needle = needle.as_string();
            DynamicValue::Int(s.find(&needle).map_or(-1, |b| s[..b].chars().count() as i64))
        }
        other => panic!("type error: index_of() expects a List or String, got {:?}", other),
    }
}

pub fn bit_and(a: DynamicValue, b: DynamicValue) -> DynamicValue { DynamicValue::Int(a.as_i64() & b.as_i64()) }
pub fn bit_or(a: DynamicValue, b: DynamicValue) -> DynamicValue { DynamicValue::Int(a.as_i64() | b.as_i64()) }
pub fn bit_xor(a: DynamicValue, b: DynamicValue) -> DynamicValue { DynamicValue::Int(a.as_i64() ^ b.as_i64()) }
pub fn bit_not(a: DynamicValue) -> DynamicValue { DynamicValue::Int(!a.as_i64()) }
pub fn shl(a: DynamicValue, n: DynamicValue) -> DynamicValue {
    let n = n.as_i64();
    if !(0..64).contains(&n) { panic!("shl(): shift amount {} is out of range 0..63", n); }
    DynamicValue::Int(a.as_i64() << n)
}
pub fn shr(a: DynamicValue, n: DynamicValue) -> DynamicValue {
    let n = n.as_i64();
    if !(0..64).contains(&n) { panic!("shr(): shift amount {} is out of range 0..63", n); }
    DynamicValue::Int(a.as_i64() >> n)
}

pub fn abs(x: DynamicValue) -> DynamicValue {
    match x {
        DynamicValue::Int(n) => DynamicValue::Int(n.abs()),
        DynamicValue::Float(n) => DynamicValue::Float(n.abs()),
        other => panic!("type error: abs() expects an Int or Float, got {:?}", other),
    }
}

pub fn min(a: DynamicValue, b: DynamicValue) -> DynamicValue {
    match (&a, &b) {
        (DynamicValue::Int(x), DynamicValue::Int(y)) => DynamicValue::Int((*x).min(*y)),
        (DynamicValue::Float(_), _) | (_, DynamicValue::Float(_)) => {
            DynamicValue::Float(a.as_f64().min(b.as_f64()))
        }
        _ => panic!("type error: min() expects two Ints/Floats, got {:?} and {:?}", a, b),
    }
}

pub fn max(a: DynamicValue, b: DynamicValue) -> DynamicValue {
    match (&a, &b) {
        (DynamicValue::Int(x), DynamicValue::Int(y)) => DynamicValue::Int((*x).max(*y)),
        (DynamicValue::Float(_), _) | (_, DynamicValue::Float(_)) => {
            DynamicValue::Float(a.as_f64().max(b.as_f64()))
        }
        _ => panic!("type error: max() expects two Ints/Floats, got {:?} and {:?}", a, b),
    }
}

pub fn sqrt(x: DynamicValue) -> DynamicValue {
    DynamicValue::Float(x.as_f64().sqrt())
}

pub fn pow(base: DynamicValue, exp: DynamicValue) -> DynamicValue {
    DynamicValue::Float(base.as_f64().powf(exp.as_f64()))
}

pub fn floor(x: DynamicValue) -> DynamicValue {
    DynamicValue::Int(x.as_f64().floor() as i64)
}

pub fn ceil(x: DynamicValue) -> DynamicValue {
    DynamicValue::Int(x.as_f64().ceil() as i64)
}

pub fn round(x: DynamicValue) -> DynamicValue {
    DynamicValue::Int(x.as_f64().round() as i64)
}

pub fn upper(s: DynamicValue) -> DynamicValue {
    DynamicValue::Str(s.as_string().to_uppercase())
}

pub fn lower(s: DynamicValue) -> DynamicValue {
    DynamicValue::Str(s.as_string().to_lowercase())
}

pub fn trim(s: DynamicValue) -> DynamicValue {
    DynamicValue::Str(s.as_string().trim().to_string())
}

pub fn split(s: DynamicValue, sep: DynamicValue) -> DynamicValue {
    let s = s.as_string();
    let sep = sep.as_string();
    if sep.is_empty() {
        DynamicValue::List(s.chars().map(|c| DynamicValue::Str(c.to_string())).collect())
    } else {
        DynamicValue::List(s.split(sep.as_str()).map(|p| DynamicValue::Str(p.to_string())).collect())
    }
}

pub fn join(list: DynamicValue, sep: DynamicValue) -> DynamicValue {
    let sep = sep.as_string();
    match list {
        DynamicValue::List(items) => {
            let parts: Vec<String> = items.iter().map(|v| v.to_string()).collect();
            DynamicValue::Str(parts.join(&sep))
        }
        other => panic!("type error: join() expects a List, got {:?}", other),
    }
}

pub fn contains(haystack: DynamicValue, needle: DynamicValue) -> DynamicValue {
    match haystack {
        DynamicValue::Str(s) => DynamicValue::Bool(s.contains(&needle.as_string())),
        DynamicValue::List(items) => DynamicValue::Bool(items.contains(&needle)),
        other => panic!("type error: contains() expects a List or String, got {:?}", other),
    }
}

pub fn starts_with(s: DynamicValue, prefix: DynamicValue) -> DynamicValue {
    DynamicValue::Bool(s.as_string().starts_with(&prefix.as_string()))
}

pub fn ends_with(s: DynamicValue, suffix: DynamicValue) -> DynamicValue {
    DynamicValue::Bool(s.as_string().ends_with(&suffix.as_string()))
}

pub fn replace(s: DynamicValue, old: DynamicValue, new: DynamicValue) -> DynamicValue {
    DynamicValue::Str(s.as_string().replace(&old.as_string(), &new.as_string()))
}

fn __ox_result_ok(val: DynamicValue) -> DynamicValue {
    DynamicValue::Enum("Result".to_string(), "Ok".to_string(), vec![val])
}

fn __ox_result_err(msg: String) -> DynamicValue {
    DynamicValue::Enum("Result".to_string(), "Err".to_string(), vec![DynamicValue::Str(msg)])
}

pub fn parse_int(s: DynamicValue) -> DynamicValue {
    let text = s.as_string();
    match text.trim().parse::<i64>() {
        Ok(n) => __ox_result_ok(DynamicValue::Int(n)),
        Err(_) => __ox_result_err(format!("cannot parse \"{text}\" as an Int")),
    }
}

pub fn parse_float(s: DynamicValue) -> DynamicValue {
    let text = s.as_string();
    match text.trim().parse::<f64>() {
        Ok(n) => __ox_result_ok(DynamicValue::Float(n)),
        Err(_) => __ox_result_err(format!("cannot parse \"{text}\" as a Float")),
    }
}

/// `int(x)` — cast to Int via `as i64`. Equivalent to `x as Int`.
pub fn __ox_int(v: DynamicValue) -> DynamicValue {
    v.cast_to("i64")
}

/// `float(x)` — cast to Float via `as f64`. Equivalent to `x as Float`.
pub fn __ox_float(v: DynamicValue) -> DynamicValue {
    v.cast_to("f64")
}

/// `str(x)` — cast to String via `.to_string()`. Equivalent to `x as String`.
pub fn __ox_str(v: DynamicValue) -> DynamicValue {
    DynamicValue::Str(v.to_string())
}

/// `bool(x)` — cast to Bool. Int → `!= 0`, Float → `!= 0.0`, Str → `!is_empty()`.
pub fn __ox_bool(v: DynamicValue) -> DynamicValue {
    match v {
        DynamicValue::Bool(b) => DynamicValue::Bool(b),
        DynamicValue::Int(n) => DynamicValue::Bool(n != 0),
        DynamicValue::Float(f) => DynamicValue::Bool(f != 0.0),
        DynamicValue::Str(s) => DynamicValue::Bool(!s.is_empty()),
        _ => panic!("type error: bool() expects Int, Float, String, or Bool, got {:?}", v),
    }
}


pub fn checked_div(a: DynamicValue, b: DynamicValue) -> DynamicValue {
    let is_zero = match &b {
        DynamicValue::Int(0) => true,
        DynamicValue::Float(x) => *x == 0.0,
        _ => false,
    };
    if is_zero {
        __ox_result_err("division by zero".to_string())
    } else if matches!((&a, &b), (DynamicValue::Int(i64::MIN), DynamicValue::Int(-1))) {
        __ox_result_err("integer overflow in /".to_string())
    } else {
        __ox_result_ok(a / b)
    }
}

// Unlike `map_get`, doesn't panic when `key` is missing.
pub fn map_try_get(m: DynamicValue, key: DynamicValue) -> DynamicValue {
    match m {
        DynamicValue::Map(entries) => match entries.get(&key).cloned() {
            Some(v) => __ox_result_ok(v),
            None => __ox_result_err(format!("no entry for key {}", key.to_string())),
        },
        other => panic!("type error: map_try_get() expects a Map, got {:?}", other),
    }
}

// Fallible counterparts of the functions that panic: same arguments, but a
// bad input gives `Result::Err(message)` instead of a panic.
pub fn try_index(target: DynamicValue, i: DynamicValue) -> DynamicValue {
    let i = i.as_i64();
    let len = match &target {
        DynamicValue::List(items) | DynamicValue::Tuple(items) => items.len(),
        DynamicValue::Str(s) => s.chars().count(),
        other => panic!("type error: try_index() expects a List, Tuple or String, got {:?}", other),
    };
    if __ox_uidx(i) >= len {
        return __ox_result_err(format!("index {i} out of bounds (len {len})"));
    }
    __ox_result_ok(target.index(i))
}

pub fn try_slice(val: DynamicValue, start: DynamicValue, end: DynamicValue) -> DynamicValue {
    let (s, e) = (start.as_i64(), end.as_i64());
    let len = match &val {
        DynamicValue::List(items) => items.len(),
        DynamicValue::Str(t) => t.chars().count(),
        other => panic!("type error: try_slice() expects a List or String, got {:?}", other),
    } as i64;
    if s < 0 || e < s || e > len {
        return __ox_result_err(format!("slice {s}..{e} out of range (len {len})"));
    }
    __ox_result_ok(slice(val, start, end))
}

pub fn try_ord(s: DynamicValue) -> DynamicValue {
    let s = s.as_string();
    let mut it = s.chars();
    match (it.next(), it.next()) {
        (Some(c), None) => __ox_result_ok(DynamicValue::Int(c as i64)),
        _ => __ox_result_err(format!("ord() expects a one-character String, got \"{s}\"")),
    }
}

pub fn try_chr(n: DynamicValue) -> DynamicValue {
    let n = n.as_i64();
    match if (0..=0x10FFFF).contains(&n) { std::char::from_u32(n as u32) } else { None } {
        Some(c) => __ox_result_ok(DynamicValue::Str(c.to_string())),
        None => __ox_result_err(format!("{n} is not a valid code point")),
    }
}

pub fn checked_add(a: DynamicValue, b: DynamicValue) -> DynamicValue {
    match a.as_i64().checked_add(b.as_i64()) {
        Some(n) => __ox_result_ok(DynamicValue::Int(n)),
        None => __ox_result_err("integer overflow in +".to_string()),
    }
}

pub fn checked_sub(a: DynamicValue, b: DynamicValue) -> DynamicValue {
    match a.as_i64().checked_sub(b.as_i64()) {
        Some(n) => __ox_result_ok(DynamicValue::Int(n)),
        None => __ox_result_err("integer overflow in -".to_string()),
    }
}

pub fn checked_mul(a: DynamicValue, b: DynamicValue) -> DynamicValue {
    match a.as_i64().checked_mul(b.as_i64()) {
        Some(n) => __ox_result_ok(DynamicValue::Int(n)),
        None => __ox_result_err("integer overflow in *".to_string()),
    }
}

/// Turns the exit value of `main` into a process exit code: an `Err`
/// escaping `main` prints `error: <message>` to stderr and exits 1.
fn __ox_main_result(v: DynamicValue) -> i32 {
    match v {
        DynamicValue::Enum(name, variant, payload) if name == "Result" && variant == "Err" => {
            eprintln!("error: {}", payload[0].to_string());
            1
        }
        _ => 0,
    }
}

fn __ox_expect_wrapped(r: &DynamicValue, caller: &str) {
    let ok = matches!(r, DynamicValue::None)
        || matches!(r, DynamicValue::Enum(name, ..) if name == "Result" || name == "Option");
    if !ok {
        panic!("type error: {caller}() expects a Result or Option, got {:?}", r);
    }
}

/// True for `Ok(..)` / `Some(..)`; false for `Err(..)`, `Option::None()` and the `None` literal.
fn __ox_is_present(r: &DynamicValue) -> bool {
    matches!(r, DynamicValue::Enum(_, v, _) if v == "Ok" || v == "Some")
}

pub fn is_some(r: DynamicValue) -> DynamicValue {
    __ox_expect_wrapped(&r, "is_some");
    DynamicValue::Bool(__ox_is_present(&r))
}

pub fn is_none(r: DynamicValue) -> DynamicValue {
    __ox_expect_wrapped(&r, "is_none");
    DynamicValue::Bool(!__ox_is_present(&r))
}

fn __ox_expect_result(r: &DynamicValue, caller: &str) {
    if !matches!(r, DynamicValue::Enum(name, ..) if name == "Result") {
        panic!("type error: {caller}() expects a Result, got {:?}", r);
    }
}

pub fn is_ok(r: DynamicValue) -> DynamicValue {
    __ox_expect_result(&r, "is_ok");
    match r {
        DynamicValue::Enum(_, variant, _) => DynamicValue::Bool(variant == "Ok"),
        _ => unreachable!(),
    }
}

pub fn is_err(r: DynamicValue) -> DynamicValue {
    __ox_expect_result(&r, "is_err");
    match r {
        DynamicValue::Enum(_, variant, _) => DynamicValue::Bool(variant == "Err"),
        _ => unreachable!(),
    }
}

pub fn unwrap(r: DynamicValue) -> DynamicValue {
    __ox_expect_wrapped(&r, "unwrap");
    match r {
        DynamicValue::Enum(_, variant, mut payload) if variant == "Ok" || variant == "Some" => payload.remove(0),
        DynamicValue::Enum(n, _, payload) if n == "Result" => {
            panic!("called unwrap() on an Err: {}", payload[0].to_string())
        }
        _ => panic!("called unwrap() on a None"),
    }
}

pub fn unwrap_or(r: DynamicValue, default: DynamicValue) -> DynamicValue {
    __ox_expect_wrapped(&r, "unwrap_or");
    match r {
        DynamicValue::Enum(_, variant, mut payload) if variant == "Ok" || variant == "Some" => payload.remove(0),
        _ => default,
    }
}

/// `unwrap_err(r)`: the payload of an `Err`; panics on an `Ok` (mirror of `unwrap`).
pub fn unwrap_err(r: DynamicValue) -> DynamicValue {
    __ox_expect_result(&r, "unwrap_err");
    match r {
        DynamicValue::Enum(_, variant, mut payload) if variant == "Err" => payload.remove(0),
        DynamicValue::Enum(_, _, payload) => {
            panic!("called unwrap_err() on an Ok: {}", payload[0].to_string())
        }
        _ => unreachable!(),
    }
}

/// `map_err(r, f)`: an `Err(e)` becomes `Err(f(e))`; an `Ok` is unchanged.
pub fn map_err(r: DynamicValue, f: DynamicValue) -> DynamicValue {
    __ox_expect_result(&r, "map_err");
    match (r, f) {
        (DynamicValue::Enum(n, v, payload), DynamicValue::Function(f)) if v == "Err" => {
            let e = f.call(vec![payload[0].clone()]);
            let e = match e { DynamicValue::Str(s) => s, other => other.to_string() };
            DynamicValue::Enum(n, v, vec![DynamicValue::Str(e)])
        }
        (r, DynamicValue::Function(_)) => r,
        (_, other) => panic!("type error: map_err() expects a function, got {:?}", other),
    }
}

/// `ok_or(v, msg)`: `None` becomes `Err(msg)`, any other value `Ok(v)`.
pub fn ok_or(v: DynamicValue, msg: DynamicValue) -> DynamicValue {
    match v {
        DynamicValue::None => __ox_result_err(msg.to_string()),
        other => __ox_result_ok(other),
    }
}

/// `unwrap_or_else(r, f)`: the `Ok` payload, or `f(message)` for an `Err`.
pub fn unwrap_or_else(r: DynamicValue, f: DynamicValue) -> DynamicValue {
    __ox_expect_wrapped(&r, "unwrap_or_else");
    match (r, f) {
        (DynamicValue::Enum(_, v, mut payload), _) if v == "Ok" || v == "Some" => payload.remove(0),
        (DynamicValue::Enum(_, _, payload), DynamicValue::Function(f)) => {
            f.call(vec![payload.first().cloned().unwrap_or(DynamicValue::None)])
        }
        (DynamicValue::None, DynamicValue::Function(f)) => f.call(vec![DynamicValue::None]),
        (_, other) => panic!("type error: unwrap_or_else() expects a function, got {:?}", other),
    }
}
"##.to_string() + crate::stdlib::STDLIB_RUNTIME + &crate::stdlib_ext::runtime()
}

#[derive(Clone)]
struct Ctx {
    vars: HashMap<String, Option<String>>,
    /// Declared trait names. A trait used as a type (`s: Shape`) names no
    /// struct, so it must not be tracked as a static struct type: its
    /// methods are dispatched at runtime on the value's real struct.
    traits: HashSet<String>,
    /// (struct, field) pairs declared `Float`, and (enum, variant, position)
    /// payload slots declared `Float`: an Int stored there is widened.
    float_fields: HashSet<(String, String)>,
    float_payloads: HashSet<(String, String, usize)>,
    /// name -> struct name, for a variable statically known to hold a
    /// particular struct's value — see `typecheck::Scope::var_struct_types`,
    /// which this mirrors; used to resolve which `impl` block a
    /// `MethodCall`'s receiver belongs to.
    var_struct_types: HashMap<String, String>,
    /// Shared (not copied) into each function body's context: copying a table
    /// of every function once per function made big programs quadratic.
    funcs: std::rc::Rc<HashMap<String, (Vec<String>, String)>>,
    /// Names declared `fn native`: implemented by the host under exactly
    /// that name, so never renamed (see `user_fn_ident`).
    native_fns: HashSet<String>,
    /// struct name -> method name -> (param Rust types including `self`,
    /// return Rust type) — see `typecheck::Scope::methods`.
    methods: HashMap<String, HashMap<String, (Vec<String>, String)>>,
    /// struct name -> method name -> the struct type that method returns —
    /// see `typecheck::Scope::method_return_structs`, which this mirrors;
    /// it's what lets `struct_type_of` resolve a chained method call or a
    /// chain of overloaded operators (`a + b + c`).
    method_return_structs: HashMap<String, HashMap<String, String>>,
    /// Declared enum names — see `Expr::EnumInit`'s codegen arm, which uses
    /// this to tell a real enum construction apart from a qualified
    /// function call that happens to share the same `Name::Other(args)`
    /// syntax (see `typecheck::Scope::enums` and
    /// `pipeline::qualify_stmts`).
    enums: HashSet<String>,
    /// Names represented as `Rc<RefCell<T>>` rather than a plain `T` in the
    /// *current* scope — a captured variable a lambda (or some enclosing
    /// lambda it's nested in) mutates. See `emit_lambda`'s doc comment for
    /// why this needs interior mutability at all (`OxFn` requires a plain
    /// `Fn`), and `ident_ref`/`emit_stmt`'s `Assign` arm for the read/write
    /// codegen this changes. Once a name enters this set it stays in it for
    /// every nested scope that captures it further, since the underlying
    /// `Rc<RefCell<_>>` is shared (via `Rc::clone`) rather than rewrapped.
    mutable_captures: HashSet<String>,
    return_type: Option<String>,
    assigned: Vec<String>,
    use_counts: HashMap<String, usize>,
    /// struct name -> its methods that mutate their receiver (see
    /// `mutating_methods_of`), which take it as `&mut DynamicValue`.
    mutating_methods: HashMap<String, HashSet<String>>,
    /// True inside one of those methods, where `self_val` is a
    /// `&mut DynamicValue` rather than an owned value.
    self_is_ref: bool,
}

impl Ctx {
    fn new() -> Self {
        // A built-in enum, available without declaration — see
        // `typecheck::Scope::new`'s matching registration for why this
        // lives in the constructor rather than only at the top of
        // `transpile`.
        let mut enums = HashSet::new();
        enums.insert("Result".to_string());
        Ctx {
            vars: HashMap::new(),
            traits: HashSet::new(),
            float_fields: HashSet::new(),
            float_payloads: HashSet::new(),
            var_struct_types: HashMap::new(),
            funcs: std::rc::Rc::new(HashMap::new()),
            native_fns: HashSet::new(),
            methods: HashMap::new(),
            method_return_structs: HashMap::new(),
            enums,
            mutable_captures: HashSet::new(),
            return_type: None,
            assigned: Vec::new(),
            use_counts: HashMap::new(),
            mutating_methods: HashMap::new(),
            self_is_ref: false,
        }
    }

    fn enter_fn(
        &mut self,
        name: &str,
        params: &[(String, Option<TypeAnn>)],
        type_params: &[String],
        ret_ty: String,
    ) {
        let param_tys: Vec<String> = params
            .iter()
            .map(|(_, ty)| {
                ty.as_ref()
                    .map(|t| rust_type_for(t))
                    .unwrap_or_else(|| "DynamicValue".into())
            })
            .collect();
        std::rc::Rc::make_mut(&mut self.funcs).insert(name.into(), (param_tys, ret_ty.clone()));
        self.return_type = Some(ret_ty);
        for (name, ty) in params {
            let rust_ty = ty.as_ref().map(|t| rust_type_for(t));
            self.vars.insert(name.clone(), rust_ty);
            // A param typed with an unrecognized (non-primitive) name is a
            // struct type — `rust_type_for` already maps it to
            // `DynamicValue` since there's no distinct static Rust type for
            // structs, so this is the only place that name survives.
            // `Box<Node>` tracks as `Node` — the indirection isn't part of
            // the struct identity a method call resolves against.
            // A type parameter (`x: T`) names no struct: its methods are found
            // at runtime, like those of an unannotated parameter.
            if let Some(t) = ty {
                if rust_type_for(t) == "DynamicValue"
                    && !type_params.iter().any(|p| p == t.base_name())
                    && !self.traits.contains(t.base_name())
                {
                    self.var_struct_types.insert(name.clone(), t.base_name().to_string());
                }
            }
        }
    }
}

/// The direct children of `expr` that are themselves expressions (a lambda's
/// and a block's statements are separate scopes and aren't included).
fn expr_children(expr: &Expr) -> Vec<&Expr> {
    match expr {
        Expr::Literal(_) | Expr::Ident(_) | Expr::Lambda { .. } | Expr::Block(_) => Vec::new(),
        Expr::Unary { expr, .. } | Expr::Cast { value: expr, .. } | Expr::FieldAccess { target: expr, .. } => vec![expr],
        Expr::Binary { lhs, rhs, .. } => vec![lhs, rhs],
        Expr::Call { callee, args } => std::iter::once(callee.as_ref()).chain(args.iter()).collect(),
        Expr::List(items) | Expr::Tuple(items) => items.iter().collect(),
        Expr::Index { target, index } => vec![target, index],
        Expr::StructInit { fields, .. } => fields.iter().map(|(_, v)| v).collect(),
        Expr::MethodCall { receiver, args, .. } => std::iter::once(receiver.as_ref()).chain(args.iter()).collect(),
        Expr::EnumInit { args, .. } => args.iter().collect(),
        Expr::Match { scrutinee, arms } => std::iter::once(scrutinee.as_ref()).chain(arms.iter().flat_map(|(p, b)| pattern_guard(p).into_iter().chain(std::iter::once(b)))).collect(),
    }
}

/// Every `match`-arm block reachable from `expr` without crossing a lambda.
fn blocks_in_expr<'a>(expr: &'a Expr, out: &mut Vec<&'a [Stmt]>) {
    if let Expr::Block(stmts) = expr {
        out.push(stmts);
        return;
    }
    for child in expr_children(expr) {
        blocks_in_expr(child, out);
    }
}

/// The match-arm blocks inside the expressions `stmt` itself evaluates
/// (nested `if`/`while`/`for` bodies are the caller's business).
fn nested_blocks(stmt: &Stmt) -> Vec<&[Stmt]> {
    let mut out = Vec::new();
    match &stmt.kind {
        StmtKind::Let { value, .. } | StmtKind::Assign { value, .. } | StmtKind::ExprStmt(value) | StmtKind::Return(Some(value)) => {
            blocks_in_expr(value, &mut out)
        }
        StmtKind::FieldAssign { target, value, .. } => {
            blocks_in_expr(target, &mut out);
            blocks_in_expr(value, &mut out);
        }
        StmtKind::IndexAssign { target, index, value } => {
            blocks_in_expr(target, &mut out);
            blocks_in_expr(index, &mut out);
            blocks_in_expr(value, &mut out);
        }
        StmtKind::If { cond, .. } | StmtKind::While { cond, .. } => blocks_in_expr(cond, &mut out),
        StmtKind::For { iterable, .. } => blocks_in_expr(iterable, &mut out),
        _ => {}
    }
    out
}

fn collect_assigned(stmts: &[Stmt], seen: &mut HashSet<String>, assigned: &mut Vec<String>) {
    for stmt in stmts {
        // A match-arm block is its own scope that can still see (and assign
        // to) the enclosing names.
        for block in nested_blocks(stmt) {
            let mut block_seen = seen.clone();
            collect_assigned(block, &mut block_seen, assigned);
        }
        match &stmt.kind {
            StmtKind::Assign { name, .. } => {
                if !assigned.contains(name) {
                    assigned.push(name.clone());
                }
            }
            StmtKind::Let { name, .. } => {
                // A repeated `let` for a name already in scope is emitted as
                // a reassignment (see emit_stmt), so its original binding
                // needs `mut`.
                if seen.contains(name) {
                    if !assigned.contains(name) {
                        assigned.push(name.clone());
                    }
                } else {
                    seen.insert(name.clone());
                }
            }
            StmtKind::If {
                then_block,
                else_block,
                ..
            } => {
                // then/else are mutually exclusive scopes at runtime, so a
                // name declared independently in both isn't a reassignment —
                // scan each branch against its own copy of `seen`.
                let mut then_seen = seen.clone();
                collect_assigned(then_block, &mut then_seen, assigned);
                if let Some(eb) = else_block {
                    let mut else_seen = seen.clone();
                    collect_assigned(eb, &mut else_seen, assigned);
                }
            }
            StmtKind::While { body, .. } => {
                collect_assigned(body, seen, assigned);
            }
            StmtKind::For { body, .. } => {
                collect_assigned(body, seen, assigned);
            }
            StmtKind::FieldAssign { target, .. } | StmtKind::IndexAssign { target, .. } => {
                if let Some(name) = place_root(target)
                    && !assigned.iter().any(|a| a == name)
                {
                    assigned.push(name.to_string());
                }
            }
            _ => {}
        }
    }
}

/// Counts how many times each identifier is read in a function/program body,
/// so `ident_ref` knows when a non-Copy value needs `.clone()` to avoid a
/// use-after-move (e.g. a loop variable read in more than one statement).
fn count_uses(stmts: &[Stmt], counts: &mut HashMap<String, usize>) {
    count_uses_weighted(stmts, counts, 1);
}

/// `count_uses` with a per-read weight. Code inside a loop runs many times, so
/// a single textual read there is a read *per iteration*: a value read once
/// in a loop body must be cloned, or the first iteration moves it away. Loop
/// conditions and bodies therefore count each read twice (anything above 1
/// means "clone").
fn count_uses_weighted(stmts: &[Stmt], counts: &mut HashMap<String, usize>, w: usize) {
    fn count_in_expr(expr: &Expr, counts: &mut HashMap<String, usize>, w: usize) {
        match expr {
            Expr::Literal(_) => {}
            Expr::Ident(name) => {
                *counts.entry(name.clone()).or_insert(0) += w;
            }
            Expr::Unary { expr, .. } => count_in_expr(expr, counts, w),
            Expr::Binary { lhs, rhs, .. } => {
                count_in_expr(lhs, counts, w);
                count_in_expr(rhs, counts, w);
            }
            Expr::Call { callee, args } => {
                count_in_expr(callee, counts, w);
                for a in args {
                    count_in_expr(a, counts, w);
                }
            }
            Expr::Block(stmts) => count_uses_weighted(stmts, counts, w),
            Expr::List(items) | Expr::Tuple(items) => {
                for i in items {
                    count_in_expr(i, counts, w);
                }
            }
            Expr::Index { target, index } => {
                count_in_expr(target, counts, w);
                count_in_expr(index, counts, w);
            }
            Expr::Cast { value, .. } => count_in_expr(value, counts, w),
            Expr::FieldAccess { target, .. } => count_in_expr(target, counts, w),
            Expr::StructInit { fields, .. } => {
                for (_, v) in fields {
                    count_in_expr(v, counts, w);
                }
            }
            Expr::MethodCall { receiver, args, .. } => {
                count_in_expr(receiver, counts, w);
                for a in args {
                    count_in_expr(a, counts, w);
                }
            }
            // A capture reads the outer variable once (at closure
            // construction) regardless of how many times it's used inside
            // the lambda body — count it as one outer-scope read.
            Expr::Lambda { params, body } => {
                for name in free_vars_raw(params, body) {
                    *counts.entry(name).or_insert(0) += w;
                }
            }
            Expr::EnumInit { args, .. } => {
                for a in args {
                    count_in_expr(a, counts, w);
                }
            }
            // Pattern bindings are scoped to (and always cloned within)
            // their own single arm expression — see `emit_match`'s doc
            // comment — so they never need the reuse-based clone heuristic
            // this counts map drives.
            Expr::Match { scrutinee, arms } => {
                count_in_expr(scrutinee, counts, w);
                for (pat, body) in arms {
                    if let Some(g) = pattern_guard(pat) {
                        count_in_expr(g, counts, w);
                    }
                    count_in_expr(body, counts, w);
                }
            }
        }
    }

    for stmt in stmts {
        match &stmt.kind {
            StmtKind::Let { value, .. } => count_in_expr(value, counts, w),
            StmtKind::Assign { value, .. } => count_in_expr(value, counts, w),
            StmtKind::Return(Some(e)) => count_in_expr(e, counts, w),
            StmtKind::Return(None) => {}
            StmtKind::If {
                cond,
                then_block,
                else_block,
            } => {
                count_in_expr(cond, counts, w);
                count_uses_weighted(then_block, counts, w);
                if let Some(eb) = else_block {
                    count_uses_weighted(eb, counts, w);
                }
            }
            StmtKind::While { cond, body } => {
                count_in_expr(cond, counts, 2);
                count_uses_weighted(body, counts, 2);
            }
            StmtKind::For { iterable, body, .. } => {
                count_in_expr(iterable, counts, w);
                count_uses_weighted(body, counts, 2);
            }
            StmtKind::Break | StmtKind::Continue => {}
            StmtKind::ExprStmt(e) => count_in_expr(e, counts, w),
            StmtKind::Fn(_) => {}
            StmtKind::StructDef(_) => {}
            StmtKind::EnumDef { .. } => {}
            // Each method gets its own `emit_fn` call (with its own
            // `count_uses` pass over its body) when the impl block itself is
            // emitted — see `emit_stmt`'s `ImplBlock` arm. A `trait`
            // declaration holds nothing but bodyless signatures.
            StmtKind::ImplBlock { .. }
            | StmtKind::ImplTraitFor { .. }
            | StmtKind::TraitDef { .. } => {}
            StmtKind::FieldAssign { target, value, .. } => {
                count_in_expr(target, counts, w);
                count_in_expr(value, counts, w);
            }
            StmtKind::IndexAssign { target, index, value } => {
                count_in_expr(target, counts, w);
                count_in_expr(index, counts, w);
                count_in_expr(value, counts, w);
            }
            // Resolved (spliced away) before transpile ever runs — see
            // `StmtKind::Import`'s doc comment in ast.rs.
            StmtKind::Import { .. } => {}
        }
    }
}

/// Emits a Copy-typed scalar variable's current value — like `ident_ref`,
/// but for a spot that needs a bare `i32`/`f64`/`bool` (e.g. to cast or to
/// pass to a `DynamicValue` variant constructor) rather than an owned
/// `DynamicValue`, so cloning doesn't apply. A mutated closure capture
/// still needs a borrow first (see `Ctx::mutable_captures`); dereferencing
/// a `Ref<T>` for a `T: Copy` scalar just copies it out.
fn scalar_ref(name: &str, ctx: &Ctx) -> String {
    if ctx.mutable_captures.contains(name) {
        format!("*{name}.borrow()")
    } else {
        name.to_string()
    }
}

/// Emits a full `{indent}name = val;\n` assignment statement, or, for a
/// mutated closure capture (`Ctx::mutable_captures`), one that writes
/// through the `RefCell` instead of trying to reassign the `Rc` binding
/// itself (which is never `mut` — interior mutability means it doesn't
/// need to be; see `emit_lambda`). `val` is staged through a temporary
/// first in that case: `val` often itself reads the same capture (e.g.
/// `counter = counter + 1`), and starting the `.borrow_mut()` before
/// evaluating a `val` that calls `.borrow()` panics at runtime ("already
/// borrowed") — Rust doesn't drop the LHS's active borrow until the whole
/// assignment statement completes, so `val` has to be fully evaluated,
/// independently of that borrow, before it starts.
/// For `name = push(name, item)` on a plain dynamically-typed local, the
/// `item` expression — the statement can then append in place. `None` when
/// the shape differs or `push` might not mean the builtin here (a user
/// function named `push`, a struct-typed receiver with its own `push`
/// method, a captured or by-reference variable).
fn in_place_push_item<'a>(name: &str, value: &'a Expr, ctx: &Ctx) -> Option<&'a Expr> {
    let Expr::Call { callee, args } = value else { return None };
    let Expr::Ident(callee_name) = callee.as_ref() else { return None };
    if callee_name != "push" || args.len() != 2 || ctx.funcs.contains_key("push") {
        return None;
    }
    if !matches!(&args[0], Expr::Ident(n) if n == name) {
        return None;
    }
    let dynamic = matches!(ctx.vars.get(name), Some(None) | Some(Some(_)))
        && matches!(ctx.vars.get(name).cloned().flatten().as_deref(), None | Some("DynamicValue"));
    let plain = !ctx.mutable_captures.contains(name)
        && !(name == "self_val" && ctx.self_is_ref)
        && struct_type_of(&args[0], ctx).is_none();
    (dynamic && plain).then_some(&args[1])
}

/// Where an annotation declares Floats inside a list or tuple type, the
/// compact spec `DynamicValue::widen_by` takes (`F` Float, `-` other,
/// `L<spec>` list of, `T(<spec>,..)` tuple); `None` when it declares none.
/// A bare `Float` is not handled here (the typechecked paths widen it).
fn float_spec(t: &TypeAnn) -> Option<String> {
    fn inner(t: &TypeAnn) -> Option<String> {
        match t {
            TypeAnn::Name(n) if n == "Float" || n == "f64" => Some("F".into()),
            TypeAnn::Boxed(i) => inner(i),
            TypeAnn::Generic { name, args } if name == "List" && args.len() == 1 => {
                inner(&args[0]).map(|s| format!("L{s}"))
            }
            TypeAnn::Tuple(ts) => {
                let parts: Vec<Option<String>> = ts.iter().map(inner).collect();
                parts.iter().any(Option::is_some).then(|| {
                    format!("T({})", parts.into_iter().map(|p| p.unwrap_or_else(|| "-".into())).collect::<Vec<_>>().join(","))
                })
            }
            _ => None,
        }
    }
    match t {
        TypeAnn::Name(_) => None,
        _ => inner(t),
    }
}

/// For `name = name + rhs` (and so `name += rhs`) on a plain dynamically-typed
/// local: the `rhs` expression, so a String can be appended in place. The
/// by-value `+` clones the left string on every iteration of a build loop.
fn in_place_add_rhs<'a>(name: &str, value: &'a Expr, ctx: &Ctx) -> Option<&'a Expr> {
    let Expr::Binary { lhs, op: BinOp::Add, rhs } = value else { return None };
    if !matches!(lhs.as_ref(), Expr::Ident(n) if n == name) {
        return None;
    }
    let dynamic = matches!(ctx.vars.get(name), Some(None) | Some(Some(_)))
        && matches!(ctx.vars.get(name).cloned().flatten().as_deref(), None | Some("DynamicValue"));
    let plain = !ctx.mutable_captures.contains(name)
        && !(name == "self_val" && ctx.self_is_ref)
        && struct_type_of(lhs, ctx).is_none();
    (dynamic && plain).then_some(rhs.as_ref())
}

/// For `name = map_set(name, k, v)` / `name = map_remove(name, k)` on a plain
/// dynamically-typed local: which builtin it is and its argument expressions,
/// so the statement can update the map in place (the by-value call would
/// copy the whole map on every write, because the variable still shares it).
fn in_place_map_update<'a>(name: &str, value: &'a Expr, ctx: &Ctx) -> Option<(&'a str, Vec<&'a Expr>)> {
    let Expr::Call { callee, args } = value else { return None };
    let Expr::Ident(callee_name) = callee.as_ref() else { return None };
    let want = match callee_name.as_str() {
        "map_set" => 3,
        "map_remove" => 2,
        _ => return None,
    };
    if args.len() != want || ctx.funcs.contains_key(callee_name.as_str()) {
        return None;
    }
    if !matches!(&args[0], Expr::Ident(n) if n == name) {
        return None;
    }
    let dynamic = matches!(ctx.vars.get(name), Some(None) | Some(Some(_)))
        && matches!(ctx.vars.get(name).cloned().flatten().as_deref(), None | Some("DynamicValue"));
    let plain = !ctx.mutable_captures.contains(name)
        && !(name == "self_val" && ctx.self_is_ref)
        && struct_type_of(&args[0], ctx).is_none();
    (dynamic && plain).then(|| (callee_name.as_str(), args[1..].iter().collect()))
}

/// Whether `a` and `b` are the same place expression (`self.xs`, `g[0].items`).
/// Index expressions must be literals or plain variables so that evaluating
/// the place once instead of twice cannot change the program's behaviour.
fn same_place(a: &Expr, b: &Expr) -> bool {
    match (a, b) {
        (Expr::Ident(x), Expr::Ident(y)) => x == y,
        (Expr::FieldAccess { target: t1, field: f1 }, Expr::FieldAccess { target: t2, field: f2 }) => {
            f1 == f2 && same_place(t1, t2)
        }
        (Expr::Index { target: t1, index: i1 }, Expr::Index { target: t2, index: i2 }) => {
            same_place(t1, t2)
                && match (i1.as_ref(), i2.as_ref()) {
                    (Expr::Literal(l1), Expr::Literal(l2)) => l1 == l2,
                    (Expr::Ident(x), Expr::Ident(y)) => x == y,
                    _ => false,
                }
        }
        _ => false,
    }
}

/// For `P = push(P, v)` / `P = map_set(P, k, v)` / `P = map_remove(P, k)` where
/// `P` is a field, element or captured variable: the statement that updates
/// the container in place. The by-value builtins clone the container (the
/// place still shares it) so a loop of such statements was quadratic.
fn emit_in_place_update(indent: &str, place: &Expr, value: &Expr, ctx: &Ctx) -> Option<String> {
    let Expr::Call { callee, args } = value else { return None };
    let Expr::Ident(callee_name) = callee.as_ref() else { return None };
    let want = match callee_name.as_str() {
        "push" => 2,
        "map_set" => 3,
        "map_remove" => 2,
        _ => return None,
    };
    if args.len() != want || ctx.funcs.contains_key(callee_name.as_str()) || !same_place(place, &args[0]) {
        return None;
    }
    // Only `DynamicValue` containers: a `List`-annotated variable is a bare Vec.
    let mut cur = place;
    loop {
        match cur {
            Expr::Ident(n) => {
                if !matches!(ctx.vars.get(n).cloned().flatten().as_deref(), None | Some("DynamicValue")) {
                    return None;
                }
                break;
            }
            Expr::FieldAccess { target, .. } => cur = target,
            Expr::Index { target, .. } => {
                if is_vec_var(target, ctx) {
                    return None;
                }
                cur = target;
            }
            _ => return None,
        }
    }
    let mut pre = Vec::new();
    let place_code = emit_place(place, ctx, &mut pre);
    let emit_arg = |a: &Expr| strip_outer_parens(emit_expr_typed(a, ctx, Some("DynamicValue".into())));
    let mut out = format!("{indent}{{\n");
    let (lets, arm) = match callee_name.as_str() {
        "push" => (
            format!("let __ox_item = {};", emit_arg(&args[1])),
            "DynamicValue::List(items) => items.push(__ox_item),".to_string(),
        ),
        "map_set" => (
            format!("let __ox_key = {}; let __ox_val = {};", emit_arg(&args[1]), emit_arg(&args[2])),
            "DynamicValue::Map(entries) => entries.insert(__ox_key, __ox_val),".to_string(),
        ),
        _ => (
            format!("let __ox_key = {};", emit_arg(&args[1])),
            "DynamicValue::Map(entries) => entries.remove(&__ox_key),".to_string(),
        ),
    };
    let expects = if callee_name == "push" { "a List" } else { "a Map" };
    out.push_str(&format!("{indent}    {lets}\n"));
    for p in &pre {
        out.push_str(&format!("{indent}    {p}\n"));
    }
    out.push_str(&format!(
        "{indent}    match {place_code} {{\n{indent}        {arm}\n{indent}        other => panic!(\"type error: {callee_name}() expects {expects}, got {{:?}}\", other),\n{indent}    }};\n{indent}}}\n"
    ));
    Some(out)
}

fn assign_target(indent: &str, name: &str, val: &str, ctx: &Ctx) -> String {
    let val = strip_outer_parens(val.to_string());
    let val = val.as_str();
    if ctx.mutable_captures.contains(name) {
        format!("{indent}let __ox_tmp = {val};\n{indent}*{name}.borrow_mut() = __ox_tmp;\n")
    } else if name == "self_val" && ctx.self_is_ref {
        format!("{indent}*self_val = {val};\n")
    } else {
        format!("{indent}{name} = {val};\n")
    }
}

/// How many times `expr` reads the variable `name`; anything that may run its
/// code more than once or later (a closure, a block, a `match`) counts as many.
fn reads_of(expr: &Expr, name: &str) -> usize {
    match expr {
        Expr::Ident(n) => usize::from(n == name),
        Expr::Lambda { .. } | Expr::Block(_) | Expr::Match { .. } => 2,
        other => expr_children(other).into_iter().map(|c| reads_of(c, name)).sum(),
    }
}

/// Emits a reference to a variable as an owned value. Non-Copy types
/// (anything but the primitive numeric/bool types) get `.clone()`d when
/// they're read more than once in scope, since `DynamicValue`/`String`
/// aren't `Copy` and a bare reference would move the binding. A mutated
/// closure capture (see `Ctx::mutable_captures`) is represented as
/// `Rc<RefCell<T>>` rather than a plain `T`, so reading it always goes
/// through a borrow regardless of the reuse count.
fn ident_ref(name: &str, var_ty: &Option<String>, ctx: &Ctx) -> String {
    if ctx.mutable_captures.contains(name) {
        return format!("{name}.borrow().clone()");
    }
    let is_copy_primitive = matches!(var_ty.as_deref(), Some("i32" | "i64" | "f32" | "f64" | "bool"));
    let reused = ctx.use_counts.get(name).copied().unwrap_or(0) > 1;
    if !is_copy_primitive && reused {
        format!("{name}.clone()")
    } else {
        name.to_string()
    }
}

/// Wraps a runtime-dynamic value into the concrete primitive/String Rust
/// type a static context expects, panicking (via the `as_*` helpers in the
/// runtime header) if the actual variant doesn't match — e.g. passing a
/// dynamically-typed variable into a function with a statically-typed
/// parameter.
fn unwrap_from_dynamic(code: &str, concrete_ty: &str) -> String {
    match concrete_ty {
        "i32" => format!("({code}.as_i64() as i32)"),
        "i64" => format!("{code}.as_i64()"),
        "f32" => format!("({code}.as_f64() as f32)"),
        "f64" => format!("{code}.as_f64()"),
        "bool" => format!("{code}.as_bool()"),
        "String" | "string" => format!("{code}.as_string()"),
        "Vec<DynamicValue>" => format!("({code}).into_list()"),
        _ => code.to_string(),
    }
}

/// Infers a concrete Rust type for an untyped `let`'s value, when one is
/// statically known — currently: copying an already-typed variable, or
/// calling a function with a declared (non-DynamicValue) return type.
/// Without this, `let s = add(2, 3)` where `add(..) -> Int` would track `s`
/// as dynamically-typed even though `add` actually returns a concrete `i64`.
fn infer_type(expr: &Expr, ctx: &Ctx) -> Option<String> {
    match expr {
        Expr::Ident(name) => ctx.vars.get(name).cloned().flatten(),
        Expr::Call { callee, .. } => {
            if let Expr::Ident(callee_name) = callee.as_ref() {
                if let Some((_, ret)) = ctx.funcs.get(callee_name) {
                    if !ret.is_empty() && ret != "DynamicValue" {
                        return Some(ret.clone());
                    }
                }
            }
            None
        }
        _ => None,
    }
}

/// Names directly `let`-bound (or, for `for`, loop-bound) within `stmts`'
/// own flat scope — recurses into `if`/`while`/`for` bodies, which share
/// that flat scope (mirroring `collect_assigned`), but treats a nested
/// `fn`/`impl`/lambda as a separate scope boundary and doesn't look inside
/// it.
fn collect_bound_names(stmts: &[Stmt], bound: &mut HashSet<String>) {
    for stmt in stmts {
        for block in nested_blocks(stmt) {
            collect_bound_names(block, bound);
        }
        match &stmt.kind {
            StmtKind::Let { name, .. } => {
                bound.insert(name.clone());
            }
            StmtKind::If { then_block, else_block, .. } => {
                collect_bound_names(then_block, bound);
                if let Some(eb) = else_block {
                    collect_bound_names(eb, bound);
                }
            }
            StmtKind::While { body, .. } => collect_bound_names(body, bound),
            StmtKind::For { var, body, .. } => {
                bound.insert(var.clone());
                collect_bound_names(body, bound);
            }
            _ => {}
        }
    }
}

/// Every identifier `stmts` reads or assigns — including, for a nested
/// lambda, only *that* lambda's own free variables (not its params or
/// internal lets), so a chain of nested closures correctly propagates an
/// inner lambda's capture requirement out to whichever enclosing scope
/// actually owns the variable. Doesn't filter out names that turn out to be
/// locally bound or globally resolvable — callers (`free_vars_raw`,
/// `free_vars_in_lambda`) do that.
fn collect_referenced_names(stmts: &[Stmt], out: &mut HashSet<String>) {
    fn walk_expr(expr: &Expr, out: &mut HashSet<String>) {
        match expr {
            Expr::Literal(_) => {}
            Expr::Ident(name) => {
                out.insert(name.clone());
            }
            Expr::Unary { expr, .. } => walk_expr(expr, out),
            Expr::Binary { lhs, rhs, .. } => {
                walk_expr(lhs, out);
                walk_expr(rhs, out);
            }
            Expr::Call { callee, args } => {
                walk_expr(callee, out);
                for a in args {
                    walk_expr(a, out);
                }
            }
            Expr::Block(stmts) => collect_referenced_names(stmts, out),
            Expr::List(items) | Expr::Tuple(items) => {
                for i in items {
                    walk_expr(i, out);
                }
            }
            Expr::Index { target, index } => {
                walk_expr(target, out);
                walk_expr(index, out);
            }
            Expr::Cast { value, .. } => walk_expr(value, out),
            Expr::FieldAccess { target, .. } => walk_expr(target, out),
            Expr::StructInit { fields, .. } => {
                for (_, v) in fields {
                    walk_expr(v, out);
                }
            }
            Expr::MethodCall { receiver, args, .. } => {
                walk_expr(receiver, out);
                for a in args {
                    walk_expr(a, out);
                }
            }
            Expr::Lambda { params, body } => {
                for name in free_vars_raw(params, body) {
                    out.insert(name);
                }
            }
            Expr::EnumInit { args, .. } => {
                for a in args {
                    walk_expr(a, out);
                }
            }
            Expr::Match { scrutinee, arms } => {
                walk_expr(scrutinee, out);
                for (pattern, body) in arms {
                    let bound = pattern_bound_names(pattern);
                    let mut arm_out = HashSet::new();
                    if let Some(g) = pattern_guard(pattern) {
                        walk_expr(g, &mut arm_out);
                    }
                    walk_expr(body, &mut arm_out);
                    for name in arm_out {
                        if !bound.contains(&name) {
                            out.insert(name);
                        }
                    }
                }
            }
        }
    }

    for stmt in stmts {
        match &stmt.kind {
            StmtKind::Let { value, .. } => walk_expr(value, out),
            StmtKind::Assign { name, value } => {
                out.insert(name.clone());
                walk_expr(value, out);
            }
            StmtKind::Return(Some(e)) => walk_expr(e, out),
            StmtKind::Return(None) => {}
            StmtKind::If { cond, then_block, else_block } => {
                walk_expr(cond, out);
                collect_referenced_names(then_block, out);
                if let Some(eb) = else_block {
                    collect_referenced_names(eb, out);
                }
            }
            StmtKind::While { cond, body } => {
                walk_expr(cond, out);
                collect_referenced_names(body, out);
            }
            StmtKind::For { iterable, body, .. } => {
                walk_expr(iterable, out);
                collect_referenced_names(body, out);
            }
            StmtKind::Break | StmtKind::Continue => {}
            StmtKind::ExprStmt(e) => walk_expr(e, out),
            StmtKind::FieldAssign { target, value, .. } => {
                walk_expr(target, out);
                walk_expr(value, out);
            }
            StmtKind::IndexAssign { target, index, value } => {
                walk_expr(target, out);
                walk_expr(index, out);
                walk_expr(value, out);
            }
            StmtKind::Fn(_)
            | StmtKind::StructDef(_)
            | StmtKind::EnumDef { .. }
            | StmtKind::ImplBlock { .. }
            | StmtKind::ImplTraitFor { .. }
            | StmtKind::TraitDef { .. }
            | StmtKind::Import { .. } => {}
        }
    }
}

/// The guard expression of a `pat if cond` arm, if any.
fn pattern_guard(pattern: &Pattern) -> Option<&Expr> {
    match pattern {
        Pattern::Guarded(_, g) => Some(g),
        _ => None,
    }
}

/// The names a pattern itself binds — see `Pattern`. Used to keep a match
/// arm's own bindings out of the free-variable set an enclosing lambda
/// would otherwise think it needs to capture (mirrors how a nested
/// lambda's params are excluded in `collect_referenced_names`'s `Lambda`
/// arm).
fn pattern_bound_names(pattern: &Pattern) -> HashSet<String> {
    match pattern {
        Pattern::EnumVariant { bindings, .. } => bindings.iter().cloned().collect(),
        Pattern::Binding(name) => {
            let mut s = HashSet::new();
            s.insert(name.clone());
            s
        }
        Pattern::Literal(_) | Pattern::Wildcard => HashSet::new(),
        Pattern::Tuple(items) => items.iter().flat_map(pattern_bound_names).collect(),
        Pattern::Variant { subs, .. } => subs.iter().flat_map(pattern_bound_names).collect(),
        Pattern::Fields { fields, .. } | Pattern::Struct { fields, .. } => {
            fields.iter().flat_map(|(_, p)| pattern_bound_names(p)).collect()
        }
        Pattern::Guarded(inner, _) => pattern_bound_names(inner),
    }
}

/// The free variables of a `fn(params) { body }` lambda — every name
/// referenced (see `collect_referenced_names`) that isn't one of `params`
/// and isn't bound by a `let`/`for` within the lambda's own flat body (see
/// `collect_bound_names`). Doesn't know about top-level functions, so a
/// bare reference to one shows up here too — `free_vars_in_lambda` filters
/// those out; `count_uses` (which has no `Ctx` to filter with, and for
/// which over-counting a non-variable name is harmless) uses this directly.
fn free_vars_raw(params: &[String], body: &[Stmt]) -> HashSet<String> {
    let mut bound: HashSet<String> = params.iter().cloned().collect();
    collect_bound_names(body, &mut bound);
    let mut referenced = HashSet::new();
    collect_referenced_names(body, &mut referenced);
    referenced.retain(|n| !bound.contains(n));
    referenced
}

/// `free_vars_raw`, filtered to the names that actually need to be captured
/// by value at this lambda's construction site: a top-level function or
/// method resolves globally in the generated Rust (it's an ordinary item,
/// visible from inside a `move` closure without capturing anything), and
/// anything left that isn't a real variable in scope is a name typecheck
/// would already have rejected before transpile ever runs. Sorted for
/// deterministic codegen.
fn free_vars_in_lambda(params: &[String], body: &[Stmt], ctx: &Ctx) -> Vec<String> {
    let mut free: Vec<String> = free_vars_raw(params, body)
        .into_iter()
        .filter(|n| !ctx.funcs.contains_key(n))
        .filter(|n| ctx.vars.contains_key(n))
        .collect();
    free.sort();
    free
}

/// The struct type of `expr`, when statically known — mirrors
/// `typecheck::struct_type_of`; see that function's doc comment for why a
/// field access or nested method call isn't covered (typecheck already
/// rejects those before transpile ever runs).
fn struct_type_of(expr: &Expr, ctx: &Ctx) -> Option<String> {
    match expr {
        Expr::Ident(name) => ctx.var_struct_types.get(name).cloned(),
        Expr::StructInit { name, .. } => Some(name.clone()),
        // Mirrors `typecheck::struct_type_of`: a method (or overloaded
        // operator) whose declared return type names a struct resolves to
        // that struct, which is what makes `a + b + c` nest correctly.
        Expr::MethodCall { receiver, method, .. } => {
            method_return_struct(receiver, method, ctx)
        }
        Expr::Binary { lhs, op, .. } => method_return_struct(lhs, op.operator_method()?, ctx),
        Expr::Unary { expr, op } => method_return_struct(expr, op.operator_method()?, ctx),
        _ => None,
    }
}

/// The struct type `receiver.method(...)` evaluates to — see
/// `typecheck::method_return_struct`.
fn method_return_struct(receiver: &Expr, method: &str, ctx: &Ctx) -> Option<String> {
    let recv_struct = struct_type_of(receiver, ctx)?;
    let returned = ctx.method_return_structs.get(&recv_struct)?.get(method)?;
    // Only a *struct* return routes further dispatch; `methods` is keyed by
    // struct name, so its presence there is the test.
    ctx.methods.contains_key(returned).then(|| returned.clone())
}

/// The operator method `operand <op> ...` dispatches to, if the operand's
/// struct type defines one: `(struct name, method name)`. Dispatch is on
/// the left operand only, and only arithmetic operators are overloadable —
/// see `ast::OPERATOR_METHODS` and `typecheck::check_operator_overload`,
/// which rejects an operator a struct doesn\'t define before codegen runs.
fn operator_overload<'a>(
    operand: &Expr,
    method: Option<&'a str>,
    ctx: &Ctx,
) -> Option<(String, &'a str)> {
    let method = method?;
    let struct_name = struct_type_of(operand, ctx)?;
    ctx.methods.get(&struct_name)?.get(method)?;
    Some((struct_name, method))
}

/// Converts a call's generated Rust code from its real return type
/// (`ret_ty`) to whatever the surrounding expression context (`expected`)
/// needs — shared by `Expr::Call` and `Expr::MethodCall`, whose codegen is
/// otherwise identical past the point the call itself is built.
/// Emits a call to method `method` of struct `struct_name`. A method that
/// mutates its receiver (see `mutating_methods_of`) takes it as
/// `&mut DynamicValue`, so the caller's variable sees the change; its other
/// arguments are evaluated into temporaries first so reading the receiver
/// in them can't conflict with that mutable borrow.
fn emit_method_call(
    struct_name: &str,
    method: &str,
    receiver: &Expr,
    args: &[Expr],
    ctx: &Ctx,
    expected: Option<&str>,
) -> String {
    let mangled = rust_ident(&format!("{struct_name}_{method}"));
    let (param_types, ret_ty) = ctx
        .methods
        .get(struct_name)
        .and_then(|m| m.get(method))
        .cloned()
        .unwrap_or_else(|| (vec!["DynamicValue".to_string(); args.len() + 1], "DynamicValue".to_string()));
    // param_types[0] is `self`, which is always DynamicValue at runtime
    // (there's no static Rust type for a struct value).
    let arg_codes: Vec<String> = args
        .iter()
        .enumerate()
        .map(|(i, a)| emit_arg(a, ctx, param_types.get(i + 1).cloned()))
        .collect();
    let mutating = ctx.mutating_methods.get(struct_name).is_some_and(|m| m.contains(method));
    let call = if mutating {
        let recv = match receiver {
            Expr::Ident(n) if n == "self_val" && ctx.self_is_ref => "&mut *self_val".to_string(),
            Expr::Ident(n) if ctx.mutable_captures.contains(n) => format!("&mut *{n}.borrow_mut()"),
            Expr::Ident(n) => format!("&mut {n}"),
            // A temporary receiver: the mutation has nowhere to go, but
            // the call itself is still valid.
            other => format!("&mut {}", emit_expr_typed(other, ctx, Some("DynamicValue".into()))),
        };
        let temps: String = arg_codes
            .iter()
            .enumerate()
            .map(|(i, c)| format!("let __ox_arg{i} = {c}; "))
            .collect();
        let mut call_args = vec![recv];
        call_args.extend((0..arg_codes.len()).map(|i| format!("__ox_arg{i}")));
        if temps.is_empty() {
            format!("{mangled}({})", call_args.join(", "))
        } else {
            format!("{{ {temps}{mangled}({}) }}", call_args.join(", "))
        }
    } else {
        let mut call_args = vec![emit_expr_typed(receiver, ctx, Some("DynamicValue".into()))];
        call_args.extend(arg_codes);
        format!("{mangled}({})", call_args.join(", "))
    };
    convert_call_result(&call, &ret_ty, expected)
}

/// Whether every path through `stmts` ends in a `return` — conservatively,
/// the same way `rustc` sees it (a loop never counts, even `while true`).
pub(crate) fn always_returns(stmts: &[Stmt]) -> bool {
    stmts.iter().any(|s| match &s.kind {
        StmtKind::Return(_) => true,
        StmtKind::If { then_block, else_block: Some(eb), .. } => always_returns(then_block) && always_returns(eb),
        _ => false,
    })
}

/// Calls `f` on every expression and sub-expression in `stmts` that belongs
/// to the same function body — nested `fn`s, `impl` methods, and lambda
/// bodies are separate functions and aren't entered.
fn visit_exprs(stmts: &[Stmt], f: &mut dyn FnMut(&Expr)) {
    fn walk(e: &Expr, f: &mut dyn FnMut(&Expr)) {
        f(e);
        match e {
            Expr::Literal(_) | Expr::Ident(_) | Expr::Lambda { .. } => {}
            Expr::Unary { expr: inner, .. }
            | Expr::Cast { value: inner, .. }
            | Expr::FieldAccess { target: inner, .. } => walk(inner, f),
            Expr::Binary { lhs, rhs, .. } => {
                walk(lhs, f);
                walk(rhs, f);
            }
            Expr::Call { callee, args } => {
                walk(callee, f);
                args.iter().for_each(|a| walk(a, f));
            }
            Expr::Block(stmts) => visit_exprs(stmts, f),
            Expr::List(items) | Expr::Tuple(items) => items.iter().for_each(|i| walk(i, f)),
            Expr::Index { target, index } => {
                walk(target, f);
                walk(index, f);
            }
            Expr::StructInit { fields, .. } => fields.iter().for_each(|(_, v)| walk(v, f)),
            Expr::MethodCall { receiver, args, .. } => {
                walk(receiver, f);
                args.iter().for_each(|a| walk(a, f));
            }
            Expr::EnumInit { args, .. } => args.iter().for_each(|a| walk(a, f)),
            Expr::Match { scrutinee, arms } => {
                walk(scrutinee, f);
                arms.iter().for_each(|(p, b)| {
                    if let Some(g) = pattern_guard(p) {
                        walk(g, f);
                    }
                    walk(b, f);
                });
            }
        }
    }
    for s in stmts {
        match &s.kind {
            StmtKind::Let { value, .. }
            | StmtKind::Assign { value, .. }
            | StmtKind::ExprStmt(value)
            | StmtKind::Return(Some(value)) => walk(value, f),
            StmtKind::FieldAssign { target, value, .. } => {
                walk(target, f);
                walk(value, f);
            }
            StmtKind::IndexAssign { target, index, value } => {
                walk(target, f);
                walk(index, f);
                walk(value, f);
            }
            StmtKind::If { cond, then_block, else_block } => {
                walk(cond, f);
                visit_exprs(then_block, f);
                if let Some(eb) = else_block {
                    visit_exprs(eb, f);
                }
            }
            StmtKind::While { cond, body } => {
                walk(cond, f);
                visit_exprs(body, f);
            }
            StmtKind::For { iterable, body, .. } => {
                walk(iterable, f);
                visit_exprs(body, f);
            }
            _ => {}
        }
    }
}

/// The variable a place expression (`x`, `x.f`, `x[i]`, `x.f[i].g`, ...) is
/// rooted at; `None` for anything that isn't a place (a call result, say).
pub(crate) fn place_root(expr: &Expr) -> Option<&str> {
    match expr {
        Expr::Ident(name) => Some(name),
        Expr::FieldAccess { target, .. } | Expr::Index { target, .. } => place_root(target),
        _ => None,
    }
}

/// Whether `stmts` assign into variable `name` (`name.f = ...`, `name[i] = ...`).
fn assigns_field_of(stmts: &[Stmt], name: &str) -> bool {
    stmts.iter().any(|s| nested_blocks(s).iter().any(|b| assigns_field_of(b, name)) || match &s.kind {
        StmtKind::FieldAssign { target, .. } | StmtKind::IndexAssign { target, .. } => place_root(target) == Some(name),
        StmtKind::If { then_block, else_block, .. } => {
            assigns_field_of(then_block, name) || else_block.as_ref().is_some_and(|eb| assigns_field_of(eb, name))
        }
        StmtKind::While { body, .. } | StmtKind::For { body, .. } => assigns_field_of(body, name),
        _ => false,
    })
}

/// The methods (by unmangled name) in one `impl` block that mutate their
/// receiver: those assigning to a field of `self`, plus — to a fixpoint —
/// those calling such a method on `self`.
pub(crate) fn mutating_methods_of(methods: &[&FunctionDef]) -> HashSet<String> {
    let mut mutating = HashSet::new();
    loop {
        let before = mutating.len();
        for fd in methods.iter().copied() {
            let Some((self_name, _)) = fd.params.first() else { continue };
            if mutating.contains(&fd.name) {
                continue;
            }
            let mut hit = assigns_field_of(&fd.body, self_name);
            visit_exprs(&fd.body, &mut |e| {
                if let Expr::MethodCall { receiver, method, .. } = e
                    && matches!(receiver.as_ref(), Expr::Ident(n) if n == self_name)
                    && mutating.contains(method)
                {
                    hit = true;
                }
            });
            if hit {
                mutating.insert(fd.name.clone());
            }
        }
        if mutating.len() == before {
            return mutating;
        }
    }
}

/// The receiver-mutating methods of each struct, judged across ALL of its
/// `impl` blocks (inherent and trait): a method that only calls a mutating
/// method written in another block mutates its receiver too.
pub(crate) fn mutating_methods_by_struct(program: &[Stmt]) -> HashMap<String, HashSet<String>> {
    let mut by_struct: HashMap<String, Vec<&FunctionDef>> = HashMap::new();
    for stmt in program {
        if let StmtKind::ImplBlock { struct_name, methods } | StmtKind::ImplTraitFor { struct_name, methods, .. } = &stmt.kind {
            by_struct.entry(struct_name.clone()).or_default().extend(methods.iter());
        }
    }
    by_struct.into_iter().map(|(s, ms)| (s, mutating_methods_of(&ms))).collect()
}

/// Adds to `assigned` every variable used as the receiver of a
/// receiver-mutating method call (matched by method name alone, which can
/// only over-approximate — an extra `mut` is harmless), since passing it
/// as `&mut` needs a mutable binding.
fn collect_mut_receivers(stmts: &[Stmt], mutating: &HashMap<String, HashSet<String>>, assigned: &mut Vec<String>) {
    visit_exprs(stmts, &mut |e| {
        let receiver = match e {
            Expr::MethodCall { receiver, method, .. } if mutating.values().any(|m| m.contains(method)) => receiver.as_ref(),
            Expr::Call { callee, args } => match (callee.as_ref(), args.first()) {
                (Expr::Ident(name), Some(first)) if mutating.values().any(|m| m.contains(name)) => first,
                _ => return,
            },
            _ => return,
        };
        if let Expr::Ident(n) = receiver
            && !assigned.contains(n)
        {
            assigned.push(n.clone());
        }
    });
}

/// `code` (a native `from`-typed value) converted with `as` to the native
/// numeric type `to`, when both are numeric and differ. Covers width
/// changes within ints/floats and int-to-float widening; float-to-int is
/// lossy, so it's left to an explicit `as` in the source (the checker
/// rejects the implicit form).
fn numeric_conversion(code: &str, from: &str, to: &str) -> Option<String> {
    let is_int = |t: &str| matches!(t, "i32" | "i64");
    let is_float = |t: &str| matches!(t, "f32" | "f64");
    if from != to && (is_int(to) || is_float(to)) && (is_int(from) || is_float(from)) && !(is_float(from) && is_int(to)) {
        Some(format!("({code} as {to})"))
    } else {
        None
    }
}

fn convert_call_result(call: &str, ret_ty: &str, expected: Option<&str>) -> String {
    let wants_dynamic = matches!(expected, None | Some("DynamicValue"));
    let returns_dynamic = ret_ty.is_empty() || ret_ty == "DynamicValue";
    if wants_dynamic && !returns_dynamic {
        match ret_ty {
            "i32" | "i64" => format!("DynamicValue::Int({call} as i64)"),
            "f32" | "f64" => format!("DynamicValue::Float({call} as f64)"),
            "String" | "string" => format!("DynamicValue::Str({call})"),
            "bool" => format!("DynamicValue::Bool({call})"),
            "Vec<DynamicValue>" => format!("DynamicValue::list({call})"),
            _ => call.to_string(),
        }
    } else if let Some(et) = expected {
        if returns_dynamic && et != "DynamicValue" {
            unwrap_from_dynamic(&format!("({call})"), et)
        } else if let Some(conv) = numeric_conversion(call, ret_ty, et) {
            conv
        } else {
            call.to_string()
        }
    } else {
        call.to_string()
    }
}

/// Renames every occurrence of identifier `from` to `to` within `expr` —
/// used to rewrite a method body's `self` references to `self_val` (`self`
/// is a Rust keyword and can't name a free function's plain parameter; see
/// `emit_stmt`'s `ImplBlock` arm).
fn rename_ident_in_expr(expr: &mut Expr, from: &str, to: &str) {
    match expr {
        Expr::Literal(_) => {}
        Expr::Ident(name) => {
            if name == from {
                *name = to.to_string();
            }
        }
        Expr::Binary { lhs, rhs, .. } => {
            rename_ident_in_expr(lhs, from, to);
            rename_ident_in_expr(rhs, from, to);
        }
        Expr::Call { callee, args } => {
            rename_ident_in_expr(callee, from, to);
            for a in args {
                rename_ident_in_expr(a, from, to);
            }
        }
        Expr::Block(stmts) => rename_ident_in_stmts(stmts, from, to),
        Expr::List(items) | Expr::Tuple(items) => {
            for i in items {
                rename_ident_in_expr(i, from, to);
            }
        }
        Expr::Unary { expr, .. } => rename_ident_in_expr(expr, from, to),
        Expr::Index { target, index } => {
            rename_ident_in_expr(target, from, to);
            rename_ident_in_expr(index, from, to);
        }
        Expr::FieldAccess { target, .. } => rename_ident_in_expr(target, from, to),
        Expr::Cast { value, .. } => rename_ident_in_expr(value, from, to),
        Expr::StructInit { fields, .. } => {
            for (_, v) in fields {
                rename_ident_in_expr(v, from, to);
            }
        }
        Expr::MethodCall { receiver, args, .. } => {
            rename_ident_in_expr(receiver, from, to);
            for a in args {
                rename_ident_in_expr(a, from, to);
            }
        }
        Expr::Lambda { params, body } => {
            // A lambda param of the same name shadows `from` inside its
            // own body — don't rename through that boundary.
            if !params.iter().any(|p| p == from) {
                rename_ident_in_stmts(body, from, to);
            }
        }
        Expr::EnumInit { args, .. } => {
            for a in args {
                rename_ident_in_expr(a, from, to);
            }
        }
        Expr::Match { scrutinee, arms } => {
            rename_ident_in_expr(scrutinee, from, to);
            for (pattern, arm_body) in arms {
                // A pattern binding of the same name shadows `from` inside
                // its own arm — same reasoning as a lambda param above.
                if !pattern_bound_names(pattern).contains(from) {
                    if let Pattern::Guarded(_, g) = pattern {
                        rename_ident_in_expr(g, from, to);
                    }
                    rename_ident_in_expr(arm_body, from, to);
                }
            }
        }
    }
}

fn rename_ident_in_stmts(stmts: &mut [Stmt], from: &str, to: &str) {
    for stmt in stmts {
        match &mut stmt.kind {
            StmtKind::Let { value, .. } => rename_ident_in_expr(value, from, to),
            StmtKind::Assign { name, value } => {
                if name == from {
                    *name = to.to_string();
                }
                rename_ident_in_expr(value, from, to);
            }
            StmtKind::Return(Some(e)) => rename_ident_in_expr(e, from, to),
            StmtKind::Return(None) => {}
            StmtKind::If { cond, then_block, else_block } => {
                rename_ident_in_expr(cond, from, to);
                rename_ident_in_stmts(then_block, from, to);
                if let Some(eb) = else_block {
                    rename_ident_in_stmts(eb, from, to);
                }
            }
            StmtKind::While { cond, body } => {
                rename_ident_in_expr(cond, from, to);
                rename_ident_in_stmts(body, from, to);
            }
            StmtKind::For { iterable, body, .. } => {
                rename_ident_in_expr(iterable, from, to);
                rename_ident_in_stmts(body, from, to);
            }
            StmtKind::Break | StmtKind::Continue => {}
            StmtKind::ExprStmt(e) => rename_ident_in_expr(e, from, to),
            StmtKind::FieldAssign { target, value, .. } => {
                rename_ident_in_expr(target, from, to);
                rename_ident_in_expr(value, from, to);
            }
            StmtKind::IndexAssign { target, index, value } => {
                rename_ident_in_expr(target, from, to);
                rename_ident_in_expr(index, from, to);
                rename_ident_in_expr(value, from, to);
            }
            // A method can't itself contain a nested fn/struct/enum/impl/
            // import whose body would reference the outer method's `self`.
            StmtKind::Fn(_)
            | StmtKind::StructDef(_)
            | StmtKind::EnumDef { .. }
            | StmtKind::ImplBlock { .. }
            | StmtKind::ImplTraitFor { .. }
            | StmtKind::TraitDef { .. }
            | StmtKind::Import { .. } => {}
        }
    }
}

/// Moves impl blocks declared inside function bodies out to the top level. An
/// impl's methods are free functions that capture nothing, so where they are
/// written makes no difference to what they do — but only top-level methods
/// are visible to the first-pass signature table and to the runtime's
/// `__ox_call_method` / `__ox_dispatch_op` dispatchers.
fn hoist_local_impls(program: &[Stmt]) -> Option<Vec<Stmt>> {
    fn has_local_impl(body: &[Stmt]) -> bool {
        body.iter().any(|s| match &s.kind {
            StmtKind::ImplBlock { .. } | StmtKind::ImplTraitFor { .. } => true,
            StmtKind::Fn(fd) => has_local_impl(&fd.body),
            _ => false,
        })
    }
    fn take_impls(body: &mut Vec<Stmt>, hoisted: &mut Vec<Stmt>) {
        let mut kept = Vec::with_capacity(body.len());
        for mut stmt in std::mem::take(body) {
            match &mut stmt.kind {
                StmtKind::ImplBlock { .. } | StmtKind::ImplTraitFor { .. } => hoisted.push(stmt),
                StmtKind::Fn(fd) => {
                    take_impls(&mut fd.body, hoisted);
                    kept.push(stmt);
                }
                _ => kept.push(stmt),
            }
        }
        *body = kept;
    }
    let local = program.iter().any(|s| matches!(&s.kind, StmtKind::Fn(fd) if has_local_impl(&fd.body)));
    if !local {
        return None;
    }
    let mut program = program.to_vec();
    let mut hoisted = Vec::new();
    for stmt in &mut program {
        if let StmtKind::Fn(fd) = &mut stmt.kind {
            take_impls(&mut fd.body, &mut hoisted);
        }
    }
    program.extend(hoisted);
    Some(program)
}

/// Whether any top-level declaration is `fn native` — decides whether the
/// generated file needs the `__oxidized_natives` import (see `transpile`).
fn has_natives(program: &[Stmt]) -> bool {
    program.iter().any(|s| match &s.kind {
        StmtKind::Fn(fd) => fd.is_native,
        _ => false,
    })
}

pub fn transpile(program: &[Stmt]) -> String {
    let hoisted = hoist_local_impls(program);
    let program = hoisted.as_deref().unwrap_or(program);
    let header = runtime_header();
    let mut ctx = Ctx::new();
    let mut body = String::new();
    // Every enum's variant names in declaration order, local ones included.
    let mut enum_orders: Vec<(String, Vec<String>)> = Vec::new();
    collect_enum_orders(program, &mut enum_orders);
    collect_float_slots(program, &mut ctx);

    // First pass: collect function and method signatures.
    for stmt in program {
        match &stmt.kind {
            StmtKind::Fn(fd) => {
                let param_tys: Vec<String> = fd
                    .params
                    .iter()
                    .map(|(_, ty)| {
                        ty.as_ref()
                            .map(|t| rust_type_for(t))
                            .unwrap_or_else(|| "".into())
                    })
                    .collect();
                let ret_ty = if fd.name == "main" {
                    if body_returns_value(&fd.body) { "DynamicValue".into() } else { "()".into() }
                } else {
                    match &fd.return_type {
                        Some(t) => rust_type_for(t),
                        // No annotation and no `return <value>`: a unit function.
                        None if !body_returns_value(&fd.body) => "()".into(),
                        None => "".into(),
                    }
                };
                std::rc::Rc::make_mut(&mut ctx.funcs).insert(fd.name.clone(), (param_tys, ret_ty));
                if fd.is_native {
                    ctx.native_fns.insert(fd.name.clone());
                }
            }
            // A trait impl's methods are registered exactly like an
            // inherent impl's: dispatch is static either way, so each
            // struct has one flat method table (see `register_impl_methods`).
            StmtKind::ImplBlock { struct_name, methods }
            | StmtKind::ImplTraitFor { struct_name, methods, .. } => {
                register_impl_methods(struct_name, methods, &mut ctx);
            }
            StmtKind::EnumDef { name, .. } => {
                ctx.enums.insert(name.clone());
            }
            StmtKind::TraitDef { name, .. } => {
                ctx.traits.insert(name.clone());
            }
            _ => {}
        }
    }

    // Judged across all of a struct's impl blocks (inherent and trait).
    ctx.mutating_methods = mutating_methods_by_struct(program);

    let mut seen = HashSet::new();
    collect_assigned(program, &mut seen, &mut ctx.assigned);
    collect_mut_receivers(program, &ctx.mutating_methods, &mut ctx.assigned);
    count_uses(program, &mut ctx.use_counts);

    for stmt in program {
        emit_stmt(stmt, &mut ctx, &mut body, "");
    }

    // When the program declares any `fn native`, its generated code calls
    // those names directly, so they have to be in scope. Rather than
    // guessing, the host is required to expose them under one documented
    // path: a `pub mod __oxidized_natives` that re-exports the engine
    // functions. Emitting the `use` unconditionally keeps the generated
    // file self-describing, and `#[allow(unused_imports)]` means a program
    // with no natives pays nothing for it.
    let natives_use = if has_natives(program) {
        "#[allow(unused_imports)]\nuse crate::__oxidized_natives::*;\n"
    } else {
        ""
    };

    let dispatch = format!(
        "{}\n{}\n{}\n{}",
        emit_operator_dispatch(&ctx),
        emit_method_dispatch(&ctx),
        emit_variant_index(&enum_orders),
        emit_float_field_fn(&ctx)
    );
    let has_main = program
        .iter()
        .any(|s| matches!(&s.kind, StmtKind::Fn(fd) if fd.name == "main" && !fd.is_native));
    let main_returns_value = program.iter().any(|s| matches!(&s.kind, StmtKind::Fn(fd) if fd.name == "main" && !fd.is_native && body_returns_value(&fd.body)));
    let main_call = if main_returns_value { "__ox_main_result(main__user())" } else { "{ main__user(); 0 }" };
    let wrapper = if has_main { MAIN_WRAPPER.replace("__OX_MAIN_CALL__", main_call) } else { String::new() };
    // A raised recursion limit lets rustc expand deeply nested `vec![..]` and
    // closure expressions that generated code can contain.
    format!("#![recursion_limit = \"4096\"]\n{header}\n{natives_use}\n{dispatch}\n{body}\n{wrapper}\n")
}


/// The generated entry point. Deeply recursive programs overflow the 8 MB
/// default main-thread stack at roughly 10k frames, so the user's `main`
/// (emitted as `main__user`) runs on a thread with a 1 GiB stack (reserved
/// lazily, so it costs nothing until used). A panic there is re-raised as
/// the usual exit code 101; wasm has no threads and calls it directly, as
/// does the fallback if the thread cannot be created.
const MAIN_WRAPPER: &str = r##"
#[cfg(not(target_arch = "wasm32"))]
fn main() {
    let run = || { __ox_set_stack_base(); __OX_MAIN_CALL__ };
    match std::thread::Builder::new().stack_size(1 << 30).spawn(run) {
        Ok(handle) => match handle.join() {
            Ok(0) => {}
            Ok(code) => std::process::exit(code),
            Err(_) => std::process::exit(101),
        },
        Err(_) => { let code = { __OX_MAIN_CALL__ }; if code != 0 { std::process::exit(code); } }
    }
}
#[cfg(target_arch = "wasm32")]
fn main() {
    let code = { __OX_MAIN_CALL__ };
    if code != 0 { std::process::exit(code); }
}
"##;

/// A method call whose receiver's struct type isn't known statically: routed
/// through the generated `__ox_call_method`, which looks the struct up by its
/// runtime name. A method that changes its receiver writes the result back to
/// the receiver variable (the checker guarantees there is one).
fn emit_dynamic_method_call(receiver: &Expr, method: &str, args: &[Expr], ctx: &Ctx, expected: Option<&str>) -> String {
    let args_code: Vec<String> = args.iter().map(|a| emit_arg(a, ctx, Some("DynamicValue".into()))).collect();
    let recv = emit_expr_typed(receiver, ctx, Some("DynamicValue".into()));
    let mutates = ctx.mutating_methods.values().any(|m| m.contains(method));
    let call = format!("__ox_call_method(\"{method}\", &mut __ox_recv, vec![{}])", args_code.join(", "));
    let code = match receiver {
        Expr::Ident(name) if mutates => {
            let write_back = assign_target("", name, "__ox_recv", ctx);
            format!("{{ let mut __ox_recv = {recv}; let __ox_ret = {call}; {write_back} __ox_ret }}")
        }
        _ => format!("{{ let mut __ox_recv = {recv}; {call} }}"),
    };
    match expected {
        None | Some("DynamicValue") => code,
        Some(et) => unwrap_from_dynamic(&code, et),
    }
}

/// `__ox_call_method(name, &mut receiver, args)`: runtime dispatch of a method
/// call on a struct value of statically unknown type, to `{Struct}_{method}`.
fn emit_method_dispatch(ctx: &Ctx) -> String {
    let mut arms = Vec::new();
    let mut structs: Vec<_> = ctx.methods.keys().collect();
    structs.sort();
    for struct_name in structs {
        let table = &ctx.methods[struct_name];
        let mut names: Vec<_> = table.keys().collect();
        names.sort();
        for method in names {
            let (param_types, ret_ty) = &table[method];
            let mutating = ctx
                .mutating_methods
                .get(struct_name.as_str())
                .is_some_and(|m| m.contains(method.as_str()));
            let mangled = rust_ident(&format!("{struct_name}_{method}"));
            let wanted = param_types.len().saturating_sub(1);
            let mut call_args = vec![if mutating { "recv".to_string() } else { "recv.clone()".to_string() }];
            for (i, pt) in param_types.iter().enumerate().skip(1) {
                call_args.push(unwrap_from_dynamic(&format!("args[{}].clone()", i - 1), pt));
            }
            let call = format!("{mangled}({})", call_args.join(", "));
            let value = if ret_ty == "()" {
                format!("{{ {call}; DynamicValue::None }}")
            } else {
                convert_call_result(&call, ret_ty, Some("DynamicValue"))
            };
            arms.push(format!(
                "        (\"{struct_name}\", \"{method}\") => {{\n            if args.len() != {wanted} {{ panic!(\"method `{struct_name}.{method}` takes {wanted} argument(s), got {{}}\", args.len()); }}\n            {value}\n        }}\n"
            ));
        }
    }
    format!(
        "#[allow(unused_variables, unreachable_code, unused_mut, dead_code)]\nfn __ox_call_method(name: &str, recv: &mut DynamicValue, args: Vec<DynamicValue>) -> DynamicValue {{\n    let sname = match &*recv {{ DynamicValue::Struct(n, _) => n.clone(), other => panic!(\"type error: cannot call method `{{}}` on {{:?}}\", name, other) }};\n    match (sname.as_str(), name) {{\n{}        (s, m) => panic!(\"struct `{{}}` has no method `{{}}`\", s, m),\n    }}\n}}\n",
        arms.concat()
    )
}

/// The runtime fallback for an overloaded operator whose left operand's
/// struct type wasn't known statically (`w.v + w.v`, `xs[0] + xs[1]`, a
/// call result...): the runtime's arithmetic impls hand a struct operand
/// here, and this routes it to the matching `Struct___op__` function by
/// the struct's name. Statically resolved operators never come through.
fn emit_operator_dispatch(ctx: &Ctx) -> String {
    let mut arms = Vec::new();
    let mut structs: Vec<_> = ctx.methods.keys().collect();
    structs.sort();
    for struct_name in structs {
        let table = &ctx.methods[struct_name];
        for (method, arity) in crate::ast::OPERATOR_METHODS {
            let Some((param_types, ret_ty)) = table.get(*method) else { continue };
            let mutating = ctx
                .mutating_methods
                .get(struct_name.as_str())
                .is_some_and(|m| m.contains(*method));
            if mutating || param_types.len() != *arity {
                continue;
            }
            let mangled = rust_ident(&format!("{struct_name}_{method}"));
            let call = if *arity == 1 {
                format!("{mangled}(a)")
            } else {
                let operand = unwrap_from_dynamic("b?", param_types[1].as_str());
                format!("{mangled}(a, {operand})")
            };
            let wrapped = convert_call_result(&call, ret_ty, Some("DynamicValue"));
            arms.push(format!("        (\"{struct_name}\", \"{method}\") => Some({wrapped}),\n"));
        }
    }
    format!(
        "#[allow(unused_variables, unreachable_code)]\nfn __ox_dispatch_op(method: &str, a: DynamicValue, b: Option<DynamicValue>) -> Option<DynamicValue> {{\n    let name = match &a {{ DynamicValue::Struct(n, _) => n.clone(), _ => return None }};\n    match (name.as_str(), method) {{\n{}        _ => None,\n    }}\n}}\n",
        arms.concat()
    )
}

/// Every `enum` declared anywhere in `stmts` (top level, function and method
/// bodies, nested blocks), as (name, variant names in declaration order).
/// Two local enums sharing a name keep the first one's order.
fn collect_enum_orders(stmts: &[Stmt], out: &mut Vec<(String, Vec<String>)>) {
    walk_decls(stmts, &mut |stmt| {
        if let StmtKind::EnumDef { name, variants, .. } = &stmt.kind {
            if !out.iter().any(|(n, _)| n == name) {
                out.push((name.clone(), variants.iter().map(|(v, _)| v.clone()).collect()));
            }
        }
    });
}

/// Calls `f` on every statement in `stmts`, descending into function and
/// method bodies, `if`/`while`/`for` blocks and expression blocks, so
/// declarations written inside functions are seen too.
fn walk_decls(stmts: &[Stmt], f: &mut dyn FnMut(&Stmt)) {
    for stmt in stmts {
        f(stmt);
        match &stmt.kind {
            StmtKind::Fn(fd) => walk_decls(&fd.body, f),
            StmtKind::ImplBlock { methods, .. } | StmtKind::ImplTraitFor { methods, .. } => {
                for m in methods {
                    walk_decls(&m.body, f);
                }
            }
            StmtKind::If { then_block, else_block, .. } => {
                walk_decls(then_block, f);
                if let Some(eb) = else_block {
                    walk_decls(eb, f);
                }
            }
            StmtKind::While { body, .. } | StmtKind::For { body, .. } => walk_decls(body, f),
            _ => {}
        }
        for block in nested_blocks(stmt) {
            walk_decls(block, f);
        }
    }
}

/// Fills `ctx.float_fields` / `ctx.float_payloads` from every struct and
/// enum declaration in the program.
fn collect_float_slots(stmts: &[Stmt], ctx: &mut Ctx) {
    let is_float = |t: &TypeAnn| matches!(rust_type_for(t).as_str(), "f64" | "f32");
    let mut fields = HashSet::new();
    let mut payloads = HashSet::new();
    walk_decls(stmts, &mut |stmt| match &stmt.kind {
        StmtKind::StructDef(sd) => {
            for (fname, ty) in &sd.fields {
                if ty.as_ref().is_some_and(is_float) {
                    fields.insert((sd.name.clone(), fname.clone()));
                }
            }
        }
        StmtKind::EnumDef { name, variants, .. } => {
            for (vname, tys) in variants {
                for (i, t) in tys.iter().enumerate() {
                    if is_float(t) {
                        payloads.insert((name.clone(), vname.clone(), i));
                    }
                }
            }
        }
        _ => {}
    });
    ctx.float_fields = fields;
    ctx.float_payloads = payloads;
}

/// `__ox_is_float_field(struct, field)`: whether the field is declared
/// `Float`; the runtime's `set_field` uses it to widen an assigned Int.
fn emit_float_field_fn(ctx: &Ctx) -> String {
    let mut arms: Vec<String> = ctx
        .float_fields
        .iter()
        .map(|(s, f)| format!("        (\"{s}\", \"{f}\") => true,\n"))
        .collect();
    arms.sort();
    format!(
        "#[allow(dead_code)]\nfn __ox_is_float_field(struct_name: &str, field: &str) -> bool {{\n    match (struct_name, field) {{\n{}        _ => false,\n    }}\n}}\n",
        arms.concat()
    )
}

/// `__ox_variant_index(enum, variant)`: a variant's position in its enum's
/// declaration, which is how `<` and `sort` order enum values. Covers every
/// enum the program declares plus the built-in `Result` and `Option`.
fn emit_variant_index(enum_orders: &[(String, Vec<String>)]) -> String {
    let mut arms = String::new();
    let builtins = [
        ("Result".to_string(), vec!["Ok".to_string(), "Err".to_string()]),
        ("Option".to_string(), vec!["Some".to_string(), "None".to_string()]),
    ];
    let user_names: HashSet<&str> = enum_orders.iter().map(|(n, _)| n.as_str()).collect();
    let builtins_unshadowed = builtins.iter().filter(|(n, _)| !user_names.contains(n.as_str()));
    for (name, variants) in enum_orders.iter().chain(builtins_unshadowed) {
        for (i, v) in variants.iter().enumerate() {
            arms.push_str(&format!("        (\"{name}\", \"{v}\") => Some({i}),\n"));
        }
    }
    format!(
        "#[allow(dead_code)]\nfn __ox_variant_index(enum_name: &str, variant: &str) -> Option<usize> {{\n    match (enum_name, variant) {{\n{arms}        _ => None,\n    }}\n}}\n"
    )
}

/// Registers one impl block's methods (inherent or trait — they're
/// indistinguishable once resolved, since dispatch is static) in `ctx`,
/// along with which of them mutate their receiver.
fn register_impl_methods(struct_name: &str, methods: &[FunctionDef], ctx: &mut Ctx) {
    let entry = ctx.methods.entry(struct_name.to_string()).or_default();
    for fd in methods {
        let param_tys: Vec<String> = fd
            .params
            .iter()
            .map(|(_, ty)| {
                ty.as_ref()
                    .map(|t| rust_type_for(t))
                    .unwrap_or_else(|| "DynamicValue".into())
            })
            .collect();
        entry.insert(fd.name.clone(), (param_tys, fn_return_type(fd)));
    }
    // The raw name behind a non-builtin return type — `fn_return_type` has
    // already collapsed it to `DynamicValue`, but operator chains need to
    // know which struct the result holds.
    let ret_entry = ctx.method_return_structs.entry(struct_name.to_string()).or_default();
    for fd in methods {
        if let Some(ret) = &fd.return_type
            && rust_type_for(ret) == "DynamicValue"
        {
            ret_entry.insert(fd.name.clone(), ret.base_name().to_string());
        }
    }
}

/// Emits one impl block's methods as free `{Struct}_{method}` functions —
/// the whole of static method dispatch, for both `impl Struct` and
/// `impl Trait for Struct`.
fn emit_impl_methods(
    struct_name: &str,
    methods: &[FunctionDef],
    ctx: &mut Ctx,
    out: &mut String,
    indent: &str,
) {
    for fd in methods {
        let mut method_fd = fd.clone();
        method_fd.name = format!("{struct_name}_{}", fd.name);
        // `self` is a Rust keyword and can't name a free function's plain
        // parameter, so it's renamed (param + every reference in the body)
        // before this reuses the ordinary `emit_fn` path used for top-level
        // functions.
        if let Some((self_name, _)) = method_fd.params.first().cloned() {
            rename_ident_in_stmts(&mut method_fd.body, &self_name, "self_val");
            method_fd.params[0].0 = "self_val".to_string();
        }
        emit_fn(&method_fd, out, indent, ctx, Some(struct_name));
    }
}

/// Runs `f` as a nested Rust block: names first bound inside it (a `let`, or
/// a `for` variable) go out of scope when it ends, exactly as the generated
/// braces make them, so a later `let` of the same name declares afresh
/// instead of assigning to a binding that no longer exists.
fn in_block_scope(ctx: &mut Ctx, f: impl FnOnce(&mut Ctx)) {
    let vars_before: HashSet<String> = ctx.vars.keys().cloned().collect();
    let structs_before: HashSet<String> = ctx.var_struct_types.keys().cloned().collect();
    f(ctx);
    ctx.vars.retain(|k, _| vars_before.contains(k));
    ctx.var_struct_types.retain(|k, _| structs_before.contains(k));
}

fn emit_stmt(
    stmt: &Stmt,
    ctx: &mut Ctx,
    out: &mut String,
    indent: &str,
) {
    match &stmt.kind {
        StmtKind::Let { name, ty, value } => {
            let new_struct = struct_type_of(value, ctx);
            let already_declared_before = ctx.vars.contains_key(name);
            let rust_ty = ty
                .as_ref()
                .map(|t| rust_type_for(t))
                .or_else(|| infer_type(value, ctx));
            let mut val = strip_outer_parens(emit_expr_typed(value, ctx, rust_ty.clone()));
            // `let xs: List<Float> = [1, 2]` holds Floats, as arguments do.
            if let Some(spec) = ty.as_ref().and_then(float_spec) {
                val = format!("({val}).widen_by(\"{spec}\")");
            }
            let already_declared = ctx.vars.contains_key(name);
            if already_declared {
                // The variable already has a binding in this function's flat
                // scope (loops/if-blocks share ctx.vars) — reuse it via
                // assignment instead of shadowing, so mutations made inside
                // a loop body are visible to the loop condition.
                out.push_str(&assign_target(indent, name, &val, ctx));
                if let Some(t) = rust_ty {
                    ctx.vars.insert(name.clone(), Some(t));
                }
            } else {
                let is_mut = ctx.assigned.contains(name);
                let prefix = if is_mut { "mut " } else { "" };
                if let Some(t) = rust_ty {
                    out.push_str(&format!("{indent}let {prefix}{name}: {t} = {val};\n"));
                    ctx.vars.insert(name.clone(), Some(t));
                } else {
                    out.push_str(&format!("{indent}let {prefix}{name} = {val};\n"));
                    ctx.vars.insert(name.clone(), None);
                }
            }
            // Re-`let` rebinds the name: what it held before says nothing about
            // the new value (a stale entry made `p.get()` call `P_get` on an Int).
            // A re-`let` is a reassignment, so like `Assign` it may only keep a
            // type every value agrees on; a fresh `let` may introduce one.
            let annotated = ty
                .as_ref()
                .filter(|t| rust_type_for(t) == "DynamicValue" && !ctx.traits.contains(t.base_name()))
                .map(|t| t.base_name().to_string());
            let new_type = annotated.or(new_struct);
            if already_declared_before && new_type != ctx.var_struct_types.get(name).cloned() {
                ctx.var_struct_types.remove(name);
            } else if !already_declared_before {
                match new_type {
                    Some(s) => ctx.var_struct_types.insert(name.clone(), s),
                    None => ctx.var_struct_types.remove(name),
                };
            }
        }
        StmtKind::Fn(fd) => {
            let param_tys: Vec<String> = fd
                .params
                .iter()
                .map(|(_, ty)| {
                    ty.as_ref()
                        .map(|t| rust_type_for(t))
                        .unwrap_or_else(|| "DynamicValue".into())
                })
                .collect();
            let ret_ty = fn_return_type(fd);
            // Register before emitting so sibling statements that call this
            // function (which may come later in program order) resolve its
            // real parameter/return types instead of falling back to
            // DynamicValue for everything.
            std::rc::Rc::make_mut(&mut ctx.funcs).insert(fd.name.clone(), (param_tys, ret_ty));
            // A `fn native` declaration is a signature only — the body is
            // implemented by the host crate, so emitting anything here
            // would be a duplicate definition at link time. Calls already
            // work: `register` above put this signature in `ctx.funcs`, so
            // `Expr::Call`'s direct-call path names the function with the
            // declared param/return types.
            if !fd.is_native {
                emit_fn(fd, out, indent, ctx, None);
            }
        }
        StmtKind::Assign { name, value } => {
            // Keep a variable's static struct type only while every value it
            // is given has that same type. An assignment may sit in one branch
            // of an `if`, so it can never introduce a type, only drop one.
            if struct_type_of(value, ctx) != ctx.var_struct_types.get(name).cloned() {
                ctx.var_struct_types.remove(name);
            }
            // `xs = push(xs, v)` rebuilds the list on every call when it goes
            // through the by-value `push` (the old list is cloned to survive
            // the call), which makes a push loop quadratic. Since the result
            // is assigned straight back, append in place instead.
            if let Some(item) = in_place_push_item(name, value, ctx) {
                let item = strip_outer_parens(emit_expr_typed(item, ctx, Some("DynamicValue".into())));
                out.push_str(&format!(
                    "{indent}{{\n{indent}    let __ox_item = {item};\n{indent}    match &mut {name} {{\n{indent}        DynamicValue::List(items) => items.push(__ox_item),\n{indent}        other => panic!(\"type error: push() expects a List, got {{:?}}\", other),\n{indent}    }}\n{indent}}}\n"
                ));
                return;
            }
            if ctx.mutable_captures.contains(name) || (name == "self_val" && ctx.self_is_ref) {
                if let Some(code) = emit_in_place_update(indent, &Expr::Ident(name.clone()), value, ctx) {
                    out.push_str(&code);
                    return;
                }
            }
            if let Some(rhs) = in_place_add_rhs(name, value, ctx) {
                let rhs = strip_outer_parens(emit_expr_typed(rhs, ctx, Some("DynamicValue".into())));
                out.push_str(&format!(
                    "{indent}{{\n{indent}    let __ox_rhs = {rhs};\n{indent}    if let (DynamicValue::Str(__ox_a), DynamicValue::Str(__ox_b)) = (&mut {name}, &__ox_rhs) {{\n{indent}        __ox_a.push_str(__ox_b);\n{indent}    }} else {{\n{indent}        let __ox_l = std::mem::replace(&mut {name}, DynamicValue::None);\n{indent}        {name} = __ox_l + __ox_rhs;\n{indent}    }}\n{indent}}}\n"
                ));
                return;
            }
            if let Some((which, rest)) = in_place_map_update(name, value, ctx) {
                let args: Vec<String> = rest
                    .iter()
                    .map(|a| strip_outer_parens(emit_expr_typed(a, ctx, Some("DynamicValue".into()))))
                    .collect();
                let body = if which == "map_set" {
                    format!("entries.insert(__ox_key, {})", "__ox_val")
                } else {
                    "entries.remove(&__ox_key)".to_string()
                };
                let val_let = if which == "map_set" { format!("{indent}    let __ox_val = {};\n", args[1]) } else { String::new() };
                out.push_str(&format!(
                    "{indent}{{\n{indent}    let __ox_key = {};\n{val_let}{indent}    match &mut {name} {{\n{indent}        DynamicValue::Map(entries) => {body},\n{indent}        other => panic!(\"type error: {which}() expects a Map, got {{:?}}\", other),\n{indent}    }}\n{indent}}}\n",
                    args[0]
                ));
                return;
            }
            let expected = ctx.vars.get(name).cloned().flatten();
            // `x = Node(next: x)` reads the old `x` once and then overwrites it,
            // so the read can move the value instead of cloning it. A clone
            // copies the whole structure, which made building a chain this
            // way quadratic.
            let movable = ctx.vars.contains_key(name)
                && !ctx.mutable_captures.contains(name)
                && name != "self_val"
                && reads_of(value, name) == 1;
            let saved = movable.then(|| ctx.use_counts.insert(name.clone(), 1));
            let val = strip_outer_parens(emit_expr_typed(value, ctx, expected));
            if let Some(prev) = saved {
                match prev {
                    Some(n) => ctx.use_counts.insert(name.clone(), n),
                    None => ctx.use_counts.remove(name),
                };
            }
            out.push_str(&assign_target(indent, name, &val, ctx));
        }
        StmtKind::Return(expr) => {
            if let Some(e) = expr {
                out.push_str(&format!(
                    "{indent}return {val};\n",
                    val = strip_outer_parens(emit_expr_typed(e, ctx, ctx.return_type.clone()))
                ));
            } else {
                // A closure (no declared return type) and a value-returning
                // function must hand back *something*; only a unit function
                // may `return;`.
                if ctx.return_type.as_deref() == Some("()") {
                    out.push_str(&format!("{indent}return;\n"));
                } else {
                    out.push_str(&format!("{indent}return DynamicValue::None;\n"));
                }
            }
        }
        StmtKind::If {
            cond,
            then_block,
            else_block,
        } => {
            out.push_str(&format!(
                "{indent}if {cond} {{\n",
                cond = strip_outer_parens(emit_bool_expr(cond, ctx))
            ));
            in_block_scope(ctx, |ctx| {
                for s in then_block {
                    emit_stmt(s, ctx, out, &format!("{indent}    "));
                }
            });
            out.push_str(&format!("{indent}    }} else {{\n"));
            if let Some(eb) = else_block {
                in_block_scope(ctx, |ctx| {
                    for s in eb {
                        emit_stmt(s, ctx, out, &format!("{indent}        "));
                    }
                });
            }
            out.push_str(&format!("{indent}    }}\n"));
        }
        StmtKind::While { cond, body: wb } => {
            out.push_str(&format!(
                "{indent}while {cond} {{\n",
                cond = strip_outer_parens(emit_bool_expr(cond, ctx))
            ));
            in_block_scope(ctx, |ctx| {
                for s in wb {
                    emit_stmt(s, ctx, out, &format!("{indent}    "));
                }
            });
            out.push_str(&format!("{indent}}}\n"));
        }
        StmtKind::For { var, iterable, body } => {
            let iter_code = emit_expr(iterable, ctx);
            let is_mut = ctx.assigned.contains(var);
            let mut_kw = if is_mut { "mut " } else { "" };
            out.push_str(&format!(
                "{indent}for {mut_kw}{var} in ({iter_code}).into_list() {{\n"
            ));
            in_block_scope(ctx, |ctx| {
                ctx.vars.insert(var.clone(), None);
                for s in body {
                    emit_stmt(s, ctx, out, &format!("{indent}    "));
                }
            });
            out.push_str(&format!("{indent}}}\n"));
        }
        StmtKind::Break => {
            out.push_str(&format!("{indent}break;\n"));
        }
        StmtKind::Continue => {
            out.push_str(&format!("{indent}continue;\n"));
        }
        // Purely informational — construction expressions name their own
        // fields, so nothing needs to be emitted for the declaration itself.
        StmtKind::StructDef(_) => {}
        StmtKind::EnumDef { .. } => {}
        // Both impl forms emit the same thing — one free
        // `{Struct}_{method}` function per method (see `emit_impl_methods`);
        // a trait impl adds no codegen of its own because dispatch is
        // static. A `trait` declaration is purely a checker-level contract
        // (bodyless signatures), so it emits nothing at all.
        StmtKind::ImplBlock { struct_name, methods }
        | StmtKind::ImplTraitFor { struct_name, methods, .. } => {
            emit_impl_methods(struct_name, methods, ctx, out, indent);
        }
        StmtKind::TraitDef { .. } => {}
        // Resolved (spliced away) before transpile ever runs — see
        // `StmtKind::Import`'s doc comment in ast.rs.
        StmtKind::Import { .. } => {}
        StmtKind::ExprStmt(e) => {
            out.push_str(&format!(
                "{indent}{val};\n",
                val = emit_expr(e, ctx)
            ));
        }
        StmtKind::FieldAssign { target, field, value }
            if emit_in_place_update(
                indent,
                &Expr::FieldAccess { target: target.clone(), field: field.clone() },
                value,
                ctx,
            )
            .is_some() =>
        {
            let place = Expr::FieldAccess { target: target.clone(), field: field.clone() };
            out.push_str(&emit_in_place_update(indent, &place, value, ctx).unwrap());
        }
        StmtKind::IndexAssign { target, index, value }
            if emit_in_place_update(
                indent,
                &Expr::Index { target: target.clone(), index: Box::new(index.clone()) },
                value,
                ctx,
            )
            .is_some() =>
        {
            let place = Expr::Index { target: target.clone(), index: Box::new(index.clone()) };
            out.push_str(&emit_in_place_update(indent, &place, value, ctx).unwrap());
        }
        StmtKind::IndexAssign { target, index, value } => {
            // The value and every index are evaluated into temporaries first,
            // so none of them can read the variable while it is mutably
            // borrowed (`xs[0] = xs[1]`, `g[g[0]][1] = 3`).
            let val = strip_outer_parens(emit_expr_typed(value, ctx, Some("DynamicValue".into())));
            let mut pre = Vec::new();
            let place = emit_place(target, ctx, &mut pre);
            let n = pre.len();
            let idx = strip_outer_parens(emit_expr_typed(index, ctx, Some("DynamicValue".into())));
            pre.push(format!("let __ox_ix{n} = {idx};"));
            out.push_str(&format!("{indent}{{\n{indent}    let __ox_tmp = {val};\n"));
            for p in &pre {
                out.push_str(&format!("{indent}    {p}\n"));
            }
            let accessor = if is_vec_var(target, ctx) { "__ox_vec_index_mut" } else { "__ox_index_mut" };
            out.push_str(&format!("{indent}    *{accessor}({place}, __ox_ix{n}) = __ox_tmp;\n{indent}}}\n"));
        }
        StmtKind::FieldAssign { target, field, value } if !matches!(target.as_ref(), Expr::Ident(_)) => {
            // A nested place (`o.p.x = v`, `xs[i].f = v`): same staging as above.
            let val = strip_outer_parens(emit_expr_typed(value, ctx, Some("DynamicValue".into())));
            let mut pre = Vec::new();
            let place = emit_place(target, ctx, &mut pre);
            out.push_str(&format!("{indent}{{\n{indent}    let __ox_tmp = {val};\n"));
            for p in &pre {
                out.push_str(&format!("{indent}    {p}\n"));
            }
            out.push_str(&format!("{indent}    ({place}).set_field(\"{field}\", __ox_tmp);\n{indent}}}\n"));
        }
        StmtKind::FieldAssign { target, field, value } => {
            // The value
            // is staged through a temporary so it can read the variable
            // itself (`p.x = p.x + 1`) before the mutable borrow starts.
            let Expr::Ident(name) = target.as_ref() else {
                unreachable!("guarded by the arm above")
            };
            let val = strip_outer_parens(emit_expr_typed(value, ctx, Some("DynamicValue".into())));
            let recv = if ctx.mutable_captures.contains(name) {
                format!("{name}.borrow_mut()")
            } else {
                name.clone()
            };
            out.push_str(&format!(
                "{indent}let __ox_tmp = {val};\n{indent}{recv}.set_field(\"{field}\", __ox_tmp);\n"
            ));
        }
    }
}

/// A Rust `&DynamicValue` expression for a read-only look at the place `expr`
/// (a variable, or fields / elements reached from one), without cloning the
/// containers on the way; `None` when `expr` isn't such a place, or reading it
/// by reference could clash with the rest of the expression (an index that
/// calls a receiver-mutating method).
fn emit_ref(expr: &Expr, ctx: &Ctx) -> Option<String> {
    match expr {
        Expr::Ident(name) => {
            match ctx.vars.get(name) {
                Some(None) => {}
                Some(Some(t)) if t == "DynamicValue" => {}
                _ => return None,
            }
            Some(if ctx.mutable_captures.contains(name) {
                format!("&*{name}.borrow()")
            } else if name == "self_val" && ctx.self_is_ref {
                "&*self_val".to_string()
            } else {
                format!("&{name}")
            })
        }
        Expr::FieldAccess { target, field } => {
            Some(format!("__ox_fld({}, \"{field}\")", emit_ref(target, ctx)?))
        }
        Expr::Index { target, index } => {
            if contains_method_call(index) {
                return None;
            }
            let inner = emit_ref(target, ctx)?;
            let key = strip_outer_parens(emit_expr_typed(index, ctx, Some("DynamicValue".into())));
            Some(format!("&*__ox_idx({inner}, {key})"))
        }
        _ => None,
    }
}

/// Whether evaluating `expr` can call a method (which may take a receiver by
/// `&mut` and so clash with a shared borrow held by the same expression).
fn contains_method_call(expr: &Expr) -> bool {
    matches!(expr, Expr::MethodCall { .. }) || expr_children(expr).into_iter().any(contains_method_call)
}

/// Whether `expr` is a variable annotated `List` — a bare `Vec<DynamicValue>`
/// in the generated Rust rather than a `DynamicValue::List`.
fn is_vec_var(expr: &Expr, ctx: &Ctx) -> bool {
    matches!(expr, Expr::Ident(v) if matches!(ctx.vars.get(v), Some(Some(t)) if t == "Vec<DynamicValue>"))
}

/// A Rust `&mut DynamicValue` expression for the place `expr` (see
/// `place_root`). Index expressions are evaluated once into `pre` (as
/// `let __ox_ixN = ...;`, left to right) and referenced by name, so they can
/// read the variable being assigned before the mutable borrow starts.
fn emit_place(expr: &Expr, ctx: &Ctx, pre: &mut Vec<String>) -> String {
    match expr {
        Expr::Ident(name) if ctx.mutable_captures.contains(name) => format!("&mut *{name}.borrow_mut()"),
        Expr::Ident(name) if name == "self_val" && ctx.self_is_ref => "&mut *self_val".to_string(),
        Expr::Ident(name) => format!("&mut {name}"),
        Expr::FieldAccess { target, field } => {
            format!("__ox_field_mut({}, \"{field}\")", emit_place(target, ctx, pre))
        }
        Expr::Index { target, index } => {
            let inner = emit_place(target, ctx, pre);
            let n = pre.len();
            let idx = strip_outer_parens(emit_expr_typed(index, ctx, Some("DynamicValue".into())));
            pre.push(format!("let __ox_ix{n} = {idx};"));
            // A variable annotated `List` is a plain `Vec<DynamicValue>`, not a
            // `DynamicValue::List`, so its elements are reached directly.
            if is_vec_var(target, ctx) {
                format!("__ox_vec_index_mut({inner}, __ox_ix{n})")
            } else {
                format!("__ox_index_mut({inner}, __ox_ix{n})")
            }
        }
        _ => unreachable!("typecheck only allows assignment to places"),
    }
}

/// Whether `stmts` can produce a value via `return <expr>` on some
/// reachable path — recurses into `if`/`while`/`for` bodies (control flow
/// that stays inside the same function) but not into a nested `fn` or a
/// lambda body, since those are separate functions with returns of their
/// own. Used by `fn_return_type` to tell an untyped void-ish function
/// (only ever called for side effects, e.g. `fn log(msg) { print(msg) }`)
/// apart from an untyped function that actually returns a `DynamicValue`.
pub(crate) fn body_returns_value(stmts: &[Stmt]) -> bool {
    body_has_value_return(stmts) || body_has_try(stmts)
}

/// Whether the body (not nested fns/closures) contains an `expr?`, which
/// `return`s the `Err` from inside an expression.
pub(crate) fn body_has_try(stmts: &[Stmt]) -> bool {
    let mut found = false;
    visit_exprs(stmts, &mut |e| found |= crate::parser::is_try_match(e));
    found
}

fn body_has_value_return(stmts: &[Stmt]) -> bool {
    let direct = stmts.iter().any(|s| match &s.kind {
        StmtKind::Return(Some(_)) => true,
        StmtKind::If { then_block, else_block, .. } => {
            body_has_value_return(then_block)
                || else_block.as_ref().is_some_and(|eb| body_has_value_return(eb))
        }
        StmtKind::While { body, .. } | StmtKind::For { body, .. } => body_has_value_return(body),
        _ => false,
    });
    // A `return` can also sit in a `match` arm's `{ ... }` block, which is an
    // expression; `visit_exprs` reaches those (but not closures or nested fns).
    let mut in_arm_block = false;
    visit_exprs(stmts, &mut |e| {
        if let Expr::Block(inner) = e {
            in_arm_block |= body_has_value_return(inner);
        }
    });
    direct || in_arm_block
}

/// The Rust return type to declare for `fd`: always `()` for `main`
/// (unconditionally treated as returning nothing, regardless of what its
/// body does); the annotated type, if `fd` declared one; otherwise
/// `DynamicValue` if the body ever returns a value and `()` if it doesn't.
/// That last case matters because emitting `-> DynamicValue` unconditionally
/// (the old default for every untyped function) left a body with no
/// value-returning path emitting no tail expression either — a Rust
/// function whose block ends in a `;`-terminated statement implicitly
/// returns `()`, which then fails to typecheck against a `DynamicValue`
/// declared return type.
fn fn_return_type(fd: &FunctionDef) -> String {
    if fd.name == "main" {
        if body_returns_value(&fd.body) { "DynamicValue".into() } else { "()".into() }
    } else if let Some(t) = fd.return_type.as_ref() {
        rust_type_for(t)
    } else if body_returns_value(&fd.body) {
        "DynamicValue".into()
    } else {
        "()".into()
    }
}

fn emit_fn(
    fd: &FunctionDef,
    out: &mut String,
    indent: &str,
    parent: &Ctx,
    // `Some(struct_name)` when `fd` is a method (already renamed to
    // `self_val`/`{StructName}_{method}` by the caller) — seeds the
    // receiver's struct type so a `self.other_method()` call inside the
    // body can resolve which `impl` block it belongs to.
    self_struct: Option<&str>,
) {
    let param_types: Vec<String> = fd
        .params
        .iter()
        .map(|(_, ty)| {
            ty.as_ref()
                .map(|t| rust_type_for(t))
                .unwrap_or_else(|| "DynamicValue".into())
        })
        .collect();
    let return_type = fn_return_type(fd);
    let self_is_ref = self_struct.is_some_and(|sn| {
        let method = fd.name.strip_prefix(&format!("{sn}_")).unwrap_or(&fd.name);
        parent.mutating_methods.get(sn).is_some_and(|m| m.contains(method))
    });

    // Names this body reassigns, re-`let`s, field-assigns, or passes as a
    // mutating method's receiver — a parameter among them needs `mut`.
    let mut local_assigned = Vec::new();
    let mut seen: HashSet<String> = fd.params.iter().map(|(n, _)| n.clone()).collect();
    collect_assigned(&fd.body, &mut seen, &mut local_assigned);
    collect_mut_receivers(&fd.body, &parent.mutating_methods, &mut local_assigned);

    let params: Vec<String> = fd
        .params
        .iter()
        .zip(&param_types)
        .enumerate()
        .map(|(i, ((name, _), ty))| {
            if i == 0 && self_is_ref {
                "self_val: &mut DynamicValue".to_string()
            } else if local_assigned.contains(name) {
                format!("mut {name}: {ty}")
            } else {
                format!("{name}: {ty}")
            }
        })
        .collect();
    out.push_str(&format!(
        "{indent}#[allow(non_snake_case, unused_variables, unused_mut, unused_assignments, unreachable_code, dead_code, arithmetic_overflow, unconditional_panic)]\n{indent}fn {name}({params}) -> {return_type} {{\n",
        name = user_fn_ident(&fd.name, parent),
        params = params.join(", "),
    ));
    out.push_str(&format!("{indent}    __ox_stack_check();\n"));

    let mut inner_ctx = Ctx::new();
    // Before `enter_fn`, which consults the trait names for parameter types.
    inner_ctx.traits = parent.traits.clone();
    inner_ctx.enter_fn(&fd.name, &fd.params, &fd.type_params, return_type.clone());
    if let Some(struct_name) = self_struct {
        inner_ctx.var_struct_types.insert("self_val".to_string(), struct_name.to_string());
    }
    // Inherit parent functions/methods and assigned vars so calls from
    // within functions resolve correctly.
    {
        let own = inner_ctx.funcs.get(&fd.name).cloned();
        inner_ctx.funcs = parent.funcs.clone();
        if let Some(own) = own {
            if !inner_ctx.funcs.contains_key(&fd.name) {
                std::rc::Rc::make_mut(&mut inner_ctx.funcs).insert(fd.name.clone(), own);
            }
        }
    }
    for (k, v) in &parent.methods {
        inner_ctx.methods.insert(k.clone(), v.clone());
    }
    inner_ctx.method_return_structs = parent.method_return_structs.clone();
    inner_ctx.enums = parent.enums.clone();
    inner_ctx.traits = parent.traits.clone();
    inner_ctx.float_fields = parent.float_fields.clone();
    inner_ctx.float_payloads = parent.float_payloads.clone();
    inner_ctx.mutating_methods = parent.mutating_methods.clone();
    inner_ctx.self_is_ref = self_is_ref;
    inner_ctx.assigned = parent.assigned.clone();
    for name in local_assigned {
        if !inner_ctx.assigned.contains(&name) {
            inner_ctx.assigned.push(name);
        }
    }
    count_uses(&fd.body, &mut inner_ctx.use_counts);
    if self_is_ref {
        // A `&mut` receiver can never be moved out of — every read clones.
        inner_ctx.use_counts.insert("self_val".to_string(), 2);
    }

    for s in &fd.body {
        emit_stmt(s, &mut inner_ctx, out, &format!("{indent}    "));
    }
    // A dynamically-typed function falling off its end returns None, the
    // same as a lambda does (see `emit_lambda`).
    if return_type == "DynamicValue" && !always_returns(&fd.body) {
        out.push_str(&format!("{indent}    DynamicValue::None\n"));
    }

    out.push_str(&format!("{indent}}}\n"));
}

/// Builtins added for CLI/WASM programs and explicit casts. Unlike the
/// older builtins they can collide with names programs already use, so a
/// user-declared function or variable of the same name takes priority.
pub(crate) fn is_cli_builtin(name: &str) -> bool {
    cli_builtin_arity(name).is_some()
}

/// Arities of the I/O and data standard library (`src/stdlib.rs`).
pub(crate) const STDLIB_BUILTINS: &[(&str, usize)] = &[
    ("read_file", 1), ("write_file", 2), ("append_file", 2), ("file_exists", 1), ("list_dir", 1),
    ("remove_file", 1), ("make_dir", 1), ("read_bytes", 1), ("write_bytes", 2), ("hex_encode", 1), ("hex_decode", 1), ("base64_encode", 1), ("base64_decode", 1), ("env", 1), ("exit", 1), ("now_ms", 0), ("mono_ms", 0),
    ("sleep_ms", 1), ("json_parse", 1), ("json_stringify", 1), ("json_pretty", 1),
    ("split_lines", 1), ("pad_left", 3), ("pad_right", 3), ("repeat", 2), ("format_float", 2),
    ("trim_start", 1), ("trim_end", 1), ("http_get", 1), ("http_serve", 2),
    ("route_match", 2), ("query_parse", 1),
    ("cookie_parse", 1), ("sort_by_key", 2), ("time_parts", 1), ("time_format", 2), ("time_parse_iso", 1), ("sha256", 1), ("hmac_sha256", 2), ("const_time_eq", 2), ("random_hex", 1),
    ("pbkdf2_sha256", 4), ("random_bytes_hex", 1), ("password_hash", 1), ("password_verify", 2),
    ("http_serve_pool", 3), ("with_lock", 2), ("shared_get", 1), ("shared_set", 2), ("shared_update", 2),
    ("assert_eq", 2), ("assert_ne", 2),
    ("db_open", 1), ("db_close", 1), ("db_exec", 3), ("db_query", 3), ("db_last_insert_id", 1),
];

fn stdlib_builtin_arity(name: &str) -> Option<usize> {
    STDLIB_BUILTINS.iter().find(|(n, _)| *n == name).map(|(_, a)| *a)
}

/// The fixed argument count of a CLI builtin, or `None` for any other name.
pub(crate) fn cli_builtin_arity(name: &str) -> Option<usize> {
    match name {
        "args" | "read_line" => Some(0),
        "int" | "float" | "str" | "bool" => Some(1),
        _ => stdlib_builtin_arity(name),
    }
}

fn emit_expr_typed(expr: &Expr, ctx: &Ctx, expected: Option<String>) -> String {
    // An unannotated parameter's type is recorded as "": no expectation at all.
    let expected = expected.filter(|e| !e.is_empty());
    match expr {
        Expr::Literal(lit) => match lit {
            Literal::Int(n) => match expected.as_deref() {
                Some("i32") => format!("{n}i32"),
                Some("i64") => format!("{n}i64"),
                Some("f32") => format!("{n}f32"),
                Some("f64") => format!("{n}f64"),
                Some("String") | Some("string") => lit_str(lit),
                Some("bool") => match lit {
                    Literal::Bool(b) => b.to_string(),
                    _ => format!("DynamicValue::Int({n})"),
                },
                _ => format!("DynamicValue::Int({n})"),
            },
            // `1e400` lexes to infinity, which has no literal spelling.
            Literal::Float(n) if !n.is_finite() => {
                let code = if n.is_nan() {
                    "f64::NAN"
                } else if *n > 0.0 {
                    "f64::INFINITY"
                } else {
                    "f64::NEG_INFINITY"
                };
                match expected.as_deref() {
                    Some("f32") => format!("({code} as f32)"),
                    Some("f64") => code.to_string(),
                    _ => format!("DynamicValue::Float({code})"),
                }
            }
            Literal::Float(n) => match expected.as_deref() {
                Some("f32") => format!("{n}f32"),
                Some("f64") => format!("{n}f64"),
                // A whole-number float (e.g. `0.0`) prints via `Display`
                // without a decimal point ("0"), which Rust parses as an
                // integer literal — invalid where `DynamicValue::Float`
                // expects an `f64`. The `f64` suffix (valid on a
                // digits-only literal, no decimal point required) sidesteps
                // that regardless of how `n` happens to print.
                _ => format!("DynamicValue::Float({n}f64)"),
            },
            Literal::Str(_) => match expected.as_deref() {
                Some("String") | Some("string") => format!("\"{}\".to_string()", lit_str(lit)),
                _ => format!("DynamicValue::Str(\"{}\".to_string())", lit_str(lit)),
            },
            Literal::Bool(b) => match expected.as_deref() {
                Some("bool") => b.to_string(),
                _ => format!("DynamicValue::Bool({b})"),
            },
            Literal::None => "DynamicValue::None".into(),
        },
        Expr::Cast { value, ty } => {
            let val = emit_expr_typed(value, ctx, Some("DynamicValue".into()));
            let cast = format!("({val}).cast_to(\"{}\")", rust_type_for(ty));
            match expected.as_deref() {
                None | Some("DynamicValue") => cast,
                Some(et) => unwrap_from_dynamic(&cast, et),
            }
        }
        Expr::Ident(name) => {
            if let Some(var_ty) = ctx.vars.get(name) {
                match (expected.as_deref(), var_ty) {
                    (None | Some("DynamicValue"), Some(ty)) => match ty.as_str() {
                        "i32" | "i64" => format!("DynamicValue::Int({} as i64)", scalar_ref(name, ctx)),
                        "f32" | "f64" => format!("DynamicValue::Float({} as f64)", scalar_ref(name, ctx)),
                        "String" | "string" => format!("DynamicValue::Str({})", ident_ref(name, var_ty, ctx)),
                        "bool" => format!("DynamicValue::Bool({})", scalar_ref(name, ctx)),
                        // Already a DynamicValue at runtime (e.g. a struct
                        // value, or a custom type annotation) — no wrapping
                        // needed, just respect reuse-based cloning.
                        "DynamicValue" => ident_ref(name, var_ty, ctx),
                        "Vec<DynamicValue>" => {
                            format!("DynamicValue::list({})", ident_ref(name, var_ty, ctx))
                        }
                        _ => format!("DynamicValue::Str({})", ident_ref(name, var_ty, ctx)),
                    },
                    (Some(et), Some(ty)) if numeric_conversion(name, ty, et).is_some() => {
                        numeric_conversion(&scalar_ref(name, ctx), ty, et).unwrap()
                    }
                    (Some(et), None) if et != "DynamicValue" => {
                        // `unwrap_from_dynamic`'s methods (`as_i64`, ...) take
                        // `&self` — no clone needed even when reused, just a
                        // borrow first for a mutated capture.
                        let code = if ctx.mutable_captures.contains(name) {
                            format!("{name}.borrow()")
                        } else {
                            name.to_string()
                        };
                        unwrap_from_dynamic(&code, et)
                    }
                    _ => ident_ref(name, var_ty, ctx),
                }
            } else if let Some((param_types, _)) = ctx.funcs.get(name) {
                // A bare reference to a declared function (not a call) —
                // turn it into a first-class function value. typecheck
                // already rejected this for a statically-typed function
                // (see `typecheck::check_expr`'s `Expr::Ident` arm), so by
                // the time we get here every param is a plain DynamicValue.
                let arg_exprs: Vec<String> = (0..param_types.len())
                    .map(|i| format!("args[{i}].clone()"))
                    .collect();
                let call = format!("{}({})", user_fn_ident(name, ctx), arg_exprs.join(", "));
                // A function that returns nothing still has to hand the
                // closure a value back: `None`.
                let body = if ctx.funcs.get(name).is_some_and(|(_, ret)| ret == "()") {
                    format!("{{ {call}; DynamicValue::None }}")
                } else {
                    call
                };
                format!("DynamicValue::Function(OxFn::new(move |args: Vec<DynamicValue>| {body}))")
            } else {
                name.clone()
            }
        }
        Expr::Unary { op, expr } if operator_overload(expr, op.operator_method(), ctx).is_some() => {
            let (struct_name, method) = operator_overload(expr, op.operator_method(), ctx)
                .expect("just checked");
            emit_method_call(&struct_name, method, expr, &[], ctx, expected.as_deref())
        }
        Expr::Unary { op, expr } => {
            match op {
                // A concrete numeric `expected` (e.g. `return -x` inside an
                // `-> i32` function) needs `expr` emitted as that same
                // native type so the negation stays native too — otherwise
                // this always fell back to negating a `DynamicValue` (valid
                // since `Neg` is implemented for it, but not the `i32`/... a
                // typed caller actually expects).
                UnOp::Neg => match expected.as_deref() {
                    Some(et @ ("i32" | "i64" | "f32" | "f64")) => {
                        format!("-{}", emit_expr_typed(expr, ctx, Some(et.into())))
                    }
                    _ => format!("-{}", emit_expr(expr, ctx)),
                },
                UnOp::Not => {
                    let rendered = format!("!({})", emit_bool_expr(expr, ctx));
                    if expected.as_deref() == Some("bool") {
                        rendered
                    } else {
                        format!("DynamicValue::Bool({})", strip_outer_parens(rendered))
                    }
                }
            }
        }
        // An arithmetic operator whose left operand is a struct that
        // overloads it becomes an ordinary static method call —
        // `a + b` emits exactly what `a.__add__(b)` would.
        Expr::Binary { lhs, op, rhs }
            if operator_overload(lhs, op.operator_method(), ctx).is_some() =>
        {
            let (struct_name, method) = operator_overload(lhs, op.operator_method(), ctx)
                .expect("just checked");
            emit_method_call(
                &struct_name,
                method,
                lhs,
                std::slice::from_ref(rhs.as_ref()),
                ctx,
                expected.as_deref(),
            )
        }
        Expr::Binary { lhs, op, rhs } if matches!(op, BinOp::And | BinOp::Or) => {
            // Short-circuit for real: emit native Rust &&/|| directly over
            // already-bool-producing operands (comparisons, other And/Or/Not),
            // or over `.is_truthy()` for anything else (a DynamicValue
            // operator overload would eagerly evaluate both sides instead).
            let l = emit_bool_expr(lhs, ctx);
            let r = emit_bool_expr(rhs, ctx);
            let op_str = if *op == BinOp::And { "&&" } else { "||" };
            let rendered = format!("({l} {op_str} {r})");
            if expected.as_deref() == Some("bool") {
                rendered
            } else {
                format!("DynamicValue::Bool({})", strip_outer_parens(rendered))
            }
        }
        // `String + String` doesn't compile in Rust — only `String + &str`
        // does (`impl Add<&str> for String`) — so a native `String`-typed
        // concatenation needs its RHS borrowed. Native `String`s always
        // coerce to `&str` here regardless of whether `r` itself came from
        // a variable or a literal, so this borrows unconditionally rather
        // than only for one of those.
        Expr::Binary { lhs, op: BinOp::Add, rhs } if matches!(expected.as_deref(), Some("String" | "string")) => {
            let l = emit_expr_typed(lhs, ctx, expected.clone());
            let r = emit_expr_typed(rhs, ctx, expected.clone());
            format!("({l} + &{r})")
        }
        Expr::Binary { lhs, op, rhs } => {
            // When expected is bool, both operands must be DynamicValue so
            // that PartialEq for DynamicValue is used.
            let expected_for_binop = if expected.as_deref() == Some("bool") {
                Some("DynamicValue".into())
            } else {
                expected.clone()
            };
            let mut l = emit_expr_typed(lhs, ctx, expected_for_binop.clone());
            // A block-shaped operand (an `if`/`match` expression) at the start
            // of a statement would end the statement before the operator.
            if l.trim_start().starts_with('{') {
                l = format!("({l})");
            }
            let r = emit_expr_typed(rhs, ctx, expected_for_binop);
            let op_str = match op {
                BinOp::Add => "+",
                BinOp::Sub => "-",
                BinOp::Mul => "*",
                BinOp::Div => "/",
                BinOp::Eq => "==",
                BinOp::Ne => "!=",
                BinOp::Lt => "<",
                BinOp::Gt => ">",
                BinOp::Le => "<=",
                BinOp::Ge => ">=",
                BinOp::Mod => "%",
                BinOp::And | BinOp::Or => unreachable!("handled above"),
            };
            // Every binary expression is parenthesised: an operand's text is
            // spliced into its parent verbatim, so dropping parens here would
            // change precedence (`(a + b) * c` must not become `a + b * c`).
            // Redundant outermost parens are stripped at statement level
            // instead, where no parent can be affected — see `strip_outer_parens`.
            let rendered = format!("({l} {op_str} {r})");
            // A comparison yields a native `bool`. Anywhere a value is
            // wanted (a `let`, a `return`, a call argument) it has to be a
            // `DynamicValue`, so wrap it unless the caller asked for `bool`.
            let is_comparison = matches!(
                op,
                BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Gt | BinOp::Le | BinOp::Ge
            );
            if is_comparison && expected.as_deref() != Some("bool") {
                format!("DynamicValue::Bool({})", strip_outer_parens(rendered))
            } else {
                rendered
            }
        }
        Expr::Call { callee, args } => {
            // For a direct call `f(...)`, resolve `f`'s bare name rather
            // than running it through the general Ident-emission logic —
            // that logic would wrap a declared function's plain name into
            // a first-class DynamicValue::Function value instead of naming
            // it for a direct Rust call.
            let callee_name = match callee.as_ref() {
                Expr::Ident(name) => Some(name.as_str()),
                _ => None,
            };
            let callee_str = match callee_name {
                Some(name) => name.to_string(),
                None => emit_expr(callee, ctx),
            };
            let collection_struct_method = if matches!(callee_str.as_str(), "push" | "slice" | "len") {
                args.first().and_then(|a| struct_type_of(a, ctx)).and_then(|struct_name| {
                    ctx.methods
                        .get(&struct_name)
                        .and_then(|m| m.get(&callee_str))
                        .cloned()
                        .map(|sig| (struct_name, sig))
                })
            } else {
                None
            };
            let len_ref = if callee_str == "len"
                && args.len() == 1
                && collection_struct_method.is_none()
                && !ctx.funcs.contains_key("len")
                && !ctx.vars.contains_key("len")
            {
                emit_ref(&args[0], ctx)
            } else {
                None
            };
            if let Some(r) = len_ref {
                convert_call_result(&format!("__ox_len({r})"), "DynamicValue", expected.as_deref())
            } else if let Some((struct_name, _)) = collection_struct_method {
                // `push(x, v)`/etc. called as a plain function, where `x` is
                // a struct that defines its own same-named method — see
                // `typecheck::check_expr`'s `Expr::Call` arm, which this
                // mirrors, and `Expr::MethodCall` just below.
                emit_method_call(&struct_name, &callee_str, &args[0], &args[1..], ctx, expected.as_deref())
            } else if callee_str == "print" {
                let args_str: Vec<String> = args
                    .iter()
                    .map(|a| emit_arg(a, ctx, Some("DynamicValue".into())))
                    .collect();
                // Multi-arg print: format! each arg to String, then join with space
                if args_str.len() == 1 {
                    format!("print({})", args_str[0])
                } else {
                    let placeholders = vec!["{}"; args_str.len()].join(" ");
                    let to_strings: Vec<String> = args_str
                        .iter()
                        .map(|a| format!("({a}).to_string()"))
                        .collect();
                    format!(
                        "print(DynamicValue::Str(format!(\"{placeholders}\", {})))",
                        to_strings.join(", ")
                    )
                }
            } else if callee_str == "__ox_tuple_arity" && args.len() == 2 {
                // Generated by `let (a, b) = ...` — see `Parser::parse_let_destructure`.
                let value = emit_expr_typed(&args[0], ctx, Some("DynamicValue".into()));
                let n = emit_expr_typed(&args[1], ctx, Some("i64".into()));
                format!("tuple_arity({value}, {n})")
            } else if callee_str == "assert_expr" || callee_str == "assert" {
                let arg = emit_expr_typed(&args[0], ctx, Some("bool".into()));
                let msg = if args.len() > 1 {
                    let m = emit_expr_typed(&args[1], ctx, Some("String".into()));
                    m
                } else {
                    "\"assertion failed\".to_string()".into()
                };
                format!("assert_expr({arg}, {msg})")
            } else if is_cli_builtin(&callee_str) && !ctx.funcs.contains_key(&callee_str) && !callee_name.is_some_and(|n| ctx.vars.contains_key(n)) {
                // `args`, `read_line`, `int`, `float`, `str`, `bool`: a user
                // function (or local variable) of the same name wins. Argument
                // counts are checked by the typechecker (`cli_builtin_arity`).
                let call = match callee_str.as_str() {
                    "args" => "__ox_args()".to_string(),
                    "read_line" => "__ox_read_line()".to_string(),
                    other => {
                        let a: Vec<String> = args
                            .iter()
                            .map(|a| emit_arg(a, ctx, Some("DynamicValue".into())))
                            .collect();
                        format!("__ox_{other}({})", a.join(", "))
                    }
                };
                // These return a `DynamicValue`; unwrap it for a typed context
                // such as `let n: Int = int("7")`.
                convert_call_result(&call, "DynamicValue", expected.as_deref())
            } else if callee_name.is_some_and(|n| ctx.vars.contains_key(n)) {
                // `callee` names a local variable holding a function value
                // (not a declared function) — dispatch through
                // DynamicValue::call_fn instead of a direct Rust call.
                let name = callee_name.unwrap();
                let args_str: Vec<String> = args
                    .iter()
                    .map(|a| emit_arg(a, ctx, Some("DynamicValue".into())))
                    .collect();
                let var_ty = ctx.vars.get(name).cloned().flatten();
                let recv = ident_ref(name, &var_ty, ctx);
                let call = format!("{recv}.call_fn(vec![{}])", args_str.join(", "));
                match expected.as_deref() {
                    None | Some("DynamicValue") => call,
                    Some(et) => unwrap_from_dynamic(&call, et),
                }
            } else if !matches!(callee.as_ref(), Expr::Ident(_)) {
                // Any callee that isn't a plain name is a function value:
                // `(fn(x) { ... })(5)`, `ops[i](x)`, `make(1)(2)`, `s.mk()(3)`,
                // `(o.f)(4)`, `t.0(5)`.
                let args_str: Vec<String> = args
                    .iter()
                    .map(|a| emit_arg(a, ctx, Some("DynamicValue".into())))
                    .collect();
                let call = format!("({callee_str}).call_fn(vec![{}])", args_str.join(", "));
                match expected.as_deref() {
                    None | Some("DynamicValue") => call,
                    Some(et) => unwrap_from_dynamic(&call, et),
                }
            } else {
                let (param_types, ret_ty) = if let Some((ptys, ret)) = ctx.funcs.get(&callee_str) {
                    (ptys.clone(), ret.clone())
                } else {
                    (
                        vec!["DynamicValue".into(); args.len()],
                        "DynamicValue".into(),
                    )
                };
                let args_str: Vec<String> = args
                    .iter()
                    .zip(param_types.iter())
                    .map(|(a, pt)| emit_arg(a, ctx, Some(pt.clone())))
                    .collect();
                let call_name = if ctx.funcs.contains_key(&callee_str) { user_fn_ident(&callee_str, ctx) } else { rust_ident(&callee_str) };
                let call = format!("{}({})", call_name, args_str.join(", "));
                convert_call_result(&call, &ret_ty, expected.as_deref())
            }
        }
        Expr::MethodCall { receiver, method, args } => {
            // typecheck already rejected any receiver whose struct type
            // isn't statically resolvable this same way — see
            // `typecheck::struct_type_of`.
            match struct_type_of(receiver, ctx) {
                Some(struct_name) => emit_method_call(&struct_name, method, receiver, args, ctx, expected.as_deref()),
                None => emit_dynamic_method_call(receiver, method, args, ctx, expected.as_deref()),
            }
        }
        Expr::List(items) => {
            let items_str: Vec<String> = items.iter().map(|i| emit_expr(i, ctx)).collect();
            if expected.as_deref() == Some("Vec<DynamicValue>") {
                format!("vec![{}]", items_str.join(", "))
            } else {
                format!("DynamicValue::list(vec![{}])", items_str.join(", "))
            }
        }
        Expr::Tuple(items) => {
            let items_str: Vec<String> = items
                .iter()
                .map(|i| emit_expr_typed(i, ctx, Some("DynamicValue".into())))
                .collect();
            format!("DynamicValue::tuple(vec![{}])", items_str.join(", "))
        }
        Expr::Index { target, index } => {
            let by_ref = if contains_method_call(index) { None } else { emit_ref(target, ctx) };
            let t = if by_ref.is_some() { String::new() } else { emit_expr(target, ctx) };
            // An integer literal can only index a List/String/Tuple: skip the Map lookup.
            let code = if let Some(r) = by_ref {
                let key = strip_outer_parens(emit_expr_typed(index, ctx, Some("DynamicValue".into())));
                format!("__ox_idx({r}, {key}).into_owned()")
            } else if matches!(index.as_ref(), Expr::Literal(Literal::Int(_))) {
                let i = strip_outer_parens(emit_expr_typed(index, ctx, Some("i64".into())));
                format!("{t}.index({i})")
            } else {
                let i = strip_outer_parens(emit_expr_typed(index, ctx, Some("DynamicValue".into())));
                format!("{t}.index_any({i})")
            };
            match expected.as_deref() {
                None | Some("DynamicValue") => code,
                Some(et) => unwrap_from_dynamic(&code, et),
            }
        }
        Expr::FieldAccess { target, field } => {
            let code = match emit_ref(target, ctx) {
                Some(r) => format!("__ox_fld({r}, \"{field}\").clone()"),
                None => format!("{}.field(\"{field}\")", emit_expr(target, ctx)),
            };
            match expected.as_deref() {
                None | Some("DynamicValue") => code,
                Some(et) => unwrap_from_dynamic(&code, et),
            }
        }
        Expr::StructInit { name, fields } => {
            let fields_str: Vec<String> = fields
                .iter()
                .map(|(fname, fval)| {
                    let mut v = emit_expr_typed(fval, ctx, Some("DynamicValue".into()));
                    if ctx.float_fields.contains(&(name.clone(), fname.clone())) {
                        v = format!("({v}).widen_int()");
                    }
                    format!("(\"{fname}\".to_string(), {v})")
                })
                .collect();
            format!(
                "DynamicValue::Struct(\"{name}\".to_string(), vec![{}])",
                fields_str.join(", ")
            )
        }
        Expr::Lambda { params, body } => emit_lambda(params, body, ctx),
        Expr::EnumInit { enum_name, variant, args } => {
            // Not actually an enum — a qualified reference into an
            // `import ... as {enum_name}`-aliased module, resolved to a
            // real function by `pipeline::qualify_stmts` — see
            // `typecheck::check_expr`'s `Expr::EnumInit` arm, which this
            // mirrors exactly (an enum always wins on a name clash).
            if !ctx.enums.contains(enum_name) {
                let qualified = format!("{enum_name}::{variant}");
                if let Some((param_types, ret_ty)) = ctx.funcs.get(&qualified).cloned() {
                    let args_str: Vec<String> = args
                        .iter()
                        .zip(param_types.iter())
                        .map(|(a, pt)| emit_arg(a, ctx, Some(pt.clone())))
                        .collect();
                    let call = format!("{}({})", rust_ident(&qualified), args_str.join(", "));
                    return convert_call_result(&call, &ret_ty, expected.as_deref());
                }
            }
            // `Option::None()` is the same value as the `None` literal (one
            // absent value: equal, the same map key, `None()` matches both).
            if enum_name == "Option" && variant == "None" && args.is_empty() {
                return "DynamicValue::None".to_string();
            }
            let args_str: Vec<String> = args
                .iter()
                .enumerate()
                .map(|(i, a)| {
                    let v = emit_arg(a, ctx, Some("DynamicValue".into()));
                    if ctx.float_payloads.contains(&(enum_name.clone(), variant.clone(), i)) {
                        format!("({v}).widen_int()")
                    } else {
                        v
                    }
                })
                .collect();
            format!(
                "DynamicValue::Enum(\"{enum_name}\".to_string(), \"{variant}\".to_string(), vec![{}])",
                args_str.join(", ")
            )
        }
        Expr::Match { scrutinee, arms } => emit_match(scrutinee, arms, ctx, expected.as_deref()),
        Expr::Block(_) => unreachable!("a block only appears as a match arm body, which `emit_match` handles"),
    }
}

/// Lowers a lambda literal to an inline Rust closure wrapped in
/// `DynamicValue::Function`. Each free variable (see `free_vars_in_lambda`)
/// gets one capture-prelude binding, evaluated at this exact point in
/// program order so a mutation of the original afterward can't affect the
/// already-captured value:
///
/// - read-only (or already `Rc<RefCell<_>>` from an enclosing lambda that
///   also mutates it — see below): `let mut {var} = {var}.clone();`, a
///   plain clone (an `Rc::clone` in the latter case, sharing the same cell).
/// - mutated inside *this* lambda's own body for the first time:
///   `let {var} = Rc::new(RefCell::new({var}.clone()));`. `OxFn` requires a
///   plain `Fn` (a lambda value might be called more than once), and Rust's
///   `Fn` closures can never reassign their own by-value-captured
///   environment — interior mutability sidesteps that entirely: the
///   closure only ever *reads* its `Rc<RefCell<_>>` binding (never
///   reassigns it, so it's never `mut`), and mutates through
///   `.borrow_mut()` instead. See `Ctx::mutable_captures`, which every read
///   (`ident_ref`/`scalar_ref`) and write (`assign_target`) of a captured
///   name in the body below now goes through.
///
/// A nested lambda capturing an already-wrapped name inherits
/// `mutable_captures` for it (whether or not it mutates it further), so a
/// plain `.clone()` of what's already an `Rc<RefCell<_>>` correctly shares
/// the same cell rather than rewrapping it.
fn emit_lambda(params: &[String], body: &[Stmt], ctx: &Ctx) -> String {
    let free = free_vars_in_lambda(params, body, ctx);

    let mut seen: HashSet<String> = free.iter().cloned().chain(params.iter().cloned()).collect();
    let mut assigned_here = Vec::new();
    collect_assigned(body, &mut seen, &mut assigned_here);
    collect_mut_receivers(body, &ctx.mutating_methods, &mut assigned_here);
    let newly_mutated: HashSet<&String> = free.iter().filter(|n| assigned_here.contains(n)).collect();

    let mut inner_ctx = Ctx::new();
    inner_ctx.funcs = ctx.funcs.clone();
    inner_ctx.native_fns = ctx.native_fns.clone();
    inner_ctx.methods = ctx.methods.clone();
    inner_ctx.method_return_structs = ctx.method_return_structs.clone();
    inner_ctx.enums = ctx.enums.clone();
    inner_ctx.traits = ctx.traits.clone();
    inner_ctx.float_fields = ctx.float_fields.clone();
    inner_ctx.float_payloads = ctx.float_payloads.clone();
    inner_ctx.mutating_methods = ctx.mutating_methods.clone();
    for name in &free {
        if let Some(ty) = ctx.vars.get(name) {
            inner_ctx.vars.insert(name.clone(), ty.clone());
        }
        if let Some(sname) = ctx.var_struct_types.get(name) {
            inner_ctx.var_struct_types.insert(name.clone(), sname.clone());
        }
        if ctx.mutable_captures.contains(name) || newly_mutated.contains(name) {
            inner_ctx.mutable_captures.insert(name.clone());
        }
    }
    for p in params {
        inner_ctx.vars.insert(p.clone(), None);
    }
    let mut seen: HashSet<String> = params.iter().cloned().collect();
    collect_assigned(body, &mut seen, &mut inner_ctx.assigned);
    collect_mut_receivers(body, &ctx.mutating_methods, &mut inner_ctx.assigned);
    count_uses(body, &mut inner_ctx.use_counts);
    // `ident_ref`'s "only clone when read more than once" heuristic assumes
    // a fresh binding per call, which holds for `params` (rebound from
    // `args` on every invocation) but not for a captured free variable —
    // its capture-prelude binding lives across every call the closure ever
    // makes, so even one read per call would move out of it on the first
    // call and fail to compile (or panic) on the second. Force every free
    // variable to always be treated as reused. (A `mutable_captures` name
    // ignores this map entirely — see `ident_ref` — so it's harmless to set
    // regardless.)
    for name in &free {
        inner_ctx.use_counts.insert(name.clone(), 2);
    }

    let mut closure_body = String::new();
    for s in body {
        emit_stmt(s, &mut inner_ctx, &mut closure_body, "        ");
    }

    let mut prelude = String::new();
    for name in &free {
        if newly_mutated.contains(name) && !ctx.mutable_captures.contains(name) {
            prelude.push_str(&format!(
                "let {name} = OxCell::new({name}.clone());\n    "
            ));
        } else {
            prelude.push_str(&format!("let mut {name} = {name}.clone();\n    "));
        }
    }

    let mut param_binds = String::new();
    for (i, p) in params.iter().enumerate() {
        param_binds.push_str(&format!("let mut {p} = args[{i}].clone();\n        "));
    }

    // The trailing `DynamicValue::None` gives the closure a tail expression
    // regardless of whether `body` ends with an explicit `return` — Rust
    // only warns ("unreachable expression") when it does, rather than
    // failing to infer the closure's return type when it doesn't.
    format!(
        "DynamicValue::Function(OxFn::new({{\n    {prelude}move |args: Vec<DynamicValue>| -> DynamicValue {{\n        {param_binds}{closure_body}        DynamicValue::None\n    }}\n}}))"
    )
}

/// Lowers `match scrutinee { pattern => expr, ... }` to a Rust if/else-if
/// chain over the scrutinee's runtime `DynamicValue`, evaluated once into a
/// `__match_scrutinee` binding (block-scoped, so nested `match`es never
/// collide). An if/else chain — rather than a native Rust `match` on the
/// variant-name string — is what actually generalizes across this
/// language's four pattern kinds without contorting three of them
/// (`Literal`/`Wildcard`/`Binding`) to fit a string-keyed `match`; every
/// arm still ultimately reduces to one boolean test plus a binding
/// prelude, so nothing about `EnumVariant` dispatch is any less direct
/// here than a native `match` would make it. Falls through to a `panic!`
/// if the scrutinee doesn't match anything — typecheck's exhaustiveness
/// check (see `typecheck::check_expr`'s `Expr::Match` arm) means this is
/// only reachable when the scrutinee's enum type wasn't statically known.
/// The test, bindings prelude and bound names for matching `pattern` against
/// the value expression `subject`. Recursive so a tuple pattern's elements
/// can themselves be literals, bindings, wildcards or further tuples.
fn pattern_code(pattern: &Pattern, subject: &str, ctx: &Ctx) -> (String, String, Vec<String>) {
    match pattern {
        Pattern::Wildcard => ("true".to_string(), String::new(), Vec::new()),
        Pattern::Binding(name) => (
            "true".to_string(),
            format!("let {name} = {subject}.clone();\n"),
            vec![name.clone()],
        ),
        Pattern::Literal(lit) => {
            let lit_code = emit_expr_typed(&Expr::Literal(lit.clone()), ctx, Some("DynamicValue".into()));
            (format!("{subject} == {lit_code}"), String::new(), Vec::new())
        }
        Pattern::EnumVariant { variant, bindings, .. } => {
            let test = format!("{subject}.enum_variant_name() == \"{variant}\"");
            let mut prelude = String::new();
            for (i, b) in bindings.iter().enumerate() {
                prelude.push_str(&format!("let {b} = {subject}.enum_payload()[{i}].clone();\n"));
            }
            (test, prelude, bindings.clone())
        }
        Pattern::Variant { variant, subs, .. } => {
            let mut tests = vec![
                format!("{subject}.enum_variant_name() == \"{variant}\""),
                format!("{subject}.has_payload_len({})", subs.len()),
            ];
            let mut prelude = String::new();
            let mut bound = Vec::new();
            for (i, sub) in subs.iter().enumerate() {
                let (t, p, b) = pattern_code(sub, &format!("{subject}.enum_payload()[{i}]"), ctx);
                if t != "true" {
                    tests.push(t);
                }
                prelude.push_str(&p);
                bound.extend(b);
            }
            (tests.join(" && "), prelude, bound)
        }
        Pattern::Struct { name, fields } => {
            let mut tests = vec![format!("{subject}.is_struct_named(\"{name}\")")];
            let mut prelude = String::new();
            let mut bound = Vec::new();
            for (fname, sub) in fields {
                let (t, p, b) = pattern_code(sub, &format!("{subject}.field(\"{fname}\")"), ctx);
                if t != "true" {
                    tests.push(t);
                }
                prelude.push_str(&p);
                bound.extend(b);
            }
            (tests.join(" && "), prelude, bound)
        }
        // `patterns::resolve` removes these before code generation; a
        // guard is split off by `emit_match`.
        Pattern::Fields { .. } => ("false".to_string(), String::new(), Vec::new()),
        Pattern::Guarded(inner, _) => pattern_code(inner, subject, ctx),
        Pattern::Tuple(items) => {
            let mut tests = vec![format!("{subject}.is_tuple_of({})", items.len())];
            let mut prelude = String::new();
            let mut bound = Vec::new();
            for (i, item) in items.iter().enumerate() {
                let (t, p, b) = pattern_code(item, &format!("{subject}.tuple_items()[{i}]"), ctx);
                if t != "true" {
                    tests.push(t);
                }
                prelude.push_str(&p);
                bound.extend(b);
            }
            (tests.join(" && "), prelude, bound)
        }
    }
}

/// A `=> { ... }` arm: its statements, then its value — the last statement
/// when that is an expression statement, otherwise nothing (the block is a
/// unit expression, which the checker keeps from being used as a value).
fn emit_block_arm(stmts: &[Stmt], ctx: &mut Ctx, expected: Option<&str>) -> String {
    let mut out = String::new();
    let (body, tail) = match stmts.split_last() {
        Some((last, rest)) if matches!(last.kind, StmtKind::ExprStmt(_)) => (rest, Some(last)),
        _ => (stmts, None),
    };
    for s in body {
        emit_stmt(s, ctx, &mut out, "    ");
    }
    if let Some(Stmt { kind: StmtKind::ExprStmt(e), .. }) = tail {
        out.push_str(&strip_outer_parens(emit_expr_typed(e, ctx, expected.map(|s| s.to_string()))));
    }
    out
}

fn emit_match(scrutinee: &Expr, arms: &[(Pattern, Expr)], ctx: &Ctx, expected: Option<&str>) -> String {
    let scrutinee_code = strip_outer_parens(emit_expr_typed(scrutinee, ctx, Some("DynamicValue".into())));
    let has_guard = arms.iter().any(|(p, _)| matches!(p, Pattern::Guarded(..)));

    let mut chain = String::new();
    for (pattern, body) in arms {
        let (inner, guard) = match pattern {
            Pattern::Guarded(inner, g) => (inner.as_ref(), Some(g.as_ref())),
            p => (p, None),
        };
        let (test, prelude, bound) = pattern_code(inner, "__match_scrutinee", ctx);

        // Everything the enclosing scope knows (including the return type, so a
        // `return` inside a block arm converts its value correctly).
        let mut arm_ctx = ctx.clone();
        for name in &bound {
            arm_ctx.vars.insert(name.clone(), None);
            // Each binding is a fresh, arm-local `let ... = ....clone();`
            // evaluated once per match — same reasoning as a lambda's
            // capture prelude: force every read of it within the arm body
            // to clone rather than move, since it may be referenced more
            // than once in that one expression.
            arm_ctx.use_counts.insert(name.clone(), 2);
        }
        let body_code = match body {
            Expr::Block(stmts) => emit_block_arm(stmts, &mut arm_ctx, expected),
            _ => strip_outer_parens(emit_expr_typed(body, &arm_ctx, expected.map(|s| s.to_string()))),
        };

        if has_guard {
            // A failed guard must fall through to the next arm, which an
            // if/else chain can't express: use a labeled block and `break`
            // out of it with the arm's value.
            let guard_code = guard.map(|g| strip_outer_parens(emit_bool_expr(g, &arm_ctx)));
            let take = format!("break '__ox_match ({{\n{body_code}\n}});");
            let inner_code = match guard_code {
                Some(g) => format!("if {g} {{\n{take}\n}}"),
                None => take,
            };
            chain.push_str(&format!("if {test} {{\n{prelude}{inner_code}\n}}\n"));
        } else {
            chain.push_str(&format!("if {test} {{\n{prelude}{body_code}\n}} else "));
        }
    }
    // `expr?` is a two-arm match on `Ok`/`Err`; falling through it means the
    // operand wasn't a Result, which deserves its own message.
    let is_try = arms.len() == 2
        && matches!(&arms[0].0, Pattern::EnumVariant { bindings, .. } if bindings.len() == 1 && bindings[0] == crate::parser::TRY_OK);
    let no_match = if is_try {
        "panic!(\"`?` needs a Result (Ok or Err), got {:?}\", __match_scrutinee)"
    } else {
        "panic!(\"no match arm matched the scrutinee: {:?}\", __match_scrutinee)"
    };
    if has_guard {
        return format!(
            "{{\nlet __match_scrutinee = {scrutinee_code};\n'__ox_match: {{\n{chain}{no_match}\n}}\n}}"
        );
    }
    chain.push_str(&format!("{{ {no_match} }}"));

    format!("{{\nlet __match_scrutinee = {scrutinee_code};\n{chain}\n}}")
}

/// Removes one pair of parentheses that wraps the *whole* of `code`, if any
/// (`(a + b)` -> `a + b`; `(a) + (b)` and `(x).foo()` are left alone). Only
/// safe where the result isn't spliced into a larger expression.
/// Emits one call argument. Arguments sit between commas, so the outermost
/// parentheses of a binary expression are redundant (and rustc warns).
fn emit_arg(expr: &Expr, ctx: &Ctx, expected: Option<String>) -> String {
    strip_outer_parens(emit_expr_typed(expr, ctx, expected))
}

fn strip_outer_parens(code: String) -> String {
    if !(code.starts_with('(') && code.ends_with(')')) {
        return code;
    }
    // Parentheses inside a string literal (`")"`) don't count.
    let mut depth = 0usize;
    let mut in_str = false;
    let mut escaped = false;
    for (i, c) in code.char_indices() {
        if in_str {
            match (escaped, c) {
                (true, _) => escaped = false,
                (false, '\\') => escaped = true,
                (false, '"') => in_str = false,
                _ => {}
            }
            continue;
        }
        match c {
            '"' => in_str = true,
            '(' => depth += 1,
            ')' => {
                depth = depth.saturating_sub(1);
                if depth == 0 && i != code.len() - 1 {
                    return code;
                }
            }
            _ => {}
        }
    }
    code[1..code.len() - 1].to_string()
}

fn emit_expr(expr: &Expr, ctx: &Ctx) -> String {
    emit_expr_typed(expr, ctx, None)
}

/// True for expressions whose generated Rust code is already a native
/// `bool` (comparisons, `&&`/`||`, `!`) rather than a `DynamicValue`.
fn is_bool_producing(expr: &Expr) -> bool {
    matches!(
        expr,
        Expr::Binary {
            op: BinOp::Eq
                | BinOp::Ne
                | BinOp::Lt
                | BinOp::Gt
                | BinOp::Le
                | BinOp::Ge
                | BinOp::And
                | BinOp::Or,
            ..
        } | Expr::Unary { op: UnOp::Not, .. }
    )
}

/// Emits an expression as a native `bool`, for use inside `&&`/`||`/`!`
/// codegen. Bool-producing expressions are used as-is; anything else is
/// treated as a `DynamicValue` and unwrapped via `is_truthy()`.
fn emit_bool_expr(expr: &Expr, ctx: &Ctx) -> String {
    if is_bool_producing(expr) {
        emit_expr_typed(expr, ctx, Some("bool".into()))
    } else {
        format!(
            "({}).is_truthy()",
            emit_expr_typed(expr, ctx, Some("DynamicValue".into()))
        )
    }
}

fn lit_str(lit: &Literal) -> String {
    match lit {
        Literal::Str(s) => {
            let mut escaped = String::with_capacity(s.len());
            for c in s.chars() {
                match c {
                    '\\' => escaped.push_str("\\\\"),
                    '"' => escaped.push_str("\\\""),
                    '\n' => escaped.push_str("\\n"),
                    '\r' => escaped.push_str("\\r"),
                    '\t' => escaped.push_str("\\t"),
                    // Control and invisible formatting characters (bidi overrides,
                    // zero-width marks, a BOM): rustc rejects some of them in a
                    // literal (`text_direction_codepoint_in_literal`), and the
                    // rest are unreadable in the generated source.
                    c if c.is_control()
                        || matches!(c as u32, 0x200B..=0x200F | 0x2028..=0x202E | 0x2060..=0x2064 | 0x2066..=0x2069 | 0xFEFF) =>
                    {
                        escaped.push_str(&format!("\\u{{{:x}}}", c as u32))
                    }
                    c => escaped.push(c),
                }
            }
            escaped
        }
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::tokenize;
    use crate::parser::Parser;

    fn transpile_source(source: &str) -> String {
        let tokens = tokenize(source).expect("lex");
        let program = Parser::new(&tokens).parse_program().expect("parse");
        transpile(&program)
    }

    #[test]
    fn transpile_let_int() {
        let rust = transpile_source("let x = 5");
        assert!(rust.contains("DynamicValue::Int(5)"));
        assert!(rust.contains("let x ="));
    }

    #[test]
    fn transpile_fn() {
        let rust = transpile_source("fn f(x) { return x + 1 }");
        assert!(rust.contains("fn f(x: DynamicValue) -> DynamicValue"));
        assert!(rust.contains("return x + DynamicValue::Int(1)"));
    }

    #[test]
    fn transpile_if() {
        let rust = transpile_source("if (x > 0) { let y = 1 } else { let y = 2 }");
        assert!(rust.contains("if x > DynamicValue::Int(0) {"));
        assert!(rust.contains("let y = DynamicValue::Int(1)"));
    }

    #[test]
    fn transpile_print() {
        let rust = transpile_source("print(42)");
        assert!(rust.contains("print(DynamicValue::Int(42))"));
    }

    #[test]
    fn transpile_list() {
        let rust = transpile_source("let xs = [1, 2]");
        assert!(
            rust.contains("DynamicValue::list(vec![DynamicValue::Int(1), DynamicValue::Int(2)]")
        );
    }

    #[test]
    fn transpile_type_annotations() {
        let rust =
            transpile_source("fn add(a: Int, b: Int) -> Int { return a + b }");
        assert!(rust.contains("fn add(a: i64, b: i64) -> i64"));
        assert!(rust.contains("return a + b;"));
    }

    #[test]
    fn transpile_assert() {
        let rust = transpile_source("let x = true assert(x)");
        assert!(rust.contains("assert_expr"));
        assert!(rust.contains("DynamicValue::Bool(true)"));
    }

    #[test]
    fn transpile_assert_with_msg() {
        let rust = transpile_source("assert(true, \"should pass\")");
        assert!(rust.contains("assert_expr"));
        assert!(rust.contains("\"should pass\""));
    }

    #[test]
    fn transpile_logical_and_or_short_circuit() {
        let rust = transpile_source("print(true && false)");
        assert!(rust.contains(".is_truthy() && ("));
        let rust = transpile_source("print(true || false)");
        assert!(rust.contains(".is_truthy() || ("));
    }

    #[test]
    fn transpile_not() {
        let rust = transpile_source("print(!true)");
        assert!(rust.contains("!((DynamicValue::Bool(true)).is_truthy())"));
    }

    #[test]
    fn transpile_index() {
        let rust = transpile_source("let xs = [1, 2]\nprint(xs[0])");
        assert!(rust.contains("__ox_idx(&xs, DynamicValue::Int(0)).into_owned()"), "{rust}");
    }

    #[test]
    fn transpile_index_unwraps_to_concrete_type() {
        let rust = transpile_source("let xs = [1, 2]\nlet y: i32 = xs[0]");
        assert!(rust.contains("__ox_idx(&xs, DynamicValue::Int(0)).into_owned().as_i64()"), "{rust}");
    }

    #[test]
    fn transpile_for_loop_codegen() {
        let rust = transpile_source("for x in xs {\n    print(x)\n}");
        assert!(rust.contains("for x in (xs).into_list()"));
    }

    #[test]
    fn transpile_for_loop_reassigned_var_is_mut() {
        let rust = transpile_source("for x in xs {\n    x = x + 1\n}");
        assert!(rust.contains("for mut x in (xs).into_list()"));
    }

    #[test]
    fn transpile_break_and_continue() {
        let rust = transpile_source("while true {\n    break\n    continue\n}");
        assert!(rust.contains("break;"));
        assert!(rust.contains("continue;"));
    }

    #[test]
    fn transpile_modulo() {
        let rust = transpile_source("5 % 2");
        assert!(rust.contains("% DynamicValue::Int(2)"));
    }

    #[test]
    fn transpile_range_call() {
        let rust = transpile_source("for x in range(0, 10) {\n    print(x)\n}");
        assert!(rust.contains("range(DynamicValue::Int(0), DynamicValue::Int(10))"));
    }

    #[test]
    fn transpile_len_call() {
        let rust = transpile_source("let xs = [1, 2]\nprint(len(xs))");
        assert!(rust.contains("len(xs"));
    }

    #[test]
    fn transpile_push_call() {
        let rust = transpile_source("let xs = [1, 2]\nlet ys = push(xs, 3)");
        assert!(rust.contains("push(xs"));
    }

    #[test]
    fn transpile_slice_call() {
        let rust = transpile_source("let xs = [1, 2, 3]\nlet ys = slice(xs, 0, 2)");
        assert!(rust.contains("slice(xs"));
    }

    #[test]
    fn transpile_string_index() {
        let rust = transpile_source(r#"let s = "hello"
print(s[0])"#);
        assert!(rust.contains(".index("));
    }

    #[test]
    fn transpile_struct_init() {
        let rust = transpile_source("let p = Point(x: 1, y: 2)");
        assert!(rust.contains("DynamicValue::Struct(\"Point\".to_string(), vec!["));
        assert!(rust.contains("(\"x\".to_string(), DynamicValue::Int(1))"));
        assert!(rust.contains("(\"y\".to_string(), DynamicValue::Int(2))"));
    }

    #[test]
    fn transpile_field_access() {
        let rust = transpile_source("let p = Point(x: 1, y: 2)\nprint(p.x)");
        assert!(rust.contains("__ox_fld(&p, \"x\").clone()"), "{rust}");
    }

    #[test]
    fn transpile_field_access_unwraps_to_concrete_type() {
        let rust = transpile_source("let p = Point(x: 1, y: 2)\nlet n: i32 = p.x");
        assert!(rust.contains("__ox_fld(&p, \"x\").clone().as_i64()"), "{rust}");
    }

    #[test]
    fn transpile_struct_def_emits_nothing() {
        let rust = transpile_source("struct Point {\n    x: Int,\n    y: Int\n}\nlet p = Point(x: 1, y: 2)");
        assert!(!rust.contains("struct Point"));
    }

    #[test]
    fn transpile_function_as_value() {
        let rust = transpile_source("fn inc(x) {\n    return x + 1\n}\nlet f = inc");
        assert!(rust.contains("DynamicValue::Function(OxFn::new(move |args: Vec<DynamicValue>| inc(args[0].clone())"));
    }

    #[test]
    fn transpile_call_via_function_value() {
        let rust = transpile_source("fn inc(x) {\n    return x + 1\n}\nlet f = inc\nprint(f(5))");
        assert!(rust.contains("f.call_fn(vec!["));
    }
}
