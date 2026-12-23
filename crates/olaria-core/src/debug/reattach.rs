//! "Reanexar ao Processo": the program attached before, now with another ID.

use crate::support::processes::Process;

/// The last process the debugger was attached to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attached {
    pub name: String,
    arguments: Vec<String>,
}

impl From<&Process> for Attached {
    fn from(process: &Process) -> Self {
        let name = process.assembly.as_ref().unwrap_or(&process.name).clone();
        Self { name, arguments: process.arguments.clone() }
    }
}

impl Attached {
    /// The same program: with the same command line, or else with the same name. Among equals, the
    /// newest one.
    pub fn find<'a>(&self, processes: &'a [Process]) -> Option<&'a Process> {
        let same_name = processes
            .iter()
            .filter(|process| process.is_mine && process.assembly.as_ref() == Some(&self.name));
        same_name.max_by_key(|process| (process.arguments == self.arguments, process.id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn process(id: i32, assembly: &str, argument: &str) -> Process {
        Process {
            id,
            name: "dotnet".into(),
            assembly: Some(assembly.into()),
            is_mine: true,
            arguments: vec!["dotnet".into(), argument.into()],
            ..Process::default()
        }
    }

    #[test]
    fn prefers_the_same_command_line_then_the_newest() {
        let last = Attached::from(&process(1, "Api", "--port=1"));
        let running = [
            process(5, "Api", "--port=1"),
            process(7, "Api", "--port=2"),
            process(9, "Worker", "--port=1"),
        ];
        assert_eq!(last.find(&running).map(|found| found.id), Some(5));
        assert_eq!(last.find(&running[1..]).map(|found| found.id), Some(7));
        assert_eq!(last.find(&running[2..]), None);
    }
}
