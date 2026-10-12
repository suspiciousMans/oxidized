// oxidized/src/manifest.rs
// Package manifest parsing: ox.toml files with [package] and [dependencies] sections.
// Hand-parsed (no external TOML crate) to avoid bloating the dependency tree.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// A parsed ox.toml manifest.
#[derive(Debug, Clone)]
pub struct Manifest {
    pub name: String,
    pub version: String,
    pub dependencies: HashMap<String, Dependency>,
}

/// A dependency declaration in the manifest.
#[derive(Debug, Clone)]
pub struct Dependency {
    pub path: PathBuf,
}

impl Manifest {
    /// Load and parse an ox.toml file from the given directory.
    pub fn load(dir: &Path) -> Result<Self, String> {
        let manifest_path = dir.join("ox.toml");
        let content = std::fs::read_to_string(&manifest_path)
            .map_err(|e| format!("cannot read ox.toml: {e}"))?;
        Manifest::parse(&content, dir)
    }

    /// Parse ox.toml content.
    pub fn parse(content: &str, base_dir: &Path) -> Result<Self, String> {
        let mut name = String::new();
        let mut version = String::new();
        let mut dependencies = HashMap::new();

        let mut in_package = false;
        let mut in_dependencies = false;

        for line in content.lines() {
            let line = line.trim();

            // Skip comments and empty lines.
            if line.is_empty() || line.starts_with('#') {
                continue;
            }

            // Section headers.
            if line == "[package]" {
                in_package = true;
                in_dependencies = false;
                continue;
            } else if line == "[dependencies]" {
                in_package = false;
                in_dependencies = true;
                continue;
            } else if line.starts_with('[') {
                in_package = false;
                in_dependencies = false;
                continue;
            }

            // Parse key = value pairs.
            if let Some(eq_idx) = line.find('=') {
                let key = line[..eq_idx].trim();
                let val_str = line[eq_idx + 1..].trim();

                if in_package {
                    if key == "name" {
                        name = unquote_string(val_str)?;
                    } else if key == "version" {
                        version = unquote_string(val_str)?;
                    }
                } else if in_dependencies {
                    // Parse: name = { path = "..." }
                    if val_str.starts_with('{') && val_str.ends_with('}') {
                        let inner = &val_str[1..val_str.len() - 1];
                        if let Some(path_idx) = inner.find("path") {
                            let after_path = &inner[path_idx + 4..].trim_start_matches('=').trim();
                            if let Some(quote_idx) = after_path.find('"') {
                                let after_quote = &after_path[quote_idx + 1..];
                                if let Some(close_quote) = after_quote.find('"') {
                                    let path_str = &after_quote[..close_quote];
                                    let path = base_dir.join(path_str);
                                    dependencies.insert(key.to_string(), Dependency { path });
                                }
                            }
                        }
                    }
                }
            }
        }

        if name.is_empty() {
            return Err("ox.toml: missing [package] name".to_string());
        }
        if version.is_empty() {
            return Err("ox.toml: missing [package] version".to_string());
        }

        Ok(Manifest {
            name,
            version,
            dependencies,
        })
    }
}

/// Remove surrounding quotes from a string value.
fn unquote_string(s: &str) -> Result<String, String> {
    if (s.starts_with('"') && s.ends_with('"')) || (s.starts_with('\'') && s.ends_with('\'')) {
        Ok(s[1..s.len() - 1].to_string())
    } else {
        Err(format!("invalid string value: {s}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_manifest() {
        let content = r#"
[package]
name = "mylib"
version = "0.1.0"

[dependencies]
foo = { path = "../foo" }
"#;
        let manifest = Manifest::parse(content, Path::new("/home/user/mylib")).unwrap();
        assert_eq!(manifest.name, "mylib");
        assert_eq!(manifest.version, "0.1.0");
        assert!(manifest.dependencies.contains_key("foo"));
        // Normalize paths to be platform-independent
        let dep_path = manifest.dependencies["foo"].path.as_path();
        assert!(dep_path.ends_with("foo") || dep_path.to_string_lossy().contains("foo"));
    }
}
