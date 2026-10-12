// oxidized/src/stdlib_ext.rs — extension runtimes.
//
// Each stdlib feature that needs Rust runtime code keeps it in its OWN file
// (`src/ext_<name>.rs`, exporting `pub const RUNTIME: &str = r##\"...\"##;`) and
// adds exactly one line below plus one `pub mod ext_<name>;` line in lib.rs.
// Features therefore never edit the same text block, so merging them cannot
// interleave or drop code. The result is appended to every generated program,
// after `stdlib::STDLIB_RUNTIME`, so extension code may call anything there.
pub fn runtime() -> String {
    let mut s = String::new();
    // One line per extension:
    s.push_str(crate::ext_sort::RUNTIME);
    s.push_str(crate::ext_time::RUNTIME);
    s.push_str(crate::ext_crypto::RUNTIME);
    s.push_str(crate::ext_shared::RUNTIME);
    s.push('\n');
    s
}
