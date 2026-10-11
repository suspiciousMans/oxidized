// oxidized/src/ext_sort.rs — sorting builtins: sort, sort_by, sort_by_key, reverse

pub const RUNTIME: &str = r##"
pub fn __ox_sort(xs: DynamicValue) -> DynamicValue {
    let mut lst = match xs {
        DynamicValue::List(l) => (*l).clone(),
        other => panic!("type error: sort() expects a List, got {:?}", other),
    };
    
    if lst.is_empty() {
        return DynamicValue::List(OxList::from(lst));
    }
    
    // Determine the type of the first element
    let first_kind = match &lst[0] {
        DynamicValue::Int(_) => "int_or_float",
        DynamicValue::Float(_) => "int_or_float",
        DynamicValue::Str(_) => "string",
        DynamicValue::Bool(_) => "bool",
        other => panic!("type error: sort() cannot sort elements of type {:?}", other),
    };
    
    // Verify all elements are compatible and perform the sort
    match first_kind {
        "int_or_float" => {
            // Check all elements are numeric
            for item in &lst {
                match item {
                    DynamicValue::Int(_) | DynamicValue::Float(_) => {},
                    other => panic!("type error: sort() found mixed types: number and {:?}", other),
                }
            }
            // Sort numerically
            lst.sort_by(|a, b| {
                let a_f = match a {
                    DynamicValue::Int(n) => *n as f64,
                    DynamicValue::Float(f) => *f,
                    _ => unreachable!(),
                };
                let b_f = match b {
                    DynamicValue::Int(n) => *n as f64,
                    DynamicValue::Float(f) => *f,
                    _ => unreachable!(),
                };
                a_f.partial_cmp(&b_f).unwrap_or(std::cmp::Ordering::Equal)
            });
        },
        "string" => {
            // Check all elements are strings
            for item in &lst {
                if !matches!(item, DynamicValue::Str(_)) {
                    panic!("type error: sort() found mixed types: String and {:?}", item);
                }
            }
            // Sort lexicographically (byte order)
            lst.sort_by(|a, b| {
                let a_str = match a {
                    DynamicValue::Str(s) => s,
                    _ => unreachable!(),
                };
                let b_str = match b {
                    DynamicValue::Str(s) => s,
                    _ => unreachable!(),
                };
                a_str.cmp(b_str)
            });
        },
        "bool" => {
            // Check all elements are bools
            for item in &lst {
                if !matches!(item, DynamicValue::Bool(_)) {
                    panic!("type error: sort() found mixed types: Bool and {:?}", item);
                }
            }
            // Sort booleans (false < true)
            lst.sort_by(|a, b| {
                let a_bool = match a {
                    DynamicValue::Bool(b) => *b,
                    _ => unreachable!(),
                };
                let b_bool = match b {
                    DynamicValue::Bool(b) => *b,
                    _ => unreachable!(),
                };
                a_bool.cmp(&b_bool)
            });
        },
        _ => unreachable!(),
    }
    
    DynamicValue::List(OxList::from(lst))
}

pub fn __ox_reverse(xs: DynamicValue) -> DynamicValue {
    match xs {
        DynamicValue::List(l) => {
            let mut lst = (*l).clone();
            lst.reverse();
            DynamicValue::List(OxList::from(lst))
        },
        DynamicValue::Str(s) => {
            let reversed: String = s.chars().rev().collect();
            DynamicValue::Str(reversed)
        },
        other => panic!("type error: reverse() expects a List or String, got {:?}", other),
    }
}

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

pub fn __ox_sort_by(xs: DynamicValue, cmp: DynamicValue) -> DynamicValue {
    let lst = match xs {
        DynamicValue::List(l) => (*l).clone(),
        other => panic!("type error: sort_by() expects a List, got {:?}", other),
    };
    
    if lst.is_empty() {
        return DynamicValue::List(OxList::from(lst));
    }
    
    let cmp_fn = match cmp {
        DynamicValue::Function(func) => func,
        other => panic!("type error: sort_by() expects a function, got {:?}", other),
    };
    
    // Build (original_index, value) tuples for stable sort
    let mut indexed: Vec<(usize, DynamicValue)> = lst.iter().enumerate().map(|(i, v)| (i, v.clone())).collect();
    
    // Use stable sort with the comparator function
    indexed.sort_by(|a, b| {
        let cmp_result = (cmp_fn.0)(vec![a.1.clone(), b.1.clone()]);
        let cmp_val = match cmp_result {
            DynamicValue::Int(n) => n,
            other => panic!("sort_by comparator must return an Int, got {:?}", other),
        };
        
        let cmp_order = if cmp_val < 0 {
            std::cmp::Ordering::Less
        } else if cmp_val > 0 {
            std::cmp::Ordering::Greater
        } else {
            std::cmp::Ordering::Equal
        };
        
        // Maintain stability by comparing original indices on equality
        if cmp_order == std::cmp::Ordering::Equal {
            a.0.cmp(&b.0)
        } else {
            cmp_order
        }
    });
    
    let sorted: Vec<DynamicValue> = indexed.into_iter().map(|(_, v)| v).collect();
    DynamicValue::List(OxList::from(sorted))
}
"##;
