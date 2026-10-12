// tests/repl_test.rs
// Test the REPL module's name extraction functions.

use oxidized::repl::Repl;

#[test]
fn test_repl_creation() {
    let repl = Repl::new();
    // Should construct without errors
    drop(repl);
}
