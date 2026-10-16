"""Stream D probes (hunt5): enums, patterns, generics, traits, operators, const fn, modules, `?`.

Found by the hunt5 depth bug check; every bug it exposed is fixed, so all of
these pass. The probes whose names start with BUG_ are the regressions.
Run with:  python3 tools/probes/run.py hunt5_enums_patterns.py
"""
import os, tempfile

# Library files for the module probes live next to the runner's probe files.
_WORK = os.path.join(tempfile.gettempdir(), "ox_probes")
os.makedirs(_WORK, exist_ok=True)
_LIBS = {
    "dlib_base.ox": "fn base() { return 1 }\nstruct B { n: Int }\n",
    "dlib_left.ox": 'import "dlib_base.ox"\nfn left() { return base() + 10 }\n',
    "dlib_right.ox": 'import "dlib_base.ox"\nfn right() { return base() + 20 }\n',
    "dlib_a.ox": "fn helper() { return 1 }\nstruct T { n: Int }\n",
    "dlib_b.ox": "fn helper() { return 2 }\nstruct T { n: Int, m: Int }\n",
    "dlib_shapes.ox": (
        "struct P { x: Int }\n"
        "enum Sh { Circle(Int), Sq(Int), Empty }\n"
        "trait Area { fn area(self) -> Int\n  fn twice(self) -> Int { return self.area() * 2 } }\n"
        "fn mk(n: Int) -> P { return P(x: n) }\n"
        "fn one() -> Int { return 1 }\n"
        "fn area_of(s: Sh) -> Int { return match s { Sh::Circle(r) => r * 3, Sh::Sq(w) => w * w, Sh::Empty() => 0 } }\n"
        "impl P { fn dbl(self) -> Int { return self.x * 2 } }\n"
        "impl Area for P { fn area(self) -> Int { return self.x * self.x } }\n"
    ),
    "dlib_generic.ox": "struct Cell<T> { v: T }\nimpl Cell<T> { fn get(self) -> T { return self.v } }\nfn id<T>(x: T) -> T { return x }\n",
    "dlib_bad_syntax.ox": "fn ok() { return 1 }\nfn bad() {\n    return 1 +\n}\n",
    "dlib_bad_type.ox": "fn ok() { return 1 }\nfn bad() -> Int {\n    let x: Int = \"s\"\n    return x\n}\n",
    "dlib_cycle_a.ox": 'import "dlib_cycle_b.ox"\nfn fa() { return 1 }\n',
    "dlib_cycle_b.ox": 'import "dlib_cycle_a.ox"\nfn fb() { return fa() + 1 }\n',
    "dlib_trait.ox": "trait Greeter { fn greet(self) -> String\n  fn twice(self) -> String { return self.greet() + self.greet() } }\n",
}
for _n, _s in _LIBS.items():
    with open(os.path.join(_WORK, _n), "w") as _f:
        _f.write(_s)

VEC = """struct V { x: Int, y: Int }
impl V {
    fn __add__(self, o: V) -> V { return V(x: self.x + o.x, y: self.y + o.y) }
    fn __sub__(self, o: V) -> V { return V(x: self.x - o.x, y: self.y - o.y) }
    fn __mul__(self, k: Int) -> V { return V(x: self.x * k, y: self.y * k) }
    fn __div__(self, k: Int) -> V { return V(x: self.x / k, y: self.y / k) }
    fn __neg__(self) -> V { return V(x: 0 - self.x, y: 0 - self.y) }
}
"""

SHAPE = """trait Sh { fn area(self) -> Int
  fn name(self) -> String { return "shape" }
  fn describe(self) -> String { return self.name() + ":" + str(self.area()) } }
struct Sq { s: Int }
struct Ci { r: Int }
impl Sh for Sq { fn area(self) -> Int { return self.s * self.s } }
impl Sh for Ci { fn area(self) -> Int { return 3 * self.r * self.r }
  fn name(self) -> String { return "circle" } }
"""

P = []
def add(name, src, expect):
    P.append(("D_" + name, src, expect))

