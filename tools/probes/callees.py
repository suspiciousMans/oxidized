"""Probe set: see tools/probes/run.py for the format."""


def M(body):
    return "fn main() {\n" + body + "\n}\n"

PROBES = [
# newline disambiguation: a `(` on a new line starts a new statement
("nl_call_then_iife",
 M("print(1)\n(fn() { print(2) })()"), ("out", "1\n2\n")),
("nl_index_then_iife",
 M("let xs = [1]\nlet a = xs[0]\n(fn() { print(a) })()"), ("out", "1\n")),
("nl_method_then_iife",
 "struct S { v: Int }\nimpl S { fn g(self) -> Int { return self.v } }\n" + M("let s = S(v: 4)\nlet a = s.g()\n(fn() { print(a) })()"), ("out", "4\n")),
("nl_paren_then_iife",
 M("let a = (1 + 2)\n(fn() { print(a) })()"), ("out", "3\n")),
("same_line_multiline_args",
 "fn mk(a) { return fn(b, c) { return a + b + c } }\n" + M("print(mk(1)(\n  2,\n  3\n))"), ("out", "6\n")),
# grouped callees
("paren_ident_callee", "fn inc(x) { return x + 1 }\n" + M("print((inc)(1))"), ("out", "2\n")),
("paren_var_callee", M("let f = fn(x) { return x * 2 }\nprint((f)(4))"), ("out", "8\n")),
("paren_field_callee",
 "struct H { f: Int }\n" + M("let m = {\"f\": fn(x) { return x - 1 }}\nprint((m.f)(10))"), ("out", "9\n")),
("paren_binary_callee_rejected", M("let a = 1\nprint((a + 1)(2))"), ("compile_err", "not a function")),
("paren_tuple_callee_rejected", M("print((1, 2)(3))"), ("compile_err", "")),  # parse error is fine
("paren_match_callee",
 M("let k = 1\nprint((match k { 1 => fn(x) { return x + 100 }, _ => fn(x) { return x } })(1))"), ("out", "101\n")),
# unit results can't be called
("unit_call_result_called", M("print(1)(2)"), ("compile_err", "no value")),
("unit_user_fn_called", "fn u() { let a = 1 }\n" + M("u()(1)"), ("compile_err", "no value")),
# for over a String
("for_over_string_literal", M("for c in \"ab\" { print(c) }"), ("compile_err", "chars(s)")),
("for_over_string_var", M("let s: String = \"ab\"\nfor c in s { print(c) }"), ("compile_err", "chars(s)")),
("for_over_chars", M("for c in chars(\"ab\") { print(c) }"), ("out", "a\nb\n")),
# match-arm returns typed context
("arm_return_into_typed_let",
 "fn f(x) { match x { 0 => { return 1 }, _ => { return 2 } } }\n" + M("let n: Int = f(0)\nprint(n + 1)"), ("out", "2\n")),
("arm_return_if_inside_block",
 "fn f(x) { match x { 0 => { if true { return \"a\" } }, _ => {} }\n }\n" + M("print(f(0), f(1))"), ("out", "a None\n")),
("arm_return_method",
 "struct S { v: Int }\nimpl S { fn g(self) { match self.v { 0 => { return \"z\" }, _ => { return \"nz\" } } } }\n" + M("print(S(v: 0).g(), S(v: 3).g())"), ("out", "z nz\n")),
]
