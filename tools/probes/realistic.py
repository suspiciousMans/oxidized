"""Probe set: see tools/probes/run.py for the format.

Realistic 10-30 line programs: state in structs, values reused across loop
iterations, methods that mutate list/map fields, closures over loop state.
"""


def M(body):
    return "fn main() {\n" + body + "\n}\n"


PROBES = [
("r_stack_struct",
 "struct Stack { items: List }\n"
 "impl Stack {\n fn push(self, v) { self.items = push(self.items, v) }\n"
 " fn pop(self) { let v = self.items[len(self.items) - 1]\n self.items = slice(self.items, 0, len(self.items) - 1)\n return v }\n"
 " fn size(self) -> Int { return len(self.items) } }\n"
 + M("let s = Stack(items: [])\nfor i in range(0, 5) { s.push(i * i) }\nlet a = s.pop()\nlet b = s.pop()\nprint(a, b, s.size(), s.items)"),
 ("out", "16 9 3 [0, 1, 4]\n")),
("r_counter_map_field",
 "struct WC { counts: Map }\n"
 "impl WC { fn add(self, w) { if map_has(self.counts, w) { self.counts[w] += 1 } else { self.counts[w] = 1 } } }\n"
 + M("let wc = WC(counts: {})\nfor w in split(\"a b a c b a\", \" \") { wc.add(w) }\nprint(wc.counts)"),
 ("out", "{a: 3, b: 2, c: 1}\n")),
("r_value_reused_each_iteration",
 M("let base = [1, 2]\nlet out = []\nfor i in range(0, 3) { let c = base\nc[0] = i\nout = push(out, c) }\nprint(out, base)"),
 ("out", "[[0, 2], [1, 2], [2, 2]] [1, 2]\n")),
("r_struct_reused_each_iteration",
 "struct P { x: Int }\n" + M("let p = P(x: 0)\nlet ps = []\nfor i in range(0, 3) { ps = push(ps, p)\np.x += 1 }\nprint(ps[0].x, ps[2].x, p.x)"),
 ("out", "0 2 3\n")),
("r_string_reused_in_while",
 M("let s = \"ab\"\nlet acc = \"\"\nlet i = 0\nwhile i < 3 { acc = acc + s\ni += 1 }\nprint(acc, s)"),
 ("out", "ababab ab\n")),
("r_closure_over_loop_accumulator",
 M("let fs = []\nlet total = 0\nfor i in range(1, 4) { total += i\nlet t = total\nfs = push(fs, fn(x) { return x + t }) }\nprint(fs[0](0), fs[1](0), fs[2](0))"),
 ("out", "1 3 6\n")),
("r_grid_neighbors",
 "fn count(g, r, c) { let n = 0\nfor dr in [-1, 0, 1] { for dc in [-1, 0, 1] {\n"
 "if dr == 0 && dc == 0 { continue }\nlet rr = r + dr\nlet cc = c + dc\n"
 "if rr >= 0 && rr < len(g) && cc >= 0 && cc < len(g[0]) { n += g[rr][cc] } } }\nreturn n }\n"
 + M("let g = [[1, 0, 1], [0, 1, 0], [1, 1, 1]]\nprint(count(g, 1, 1), count(g, 0, 0), count(g, 2, 2))"),
 ("out", "5 1 2\n")),
("r_life_step",
 "fn step(g) { let n = len(g)\nlet out = []\nfor r in range(0, n) { let row = []\nfor c in range(0, n) {\n"
 "let k = 0\nfor dr in [-1, 0, 1] { for dc in [-1, 0, 1] { if !(dr == 0 && dc == 0) {\n"
 "let rr = (r + dr + n) % n\nlet cc = (c + dc + n) % n\nk += g[rr][cc] } } }\n"
 "let alive = g[r][c] == 1\nrow = push(row, if (alive && (k == 2 || k == 3)) || (!alive && k == 3) { 1 } else { 0 }) }\n"
 "out = push(out, row) }\nreturn out }\n"
 + M("let g = [[0,1,0,0,0],[0,1,0,0,0],[0,1,0,0,0],[0,0,0,0,0],[0,0,0,0,0]]\ng = step(g)\nprint(g[1])\ng = step(g)\nprint(g[0], g[1], g[2])"),
 ("out", "[1, 1, 1, 0, 0]\n[0, 1, 0, 0, 0] [0, 1, 0, 0, 0] [0, 1, 0, 0, 0]\n")),
("r_bank_result_flow",
 "struct Acct { bal: Int }\n"
 "impl Acct { fn withdraw(self, n) { if n > self.bal { return Err(\"insufficient\") }\n self.bal -= n\n return Ok(self.bal) } }\n"
 "fn run(a) { let r1 = a.withdraw(30)?\nlet r2 = a.withdraw(80)?\nreturn Ok(r1 + r2) }\n"
 + M("let a = Acct(bal: 100)\nprint(a.withdraw(30), a.withdraw(80), a.bal)\nprint(run(Acct(bal: 100)))"),
 ("out", "Ok(70) Err(insufficient) 70\nErr(insufficient)\n")),
("r_enum_state_machine",
 "enum St { Idle, Run(Int), Done(String) }\n"
 "fn next(s) { return match s { St::Idle() => St::Run(0), St::Run(n) if n >= 2 => St::Done(\"ok after {n}\"), St::Run(n) => St::Run(n + 1), St::Done(m) => St::Done(m) } }\n"
 + M("let s = St::Idle()\nfor i in range(0, 5) { s = next(s)\nprint(s) }"),
 ("out", "Run(0)\nRun(1)\nRun(2)\nDone(ok after 2)\nDone(ok after 2)\n")),
("r_bst_insert_inorder",
 "struct N { v: Int, l: Box<N>, r: Box<N> }\n"
 "fn ins(t, v) { if t == None { return N(v: v, l: None, r: None) }\n"
 "if v < t.v { return N(v: t.v, l: ins(t.l, v), r: t.r) }\nreturn N(v: t.v, l: t.l, r: ins(t.r, v)) }\n"
 "fn inorder(t) { if t == None { return [] }\nlet out = inorder(t.l)\nout = push(out, t.v)\nfor x in inorder(t.r) { out = push(out, x) }\nreturn out }\n"
 + M("let t = None\nfor v in [5, 3, 8, 1, 4, 9] { t = ins(t, v) }\nprint(inorder(t))"),
 ("out", "[1, 3, 4, 5, 8, 9]\n")),
("r_memo_fib_map",
 "fn fib(n, memo) { if n < 2 { return (n, memo) }\nif map_has(memo, n) { return (memo[n], memo) }\n"
 "let (a, m1) = fib(n - 1, memo)\nlet (b, m2) = fib(n - 2, m1)\nm2[n] = a + b\nreturn (a + b, m2) }\n"
 + M("let (v, m) = fib(80, {})\nprint(v, len(m))"),
 ("out", "23416728348467685 79\n")),
("r_sort_structs_ok",
 "struct P { name: String, age: Int }\n"
 + M("let ps = [P(name: \"b\", age: 30), P(name: \"a\", age: 30), P(name: \"c\", age: 20)]\n"
     "let s = sort_by(ps, fn(x, y) { if x.age != y.age { return x.age - y.age }\nif x.name < y.name { return -1 }\nreturn 1 })\n"
     "let names = []\nfor p in s { names = push(names, p.name) }\nprint(join(names, \",\"))"),
 ("out", "c,a,b\n")),
("r_nested_closure_counter_shared",
 M("let make = fn() { let n = 0\nlet inc = fn() { n += 1\nreturn n }\nlet get = fn() { return n }\nreturn (inc, get) }\n"
   "let (inc, get) = make()\ninc()\ninc()\nprint(get())"),
 ("out", "0\n")),
("r_method_mutates_list_of_structs_field",
 "struct T { done: Bool, name: String }\nstruct L { ts: List }\n"
 "impl L { fn finish(self, i) { self.ts[i].done = true }\n fn open(self) -> Int { let n = 0\nfor t in self.ts { if !t.done { n += 1 } }\nreturn n } }\n"
 + M("let l = L(ts: [T(done: false, name: \"a\"), T(done: false, name: \"b\")])\nl.finish(1)\nprint(l.open(), l.ts[1].done, l.ts[0].done)"),
 ("out", "1 true false\n")),
("r_string_builder_interp_loop",
 M("let rows = []\nfor i in range(1, 4) { rows = push(rows, \"{i}x{i}={i * i}\") }\nprint(join(rows, \"; \"))"),
 ("out", "1x1=1; 2x2=4; 3x3=9\n")),
("r_while_with_break_value",
 M("let xs = [3, 8, 2, 9]\nlet i = 0\nlet found = -1\nwhile i < len(xs) { if xs[i] > 5 { found = i\nbreak }\ni += 1 }\nprint(found)"),
 ("out", "1\n")),
("r_json_build_and_read",
 M("let d = {\"users\": [{\"n\": \"a\", \"age\": 3}, {\"n\": \"b\", \"age\": 5}]}\nlet t = 0\nfor u in d[\"users\"] { t += u[\"age\"] }\n"
   "let back = unwrap(json_parse(unwrap(json_stringify(d))))\nprint(t, back == d, back[\"users\"][1][\"n\"])"),
 ("out", "8 true b\n")),
("r_recursion_deep_list_build",
 "fn build(n) { if n == 0 { return [] }\nlet r = build(n - 1)\nreturn push(r, n) }\n" + M("let xs = build(3000)\nprint(len(xs), xs[0], xs[2999], sum(xs))"),
 ("out", "3000 1 3000 4501500\n")),
("r_tuple_swap_loop",
 M("let a = 0\nlet b = 1\nfor i in range(0, 10) { let (x, y) = (b, a + b)\na = x\nb = y }\nprint(a, b)"),
 ("out", "55 89\n")),
("r_shadowed_builtin_var",
 M("let len = 3\nlet xs = [1, 2]\nprint(len + 1)"),
 ("out", "4\n")),
("r_builtin_name_fn_shadow_then_used",
 "fn split(a) { return a * 2 }\n" + M("print(split(4))"),
 ("out", "8\n")),
]