# ---------------------------------------------------------------- operators (passing coverage)
add("op_basic", VEC + """fn main() {
    let a = V(x: 1, y: 2)
    let b = V(x: 10, y: 20)
    print(a + b)
    print(b - a)
    print(a * 3)
    print(b / 5)
    print(-a)
    print(-(a + b))
}""", ("out", "V { x: 11, y: 22 }\nV { x: 9, y: 18 }\nV { x: 3, y: 6 }\nV { x: 2, y: 4 }\nV { x: -1, y: -2 }\nV { x: -11, y: -22 }\n"))
add("op_compound", VEC + """fn main() {
    let a = V(x: 1, y: 2)
    a += V(x: 1, y: 1)
    a -= V(x: 2, y: 2)
    a *= 4
    a /= 2
    print(a)
}""", ("out", "V { x: 0, y: 2 }\n"))
add("op_chain_precedence", VEC + """fn main() {
    let a = V(x: 1, y: 2)
    let b = V(x: 10, y: 20)
    let c = V(x: 100, y: 200)
    print(a + b + c)
    print(a + b * 2)
    print((a + b) * 2 - c)
    print(c - b - a)
    print(a + b * 2 + c / 10)
}""", ("out", "V { x: 111, y: 222 }\nV { x: 21, y: 42 }\nV { x: -78, y: -156 }\nV { x: 89, y: 178 }\nV { x: 31, y: 62 }\n"))
add("op_field_list_call", VEC + """struct W { p: V, v: V }
fn mk(n: Int) -> V { return V(x: n, y: n) }
fn main() {
    let w = W(p: V(x: 1, y: 1), v: V(x: 2, y: 3))
    print(w.p + w.v)
    let vs = [V(x: 1, y: 1), V(x: 5, y: 5)]
    print(vs[0] + vs[1])
    print(mk(1) + mk(2), mk(3) * 2, -mk(3))
    w.p += w.v
    print(w.p)
    vs[0] += vs[1]
    print(vs[0])
}""", ("out", "V { x: 3, y: 4 }\nV { x: 6, y: 6 }\nV { x: 3, y: 3 } V { x: 6, y: 6 } V { x: -3, y: -3 }\nV { x: 3, y: 4 }\nV { x: 6, y: 6 }\n"))
add("op_loop_accumulate", VEC + """fn main() {
    let acc = V(x: 0, y: 0)
    for i in range(0, 4) { acc = acc + V(x: i, y: 1) }
    let t = V(x: 0, y: 0)
    let i = 0
    while i < 3 { t += V(x: 1, y: 2); i += 1 }
    print(acc, t)
}""", ("out", "V { x: 6, y: 4 } V { x: 3, y: 6 }\n"))
add("op_mixed_structs_chain", """struct M { n: Int }
struct N { n: Int }
impl M { fn __add__(self, o: N) -> N { return N(n: self.n + o.n) } }
impl N { fn __add__(self, o: N) -> N { return N(n: self.n + o.n + 100) } }
fn main() { let a = M(n: 1); let b = N(n: 2); print(a + b + b) }""", ("out", "N { n: 105 }\n"))
add("op_dynamic_dispatch", VEC + """fn add(a, b) { return a + b }
fn main() { print(add(V(x: 1, y: 1), V(x: 2, y: 2)), add(1, 2), add("a", "b"), add(1.5, 2.5)) }""",
    ("out", "V { x: 3, y: 3 } 3 ab 4.0\n"))
add("cmp_eq_lt_sort_contains", """struct Ver { major: Int, minor: Int }
impl Ver {
    fn __eq__(self, o: Ver) -> Bool { return self.major == o.major }
    fn __lt__(self, o: Ver) -> Bool { return self.major < o.major }
}
fn main() {
    let a = Ver(major: 1, minor: 5)
    let b = Ver(major: 1, minor: 9)
    let c = Ver(major: 2, minor: 0)
    print(a == b, a != b, a < c, a > c, a <= b, a >= b, c > a, c <= a)
    let s = sort([c, b, a])
    print(s[0].minor, s[1].minor, s[2].major)
    print(contains([c, b, a], Ver(major: 2, minor: 99)), [a] == [b], [a, c] == [b, c], [a] < [c])
}""", ("out", "true false true false true true true false\n9 5 2\ntrue true true true\n"))
add("cmp_struct_default_fieldwise", """struct S { n: Int, m: Int }
fn main() { let a = S(n: 1, m: 5); let b = S(n: 1, m: 6); print(a < b, a == b, a != b, a >= b) }""",
    ("out", "true false true false\n"))
add("op_err_wrong_rhs_int", VEC + """fn main() { let a = V(x: 1, y: 2); print(a + 1) }""", ("compile_err", "operator `+`"))
add("op_err_chain_wrong_rhs", VEC + """fn main() { let a = V(x: 1, y: 2); print(a + a + 1) }""", ("compile_err", "operator `+`"))
add("op_err_compound_wrong_rhs", VEC + """fn main() { let a = V(x: 1, y: 2); a += 1; print(a) }""", ("compile_err", "operator `+`"))
add("op_err_scalar_left", VEC + """fn main() { let a = V(x: 1, y: 2); print(2 * a) }""", ("compile_err", "left operand"))
add("op_err_mul_str", VEC + """fn main() { let a = V(x: 1, y: 2); print(a * "s") }""", ("compile_err", "operator `*`"))
add("op_err_no_add", """struct S { n: Int }
fn main() { let a = S(n: 1); print(a + a) }""", ("compile_err", "does not define operator `+`"))
add("op_err_no_neg", """struct S { n: Int }
fn main() { let a = S(n: 1); print(-a) }""", ("compile_err", "does not define operator `-`"))
add("op_err_mod_not_overloadable", VEC + """fn main() { let a = V(x: 1, y: 2); print(a % a) }""", ("compile_err", "isn't overloadable"))
add("op_err_eq_not_bool", """struct S { n: Int }
impl S { fn __eq__(self, o: S) -> Int { return 1 } }
fn main() { print(1) }""", ("compile_err", "must be declared `-> Bool`"))
add("op_err_lt_mutates", """struct S { n: Int }
impl S { fn __lt__(self, o: S) -> Bool { self.n = 1
 return true } }
fn main() { print(1) }""", ("compile_err", "can't change `self`"))
add("op_err_lt_other_struct", """struct S { n: Int }
struct T { n: Int }
fn main() { print(S(n: 1) < T(n: 2)) }""", ("compile_err", "cannot order"))
add("op_err_neg_arity", """struct S { n: Int }
impl S { fn __neg__(self, o: Int) -> S { return self } }
fn main() { print(1) }""", ("compile_err", "exactly 1 parameter"))

