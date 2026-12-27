//! The lines Visual Studio writes at the end of a build, in Portuguese.

use std::time::Duration;

use super::commands::BuildKind;

/// How a build of one or more targets went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BuildSummary {
    pub kind: BuildKind,
    pub succeeded: usize,
    pub failed: usize,
    /// Targets not started because the build was cancelled.
    pub skipped: usize,
    pub elapsed: Duration,
}

impl BuildSummary {
    fn name(&self) -> &'static str {
        match self.kind {
            BuildKind::Build => "Compilação",
            BuildKind::Rebuild => "Recompilação",
            BuildKind::Clean => "Limpeza",
        }
    }

    /// `========== Compilação: 2 com êxito, 0 com falha, 0 ignorado ==========`.
    pub fn counts_line(&self) -> String {
        format!(
            "========== {}: {} com êxito, {} com falha, {} ignorado ==========",
            self.name(),
            self.succeeded,
            self.failed,
            self.skipped
        )
    }

    /// `========== Compilação concluída às 14:32 e levou 2,3 segundos ==========`, with the time of
    /// day already formatted.
    pub fn time_line(&self, finished_at: &str) -> String {
        let seconds = self.elapsed.as_secs_f64();
        let seconds = format!("{seconds:.1}").replace('.', ",");
        let unit = if seconds == "1,0" { "segundo" } else { "segundos" };
        format!(
            "========== {} concluída às {finished_at} e levou {seconds} {unit} ==========",
            self.name()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_the_lines_of_visual_studio() {
        let summary = BuildSummary {
            kind: BuildKind::Build,
            succeeded: 2,
            failed: 1,
            skipped: 0,
            elapsed: Duration::from_millis(2_345),
        };
        assert_eq!(
            summary.counts_line(),
            "========== Compilação: 2 com êxito, 1 com falha, 0 ignorado =========="
        );
        assert_eq!(
            summary.time_line("14:32"),
            "========== Compilação concluída às 14:32 e levou 2,3 segundos =========="
        );
        let clean =
            BuildSummary { kind: BuildKind::Clean, elapsed: Duration::from_secs(1), ..summary };
        assert!(
            clean.time_line("09:05").contains("Limpeza concluída às 09:05 e levou 1,0 segundo ")
        );
        let rebuild = BuildSummary { kind: BuildKind::Rebuild, ..summary };
        assert!(rebuild.counts_line().starts_with("========== Recompilação: 2 com êxito"));
    }
}
