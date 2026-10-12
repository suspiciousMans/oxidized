# Mock & Binary I/O Features: Fragility Analysis

## Summary
Analyzed commits 8b42924 (native mocking) and 8783e6c (binary I/O) introduced in oxidized. Created comprehensive test suites (48 tests total) to harden these features. Identified 3 significant fragilities in the mock implementation.

## Test Coverage
- **mock_tests.rs**: 22 tests for native mocking
  - Basic functionality, multiple mocks, isolation, error handling
  - Fragility tests: signature mismatch, return type mismatch, name collisions
  
- **binary_io_tests.rs**: 26 tests for binary I/O
  - All 256 byte values roundtrip correctly
  - Empty files, hex/base64 encoding/decoding
  - Error cases: invalid input, out-of-range values
  - Performance: 1MB file read/write
  - All tests pass

## Identified Fragilities

### FRAGILITY #1: Mock Signature Validation Happens at rustc Time, Not Compile Time

**Impact**: HIGH (causes cryptic rustc errors instead of clear oxidized errors)

**Location**: `src/pipeline.rs` - `native_test_stubs()` function

**Issue**: When a mock `fn` has a different signature than its native `fn`, the mismatch is not caught during oxidized type checking. Instead:
1. Mock is renamed to `__oxmock_<name>`
2. Native stub wrapper is generated that calls the mock
3. rustc compilation fails with E0061 (wrong arity) or E0308 (type mismatch)

**Evidence**:
```rust
// This compiles and typechecks in oxidized:
fn native native_fn() -> Int;
mock fn native_fn(x: Int) -> Int { return x }

// But fails at rustc with:
// error[E0061]: this function takes 1 argument but 0 arguments were supplied
//     pub fn native_fn() -> i64 { __oxmock_native_fn() }
//                                 ^^^^^^^^^^^^^^^^^^-- argument #1 of type `i64` is missing
```

**Fix Needed**: Add signature validation in `compile_tests_file()`:
- Compare mock params/return type against native declaration
- Emit type error if they don't match
- This would provide errors at line-of-code like other type errors

### FRAGILITY #2: __oxmock_* Name Collision Not Prevented

**Impact**: MEDIUM (user error causes cryptic duplicate definition error)

**Location**: `src/pipeline.rs` - `compile_tests_file()` renames mocks to `__oxmock_<name>`

**Issue**: The renaming strategy `__oxmock_<name>` was chosen to avoid collisions with the original native declaration. However, it creates a NEW collision risk: if a user defines a function literally named `__oxmock_foo`, and has `mock fn foo`, they collide.

**Evidence**:
```rust
fn __oxmock_foo() -> Int { return 123 }
mock fn foo() -> Int { return 456 }
// Error: duplicate definition of `__oxmock_foo`
```

**Fix Needed**: Either:
1. Use a less likely prefix like `__ox_test_mock_foo_<random>`
2. Check for existing `__oxmock_*` functions at parse time and reject them
3. Rename to something completely namespace-isolated like `__ox_internal_mock_<name>`

### FRAGILITY #3: Untyped Parameters in Native Signatures Break Mock Wrappers

**Impact**: MEDIUM (limits use of mocks with certain native signatures)

**Location**: `src/pipeline.rs` - `type_to_rust_type()` called in `native_test_stubs()`

**Issue**: When a native is declared with untyped parameters:
```rust
fn native simple_add(x, y) -> Int;
```

The native wrapper is generated with `()` (unit type) for the parameter types:
```rust
pub fn simple_add(_a0: (), _a1: ()) -> i64 { __oxmock_simple_add(_a0, _a1) }
```

This fails at rustc because `()` doesn't match what the mock expects (DynamicValue).

**Evidence**: 
```
error[E0308]: arguments to this function are incorrect
    --> test.rs:4262:50
     |
4262 |     pub fn simple_add(_a0: (), _a1: ()) -> i64 { __oxmock_simple_add(_a0, _a1) }
     |                                                  ^^^^^^^^^^^^^^^^^^^ ---  --- expected `DynamicValue`, found `()`
```

**Root Cause**: `type_to_rust_type()` returns `"()"` for `None` type annotations, rather than `"DynamicValue"`.

**Fix Needed**: 
- Untyped parameters should become `DynamicValue` in the stub wrapper
- Or require type annotations on all natives that will be mocked
- Or validate at compile time and reject untyped natives with mocks

## Test Results

### mock_tests.rs: 22/22 PASS ✓
Tests native mocking behavior:
- Basic mock usage and return values
- Multiple mocks, isolation between test files
- Mock-only exists under `oxidized test` (fails with "duplicate definition" under `run`)
- Unmocked natives panic with clear error
- Error cases documented as rustc-time failures (not oxidized-time)

### binary_io_tests.rs: 26/26 PASS ✓
Tests binary I/O roundtrips:
- All 256 byte values readable/writable
- Empty files
- Hex encoding/decoding with padding, odd-length rejection
- Base64 encoding/decoding with padding variants
- Invalid input rejection (out-of-range, non-int, wrong format)
- 1MB file performance (not O(n²))
- Atomic writes (no temp file left on disk)

## Recommendations

### Priority 1: Fix Mock Signature Validation
The most disruptive fragility. Users get cryptic rustc errors instead of clear type errors pointing to the mock declaration. This should be caught at oxidized-time.

**Estimated effort**: Low (validation logic already exists for regular functions)

### Priority 2: Safer __oxmock_* Renaming
Users can accidentally create collisions with unlikely-named user functions. Use a more unique prefix or check for collisions.

**Estimated effort**: Low

### Priority 3: Document Untyped Parameter Limitation
For now, document that natives with untyped parameters cannot be mocked reliably. Recommend type annotations.

**Estimated effort**: Documentation only

## Commits Analyzed
- **8b42924** (feat: native mocking for oxidized test)
  - Introduces `mock fn` syntax
  - Renames mocks to `__oxmock_*` 
  - Generates native stubs that call mocks
  
- **6b45f1c** (docs: native mocking syntax and usage in README)
  - Documents expected behavior
  
- **8783e6c** (Binary I/O: read_bytes, write_bytes, hex/base64 encode/decode)
  - Solid implementation, well-tested

## Test Execution Commands

Run new test suites:
```bash
cargo test --test mock_tests
cargo test --test binary_io_tests
cargo test --test mock_tests --test binary_io_tests
```

Filter to fragility tests:
```bash
# Tests that verify fragility behavior
cargo test --test mock_tests mock_signature_mismatch_caught
cargo test --test mock_tests mock_wrong_return_type_caught
cargo test --test mock_tests mock_name_collision_avoidance
```
