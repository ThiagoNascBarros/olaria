//! Operations with a Git server (OLARIA-061): one at a time, with their progress and questions in
//! [`ConnectionView`].

use std::{path::PathBuf, thread, time::Duration};

use gpui_kit::{AppContext as _, Context, Entity, PathPromptOptions, Task, Window};
use olaria_core::{
    dotnet::solution::solutions_in,
    vcs::git::{
        Askpass, Cancel, GitError, Network, Progress, Question, Reply, Repository, Request,
        forget_credential, keeps_credentials,
    },
};

use super::{Open, Screen, Workspace, notify_error};
use crate::views::{
    clone::{CloneEvent, CloneView},
    connection::{Answer, ConnectionEvent, ConnectionView},
    editor::EditorView,
};

/// How often the progress is drawn.
const FRAME: Duration = Duration::from_millis(50);

enum Message {
    Progress(Progress),
    Question(Request),
}

/// A user and password typed during an operation, which may need them again.
struct Typed {
    url: String,
    answer: Answer,
}

pub(super) struct Connection {
    pub view: Entity<ConnectionView>,
    /// What Git runs to ask: Olaria itself.
    program: Option<PathBuf>,
    /// Of the operation in progress.
    cancel: Option<Cancel>,
    listening: Option<Task<()>>,
    waiting: Option<(Question, Reply)>,
    typed: Option<Typed>,
    cloning: Option<Task<()>>,
}

impl Connection {
    pub fn new(view: Entity<ConnectionView>) -> Self {
        Self {
            view,
            program: std::env::current_exe().ok(),
            cancel: None,
            listening: None,
            waiting: None,
            typed: None,
            cloning: None,
        }
    }
}

impl Workspace {
    /// Replaces the program that Git runs to ask, for the tests.
    pub fn set_askpass(&mut self, program: PathBuf) {
        self.connection.program = Some(program);
    }

    pub fn connection(&self) -> &Entity<ConnectionView> {
        &self.connection.view
    }

    /// Shows the operation as in progress. `None` if there is another.
    fn connect(
        &mut self,
        title: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Network> {
        if self.connection.cancel.is_some() {
            let message = "Outra operação com o servidor ainda está em andamento.";
            notify_error(message.to_owned(), window, cx);
            return None;
        }
        let (sender, messages) = async_channel::unbounded();
        let questions = sender.clone();
        let askpass = self.connection.program.clone().and_then(|program| {
            let ask = move |request| {
                questions.try_send(Message::Question(request)).ok();
            };
            Askpass::start(program, ask).ok()
        });
        let cancel = Cancel::default();
        self.connection.cancel = Some(cancel.clone());
        self.connection.view.update(cx, |view, cx| view.start(title, cx));
        self.connection.listening = Some(cx.spawn_in(window, async move |this, cx| {
            while let Ok(mut message) = messages.recv().await {
                // Only the newest progress matters.
                while let Message::Progress(_) = message
                    && let Ok(newer) = messages.try_recv()
                {
                    message = newer;
                }
                let is_progress = matches!(message, Message::Progress(_));
                let handled = this.update_in(cx, |this, window, cx| match message {
                    Message::Progress(progress) => {
                        this.connection.view.update(cx, |view, cx| view.set_progress(progress, cx));
                    }
                    Message::Question(request) => this.on_question(request, window, cx),
                });
                if handled.is_err() {
                    return;
                }
                if is_progress {
                    cx.background_executor().timer(FRAME).await;
                }
            }
        }));
        let on_progress = Box::new(move |progress| {
            sender.try_send(Message::Progress(progress)).ok();
        });
        Some(Network { cancel, askpass, on_progress })
    }

    /// The operation ended, or nobody waits for it any more.
    pub(super) fn disconnect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(cancel) = self.connection.cancel.take() else { return };
        // Does nothing to one that ended.
        cancel.cancel();
        self.connection.listening = None;
        self.connection.waiting = None;
        self.connection.view.update(cx, |view, cx| view.finish(window, cx));
        let Some(Typed { url, answer }) = self.connection.typed.take() else { return };
        if !answer.remember {
            // Git hands every password that worked to its helper, without asking.
            let folder = self.git_folder(cx);
            // Failing means it was not kept in the first place.
            cx.background_spawn(async move {
                forget_credential(&folder, &url, &answer.username, &answer.secret).ok();
            })
            .detach();
        }
    }

