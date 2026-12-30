//! The speed of `njavac` in lines per second.

use std::path::Path;

use super::Config;
use super::fixture::Fixture;
use super::measurement::{self, SourceSize};
use super::model::summary;
use super::report::metadata;

/// The power mode in which the minimum counts.
const FULL_POWER: &str = "AC power, low power mode off";

/// Compile all fixtures together and print the speed with files and in memory.
pub(super) fn run(config: &Config, fixtures: &[Fixture], out_dir: &Path) -> Result<(), String> {
    let loaded = measurement::load_fixtures(fixtures, &config.library)?;
    let size = SourceSize::of(&loaded);
    let times = measurement::corpus_times(config, &loaded, out_dir)?;
    let power = metadata("NJAVAC_BENCH_POWER_MODE");

    println!("{} files, {} lines", size.files, size.physical_lines);
    println!("power: {power}");
    println!("median and range of {} runs", times.with_files.len());
    let lines = size.physical_lines as f64;
    let found = print_speed("with files", lines, &times.with_files)?;
    print_speed("in memory", lines, &times.in_memory)?;
    if let Some(minimum) = config.minimum_speed {
        println!("{}", verdict(found, minimum as f64, &power));
    }
    Ok(())
}

/// The speed in thousands of lines per second.
fn speed(lines: f64, wall_ns: f64) -> f64 {
    lines / wall_ns * 1_000_000.0
}

/// Print the speeds for the times in nanoseconds and return that of the median.
fn print_speed(name: &str, lines: f64, times_ns: &[u64]) -> Result<f64, String> {
    let times: Vec<f64> = times_ns.iter().map(|&it| it as f64).collect();
    let slowest = times.iter().copied().fold(0.0, f64::max);
    let summary = summary(times)?;
    let found = speed(lines, summary.median);
    println!(
        "{name:<11}{:>8.1} ms {found:>7.1} kLOC/s  ({:.1} to {:.1})",
        summary.median / 1_000_000.0,
        speed(lines, slowest),
        speed(lines, summary.min),
    );
    Ok(found)
}

/// How the speed with files compares with the minimum.
fn verdict(found: f64, minimum: f64, power: &str) -> String {
    let difference = (found / minimum - 1.0) * 100.0;
    let result = if power != FULL_POWER {
        format!("not judged, which needs {FULL_POWER}")
    } else if difference < 0.0 {
        // A speed below the minimum never seems equal to it.
        format!("missed by {:.1} %", (-difference).max(0.1))
    } else {
        format!("met, {difference:.1} % above")
    };
    format!("minimum {minimum} kLOC/s: {result}")
}

#[cfg(test)]
mod tests {
    use super::{FULL_POWER, speed, verdict};

    #[test]
    fn the_minimum_is_met_by_an_equal_speed_and_judged_only_at_full_power() {
        // 25,000 lines in 100 ms.
        let found = speed(25_000.0, 100_000_000.0);
        assert_eq!(found, 250.0);
        assert_eq!(
            verdict(found, 250.0, FULL_POWER),
            "minimum 250 kLOC/s: met, 0.0 % above"
        );
        assert_eq!(
            verdict(249.99, 250.0, FULL_POWER),
            "minimum 250 kLOC/s: missed by 0.1 %"
        );
        assert_eq!(
            verdict(240.0, 250.0, FULL_POWER),
            "minimum 250 kLOC/s: missed by 4.0 %"
        );
        for power in [
            "AC power, low power mode on",
            "battery power, low power mode off",
            "unknown",
        ] {
            assert!(
                verdict(300.0, 250.0, power).contains("not judged"),
                "{power}"
            );
        }
    }
}
