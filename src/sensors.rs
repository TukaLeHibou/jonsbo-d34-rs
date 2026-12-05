//! The four values the D34 screen shows (besides the clock), and the sensors that can feed each.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Metric {
    CpuTemp = 0,
    GpuTemp = 1,
    CpuUsage = 2,
    CpuFreq = 3,
}

pub const METRICS: [Metric; 4] = [Metric::CpuTemp, Metric::GpuTemp, Metric::CpuUsage, Metric::CpuFreq];

/// One reading. Keys are stable across runs (they are what settings.ini stores).
#[derive(Clone, Debug)]
pub struct Sensor {
    pub metric: Metric,
    pub key: String,
    pub title: String,
    pub device: String,
    pub value: f64,
}

/// The saved choice if it still exists, otherwise a sensible default for this hardware.
pub fn resolve<'a>(sensors: &'a [Sensor], metric: Metric, saved: &str) -> Option<&'a Sensor> {
    let mut options = sensors.iter().filter(|s| s.metric == metric);
    let first = options.clone().next()?;
    if let Some(s) = options.clone().find(|s| s.key == saved) {
        return Some(s);
    }
    let find = |text: &str| sensors.iter().find(|s| s.metric == metric && s.title.contains(text));
    Some(match metric {
        // AMD: "Core (Tctl/Tdie)" (Tdie on the early parts with an offset); Intel: "CPU Package".
        Metric::CpuTemp => find("Tctl/Tdie").or_else(|| find("(Tdie)")).or_else(|| find("Package")).unwrap_or(first),
        Metric::CpuUsage => options.find(|s| s.title == "CPU Total").unwrap_or(first),
        // GPU: the first discrete adapter; clock: highest core (listed first), else Windows' average.
        _ => first,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(metric: Metric, key: &str, title: &str) -> Sensor {
        Sensor { metric, key: key.into(), title: title.into(), device: String::new(), value: 1.0 }
    }

    #[test]
    fn defaults_and_saved_choice() {
        let all = vec![
            s(Metric::CpuTemp, "cpu:ccd1", "CCD1 (Tdie)"),
            s(Metric::CpuTemp, "cpu:tctl-tdie", "Core (Tctl/Tdie)"),
            s(Metric::CpuUsage, "cpu:load:core-max", "CPU Core Max"),
            s(Metric::CpuUsage, "cpu:load:total", "CPU Total"),
        ];
        assert_eq!(resolve(&all, Metric::CpuTemp, "").unwrap().key, "cpu:tctl-tdie");
        assert_eq!(resolve(&all, Metric::CpuTemp, "cpu:ccd1").unwrap().key, "cpu:ccd1");
        assert_eq!(resolve(&all, Metric::CpuTemp, "gone").unwrap().key, "cpu:tctl-tdie");
        assert_eq!(resolve(&all, Metric::CpuUsage, "").unwrap().key, "cpu:load:total");
        assert!(resolve(&all, Metric::GpuTemp, "").is_none());
    }
}