# ---------------------------------------------------------------- exhaustiveness / patterns (passing coverage)
add("exh_guarded_only", """enum E { A(Int), B }
fn main() { let e = E::A(1); print(match e { E::A(x) if x > 0 => 1, E::B() => 2 }) }""", ("compile_err", "not exhaustive"))
add("exh_two_guards_not_cover", """enum E { A(Int), B }
fn main() { let e = E::A(1); print(match e { E::A(n) if n > 3 => 1, E::A(n) if n <= 3 => 2, E::B() => 3 }) }""", ("compile_err", "not covered"))
add("exh_nested_missing", """enum Pair { One(Int), Two(Int, Int) }
enum Opt { Some(Pair), Nothing }
fn total(o: Opt) { return match o { Opt::Some(Pair::One(a)) => a, Opt::Nothing() => 0 } }
fn main() { print(total(Opt::Nothing())) }""", ("compile_err", "not covered: Opt::Some(Pair::Two(_, _))"))
add("exh_nested_bool_missing", """enum E { A(Bool), B }
fn f(e: E) { return match e { E::A(true) => 1, E::B() => 0 } }
fn main() { print(f(E::B())) }""", ("compile_err", "not exhaustive"))
add("exh_nested_bool_ok", """enum E { A(Bool, Bool), B }
fn f(e: E) { return match e { E::A(true, true) => 1, E::A(true, false) => 3, E::A(false, _) => 2, E::B() => 0 } }
fn main() { print(f(E::A(true,false)), f(E::A(false,true)), f(E::B())) }""", ("out", "3 2 0\n"))
add("exh_param_annot", """enum E { A(Int), B }
fn f(e: E) -> Int { return match e { E::A(x) => x } }
fn main() { print(f(E::B())) }""", ("compile_err", "not exhaustive"))
add("exh_generic_enum_param", """enum Opt<T> { Some(T), Nothing }
fn get<T>(o: Opt<T>, d: T) -> T { return match o { Opt::Some(v) => v } }
fn main() { print(get(Opt::Nothing(), 3)) }""", ("compile_err", "not exhaustive"))
add("exh_result_ctor", """fn main() { let r = Result::Ok(5); print(match r { Ok(v) => v }) }""", ("compile_err", "not exhaustive"))
add("exh_option_ctor", """fn main() { let o = Option::Some(3); print(match o { Some(v) => v }) }""", ("compile_err", "not exhaustive"))
add("exh_struct_lit_nested", """struct P { x: Int, y: Int }
enum S { A(P), B }
fn main() { let s = S::A(P(x: 1, y: 2)); print(match s { S::A(P { x: 1, .. }) => "one", S::B() => "b" }) }""", ("compile_err", "not covered"))
add("exh_list_elem_not_checked_ok", """enum E { A(Int), B }
fn main() { let xs = [E::A(1), E::B()]; for e in xs { print(match e { E::A(x) => x, E::B() => 0 }) } }""", ("out", "1\n0\n"))
add("exh_unreachable_after_catchall", """enum E { A(Int), B }
fn main() { let e = E::A(1); print(match e { x => 1, E::A(n) => 2 }) }""", ("compile_err", "unreachable"))
add("exh_unreachable_dup_shape", """enum E { A(Int), B }
fn main() { let e = E::A(1); print(match e { E::A(x) => x, E::B() => 0, E::A(y) => y }) }""", ("compile_err", "unreachable"))
add("exh_unreachable_literal_dup", """fn main() { let n = 3; print(match n { 1 => "a", 1 => "b", _ => "c" }) }""", ("compile_err", "unreachable"))
add("pat_dup_binding", """fn main() { let t = (1, 1); print(match t { (a, a) => a, _ => 0 }) }""", ("compile_err", "bound more than once"))
add("pat_guard_shadow_outer", """fn main() { let x = 100; let r = match 5 { x if x > 3 => x, _ => 0 }; print(r, x) }""", ("out", "5 100\n"))
add("pat_guard_binding_scope", """enum E { A(Int), B }
fn main() {
    let n = 100
    let e = E::A(3)
    let r = match e { E::A(n) if n > 5 => "big", E::A(m) if m + n > 5 => "yes{n}", E::A(_) => "no", E::B() => "b" }
    print(r, n)
}""", ("out", "yes100 100\n"))
add("pat_whole_and_payload", """enum E { A(Int), B }
fn main() {
    print(match E::A(4) { E::A(n) => n, other => 0 })
    print(match E::B() { E::A(n) => "a", other => "other={other}" })
}""", ("out", "4\nother=B\n"))
add("pat_underscore_repeat", """enum E { T(Int, Int, Int) }
fn main() { print(match E::T(1, 2, 3) { E::T(_, _, z) => z }) }""", ("out", "3\n"))
add("pat_option_result_nested", """fn main() {
    let r = Ok(Some(2))
    print(match r { Ok(Some(v)) => v, Ok(None()) => 0, Err(e) => -1 })
    let o = Option::Some(3)
    print(match o { Some(v) => v * 2, None() => 0 })
    let n = Option::None()
    print(match n { Some(v) => v, None() => -1 })
}""", ("out", "2\n6\n-1\n"))
add("pat_err_payload_map", """fn f() { return Err({"code": 404}) }
fn main() { print(match f() { Ok(v) => 0, Err(e) => e["code"] }) }""", ("out", "404\n"))
add("pat_none_from_fn_none_case", """fn find(xs, t) { for x in xs { if x == t { return x } } }
fn main() { let r = find([1, 2], 9); print(match r { None() => "none", v => "got {v}" }) }""", ("out", "none\n"))
add("pat_nested_literals", """enum E { A(Int), B }
fn main() {
    let xs = [E::A(-1), E::A(1), E::B()]
    for e in xs { print(match e { E::A(-1) => "neg", E::A(n) => "n{n}", E::B() => "b" }) }
}""", ("out", "neg\nn1\nb\n"))
add("pat_struct_variant", """enum Ev { Click { x: Int, y: Int }, Key { code: Int, shift: Bool }, Quit }
fn d(e: Ev) { return match e { Ev::Click { x, y: 0 } => "axis {x}", Ev::Click { x, y } => "c {x},{y}", Ev::Key { code, shift: true } => "S{code}", Ev::Key { code, .. } => "k{code}", Ev::Quit() => "q" } }
fn main() { print(d(Ev::Click(y: 0, x: 5)), d(Ev::Click(x: 1, y: 2)), d(Ev::Key(code: 66, shift: true)), d(Ev::Key(shift: false, code: 1)), d(Ev::Quit())) }""",
    ("out", "axis 5 c 1,2 S66 k1 q\n"))
