//! Memory and CPU of a process, read from `/proc` without any tool.

use std::{
    path::{Path, PathBuf},
    time::Instant,
};

use rustix::param::{clock_ticks_per_second, page_size};

/// What the process was using at some moment.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Sample {
    /// Resident memory, in bytes.
    pub memory: u64,
    /// Percentage of all the processors, since the previous sample.
    pub cpu: f64,
}

pub struct Sampler {
    folder: PathBuf,
    ticks_per_second: f64,
    processors: f64,
    /// The CPU time so far and when it was read.
    last: Option<(u64, Instant)>,
}

impl Sampler {
    pub fn new(process: i64) -> Self {
        Self::in_folder(Path::new("/proc"), process)
    }

    fn in_folder(proc: &Path, process: i64) -> Self {
        let processors = std::thread::available_parallelism().map_or(1, usize::from);
        Self {
            folder: proc.join(process.to_string()),
            ticks_per_second: clock_ticks_per_second() as f64,
            processors: processors as f64,
            last: None,
        }
    }

    /// `None` when the process is gone.
    pub fn sample(&mut self) -> Option<Sample> {
        self.sample_at(Instant::now())
    }

    fn sample_at(&mut self, now: Instant) -> Option<Sample> {
        let stat = std::fs::read_to_string(self.folder.join("stat")).ok()?;
        let ticks = cpu_ticks(&stat)?;
        let pages = std::fs::read_to_string(self.folder.join("statm")).ok()?;
        let pages: u64 = pages.split_whitespace().nth(1)?.parse().ok()?;
        let cpu = match self.last.replace((ticks, now)) {
            Some((before, then)) if now > then => {
                let used = ticks.saturating_sub(before) as f64 / self.ticks_per_second;
                100. * used / now.duration_since(then).as_secs_f64() / self.processors
            }
            _ => 0.,
        };
        Some(Sample { memory: pages * page_size() as u64, cpu: cpu.min(100.) })
    }
}

/// Time in the program and in the system. The name of the process may have spaces and `)`.
fn cpu_ticks(stat: &str) -> Option<u64> {
    let (_, fields) = stat.rsplit_once(')')?;
    let mut fields = fields.split_whitespace();
    let user: u64 = fields.nth(11)?.parse().ok()?;
    let system: u64 = fields.next()?.parse().ok()?;
    // A process that ended and nobody waited for uses nothing.
    (!stat.contains(") Z ")).then_some(user + system)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn measures_between_two_samples() {
        let proc = tempfile::tempdir().unwrap();
        let folder = proc.path().join("7");
        std::fs::create_dir(&folder).unwrap();
        let write = |ticks: u64, pages: u64| {
            let stat = format!("7 (a) b) S 1 7 7 0 -1 4 1 0 0 0 {ticks} 0 0 0 20 0 9 0 1 1 1");
            std::fs::write(folder.join("stat"), stat).unwrap();
            std::fs::write(folder.join("statm"), format!("900 {pages} 1 1 0 1 0")).unwrap();
        };
        let mut sampler = Sampler::in_folder(proc.path(), 7);
        (sampler.ticks_per_second, sampler.processors) = (100., 4.);
        write(100, 10);
        let start = Instant::now();
        let first = sampler.sample_at(start).unwrap();
        assert_eq!(first, Sample { memory: 10 * page_size() as u64, cpu: 0. });
        write(200, 20);
        let second = sampler.sample_at(start + Duration::from_millis(500)).unwrap();
        // Two whole processors out of four.
        assert_eq!((second.memory, second.cpu), (20 * page_size() as u64, 50.));
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(sampler.sample(), None);
    }

    #[test]
    fn this_process_uses_memory() {
        let sample = Sampler::new(std::process::id().into()).sample().unwrap();
        assert!(sample.memory > 1024 * 1024);
    }
}