    /// Whose configuration says where the passwords are kept.
    fn git_folder(&self, cx: &Context<Self>) -> PathBuf {
        let folder = self.editor().map(|editor| editor.read(cx).solution().root.clone());
        folder.unwrap_or_else(|| self.dirs.home.clone())
    }

    fn on_question(&mut self, request: Request, window: &mut Window, cx: &mut Context<Self>) {
        let Request { question, reply } = request;
        // The user and the password are typed together, and an operation may connect twice.
        if let Some(Typed { url: known, answer }) = &self.connection.typed {
            match &question {
                Question::Username { url } if url == known => return reply.send(&answer.username),
                Question::Password { url, username }
                    if url == known
                        && username.as_ref().is_none_or(|it| *it == answer.username) =>
                {
                    return reply.send(&answer.secret);
                }
                _ => {}
            }
        }
        let url = match &question {
            Question::Username { url } | Question::Password { url, .. } => url.clone(),
            _ => String::new(),
        };
        let folder = self.git_folder(cx);
        self.connection.waiting = Some((question.clone(), reply));
        let reading = cx.background_spawn(async move {
            url.starts_with("http") && keeps_credentials(&folder, &url)
        });
        cx.spawn_in(window, async move |this, cx| {
            let can_remember = reading.await;
            this.update_in(cx, |this, window, cx| {
                if this.connection.waiting.as_ref().is_some_and(|(it, _)| *it == question) {
                    this.connection
                        .view
                        .update(cx, |view, cx| view.ask(question, can_remember, window, cx));
                }
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn on_connection_event(
        &mut self,
        _: &Entity<ConnectionView>,
        event: &ConnectionEvent,
        _: &mut Window,
        _: &mut Context<Self>,
    ) {
        match event {
            ConnectionEvent::Cancel => {
                self.connection.waiting = None;
                if let Some(cancel) = &self.connection.cancel {
                    cancel.cancel();
                }
            }
            ConnectionEvent::Trust => {
                if let Some((_, reply)) = self.connection.waiting.take() {
                    reply.send("yes");
                }
            }
            ConnectionEvent::Answer(answer) => {
                let Some((question, reply)) = self.connection.waiting.take() else { return };
                let first = match &question {
                    Question::Username { .. } => &answer.username,
                    _ => &answer.secret,
                };
                reply.send(first);
                if let Question::Username { url } | Question::Password { url, .. } = question
                    && url.starts_with("http")
                {
                    self.connection.typed = Some(Typed { url, answer: answer.clone() });
                }
            }
        }
    }

    /// [`Workspace::run_git`] for what talks to the server.
    pub(super) fn run_git_online(
        &mut self,
        busy: &'static str,
        save: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
        operation: impl FnOnce(&Repository, &Network) -> Result<(), GitError> + Send + 'static,
    ) {
        if self.is_git_running() {
            return;
        }
        let Some(repository) = self.git_repository().cloned() else { return };
        let Some(network) = self.connect(busy, window, cx) else { return };
        let operation = on_thread(move || operation(&repository, &network));
        self.run_git_task(busy, save, window, cx, Box::pin(operation));
    }

    pub(super) fn fetch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let prune = self.settings.git.prune;
        self.run_git_online("Buscando...", false, window, cx, move |git, network| {
            git.fetch(network, prune)
        });
    }

    pub(super) fn pull(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let options = self.settings.git;
        self.run_git_online("Recebendo...", true, window, cx, move |git, network| {
            git.pull(network, options.rebase_on_pull, options.prune)
        });
    }

    pub(super) fn push(
        &mut self,
        editor: &Entity<EditorView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let has_upstream = has_upstream(editor, cx);
        self.git.sends = !self.is_git_running();
        self.run_git_online("Enviando...", false, window, cx, move |git, network| {
            git.push(network, has_upstream)
        });
    }

    /// Receives and then sends.
    pub(super) fn sync(
        &mut self,
        editor: &Entity<EditorView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let has_upstream = has_upstream(editor, cx);
        let options = self.settings.git;
        self.git.sends = !self.is_git_running();
        self.run_git_online("Sincronizando...", true, window, cx, move |git, network| {
            if has_upstream {
                git.pull(network, options.rebase_on_pull, options.prune)?;
            }
            git.push(network, has_upstream)
        });
    }

    /// "Clonar um repositório", in the start screen.
    pub(super) fn show_clone(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.clone_view.is_none() {
            let (home, connection) = (self.dirs.home.clone(), self.connection.view.clone());
            let view = cx.new(|cx| CloneView::new(home, connection, window, cx));
            let subscription = cx.subscribe_in(&view, window, Self::on_clone_event);
            self.start.update(cx, |start, cx| start.set_clone(Some(view.clone()), cx));
            self.clone_view =
                Some(Open { view, _subscription: subscription, session_observer: None });
        }
        self.show(Screen::Start, window, cx);
    }

    pub(super) fn leave_clone(&mut self, cx: &mut Context<Self>) {
        self.clone_view = None;
        self.start.update(cx, |start, cx| start.set_clone(None, cx));
    }

    fn on_clone_event(
        &mut self,
        view: &Entity<CloneView>,
        event: &CloneEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            CloneEvent::Back => {
                self.leave_clone(cx);
                let screen = if self.editor.is_some() { Screen::Editor } else { Screen::Start };
                self.show(screen, window, cx);
            }
            CloneEvent::Browse => self.pick_clone_folder(view, window, cx),
            CloneEvent::Open(path) => {
                self.leave_clone(cx);
                self.open_solution(path.clone(), window, cx);
            }
            CloneEvent::Clone { address, folder } => {
                self.clone_repository(view.clone(), address.clone(), folder.clone(), window, cx);
            }
        }
    }

    fn pick_clone_folder(
        &mut self,
        view: &Entity<CloneView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Escolher".into()),
        });
        let view = view.downgrade();
        cx.spawn_in(window, async move |_, cx| {
            let picked = paths.await;
            cx.update(|window, cx| match picked {
                Ok(Ok(Some(paths))) => {
                    if let Some(path) = paths.first() {
                        view.update(cx, |view, cx| view.set_parent(path, window, cx)).ok();
                    }
                }
                Ok(Err(error)) => notify_error(format!("{error:#}"), window, cx),
                Ok(Ok(None)) | Err(_) => {}
            })
            .ok();
        })
        .detach();
    }

    fn clone_repository(
        &mut self,
        view: Entity<CloneView>,
        address: String,
        folder: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(network) = self.connect("Clonando...", window, cx) else { return };
        view.update(cx, |view, cx| view.start(cx));
        let target = folder.clone();
        let cloning = on_thread(move || {
            network.clone_repository(&address, &target)?;
            Ok(solutions_in(&target))
        });
        self.connection.cloning = Some(cx.spawn_in(window, async move |this, cx| {
            let result = cloning.await;
            this.update_in(cx, |this, window, cx| {
                this.disconnect(window, cx);
                match result {
                    Ok(solutions) if solutions.len() > 1 => {
                        view.update(cx, |view, cx| view.choose(folder, solutions, cx));
                    }
                    Ok(solutions) => {
                        this.leave_clone(cx);
                        let path = solutions.into_iter().next().unwrap_or(folder);
                        this.open_solution(path, window, cx);
                    }
                    Err(GitError::Cancelled) => view.update(cx, |view, cx| view.fail(None, cx)),
                    Err(error) => {
                        view.update(cx, |view, cx| view.fail(Some(error.to_string()), cx));
                    }
                }
            })
            .ok();
        }));
    }
}

/// Runs the operation in a thread of its own: it can wait for minutes, for the server or for the
/// user, and would take the place of others in the background executor.
async fn on_thread<T: Send + 'static>(
    operation: impl FnOnce() -> Result<T, GitError> + Send + 'static,
) -> Result<T, GitError> {
    let (sender, receiver) = async_channel::bounded(1);
    thread::Builder::new().name("git".into()).spawn(move || {
        sender.try_send(operation()).ok();
    })?;
    receiver.recv().await.unwrap_or(Err(GitError::Cancelled))
}

fn has_upstream(editor: &Entity<EditorView>, cx: &Context<Workspace>) -> bool {
    let status = editor.read(cx).git().read(cx).status();
    status.is_some_and(|status| status.upstream.is_some())
}