add("pat_struct_variant_positional_err", """enum Ev { Click { x: Int, y: Int }, Quit }
fn main() { print(Ev::Click(1, 2)) }""", ("compile_err", "has named fields"))
add("pat_variant_arity_err", """enum E { A(Int, Int), B }
fn f(e: E) { return match e { E::A(x) => x, E::B() => 0 } }
fn main() { print(f(E::B())) }""", ("compile_err", "binds 1 name"))
add("pat_unknown_variant_err", """enum E { A(Int), B }
fn f(e: E) { return match e { E::A(x) => x, E::C() => 0, E::B() => 1 } }
fn main() { print(f(E::B())) }""", ("compile_err", "no variant `C`"))
add("pat_tuple_arity_mixed_err", """fn main() { let t = (1, 2); print(match t { (a, b, c) => 1, (a, b) => 2 }) }""", ("compile_err", "same size"))
add("enum_order_eq_sort", """enum E { A(Int), B, C(Int, Int) }
fn main() { print(E::A(1) < E::A(2), E::A(9) < E::B(), E::B() < E::C(0,0), E::C(1,2) < E::C(1,3), sort([E::C(0,0), E::B(), E::A(5), E::A(1)]))
 print(E::A(1) == E::A(1), E::A(1) == E::A(2), E::B() == E::B(), E::A(1) != E::B()) }""",
    ("out", "true true true true [A(1), A(5), B, C(0, 0)]\ntrue false true true\n"))
add("variant_name_in_two_enums", """enum E { A(Int), B }
enum F { A(Int), C }
fn main() { let e = E::A(1); let f = F::A(2); print(match e { A(n) => n, B() => 0 }, match f { A(n) => n, C() => 0 }) }""", ("out", "1 2\n"))

# ---------------------------------------------------------------- generics / traits
add("gen_consistency_call", """fn pair<A>(a: A, b: A) { return [a, b] }
fn main() { print(pair(1, "two")) }""", ("compile_err", "resolves to both"))
add("gen_consistency_struct", """struct P<A> { x: A, y: A }
fn main() { let p = P(x: 1, y: "s"); print(p) }""", ("compile_err", "resolves to both"))
add("gen_ret_into_typed_let", """fn id<T>(x: T) -> T { return x }
fn main() { let n: Int = id("s"); print(n) }""", ("compile_err", "mismatch"))
add("gen_struct_method_subst", """struct Box2<T> { v: T }
impl Box2<T> {
    fn get(self) -> T { return self.v }
    fn set(self, v: T) { self.v = v }
}
fn main() {
    let b = Box2(v: 3)
    b.set(4)
    print(b.get() + 1)
    let s = Box2(v: "a")
    print(s.get() + "b")
}""", ("out", "5\nab\n"))
add("gen_method_wrong_arg", """struct Cell<T> { v: T }
impl Cell<T> { fn set(self, x: T) { self.v = x } }
fn main() { let c: Cell<Int> = Cell(v: 1); c.set("s"); print(c.v) }""", ("compile_err", "expected Int"))
add("gen_multi_bound", """trait Sh { fn area(self) -> Int }
trait Nm { fn name(self) -> String }
struct A { n: Int }
impl Sh for A { fn area(self) -> Int { return self.n } }
impl Nm for A { fn name(self) -> String { return "a" } }
fn both<T: Sh + Nm>(s: T) -> String { return s.name() + str(s.area()) }
fn main() { print(both(A(n: 2))) }""", ("out", "a2\n"))
add("gen_bound_missing_impl", """trait Sh { fn area(self) -> Int }
struct A { n: Int }
struct B { n: Int }
impl Sh for A { fn area(self) -> Int { return self.n } }
fn d<T: Sh>(s: T) -> Int { return s.area() }
fn main() { print(d(A(n: 2))); print(d(B(n: 3))) }""", ("compile_err", "doesn't implement trait `Sh`"))
add("gen_bound_int_arg", """trait Sh { fn area(self) -> Int }
struct A { n: Int }
impl Sh for A { fn area(self) -> Int { return self.n } }
fn d<T: Sh>(s: T) -> Int { return s.area() }
fn main() { print(d(5)) }""", ("compile_err", "can't implement a trait"))
add("gen_bound_body_method_not_in_trait", """trait Sh { fn area(self) -> Int }
struct A { n: Int }
impl Sh for A { fn area(self) -> Int { return self.n } }
impl A { fn other(self) -> Int { return 1 } }
fn d<T: Sh>(s: T) -> Int { return s.other() }
fn main() { print(d(A(n: 2))) }""", ("compile_err", "only known to implement `Sh`"))
add("gen_bound_forwarding_missing", """trait Sh { fn area(self) -> Int }
trait Nm { fn name(self) -> String }
struct A { n: Int }
impl Sh for A { fn area(self) -> Int { return self.n } }
impl Nm for A { fn name(self) -> String { return "a" } }
fn inner<T: Nm>(s: T) -> String { return s.name() }
fn outer<T: Sh>(s: T) -> String { return inner(s) }
fn main() { print(outer(A(n: 2))) }""", ("compile_err", "add `Nm` to its bounds"))
add("gen_struct_bound_violation", """trait Sh { fn area(self) -> Int }
struct N { z: Int }
struct Slot<T: Sh> { item: T }
fn main() { let s = Slot(item: N(z: 1)); print(1) }""", ("compile_err", "doesn't implement trait `Sh`"))
add("gen_method_own_param_bound", """trait Sh { fn area(self) -> Int }
struct B { n: Int }
struct L { t: Int }
impl Sh for B { fn area(self) -> Int { return self.n } }
impl L { fn add<S: Sh>(self, x: S) -> Int { return self.t + x.area() } }
fn main() { let l = L(t: 1); print(l.add(B(n: 3))) }""", ("out", "4\n"))
add("gen_nested_calls", """fn id<T>(x: T) -> T { return x }
fn main() { print(id(id(id(5))) + 1, id([1,2])[1], id((1, "a")).1) }""", ("out", "6 2 a\n"))
add("gen_enum_user", """enum Opt<T> { Some(T), Nothing }
fn unwrap_or_d<T>(o: Opt<T>, d: T) -> T { return match o { Opt::Some(v) => v, Opt::Nothing() => d } }
fn main() { print(unwrap_or_d(Opt::Some(3), 0), unwrap_or_d(Opt::Nothing(), "d")) }""", ("out", "3 d\n"))

