//! The D34 screen's protocol, shared by the Windows and Linux builds: one 64-byte HID output report.

/// The values the screen shows besides the clock; NaN = not available (sent as 0).
#[derive(Clone, Copy, Debug)]
pub struct Reading {
    pub cpu_temp: f64,
    pub gpu_temp: f64,
    pub cpu_usage: f64,
    pub cpu_freq_mhz: f64,
}

impl Reading {
    pub const NONE: Reading = Reading { cpu_temp: f64::NAN, gpu_temp: f64::NAN, cpu_usage: f64::NAN, cpu_freq_mhz: f64::NAN };
}

/// Local time as the screen wants it. weekday: 0 = Sunday.
#[derive(Clone, Copy, Debug, Default)]
pub struct Clock {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
    pub weekday: u8,
}

/// Data packet: [0x00, 0x01, 0x02, v0..v32]. The D34 shows the clock (v22..v29), CPU temp (v0, v1, unit v2),
/// CPU usage (v3), CPU clock in MHz split into hundreds/remainder (v6, v7) and GPU temp (v10, v11, unit v12).
/// Fields it doesn't show (power, voltage, fans, RAM) are left at zero.
pub fn build_packet(d: &mut [u8; 64], r: &Reading, t: &Clock, fahrenheit: bool) {
    d.fill(0);
    d[1] = 1;
    d[2] = 2;
    let v = &mut d[3..];
    put_temp(v, 0, r.cpu_temp, fahrenheit);
    v[3] = byte(r.cpu_usage.round());
    if !r.cpu_freq_mhz.is_nan() {
        let mhz = r.cpu_freq_mhz as i64;
        v[6] = byte((mhz / 100) as f64);
        v[7] = byte((mhz % 100) as f64);
    }
    put_temp(v, 10, r.gpu_temp, fahrenheit);
    v[22] = byte((t.year / 100) as f64);
    v[23] = byte((t.year % 100) as f64);
    v[24] = t.month;
    v[25] = t.day;
    v[26] = t.hour;
    v[27] = t.minute;
    v[28] = t.second;
    v[29] = t.weekday;
}

/// The command the vendor app sends on exit (screen goes to its idle state).
pub fn build_off_packet(d: &mut [u8; 64]) {
    d.fill(0);
    d[1] = 0x0F;
}

fn put_temp(v: &mut [u8], at: usize, celsius: f64, fahrenheit: bool) {
    v[at + 2] = fahrenheit as u8;
    if celsius.is_nan() {
        return;
    }
    let t = if fahrenheit { celsius * 1.8 + 32.0 } else { celsius };
    let whole = t.floor();
    v[at] = byte(whole);
    v[at + 1] = byte(((t - whole) * 100.0).round().min(99.0));
}

fn byte(x: f64) -> u8 {
    if x.is_nan() {
        0
    } else {
        x.clamp(0.0, 255.0) as u8
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reading() -> Reading {
        Reading { cpu_temp: 61.25, gpu_temp: 45.5, cpu_usage: 12.6, cpu_freq_mhz: 4851.0 }
    }

    #[test]
    fn packet_layout_matches_the_vendor_protocol() {
        let mut p = [0u8; 64];
        let t = Clock { year: 2026, month: 12, day: 5, hour: 17, minute: 42, second: 9, weekday: 6 };
        build_packet(&mut p, &reading(), &t, false);
        assert_eq!(&p[..3], &[0, 1, 2]);
        let v = &p[3..];
        assert_eq!((v[0], v[1], v[2]), (61, 25, 0));
        assert_eq!(v[3], 13);
        assert_eq!((v[6], v[7]), (48, 51));
        assert_eq!((v[10], v[11], v[12]), (45, 50, 0));
        assert_eq!(&v[22..30], &[20, 26, 12, 5, 17, 42, 9, 6]);
    }

    #[test]
    fn fahrenheit_and_missing_values() {
        let mut p = [0u8; 64];
        let r = Reading { cpu_temp: 100.0, gpu_temp: f64::NAN, ..reading() };
        build_packet(&mut p, &r, &Clock::default(), true);
        let v = &p[3..];
        assert_eq!((v[0], v[1], v[2]), (212, 0, 1));
        assert_eq!((v[10], v[11], v[12]), (0, 0, 1));
    }

    #[test]
    fn off_packet() {
        let mut p = [0xAAu8; 64];
        build_off_packet(&mut p);
        assert_eq!(p[1], 0x0F);
        assert!(p.iter().enumerate().all(|(i, b)| i == 1 || *b == 0));
    }
}
