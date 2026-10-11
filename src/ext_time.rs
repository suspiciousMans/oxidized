// oxidized/src/ext_time.rs — UTC time helpers: time_parts, time_format, time_parse_iso.
// Civil-date maths is Howard Hinnant's days_from_civil / civil_from_days, using
// Euclidean division so dates before 1970 work. No timezone database: UTC only.

pub const RUNTIME: &str = r##"
fn __ox_days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn __ox_civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn __ox_days_in_month(y: i64, m: i64) -> i64 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ => if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 { 29 } else { 28 },
    }
}

// (year, month, day, hour, minute, second, ms, weekday 0=Sunday, yearday 1-based)
fn __ox_time_split(ms: i64) -> (i64, i64, i64, i64, i64, i64, i64, i64, i64) {
    let days = ms.div_euclid(86_400_000);
    let mid = ms.rem_euclid(86_400_000);
    let (y, mo, d) = __ox_civil_from_days(days);
    let weekday = (days + 4).rem_euclid(7);
    let yearday = days - __ox_days_from_civil(y, 1, 1) + 1;
    (y, mo, d, mid / 3_600_000, (mid / 60_000) % 60, (mid / 1000) % 60, mid % 1000, weekday, yearday)
}

pub fn __ox_time_parts(ms: DynamicValue) -> DynamicValue {
    let total = match ms {
        DynamicValue::Int(n) => n,
        other => panic!("type error: time_parts() expects an Int (milliseconds since the Unix epoch), got {:?}", other),
    };
    if total.abs() > 8_000_000_000_000_000 {
        panic!("time_parts(): {} ms is out of the supported range", total);
    }
    let (y, mo, d, h, mi, s, msec, wd, yd) = __ox_time_split(total);
    __ox_map_from(vec![
        (DynamicValue::Str("year".to_string()), DynamicValue::Int(y)),
        (DynamicValue::Str("month".to_string()), DynamicValue::Int(mo)),
        (DynamicValue::Str("day".to_string()), DynamicValue::Int(d)),
        (DynamicValue::Str("hour".to_string()), DynamicValue::Int(h)),
        (DynamicValue::Str("minute".to_string()), DynamicValue::Int(mi)),
        (DynamicValue::Str("second".to_string()), DynamicValue::Int(s)),
        (DynamicValue::Str("ms".to_string()), DynamicValue::Int(msec)),
        (DynamicValue::Str("weekday".to_string()), DynamicValue::Int(wd)),
        (DynamicValue::Str("yearday".to_string()), DynamicValue::Int(yd)),
    ])
}

pub fn __ox_time_format(ms: DynamicValue, fmt: DynamicValue) -> DynamicValue {
    const WD: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
    const MN: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    let total = match ms {
        DynamicValue::Int(n) => n,
        other => panic!("type error: time_format() expects an Int (milliseconds since the Unix epoch), got {:?}", other),
    };
    let f = match fmt {
        DynamicValue::Str(s) => s,
        other => panic!("type error: time_format() expects a String format, got {:?}", other),
    };
    if total.abs() > 8_000_000_000_000_000 {
        panic!("time_format(): {} ms is out of the supported range", total);
    }
    let (y, mo, d, h, mi, s, msec, wd, yd) = __ox_time_split(total);
    let cs: Vec<char> = f.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < cs.len() {
        if cs[i] != '%' || i + 1 >= cs.len() {
            out.push(cs[i]);
            i += 1;
            continue;
        }
        let c = cs[i + 1];
        if c == '3' && i + 2 < cs.len() && cs[i + 2] == 'f' {
            out.push_str(&format!("{:03}", msec));
            i += 3;
            continue;
        }
        match c {
            'Y' => out.push_str(&format!("{:04}", y)),
            'y' => out.push_str(&format!("{:02}", y.rem_euclid(100))),
            'm' => out.push_str(&format!("{:02}", mo)),
            'd' => out.push_str(&format!("{:02}", d)),
            'e' => out.push_str(&format!("{:2}", d)),
            'H' => out.push_str(&format!("{:02}", h)),
            'M' => out.push_str(&format!("{:02}", mi)),
            'S' => out.push_str(&format!("{:02}", s)),
            'j' => out.push_str(&format!("{:03}", yd)),
            'a' => out.push_str(&WD[wd as usize][..3]),
            'A' => out.push_str(WD[wd as usize]),
            'b' => out.push_str(&MN[(mo - 1) as usize][..3]),
            'B' => out.push_str(MN[(mo - 1) as usize]),
            '%' => out.push('%'),
            other => {
                out.push('%');
                out.push(other);
            }
        }
        i += 2;
    }
    DynamicValue::Str(out)
}

pub fn __ox_time_parse_iso(s: DynamicValue) -> DynamicValue {
    let text = match s {
        DynamicValue::Str(t) => t,
        other => panic!("type error: time_parse_iso() expects a String, got {:?}", other),
    };
    let b = text.as_bytes();
    let err = |why: &str| __ox_result_err(format!("time_parse_iso: {} in {:?}", why, text));
    let digits = |from: usize, n: usize| -> Option<i64> {
        if from + n > b.len() {
            return None;
        }
        let mut v: i64 = 0;
        for k in from..from + n {
            if !b[k].is_ascii_digit() {
                return None;
            }
            v = v * 10 + (b[k] - b'0') as i64;
        }
        Some(v)
    };
    if b.len() < 10 || b[4] != b'-' || b[7] != b'-' {
        return err("expected YYYY-MM-DD");
    }
    let (y, mo, d) = match (digits(0, 4), digits(5, 2), digits(8, 2)) {
        (Some(y), Some(mo), Some(d)) => (y, mo, d),
        _ => return err("non-digit in the date"),
    };
    if !(1..=12).contains(&mo) {
        return err("month out of range");
    }
    if d < 1 || d > __ox_days_in_month(y, mo) {
        return err("day out of range");
    }
    let (mut h, mut mi, mut sec, mut msec) = (0i64, 0i64, 0i64, 0i64);
    if b.len() > 10 {
        if b[10] != b'T' || b.len() < 20 || b[13] != b':' || b[16] != b':' {
            return err("expected THH:MM:SS");
        }
        match (digits(11, 2), digits(14, 2), digits(17, 2)) {
            (Some(a), Some(c), Some(e)) => { h = a; mi = c; sec = e; }
            _ => return err("non-digit in the time"),
        }
        if h > 23 || mi > 59 || sec > 59 {
            return err("time out of range");
        }
        let mut p = 19;
        if p < b.len() && b[p] == b'.' {
            p += 1;
            let start = p;
            while p < b.len() && b[p].is_ascii_digit() {
                p += 1;
            }
            if p == start {
                return err("empty fraction");
            }
            let mut frac = 0i64;
            for k in 0..3 {
                frac = frac * 10 + if start + k < p { (b[start + k] - b'0') as i64 } else { 0 };
            }
            msec = frac;
        }
        if p + 1 != b.len() || b[p] != b'Z' {
            return err("expected a trailing Z");
        }
    }
    let days = __ox_days_from_civil(y, mo, d);
    __ox_result_ok(DynamicValue::Int(days * 86_400_000 + h * 3_600_000 + mi * 60_000 + sec * 1000 + msec))
}
"##;