add("trait_default_calls_required", SHAPE + """fn main() {
    let a = Sq(s: 2)
    print(a.describe())
    let xs = [Sq(s: 3), Ci(r: 1)]
    for x in xs { print(x.describe()) }
}""", ("out", "shape:4\nshape:9\ncircle:3\n"))
add("trait_override_default_and_call_default", SHAPE + """struct Tr { b: Int }
impl Sh for Tr { fn area(self) -> Int { return self.b } fn describe(self) -> String { return "tri/" + self.name() } }
fn main() { print(Tr(b: 3).describe(), Tr(b: 3).name()) }""", ("out", "tri/shape shape\n"))
add("trait_dyn_unannotated_param", SHAPE + """fn d(s) { return s.describe() }
fn main() { print(d(Sq(s: 2)), d(Ci(r: 2))) }""", ("out", "shape:4 circle:12\n"))
add("trait_bound_generic_fn", SHAPE + """fn pick<T: Sh>(a: T, b: T) -> T { if a.area() > b.area() { return a } else { return b } }
fn main() { print(pick(Sq(s: 2), Sq(s: 3)).describe()) }""", ("out", "shape:9\n"))
add("trait_missing_method_runtime", """struct P { n: Int }
struct Q { n: Int }
impl P { fn go(self) -> Int { return self.n } }
fn main() { let xs = [P(n: 1), Q(n: 2)]; for x in xs { print(x.go()) } }""", ("runtime_err", "struct `Q` has no method `go`"))
add("trait_dyn_wrong_argc", """trait Sh { fn scale(self, f: Int) -> Int }
struct A { n: Int }
impl Sh for A { fn scale(self, f: Int) -> Int { return self.n * f } }
fn go(s) { return s.scale(10, 20) }
fn main() { print(go(A(n: 2))) }""", ("compile_err", "expected 1"))
add("trait_two_traits_same_method", """trait A { fn hi(self) -> String }
trait B { fn hi(self) -> String }
struct S { n: Int }
impl A for S { fn hi(self) -> String { return "a" } }
impl B for S { fn hi(self) -> String { return "b" } }
fn main() { print(S(n: 1).hi()) }""", ("compile_err", "duplicate definition of method `S.hi`"))
add("trait_impl_missing_required", """trait A { fn hi(self) -> String
  fn bye(self) -> String }
struct S { n: Int }
impl A for S { fn hi(self) -> String { return "a" } }
fn main() { print(1) }""", ("compile_err", "does not implement method `bye`"))
add("trait_impl_twice", """trait A { fn hi(self) -> String }
struct S { n: Int }
impl A for S { fn hi(self) -> String { return "a" } }
impl A for S { fn hi(self) -> String { return "b" } }
fn main() { print(1) }""", ("compile_err", "implemented more than once"))
add("trait_field_and_list_typed_ok", """trait Sh { fn area(self) -> Int }
struct A { n: Int }
impl Sh for A { fn area(self) -> Int { return self.n } }
struct H { s: Sh }
fn tot(xs: List<Sh>) -> Int { let t = 0
  for x in xs { t += x.area() }
  return t }
fn mk() -> Sh { return A(n: 3) }
fn main() { print(H(s: A(n: 3)).s.area(), tot([A(n: 3), A(n: 4)]), mk().area()) }""", ("out", "3 7 3\n"))

