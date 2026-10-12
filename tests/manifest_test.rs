// tests/manifest_test.rs
// Test the package manifest system and ox.toml parsing.

use std::path::Path;
use oxidized::manifest::Manifest;

#[test]
fn test_manifest_creation() {
    let content = r#"
[package]
name = "testlib"
version = "1.0.0"

[dependencies]
"#;
    let manifest = Manifest::parse(content, Path::new(".")).expect("failed to parse");
    assert_eq!(manifest.name, "testlib");
    assert_eq!(manifest.version, "1.0.0");
}

#[test]
fn test_manifest_with_dependencies() {
    let content = r#"
[package]
name = "myapp"
version = "0.1.0"

[dependencies]
lib1 = { path = "../lib1" }
lib2 = { path = "../../lib2" }
"#;
    let manifest = Manifest::parse(content, Path::new("/home/user/myapp"))
        .expect("failed to parse");
    assert_eq!(manifest.dependencies.len(), 2);
    assert!(manifest.dependencies.contains_key("lib1"));
    assert!(manifest.dependencies.contains_key("lib2"));
}
