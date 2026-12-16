//! Processos que podem ser interrompidos junto com tudo que eles abriram.

use std::{
    process::Command,
    sync::{Arc, Mutex, PoisonError},
};

use rustix::process::{Pid, Signal, kill_process_group};

/// Interrompe um processo em andamento. Os clones controlam o mesmo.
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
    /// Encerra o processo. Se ele ainda não começou, não chega a começar.
    pub fn cancel(&self) {
        let mut state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let State::Running(group) = *state {
            // O `dotnet build` abre outros processos; o sinal vai para o grupo inteiro.
            kill_process_group(group, Signal::TERM).ok();
        }
        *state = State::Cancelled;
    }

    pub fn is_cancelled(&self) -> bool {
        matches!(*self.0.lock().unwrap_or_else(PoisonError::into_inner), State::Cancelled)
    }

    /// Prepara `command` para ser líder de um grupo próprio, que é o que `cancel` encerra.
    pub(crate) fn isolate(command: &mut Command) {
        use std::os::unix::process::CommandExt as _;
        command.process_group(0);
    }

    /// Registra o processo iniciado. `false` se o cancelamento chegou antes.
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

    /// Depois que o processo termina, o número dele pode ser de outro programa.
    pub(crate) fn finished(&self) {
        let mut state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if matches!(*state, State::Running(_)) {
            *state = State::Idle;
        }
    }
}