# ---------------------------------------------------------------- `?`
add("q_method_nested_loop", """struct P { n: Int }
impl P { fn go(self, s) { let v = parse_int(s)?; return Ok(v + self.n) } }
fn sum(xs) { let t = 0
  for x in xs { t += parse_int(x)? }
  return Ok(t) }
fn f(a, b) { return Ok(parse_int(a)? * 10 + parse_int(b)?) }
fn main() {
    let p = P(n: 1)
    print(p.go("5"), p.go("x"))
    print(sum(["1","2","3"]), sum(["1","b","3"]))
    print(f("1", "2"), f("1", "z"))
}""", ("out", "Ok(6) Err(cannot parse \"x\" as an Int)\nOk(6) Err(cannot parse \"b\" as an Int)\nOk(12) Err(cannot parse \"z\" as an Int)\n"))
add("q_custom_err_payload", """struct E { code: Int }
fn f(n) { if n < 0 { return Err({"code": n}) }; return Ok(n) }
fn g(n) { let v = f(n)?; return Ok(v + 1) }
fn h(n) { if n < 0 { return Err(E(code: n)) }; return Ok(n) }
fn k(n) { let v = h(n)?; return Ok(v + 1) }
fn main() { print(g(1), match g(-4) { Ok(v) => "ok", Err(e) => e["code"] }, match k(-2) { Ok(v) => 0, Err(e) => e.code }) }""", ("out", "Ok(2) -4 -2\n"))
add("q_in_interp_match_cond_args", """fn add(a, b) { return a + b }
fn a(s) { return Ok("v={parse_int(s)?}") }
fn b(s) { return Ok(match parse_int(s)? { 0 => "zero", n => "n={n}" }) }
fn c(s) { if parse_int(s)? > 3 { return Ok("big") } else { return Ok("small") } }
fn d(s) { return Ok(add(parse_int(s)?, parse_int(s)?)) }
fn main() { print(a("5"), a("x")); print(b("0"), b("4"), b("x")); print(c("9"), c("1"), c("x")); print(d("9"), d("x")) }""",
    ("out", "Ok(v=5) Err(cannot parse \"x\" as an Int)\nOk(zero) Ok(n=4) Err(cannot parse \"x\" as an Int)\nOk(big) Ok(small) Err(cannot parse \"x\" as an Int)\nOk(18) Err(cannot parse \"x\" as an Int)\n"))
add("q_main_ok", """fn f(s) { return Ok(parse_int(s)? + 1) }
fn main() { let n = f("4")?; print(n) }""", ("out", "5\n"))
add("q_main_err", """fn f(s) { return Ok(parse_int(s)? + 1) }
fn main() { let n = f("zz")?; print("never") }""", ("runtime_err", "error: cannot parse \"zz\" as an Int"))
add("q_on_int_err", """fn f() { let n = 5; let v = n?; return Ok(v) }
fn main() { print(f()) }""", ("compile_err", "`?` needs a Result"))
add("q_on_option_known_err", """fn f() { let o = Option::Some(3); let v = o?; return Ok(v) }
fn main() { print(f()) }""", ("compile_err", "`?` needs a Result"))
add("q_in_closure_err", """fn main() { let f = fn(s) { return Ok(parse_int(s)? + 1) }; print(f("1")) }""", ("compile_err", "closure"))
add("q_in_typed_int_fn_err", """fn f(s: String) -> Int { let n = parse_int(s)?; return n }
fn main() { print(f("1")) }""", ("compile_err", "returns Result"))

# ---------------------------------------------------------------- const fn
add("const_fold_basic", """const fn sq(n: Int) -> Int { return n * n }
const fn f(n: Int) -> Int { return sq(n) + sq(n + 1) }
fn main() { print(f(3), sq(-4)) }""", ("out", "25 16\n"))
add("const_neg_div_mod", """const fn d(a: Int, b: Int) -> Int { return a / b }
const fn m(a: Int, b: Int) -> Int { return a % b }
fn main() { print(d(-7, 2), d(7, -2), d(-7, -2), m(-7, 2), m(7, -2), m(-7, -2)) }""", ("out", "-3 -3 3 -1 1 -1\n"))
add("const_cast_float", """const fn f(x: Float) -> Int { return x as Int }
const fn g(n: Int) -> Float { return n as Float / 2.0 }
fn main() { print(f(3.9), f(-3.9), g(5), f(1e30)) }""", ("out", "3 -3 2.5 9223372036854775807\n"))
add("const_loop_break_continue", """const fn f(n: Int) -> Int { let s = 0; let i = 0; while true { i += 1; if i > n { break }; if i % 2 == 0 { continue }; s += i }; return s }
fn main() { print(f(10)) }""", ("out", "25\n"))
add("const_recursion_deep", """const fn down(n: Int) -> Int { if n == 0 { return 0 }; return 1 + down(n - 1) }
fn main() { print(down(100000)) }""", ("out", "100000\n"))
add("const_overflow_falls_to_runtime", """const fn fact(n: Int) -> Int { if n <= 1 { return 1 }; return n * fact(n - 1) }
fn main() { print(fact(20)); print(fact(21)) }""", ("runtime_err", "overflow"))
add("const_div0_falls_to_runtime", """const fn f(n: Int) -> Int { return 10 / n }
fn main() { print(f(0)) }""", ("runtime_err", "divide by zero"))
add("const_calls_nonconst_err", """fn helper(n: Int) -> Int { return n + 1 }
const fn f(n: Int) -> Int { return helper(n) }
fn main() { print(f(1)) }""", ("compile_err", "isn't a `const fn`"))
add("const_float_int_arg_widen", """const fn f(x: Float) -> Float { return x * 2.0 }
fn main() { print(f(3)) }""", ("out", "6.0\n"))
add("const_runtime_arg_same_as_folded", """const fn f(a: Int, b: Int) -> Int { return a - b }
fn main() { let x = 10; print(f(x, 3), f(3, 10), f(x, x), f(f(3, 1), 1)) }""", ("out", "7 -7 0 1\n"))

