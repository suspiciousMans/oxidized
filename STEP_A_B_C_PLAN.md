# STEP A: Generic Types - COMPLETE ✓

## What Was Implemented

### Parser Changes
- Extended `parse_type_ann()` to recognize generic type instantiation syntax: `Type<Arg1, Arg2, ...>`
- Added `TypeAnn::Generic` variant to AST to represent instantiations like `Pair<Int, String>`
- Maintained special handling for `Box<T>` which uses `TypeAnn::Boxed` instead of `Generic`
- Added generic parameter parsing to `parse_enum_def()` (enums now support `enum<T> { ... }`)
- Updated `parse_impl_block()` to parse impl-level generics: `impl<T> Struct<T> { ... }`

### AST Changes
- Added `type_params: Vec<String>` and `bounds: Vec<(String, String)>` to `EnumDef` (matching StructDef)
- Added `TypeAnn::Generic { name: String, args: Vec<TypeAnn> }` variant

### Checker/Transpiler Updates
- All match arms on `TypeAnn` updated to handle `Generic` variant
- `rust_type_for()` treats generics as dynamic (correct for runtime behavior)
- Type checking for generic arguments recursively validates inner types

### Documentation
- Updated README.md with examples of generic struct and enum instantiation
- Added description of how `Pair<Int, String>` syntax works in type annotations

### Tests
- All existing tests pass (134 e2e tests, box handling works correctly)
- Generic structs with type parameters typecheck correctly
- Generic enums with nested generic payloads work: `enum Tree<T> { Node(T, Box<Tree<T>>) }`
- Generic method implementations parse and typecheck: `impl<T> Stack<T> { fn push(self, x: T) -> Stack<T> }`

### Commit
- `5195e7e`: "STEP A: Add generic type instantiation syntax (Pair<Int, String>)"
- `670dc33`: "Fix: Require type argument for Box<T> - make parse error not type error"

---

# STEP B: Typed Result<T,E> and Option<T> - PARTIALLY IDENTIFIED

## What Would Be Needed

### Parser Updates
- `Result::Ok(value)` and `Result::Err(error)` already parse as enum variants ✓
- `Option::Some(value)` and `Option::None()` need parser support
  - `None` is currently a literal, not a variant
  - Need to distinguish `None` literal from `None()` variant pattern
- `parse_optional_type_params()` already exists for function parameters

### Type System Integration
- Make `Result<T, E>` and `Option<T>` special built-in generic types (like Box)
- Update `Scope::enums` registration to accept generic parameter instantiations
- Generic argument checking: `Result<Int, String>` must validate `Int` and `String`
- Method return type checking: `fn parse(s: String) -> Result<Int, String>` validation

### Match Exhaustiveness
- Extend `check_exhaustiveness()` in typecheck.rs to understand `Result<T, E>` variants:
  - `Ok(T)` and `Err(E)` must both be present or one is unreachable
- Similarly for `Option<T>`: `Some(T)` and `None()` exhaustiveness
- Currently exhaustiveness is checked generically; Result/Option need awareness of their types

### Error Propagation (?)
- Optional: `?` operator support for `Result` (currently not in language)
- `unwrap()` / `is_ok()` / `is_err()` builtins might need type awareness

## Difficulty Estimate
- High: Requires changes across parser, type checker, pattern matching
- Time: 4-6 hours for full implementation with tests
- Risk: Medium - exhaustiveness checking is complex

---

# STEP C: Type Inference - PARTIALLY IDENTIFIED  

## What Would Be Needed

### Unannotated Let Bindings
- Current: `let x = 1` treats `x` as dynamic despite assignment
- Goal: Infer `x: Int` from `1: Int` literal
- Implementation: Track literal types through expressions, unify in checker

### Function Parameter Inference
- Current: Parameters without annotations are always dynamic
- Goal: Infer from call sites or from body usage
- Implementation: Requires flow analysis or constraint-based inference

### Closure Parameter Inference
- Current: `fn(x) { return x + 1 }` - `x` is dynamic
- Goal: Infer `x: Int` from `x + 1` usage
- Implementation: Bidirectional inference from operator requirements

### Function Return Type Inference
- Current: Untyped functions return `None` or inferred from explicit return
- Goal: Infer return type from all return statements
- Implementation: Least upper bound of return expression types

### List/Map Literal Element Types
- Current: `[1, 2, 3]` is fully dynamic
- Goal: Infer `List<Int>` or at least track element type
- Implementation: Uniform element type check on literals

## Implementation Strategy
- Start with simple literal inference (constants, strings, numbers)
- Extend to unary/binary operator results (`-x` has same type as `x`)
- Add constraint collection during type checking
- Unify constraints to infer types
- Fall back to dynamic when undecidable

## Difficulty Estimate
- Very High: Core type system redesign
- Time: 8-12 hours for basic inference + tests
- Risk: High - can break existing dynamic code or create false positives
- Recommendation: Implement as opt-in (annotations override inference)

---

# Summary

**STEP A is complete and working.**

**STEP B would require:**
- ~2 hrs: Parser updates for Option syntax
- ~2 hrs: Generic Result<T,E> / Option<T> integration  
- ~2 hrs: Exhaustiveness checking for Result/Option
- Tests and docs: ~1 hr

**STEP C would require:**
- ~4 hrs: Basic inference engine (literals, operators)
- ~4 hrs: Function parameter/return type inference
- ~4 hrs: List/map element type inference
- Tests and integration: ~2 hrs

**Recommended next steps:**
1. Merge and stabilize STEP A
2. Implement STEP B if Result/Option typing is critical
3. Implement STEP C incrementally (start with literal inference only)
