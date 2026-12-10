    use super::*;

    /// `BUILTIN_ARITY` must agree with the runtime library's real signatures.
    #[test]
    fn arity_table_matches_the_runtime_header() {
        let header = crate::transpiler::runtime_header();
        for (name, arity) in BUILTIN_ARITY {
            let sig = header
                .lines()
                .find(|l| l.starts_with(&format!("pub fn {name}(")))
                .unwrap_or_else(|| panic!("`{name}` is not a runtime function"));
            let params = sig.split_once('(').unwrap().1.split_once(')').unwrap().0.trim();
            let declared = if params.is_empty() { 0 } else { params.matches(':').count() };
            assert_eq!(declared, *arity, "arity of `{name}` drifted from the runtime header");
        }
    }
