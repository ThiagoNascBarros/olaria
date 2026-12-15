//! Programas em uma janela do terminal do sistema, fora da Olaria.
//!
//! Muitos terminais entregam o pedido a um processo que já está aberto, então o que a Olaria
//! inicia não é quem roda o programa. Um pequeno roteiro dentro da janela conta o que acontece
//! por arquivos em uma pasta temporária.

use std::{
    collections::HashMap,
    env,
    ffi::OsStr,
    fs, io,
    os::unix::ffi::OsStrExt as _,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use rustix::process::{Pid, Signal, getpgid, getpgrp, kill_process_group};
use tempfile::TempDir;

/// Roda de um arquivo, depois de um `set --` com a pasta das mensagens, o título, a pasta do programa
/// e o comando. Sem comando, a janela só fica à disposição do depurador.
///
/// Nada disso vai como argumento do terminal: o Ptyxis, por exemplo, troca `$$` por `$` neles.
const SCRIPT: &str = r#"
dir=$1; title=$2; folder=$3; shift 3
printf '\033]0;%s\007' "$title"
cd "$folder" || {
    echo 1 > "$dir/exit"
    printf 'Pressione Enter para fechar esta janela.'
    read -r _
    exit 1
}
printf '%s\n%s\n' "$$" "$(tty)" > "$dir/new" && mv "$dir/new" "$dir/started" || exit 0
if [ $# -gt 0 ]; then
    # Ctrl+C encerra o programa, mas não esta janela.
    trap : INT
    "$@"
    code=$?
    echo "$code" > "$dir/exit"
    message="O programa terminou com o código $code."
else
    while [ -d "$dir" ] && [ ! -e "$dir/ended" ]; do sleep 0.2; done
    message=$(cat "$dir/ended" 2>/dev/null) || exit 0
    rm -f "$dir/ended" "$dir/started" "$dir/run"
    rmdir "$dir" 2>/dev/null
fi
printf '\n\033[2m%s\nPressione Enter para fechar esta janela.\033[0m' "$message"
read -r _
"#;

/// Como cada terminal recebe um comando, na ordem de preferência. O primeiro respeita o terminal
/// escolhido nas configurações do sistema.
const KNOWN: [(&str, &[&str]); 8] = [
    ("xdg-terminal-exec", &[]),
    ("ptyxis", &["--"]),
    ("gnome-terminal", &["--"]),
    ("kgx", &["--"]),
    ("konsole", &["-e"]),
    ("xfce4-terminal", &["-x"]),
    ("x-terminal-emulator", &["-e"]),
    ("xterm", &["-e"]),
];

#[derive(Debug, Clone)]
pub struct SystemTerminal {
    program: PathBuf,
    arguments: Vec<String>,
}

impl SystemTerminal {
    pub fn new(program: impl Into<PathBuf>, arguments: &[&str]) -> Self {
        let arguments = arguments.iter().map(|argument| (*argument).to_owned()).collect();
        Self { program: program.into(), arguments }
    }

    /// Procura o terminal do sistema. `None` se nenhum conhecido está instalado.
    pub fn find() -> Option<Self> {
        let path = env::var_os("PATH")?;
        KNOWN.iter().find_map(|(name, arguments)| {
            let mut candidates = env::split_paths(&path).map(|dir| dir.join(name));
            Some(Self::new(candidates.find(|program| program.is_file())?, arguments))
        })
    }

    /// Abre uma janela. Sem `command`, ela espera pelo depurador.
    pub fn open(
        &self,
        title: &str,
        folder: &Path,
        command: Option<&(String, Vec<String>)>,
        environment: &HashMap<String, String>,
    ) -> io::Result<ExternalProgram> {
        let dir = tempfile::Builder::new().prefix("olaria-").tempdir()?;
        let mut script = b"set --".to_vec();
        let mut argument = |value: &OsStr| {
            script.extend(b" '");
            for byte in value.as_bytes() {
                match byte {
                    b'\'' => script.extend(br"'\''"),
                    byte => script.push(*byte),
                }
            }
            script.push(b'\'');
        };
        argument(dir.path().as_os_str());
        argument(title.as_ref());
        argument(folder.as_os_str());
        if let Some((program, arguments)) = command {
            // O processo que já está aberto não receberia as variáveis de outro jeito.
            argument("env".as_ref());
            for (name, value) in environment {
                argument(format!("{name}={value}").as_ref());
            }
            argument(program.as_ref());
            arguments.iter().for_each(|value| argument(value.as_ref()));
        }
        script.extend(SCRIPT.as_bytes());
        let file = dir.path().join("run");
        fs::write(&file, script)?;
        let mut terminal = Command::new(&self.program);
        terminal.args(&self.arguments).arg("/bin/sh").arg(file);
        let null = || Stdio::null();
        let mut child = terminal.stdin(null()).stdout(null()).stderr(null()).spawn()?;
        // Alguns terminais terminam logo e outros só com a janela; alguém precisa recolhê-los.
        std::thread::spawn(move || child.wait());
        Ok(ExternalProgram { dir: Some(dir), process: None })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExternalState {
    Starting,
    /// Com o terminal da janela, como `/dev/pts/3`.
    Running(PathBuf),
    Exited(i32),
    /// A janela foi fechada.
    Closed,
}

/// Um programa em outra janela. Descartar o encerra, se ele ainda estiver rodando.
#[derive(Debug)]
pub struct ExternalProgram {
    dir: Option<TempDir>,
    process: Option<Pid>,
}

impl ExternalProgram {
    /// Situação atual. Consulte de tempos em tempos.
    pub fn poll(&mut self) -> ExternalState {
        let Some(dir) = self.dir.as_ref().map(TempDir::path) else { return ExternalState::Closed };
        if let Ok(code) = fs::read_to_string(dir.join("exit"))
            && let Ok(code) = code.trim().parse()
        {
            self.process = None;
            return ExternalState::Exited(code);
        }
        let Ok(started) = fs::read_to_string(dir.join("started")) else {
            return ExternalState::Starting;
        };
        let mut lines = started.lines();
        let process = lines.next().and_then(|id| id.parse().ok()).and_then(Pid::from_raw);
        let Some(process) = process else { return ExternalState::Starting };
        if !Path::new("/proc").join(process.as_raw_nonzero().to_string()).exists() {
            self.process = None;
            return ExternalState::Closed;
        }
        self.process = Some(process);
        ExternalState::Running(lines.next().unwrap_or_default().into())
    }

    /// Termina a espera pelo depurador, com uma mensagem na janela.
    pub fn finish(mut self, message: &str) -> io::Result<()> {
        // Uma janela já fechada não leria a mensagem nem apagaria a pasta.
        let is_open = matches!(self.poll(), ExternalState::Running(_));
        self.process = None;
        if let Some(dir) = self.dir.take().filter(|_| is_open) {
            // Quem apaga a pasta é o roteiro, depois de ler a mensagem.
            let dir = dir.keep();
            fs::write(dir.join("new"), message)?;
            fs::rename(dir.join("new"), dir.join("ended"))?;
        }
        Ok(())
    }
}

impl Drop for ExternalProgram {
    fn drop(&mut self) {
        self.poll();
        // O grupo inclui o roteiro e tudo que o programa abriu. Nunca o da própria Olaria.
        if let Some(group) = self.process.and_then(|process| getpgid(Some(process)).ok())
            && group != getpgrp()
        {
            kill_process_group(group, Signal::TERM).ok();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{thread::sleep, time::Duration};

    use super::*;

    /// Um terminal sem janela: roda o comando em um pseudoterminal e guarda o que apareceu.
    fn fake(dir: &Path) -> SystemTerminal {
        let script = dir.join("terminal.sh");
        // Como o Ptyxis, troca `$$` por `$` no que recebe.
        let text = r#"sleep 15 | script -qfec "$(echo "$*" | sed 's/[$][$]/$/g')" "$(dirname "$0")/tela" >/dev/null"#;
        fs::write(&script, text).unwrap();
        SystemTerminal::new("/bin/sh", &[script.to_str().unwrap()])
    }

    fn wait(program: &mut ExternalProgram, done: impl Fn(&ExternalState) -> bool) -> ExternalState {
        for _ in 0..200 {
            let state = program.poll();
            if done(&state) {
                return state;
            }
            sleep(Duration::from_millis(50));
        }
        panic!("parado em {:?}", program.poll());
    }

    #[test]
    fn program_runs_with_its_folder_variables_and_code() {
        let dir = tempfile::tempdir().unwrap();
        let shell = "echo \"$NOME em $(pwd) $1\"; exit 3";
        let command =
            ("sh".to_owned(), vec!["-c".into(), shell.into(), "x".into(), "a 'b' $$".into()]);
        let variables = HashMap::from([("NOME".to_owned(), "Ana Lu".to_owned())]);
        let terminal = fake(dir.path());
        let mut program =
            terminal.open("Loja", Path::new("/usr"), Some(&command), &variables).unwrap();
        let state = wait(&mut program, |state| matches!(state, ExternalState::Exited(_)));
        assert_eq!(state, ExternalState::Exited(3));
        sleep(Duration::from_millis(300));
        let screen = fs::read_to_string(dir.path().join("tela")).unwrap();
        assert!(screen.contains("Ana Lu em /usr a 'b' $$"), "{screen}");
        assert!(screen.contains("código 3"), "{screen}");
    }

    #[test]
    fn dropping_stops_the_program() {
        let dir = tempfile::tempdir().unwrap();
        let command = ("sleep".to_owned(), vec!["300".into()]);
        let terminal = fake(dir.path());
        let mut program =
            terminal.open("Loja", Path::new("/"), Some(&command), &HashMap::new()).unwrap();
        wait(&mut program, |state| matches!(state, ExternalState::Running(_)));
        let process =
            Path::new("/proc").join(program.process.unwrap().as_raw_nonzero().to_string());
        assert!(process.exists());
        drop(program);
        for _ in 0..60 {
            if !process.exists() {
                return;
            }
            sleep(Duration::from_millis(50));
        }
        panic!("o programa continuou rodando");
    }

    #[test]
    fn waiting_window_shows_the_final_message() {
        let dir = tempfile::tempdir().unwrap();
        let terminal = fake(dir.path());
        let mut program = terminal.open("Loja", Path::new("/"), None, &HashMap::new()).unwrap();
        let state = wait(&mut program, |state| matches!(state, ExternalState::Running(_)));
        assert!(matches!(state, ExternalState::Running(device) if device.starts_with("/dev/pts")));
        program.finish("Encerrado com código 0.").unwrap();
        for _ in 0..60 {
            let screen = fs::read_to_string(dir.path().join("tela")).unwrap_or_default();
            if screen.contains("Encerrado com código 0.") {
                return;
            }
            sleep(Duration::from_millis(50));
        }
        panic!("a mensagem não apareceu");
    }
}
