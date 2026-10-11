// oxidized/src/ext_time.rs — UTC time helpers: time_parts, time_format, time_parse_iso

pub const RUNTIME: &str = r##"
// Days-from-civil algorithm (Zeller's variant)
fn __ox_days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y / 400;
    let yoe = y % 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe
}

// Civil-from-days algorithm (reverse of above)
fn __ox_civil_from_days(z: i64) -> (i64, i64, i64) {
    let era = z / 146097;
    let doe = z % 146097;
    let yoe = (doe - doe / 1461 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let m = (5 * doy + 2) / 153;
    let d = doy - (153 * m + 2) / 5 + 1;
    let month = if m < 10 { m + 3 } else { m - 9 };
    let year = if m < 10 { y } else { y + 1 };
    (year, month, d)
}

pub fn __ox_time_parts(ms: DynamicValue) -> DynamicValue {
    let total_ms = match ms {
        DynamicValue::Int(n) => n,
        other => panic!("type error: time_parts() expects an Int (milliseconds), got {:?}", other),
    };
    
    // Convert ms since epoch to days and ms within day
    let days = total_ms / (24 * 60 * 60 * 1000);
    let ms_in_day = total_ms % (24 * 60 * 60 * 1000);
    let ms_in_day = if ms_in_day < 0 {
        ms_in_day + 24 * 60 * 60 * 1000
    } else {
        ms_in_day
    };
    
    // Handle negative days
    let (days, ms_in_day) = if total_ms < 0 && ms_in_day != 0 {
        (days - 1, 24 * 60 * 60 * 1000 + ms_in_day)
    } else {
        (days, ms_in_day)
    };
    
    // Convert days to year/month/day (civil_from_days works from day 0 = 1970-01-01)
    let (year, month, day) = __ox_civil_from_days(days);
    
    // Extract time components
    let hour = ms_in_day / (60 * 60 * 1000);
    let minute = (ms_in_day % (60 * 60 * 1000)) / (60 * 1000);
    let second = (ms_in_day % (60 * 1000)) / 1000;
    let millisecond = ms_in_day % 1000;
    
    // Calculate weekday (0=Sunday, 6=Saturday)
    // January 1, 1970 was a Thursday (4), so days + 4 mod 7
    let weekday = ((days + 4) % 7 + 7) % 7;
    
    // Calculate day of year (1-based)
    let days_at_year_start = __ox_days_from_civil(year, 1, 1);
    let yearday = days - days_at_year_start + 1;
    
    // Build the result map
    let mut map = OxMap::new();
    map.insert(DynamicValue::Str("year".to_string()), DynamicValue::Int(year));
    map.insert(DynamicValue::Str("month".to_string()), DynamicValue::Int(month));
    map.insert(DynamicValue::Str("day".to_string()), DynamicValue::Int(day));
    map.insert(DynamicValue::Str("hour".to_string()), DynamicValue::Int(hour));
    map.insert(DynamicValue::Str("minute".to_string()), DynamicValue::Int(minute));
    map.insert(DynamicValue::Str("second".to_string()), DynamicValue::Int(second));
    map.insert(DynamicValue::Str("ms".to_string()), DynamicValue::Int(millisecond));
    map.insert(DynamicValue::Str("weekday".to_string()), DynamicValue::Int(weekday));
    map.insert(DynamicValue::Str("yearday".to_string()), DynamicValue::Int(yearday));
    
    DynamicValue::Map(map)
}

pub fn __ox_time_format(ms: DynamicValue, fmt: DynamicValue) -> DynamicValue {
    let total_ms = match ms {
        DynamicValue::Int(n) => n,
        other => panic!("type error: time_format() expects an Int, got {:?}", other),
    };
    
    let format_str = match fmt {
        DynamicValue::Str(s) => s,
        other => panic!("type error: time_format() expects a String format, got {:?}", other),
    };
    
    // Get time parts
    let parts_val = __ox_time_parts(DynamicValue::Int(total_ms));
    let parts = match parts_val {
        DynamicValue::Map(m) => m,
        _ => unreachable!(),
    };
    
    let get_int = |key: &str| -> i64 {
        parts.get(&DynamicValue::Str(key.to_string()))
            .and_then(|v| if let DynamicValue::Int(n) = v { Some(*n) } else { None })
            .unwrap_or(0)
    };
    
    let year = get_int("year");
    let month = get_int("month");
    let day = get_int("day");
    let hour = get_int("hour");
    let minute = get_int("minute");
    let second = get_int("second");
    let ms_val = get_int("ms");
    let weekday = get_int("weekday");
    let yearday = get_int("yearday");
    
    // Month and weekday names
    let month_names = ["", "January", "February", "March", "April", "May", "June",
                       "July", "August", "September", "October", "November", "December"];
    let month_abbr = ["", "Jan", "Feb", "Mar", "Apr", "May", "Jun",
                      "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let weekday_names = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
    let weekday_abbr = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    
    let mut result = String::new();
    let mut chars = format_str.chars().peekable();
    
    while let Some(ch) = chars.next() {
        if ch == '%' {
            if let Some(spec) = chars.next() {
                match spec {
                    'Y' => result.push_str(&format!("{:04}", year)),
                    'y' => result.push_str(&format!("{:02}", year % 100)),
                    'm' => result.push_str(&format!("{:02}", month)),
                    'd' => result.push_str(&format!("{:02}", day)),
                    'e' => result.push_str(&format!("{:2}", day)),
                    'H' => result.push_str(&format!("{:02}", hour)),
                    'M' => result.push_str(&format!("{:02}", minute)),
                    'S' => result.push_str(&format!("{:02}", second)),
                    'j' => result.push_str(&format!("{:03}", yearday)),
                    'a' => {
                        let idx = ((weekday + 7) % 7) as usize;
                        result.push_str(if idx < weekday_abbr.len() { weekday_abbr[idx] } else { "" });
                    },
                    'A' => {
                        let idx = ((weekday + 7) % 7) as usize;
                        result.push_str(if idx < weekday_names.len() { weekday_names[idx] } else { "" });
                    },
                    'b' => {
                        let idx = month as usize;
                        result.push_str(if idx < month_abbr.len() { month_abbr[idx] } else { "" });
                    },
                    'B' => {
                        let idx = month as usize;
                        result.push_str(if idx < month_names.len() { month_names[idx] } else { "" });
                    },
                    '3' => {
                        // Check if next is 'f' for %3f (milliseconds)
                        if chars.peek() == Some(&'f') {
                            chars.next();
                            result.push_str(&format!("{:03}", ms_val));
                        } else {
                            result.push('%');
                            result.push('3');
                        }
                    },
                    '%' => result.push('%'),
                    _ => {
                        result.push('%');
                        result.push(spec);
                    },
                }
            }
        } else {
            result.push(ch);
        }
    }
    
    DynamicValue::Str(result)
}

pub fn __ox_time_parse_iso(s: DynamicValue) -> DynamicValue {
    let input = match s {
        DynamicValue::Str(s) => s,
        other => panic!("type error: time_parse_iso() expects a String, got {:?}", other),
    };
    
    // Parse ISO 8601 format: YYYY-MM-DD[THH:MM:SS[.sss]][Z]
    // Also support: YYYY-MM-DD (date only)
    
    let input = input.trim();
    
    // Try to parse year-month-day
    if input.len() < 10 {
        return __ox_result_err("invalid ISO date: too short".to_string());
    }
    
    let year_str = &input[0..4];
    let year: i64 = match year_str.parse() {
        Ok(n) => n,
        Err(_) => return __ox_result_err("invalid year".to_string()),
    };
    
    if input.len() < 10 || &input[4..5] != "-" || &input[7..8] != "-" {
        return __ox_result_err("invalid ISO date format".to_string());
    }
    
    let month_str = &input[5..7];
    let month: i64 = match month_str.parse() {
        Ok(n) => n,
        Err(_) => return __ox_result_err("invalid month".to_string()),
    };
    
    if month < 1 || month > 12 {
        return __ox_result_err("month out of range (1-12)".to_string());
    }
    
    let day_str = &input[8..10];
    let day: i64 = match day_str.parse() {
        Ok(n) => n,
        Err(_) => return __ox_result_err("invalid day".to_string()),
    };
    
    // Validate day (simple check, doesn't account for month lengths perfectly)
    if day < 1 || day > 31 {
        return __ox_result_err("day out of range".to_string());
    }
    
    // Check for date-only format
    if input.len() == 10 {
        // Date only: YYYY-MM-DD
        let days = __ox_days_from_civil(year, month, day);
        let total_ms = days * 24 * 60 * 60 * 1000;
        return __ox_result_ok(DynamicValue::Int(total_ms));
    }
    
    // Parse time if present
    if input.len() < 19 || &input[10..11] != "T" {
        return __ox_result_err("invalid ISO format: missing T separator".to_string());
    }
    
    let hour_str = &input[11..13];
    let hour: i64 = match hour_str.parse() {
        Ok(n) => n,
        Err(_) => return __ox_result_err("invalid hour".to_string()),
    };
    
    if hour < 0 || hour > 23 {
        return __ox_result_err("hour out of range (0-23)".to_string());
    }
    
    if &input[13..14] != ":" {
        return __ox_result_err("invalid ISO format: missing : after hour".to_string());
    }
    
    let minute_str = &input[14..16];
    let minute: i64 = match minute_str.parse() {
        Ok(n) => n,
        Err(_) => return __ox_result_err("invalid minute".to_string()),
    };
    
    if minute < 0 || minute > 59 {
        return __ox_result_err("minute out of range (0-59)".to_string());
    }
    
    if &input[16..17] != ":" {
        return __ox_result_err("invalid ISO format: missing : after minute".to_string());
    }
    
    let second_str = &input[17..19];
    let second: i64 = match second_str.parse() {
        Ok(n) => n,
        Err(_) => return __ox_result_err("invalid second".to_string()),
    };
    
    if second < 0 || second > 59 {
        return __ox_result_err("second out of range (0-59)".to_string());
    }
    
    let mut millisecond: i64 = 0;
    let mut offset = 19;
    
    // Parse fractional seconds if present
    if offset < input.len() && &input[offset..offset+1] == "." {
        offset += 1;
        let frac_start = offset;
        while offset < input.len() && input.as_bytes()[offset] >= b'0' && input.as_bytes()[offset] <= b'9' {
            offset += 1;
        }
        let frac_str = &input[frac_start..offset];
        if !frac_str.is_empty() {
            // Pad or truncate to 3 digits (milliseconds)
            let padded = if frac_str.len() < 3 {
                format!("{:<3}", frac_str).replace(' ', "0")
            } else {
                frac_str[0..3].to_string()
            };
            millisecond = match padded.parse::<i64>() {
                Ok(n) => n,
                Err(_) => return __ox_result_err("invalid fractional seconds".to_string()),
            };
        }
    }
    
    // Check for Z or timezone
    if offset < input.len() {
        let rest = &input[offset..];
        if rest == "Z" || rest == "" {
            // UTC, which is what we want
        } else if rest.starts_with("+") || rest.starts_with("-") {
            // Timezone offset not supported yet
            return __ox_result_err("timezone offsets not supported".to_string());
        } else {
            return __ox_result_err("invalid ISO format: unexpected characters after time".to_string());
        }
    }
    
    // Convert to milliseconds since epoch
    let days = __ox_days_from_civil(year, month, day);
    let total_ms = days * 24 * 60 * 60 * 1000
        + hour * 60 * 60 * 1000
        + minute * 60 * 1000
        + second * 1000
        + millisecond;
    
    __ox_result_ok(DynamicValue::Int(total_ms))
}
"##;
