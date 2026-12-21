//! Processes that can be interrupted along with everything they spawned.

use std::{
    process::Command,
    sync::{Arc, Mutex, PoisonError},
};

use rustix::process::{Pid, Signal, kill_process_group};

/// Interrupts a running process. Clones control the same one.
#[derive(Debug, Clone, Default)]
pub struct Cancel(Arc<Mutex<State>>);

#[derive(Debug, Default)]
enum State {
    #[default]
    Idle,
    Running(Pid),
    Cancelled,
}

impl Cancel {
    /// Ends the process. If it has not started yet, it never starts.
    pub fn cancel(&self) {
        let mut state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let State::Running(group) = *state {
            // `dotnet build` spawns other processes; the signal goes to the whole group.
            kill_process_group(group, Signal::TERM).ok();
        }
        *state = State::Cancelled;
    }

    pub fn is_cancelled(&self) -> bool {
        matches!(*self.0.lock().unwrap_or_else(PoisonError::into_inner), State::Cancelled)
    }

    /// Prepares `command` to lead its own group, which is what `cancel` ends.
    pub(crate) fn isolate(command: &mut Command) {
        use std::os::unix::process::CommandExt as _;
        command.process_group(0);
    }

    /// Records the started process. `false` if the cancellation arrived first.
    pub(crate) fn started(&self, id: u32) -> bool {
        let mut state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(group) = i32::try_from(id).ok().and_then(Pid::from_raw) else { return true };
        if matches!(*state, State::Cancelled) {
            kill_process_group(group, Signal::TERM).ok();
            return false;
        }
        *state = State::Running(group);
        true
    }

    /// After the process ends, its number may belong to another program.
    pub(crate) fn finished(&self) {
        let mut state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if matches!(*state, State::Running(_)) {
            *state = State::Idle;
        }
    }
}
