//! The speed of `njavac` in lines per second.

use std::path::Path;

use super::Config;
use super::fixture::Fixture;
use super::measurement::{self, SourceSize};
use super::model::summary;
use super::report::metadata;

/// Compile all fixtures together and print the speed with files and in memory. Fail if the fastest
/// run in memory misses the minimum.
pub(super) fn run(config: &Config, fixtures: &[Fixture], out_dir: &Path) -> Result<(), String> {
    let loaded = measurement::load_fixtures(fixtures, &config.library)?;
    let size = SourceSize::of(&loaded);
    let times = measurement::corpus_times(config, &loaded, out_dir)?;

    println!("{} files, {} lines", size.files, size.physical_lines);
    println!("power: {}", metadata("NJAVAC_BENCH_POWER_MODE"));
    println!("median and range of {} runs", times.with_files.len());
    let lines = size.physical_lines as f64;
    print_speed("with files", lines, &times.with_files)?;
    let fastest = print_speed("in memory", lines, &times.in_memory)?;
    if let Some(minimum) = config.minimum_speed {
        println!("{}", verdict(fastest, minimum as f64)?);
    }
    Ok(())
}

/// The speed in thousands of lines per second.
fn speed(lines: f64, wall_ns: f64) -> f64 {
    lines / wall_ns * 1_000_000.0
}

/// Print the speeds for the times in nanoseconds and return the highest.
fn print_speed(name: &str, lines: f64, times_ns: &[u64]) -> Result<f64, String> {
    let times: Vec<f64> = times_ns.iter().map(|&it| it as f64).collect();
    let slowest = times.iter().copied().fold(0.0, f64::max);
    let summary = summary(times)?;
    let fastest = speed(lines, summary.min);
    println!(
        "{name:<11}{:>8.1} ms {:>7.1} kLOC/s  ({:.1} to {fastest:.1})",
        summary.median / 1_000_000.0,
        speed(lines, summary.median),
        speed(lines, slowest),
    );
    Ok(fastest)
}

/// How the fastest run in memory compares with the minimum. A miss is an error.
fn verdict(fastest: f64, minimum: f64) -> Result<String, String> {
    let difference = (fastest / minimum - 1.0) * 100.0;
    let rule = format!("minimum {minimum} kLOC/s for the fastest in memory");
    if difference < 0.0 {
        // A speed below the minimum never seems equal to it.
        Err(format!("{rule}: missed by {:.1} %", (-difference).max(0.1)))
    } else {
        Ok(format!("{rule}: met, {difference:.1} % above"))
    }
}

#[cfg(test)]
mod tests {
    use super::{print_speed, verdict};

    #[test]
    fn the_fastest_run_is_compared_with_the_minimum() {
        // The fastest of three runs has 25,000 lines in 100 ms.
        let times = [200_000_000, 100_000_000, 400_000_000];
        let fastest = print_speed("in memory", 25_000.0, &times).unwrap();
        assert_eq!(fastest, 250.0);
        assert_eq!(
            verdict(fastest, 250.0),
            Ok("minimum 250 kLOC/s for the fastest in memory: met, 0.0 % above".to_string())
        );
        assert_eq!(
            verdict(249.99, 250.0),
            Err("minimum 250 kLOC/s for the fastest in memory: missed by 0.1 %".to_string())
        );
        assert_eq!(
            verdict(240.0, 250.0),
            Err("minimum 250 kLOC/s for the fastest in memory: missed by 4.0 %".to_string())
        );
    }
}