# ---------------------------------------------------------------- modules
add("mod_diamond", """import "dlib_left.ox"
import "dlib_right.ox"
fn main() { print(left(), right(), B(n: 3)) }""", ("out", "11 21 B { n: 3 }\n"))
add("mod_alias_clash_ok", """import "dlib_a.ox" as a
import "dlib_b.ox" as b
fn helper() { return 3 }
struct T { z: Int }
fn main() { print(a::helper(), b::helper(), helper()) }""", ("out", "1 2 3\n"))
add("mod_flat_clash_err", """import "dlib_a.ox"
import "dlib_b.ox"
fn main() { print(helper()) }""", ("compile_err", "duplicate top-level name `helper`"))
add("mod_alias_struct_method_trait", """import "dlib_shapes.ox" as g
fn main() {
    let p = g::P(x: 4)
    print(p.dbl(), p.area(), p.twice())
    print(g::mk(3).dbl())
}""", ("out", "8 16 32\n6\n"))
add("mod_alias_generic", """import "dlib_generic.ox" as g
fn main() { let c = g::Cell(v: 5); print(c.get() + 1, g::id("s")) }""", ("out", "6 s\n"))
add("mod_impl_alias_trait_and_bound", """import "dlib_trait.ox" as g
struct P { n: Int }
impl g::Greeter for P { fn greet(self) -> String { return "p" + str(self.n) } }
fn show<T: g::Greeter>(t: T) -> String { return t.twice() }
fn main() { print(P(n: 1).greet(), show(P(n: 2))) }""", ("out", "p1 p2p2\n"))
add("mod_cycle_terminates", """import "dlib_cycle_a.ox"
fn main() { print(fa(), fb()) }""", ("out", "1 2\n"))
add("mod_alias_unqualified_ref_err", """import "dlib_shapes.ox" as g
fn main() { print(mk(1)) }""", ("compile_err", "undefined function `mk`"))
add("mod_error_in_import_names_file", """import "dlib_bad_syntax.ox"
fn main() { print(ok()) }""", ("compile_err", "dlib_bad_syntax.ox"))
add("mod_type_error_in_import_names_file", """import "dlib_bad_type.ox"
fn main() { print(ok()) }""", ("compile_err", "dlib_bad_type.ox"))
add("mod_missing_file", """import "dlib_nope.ox"
fn main() { print(1) }""", ("compile_err", "cannot resolve import"))

