// oxidized/src/ext_sort.rs — sorting builtins: sort, sort_by, sort_by_key, reverse

pub const RUNTIME: &str = r##"
pub fn __ox_sort_by_key(xs: DynamicValue, f: DynamicValue) -> DynamicValue {
    let lst = match xs {
        DynamicValue::List(l) => (*l).clone(),
        other => panic!("type error: sort_by_key() expects a List, got {:?}", other),
    };
    
    if lst.is_empty() {
        return DynamicValue::List(OxList::from(lst));
    }
    
    let f = match f {
        DynamicValue::Function(func) => func,
        other => panic!("type error: sort_by_key() expects a function, got {:?}", other),
    };
    
    // Build (key, original_value, original_index) tuples
    let mut indexed: Vec<(DynamicValue, DynamicValue, usize)> = Vec::new();
    for (i, item) in lst.iter().enumerate() {
        let key = f.0(vec![item.clone()]);
        indexed.push((key, item.clone(), i));
    }
    
    // Check that all keys are the same sortable type
    if !indexed.is_empty() {
        let first_key_kind = match &indexed[0].0 {
            DynamicValue::Int(_) => "int_or_float",
            DynamicValue::Float(_) => "int_or_float",
            DynamicValue::Str(_) => "string",
            DynamicValue::Bool(_) => "bool",
            other => panic!("type error: sort_by_key() keys must be Int, Float, String or Bool, got {:?}", other),
        };
        
        for (key, _, _) in &indexed {
            match key {
                DynamicValue::Int(_) | DynamicValue::Float(_) if first_key_kind == "int_or_float" => {},
                DynamicValue::Str(_) if first_key_kind == "string" => {},
                DynamicValue::Bool(_) if first_key_kind == "bool" => {},
                other => panic!("type error: sort_by_key() found mixed key types: {:?}", other),
            }
        }
    }
    
    // Sort by key (stable sort is the default)
    match &indexed[0].0 {
        DynamicValue::Int(_) | DynamicValue::Float(_) => {
            indexed.sort_by(|a, b| {
                let a_f = match &a.0 {
                    DynamicValue::Int(n) => *n as f64,
                    DynamicValue::Float(f) => *f,
                    _ => unreachable!(),
                };
                let b_f = match &b.0 {
                    DynamicValue::Int(n) => *n as f64,
                    DynamicValue::Float(f) => *f,
                    _ => unreachable!(),
                };
                let cmp = a_f.partial_cmp(&b_f).unwrap_or(std::cmp::Ordering::Equal);
                // Maintain stability by comparing original indices on equality
                if cmp == std::cmp::Ordering::Equal {
                    a.2.cmp(&b.2)
                } else {
                    cmp
                }
            });
        },
        DynamicValue::Str(_) => {
            indexed.sort_by(|a, b| {
                let a_str = match &a.0 {
                    DynamicValue::Str(s) => s,
                    _ => unreachable!(),
                };
                let b_str = match &b.0 {
                    DynamicValue::Str(s) => s,
                    _ => unreachable!(),
                };
                let cmp = a_str.cmp(b_str);
                if cmp == std::cmp::Ordering::Equal {
                    a.2.cmp(&b.2)
                } else {
                    cmp
                }
            });
        },
        DynamicValue::Bool(_) => {
            indexed.sort_by(|a, b| {
                let a_bool = match &a.0 {
                    DynamicValue::Bool(b) => *b,
                    _ => unreachable!(),
                };
                let b_bool = match &b.0 {
                    DynamicValue::Bool(b) => *b,
                    _ => unreachable!(),
                };
                let cmp = a_bool.cmp(&b_bool);
                if cmp == std::cmp::Ordering::Equal {
                    a.2.cmp(&b.2)
                } else {
                    cmp
                }
            });
        },
        _ => unreachable!(),
    }
    
    // Extract just the values in sorted order
    let sorted: Vec<DynamicValue> = indexed.into_iter().map(|(_, v, _)| v).collect();
    DynamicValue::List(OxList::from(sorted))
}
"##;