# ================================================================ BUGS (each was a failing probe before its fix)
add("BUG_none_pat_on_value", """fn find(xs, t) {
    for x in xs { if x == t { return x } }
}
fn main() {
    print(match find([1, 2], 9) { None() => "none", v => "got {v}" })
    print(match find([1, 2], 2) { None() => "none", v => "got {v}" })
}""", ("out", "none\ngot 2\n"))
add("BUG_some_pat_on_int_falls_through", """fn f(x) { return x }
fn main() { print(match f(2) { Some(v) => "some", _ => "other" }) }""", ("out", "other\n"))
add("BUG_enum_pat_on_int_falls_through", """enum E { A(Int) }
fn f(x) { return x }
fn main() { print(match f(2) { E::A(v) => "a", _ => "other" }) }""", ("out", "other\n"))
add("BUG_trait_type_param_annot", """trait Sh { fn area(self) -> Int }
struct A { n: Int }
impl Sh for A { fn area(self) -> Int { return self.n } }
fn f(s: Sh) -> Int { return s.area() }
fn main() { print(f(A(n: 4))) }""", ("out", "4\n"))
add("BUG_trait_type_let_annot", """trait Sh { fn area(self) -> Int }
struct A { n: Int }
impl Sh for A { fn area(self) -> Int { return self.n } }
fn main() { let s: Sh = A(n: 3); print(s.area()) }""", ("out", "3\n"))
add("BUG_trait_param_accepts_int", """trait Sh { fn area(self) -> Int }
fn f(s: Sh) -> Int { return 1 }
fn main() { print(f(5)) }""", ("compile_err", "trait"))
add("BUG_op_struct_rhs_for_int_param", """struct V { x: Int }
impl V { fn __mul__(self, k: Int) -> V { return V(x: self.x * k) } }
fn main() { let a = V(x: 2); print(a * a) }""", ("compile_err", "operator `*`"))
add("BUG_op_compound_struct_rhs_for_int_param", """struct V { x: Int }
impl V { fn __mul__(self, k: Int) -> V { return V(x: self.x * k) } }
fn main() { let a = V(x: 2); a *= a; print(a) }""", ("compile_err", "operator `*`"))
add("BUG_op_call_result_wrong_rhs", """struct V { x: Int }
impl V { fn __add__(self, o: V) -> V { return V(x: self.x + o.x) } }
fn mk() -> V { return V(x: 1) }
fn main() { print(mk() + 1) }""", ("compile_err", "operator `+`"))
add("BUG_op_field_wrong_rhs", """struct V { x: Int }
impl V { fn __add__(self, o: V) -> V { return V(x: self.x + o.x) } }
struct W { p: V }
fn main() { let w = W(p: V(x: 1)); print(w.p + 1) }""", ("compile_err", "operator `+`"))
add("BUG_generic_ret_arith_mismatch", """fn id<T>(x: T) -> T { return x }
fn main() { print(id(3) + 1.5) }""", ("compile_err", "mismatch"))
add("BUG_generic_ret_let_arith_mismatch", """fn id<T>(x: T) -> T { return x }
fn main() { let a = id(3); print(a + 1.5) }""", ("compile_err", "mismatch"))
add("BUG_generic_list_ret_typed_let", """fn first<T>(xs: List<T>) -> T { return xs[0] }
fn main() { let n: String = first([1, 2]); print(n) }""", ("compile_err", "mismatch"))
add("readme_box_is_a_type_only", """enum Tree<T> { Leaf, Node(T, Box<Tree<T>>) }
fn main() {
    let t = Tree::Node(42, Tree::Leaf())
    print(1)
}""", ("out", "1\n"))
add("BUG_exh_tuple_of_enums", """enum C { R, G }
fn main() {
    let a = C::R()
    let b = C::G()
    print(match (a, b) { (C::R(), C::R()) => "rr", (C::G(), _) => "g_" })
}""", ("compile_err", "not exhaustive"))
add("BUG_exh_tuple_of_bools", """fn main() {
    let a = true
    let b = false
    print(match (a, b) { (true, true) => 1, (false, _) => 3 })
}""", ("compile_err", "not exhaustive"))
add("BUG_exh_call_with_declared_enum_ret", """enum E { A(Int), B }
fn mk() -> E { return E::B() }
fn main() { print(match mk() { E::A(x) => x }) }""", ("compile_err", "not exhaustive"))
add("BUG_exh_let_from_declared_call", """enum E { A(Int), B }
fn mk() -> E { return E::B() }
fn main() { let e = mk(); print(match e { E::A(x) => x }) }""", ("compile_err", "not exhaustive"))
add("BUG_exh_let_from_struct_field", """enum E { A(Int), B }
struct H { e: E }
fn main() { let h = H(e: E::B()); print(match h.e { E::A(x) => x }) }""", ("compile_err", "not exhaustive"))
add("BUG_pattern_of_other_enum_matches", """enum E { A(Int), B }
enum F { A(Int), C }
fn f(e: E) { return match e { F::A(x) => x, _ => 0 } }
fn main() { print(f(E::A(5))) }""", ("compile_err", "F"))
add("BUG_duplicate_variant_accepted", """enum E { A(Int), A }
fn main() { print(1) }""", ("compile_err", "duplicate"))
add("BUG_float_widen_struct_field", """struct S { f: Float }
fn main() { let s = S(f: 3); print(s); print(s.f * 1.5) }""", ("out", "S { f: 3.0 }\n4.5\n"))
add("BUG_float_widen_field_assign", """struct S { f: Float }
fn main() { let s = S(f: 1.0); s.f = 3; print(s.f * 1.5) }""", ("out", "4.5\n"))
add("BUG_float_widen_enum_payload", """enum E { A(Float) }
fn main() { let e = E::A(3); print(e); print(match e { E::A(f) => f * 1.5 }) }""", ("out", "A(3.0)\n4.5\n"))
add("BUG_float_widen_struct_variant", """enum E { A { f: Float } }
fn main() { let e = E::A(f: 3); print(match e { E::A { f } => f * 1.5 }) }""", ("out", "4.5\n"))
add("BUG_float_widen_annot_list", """fn main() { let xs: List<Float> = [1, 2]; print(xs[0] * 1.5) }""", ("out", "1.5\n"))
add("BUG_float_widen_annot_tuple", """fn main() { let t: (Float, Int) = (3, 4); print(t.0 * 1.5) }""", ("out", "4.5\n"))
add("BUG_constfold_inf", """const fn f(x: Float) -> Float { return x / 0.0 }
fn main() { print(f(1.5)) }""", ("out", "inf\n"))
add("BUG_constfold_nan", """const fn f(x: Float) -> Float { return x / x }
fn main() { print(f(0.0)) }""", ("out", "NaN\n"))
add("BUG_constfold_float_overflow_inf", """const fn f(x: Float) -> Float { return x * 1e200 * 1e200 }
fn main() { print(f(1.5)) }""", ("out", "inf\n"))
add("BUG_q_on_none_message", """fn f(xs) { let v = xs?; return Ok(v) }
fn main() { print(f(None)) }""", ("runtime_err", "?"))
add("BUG_mod_alias_fn_ret_int_let", """import "dlib_shapes.ox" as g
fn main() { let n: Int = g::one(); print(n) }""", ("out", "1\n"))
add("BUG_mod_alias_fn_ret_int_return", """import "dlib_shapes.ox" as g
fn f() -> Int { return g::one() }
fn main() { print(f()) }""", ("out", "1\n"))
add("BUG_mod_alias_fn_ret_int_arg", """import "dlib_shapes.ox" as g
fn takes(n: Int) -> Int { return n }
fn main() { print(takes(g::one())) }""", ("out", "1\n"))
add("mod_alias_method_ret_int_typed_let", """import "dlib_shapes.ox" as g
fn main() { let p = g::mk(3); let n: Int = p.dbl(); print(n) }""", ("out", "6\n"))
add("BUG_mod_alias_enum_construct", """import "dlib_shapes.ox" as g
fn main() { let s = g::Sh::Circle(2); print(g::area_of(s)) }""", ("out", "6\n"))
add("BUG_dup_generic_param", """fn f<T, T>(t: T) -> Int { return 1 }
fn main() { print(f(1)) }""", ("compile_err", "duplicate"))

PROBES = P
