//! The threads of the programs that are stopped (OLARIA-053).

use gpui_kit::{Context, SharedString};
use serde_json::json;

use super::{
    Debugger, DebuggerEvent, Frame, Session, SessionId,
    client::{parse_frames, request},
};

/// How many stacks are asked for at once.
const AT_ONCE: usize = 8;

/// Tells the threads of all programs apart.
pub type ThreadKey = (SessionId, i64);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Thread {
    pub id: i64,
    pub name: String,
    pub kind: ThreadKind,
    pub frames: Vec<Frame>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThreadKind {
    Main,
    Pool,
    Worker,
}

impl ThreadKind {
    fn of(name: &str) -> Self {
        match name {
            "Main Thread" => Self::Main,
            name if name.starts_with(".NET TP") => Self::Pool,
            _ => Self::Worker,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Main => "Principal",
            Self::Pool => "Pool",
            Self::Worker => "Trabalho",
        }
    }
}

impl Thread {
    /// Where it is, in the user's code if it went through there.
    pub fn place(&self) -> String {
        let own = self.frames.iter().find_map(|frame| Some((frame, frame.source.as_ref()?)));
        match own {
            Some((frame, (_, line))) => format!("{}, linha {}", frame.name, line + 1),
            None if self.frames.is_empty() => "Não disponível".to_owned(),
            None => "[Código externo]".to_owned(),
        }
    }
}

/// The threads of a program, since it stopped.
#[derive(Debug, Default)]
pub(super) struct Threads {
    list: Vec<Thread>,
    /// Whether their stacks were already asked for.
    has_stacks: bool,
}

impl Session {
    pub fn threads(&self) -> &[Thread] {
        self.stopped.as_ref().map(|stopped| stopped.threads.list.as_slice()).unwrap_or_default()
    }
}

impl Debugger {
    /// Reads which threads there are, as soon as the program stops.
    pub(super) fn load_threads(&mut self, id: SessionId, cx: &mut Context<Self>) {
        let Some(session) = self.sessions.iter().find(|session| session.id == id) else { return };
        let Some(stop) = session.stopped.as_ref().map(|stopped| stopped.stop) else { return };
        let asking = request(&session.client, "threads", json!({}));
        cx.spawn(async move |this, cx| {
            let body = asking.await.unwrap_or_default();
            let threads = body["threads"].as_array().into_iter().flatten().map(|thread| {
                let name = thread["name"].as_str().unwrap_or_default();
                Thread {
                    id: thread["id"].as_i64().unwrap_or_default(),
                    name: if name == "<No name>" { String::new() } else { name.to_owned() },
                    kind: ThreadKind::of(name),
                    frames: Vec::new(),
                }
            });
            let threads: Vec<_> = threads.collect();
            this.update(cx, |this, cx| {
                if let Some(now) = this.threads_mut(id, stop) {
                    now.list = threads;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    fn threads_mut(&mut self, id: SessionId, stop: usize) -> Option<&mut Threads> {
        let session = self.sessions.iter_mut().find(|session| session.id == id)?;
        let stopped = session.stopped.as_mut().filter(|stopped| stopped.stop == stop)?;
        Some(&mut stopped.threads)
    }

    /// Reads the stack of every thread, once per stop: only the windows that show them ask.
    pub fn load_all_stacks(&mut self, cx: &mut Context<Self>) {
        for session in &mut self.sessions {
            let id = session.id;
            let Some(stopped) = &mut session.stopped else { continue };
            if stopped.threads.has_stacks || stopped.threads.list.is_empty() {
                continue;
            }
            stopped.threads.has_stacks = true;
            let stop = stopped.stop;
            let ids: Vec<_> = stopped.threads.list.iter().map(|thread| thread.id).collect();
            let client = session.client.clone();
            cx.spawn(async move |this, cx| {
                for ids in ids.chunks(AT_ONCE) {
                    let asking: Vec<_> = ids
                        .iter()
                        .map(|thread| {
                            let arguments = json!({"threadId": thread, "levels": 200});
                            (*thread, request(&client, "stackTrace", arguments))
                        })
                        .collect();
                    let mut stacks = Vec::new();
                    for (thread, asking) in asking {
                        stacks.push((thread, parse_frames(&asking.await.unwrap_or_default())));
                    }
                    let is_there = this.update(cx, |this, cx| {
                        let Some(now) = this.threads_mut(id, stop) else { return false };
                        for (id, frames) in stacks {
                            if let Some(thread) = now.list.iter_mut().find(|it| it.id == id) {
                                thread.frames = frames;
                            }
                        }
                        cx.notify();
                        true
                    });
                    if !matches!(is_there, Ok(true)) {
                        return;
                    }
                }
            })
            .detach();
        }
    }

    /// The thread in the panels and in the code.
    pub fn current_thread(&self) -> Option<ThreadKey> {
        Some((self.current, self.stopped()?.thread))
    }

    /// Puts another thread in the panels and in the code, at one of its calls or, without it, at
    /// the first one in the user's code.
    pub fn choose_thread(
        &mut self,
        (id, thread): ThreadKey,
        frame: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.sessions.iter().find(|session| session.id == id) else { return };
        let Some(stopped) = &session.stopped else { return };
        if stopped.thread == thread {
            return self.show_thread(id, thread, None, frame, cx);
        }
        let known = stopped.threads.list.iter().find(|it| it.id == thread);
        if let Some(frames) = known.map(|it| it.frames.clone()).filter(|it| !it.is_empty()) {
            return self.show_thread(id, thread, Some(frames), frame, cx);
        }
        let stop = stopped.stop;
        let arguments = json!({"threadId": thread, "levels": 200});
        let asking = request(&session.client, "stackTrace", arguments);
        cx.spawn(async move |this, cx| {
            let frames = parse_frames(&asking.await.unwrap_or_default());
            this.update(cx, |this, cx| {
                if this.threads_mut(id, stop).is_none() {
                    return;
                }
                match frames.is_empty() {
                    true => {
                        let text = format!("A thread {thread} não tem chamadas para mostrar");
                        cx.emit(DebuggerEvent::Log(text));
                    }
                    false => this.show_thread(id, thread, Some(frames), frame, cx),
                }
            })
            .ok();
        })
        .detach();
    }

    fn show_thread(
        &mut self,
        id: SessionId,
        thread: i64,
        frames: Option<Vec<Frame>>,
        frame: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        self.remember();
        self.current = id;
        // The answers about the thread before this one are of no use.
        let generation = self.number();
        let Some(session) = self.session_mut() else { return };
        session.generation = generation;
        session.thread = Some(thread);
        let Some(stopped) = &mut session.stopped else { return };
        stopped.thread = thread;
        if let Some(frames) = frames {
            stopped.frames = frames;
            stopped.frame = 0;
        }
        let own = stopped.frames.iter().position(|frame| frame.source.is_some());
        let frame = frame.or(own).unwrap_or(stopped.frame);
        self.select_frame(frame, cx);
    }

    /// Marks a thread, to follow it among the others. It lasts until the program ends.
    pub fn toggle_flag(&mut self, (id, thread): ThreadKey, cx: &mut Context<Self>) {
        let Some(session) = self.sessions.iter_mut().find(|session| session.id == id) else {
            return;
        };
        if !session.flagged.remove(&thread) {
            session.flagged.insert(thread);
        }
        cx.notify();
    }

    pub fn is_flagged(&self, (id, thread): ThreadKey) -> bool {
        let session = self.sessions.iter().find(|session| session.id == id);
        session.is_some_and(|session| session.flagged.contains(&thread))
    }

    /// Whose thread it is, in the windows that show several programs.
    pub fn thread_label(&self, (id, thread): ThreadKey) -> SharedString {
        let session = self.sessions.iter().find(|session| session.id == id);
        let name = session
            .and_then(|session| session.threads().iter().find(|it| it.id == thread))
            .map(|thread| thread.name.as_str())
            .filter(|name| !name.is_empty());
        let label = match name {
            Some(name) => format!("[{thread}] {name}"),
            None => format!("[{thread}] Sem nome"),
        };
        match session.filter(|_| self.sessions.len() > 1) {
            Some(session) => format!("{}: {label}", session.name).into(),
            None => label.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_what_a_thread_is_and_where() {
        let kinds =
            ["Main Thread", ".NET TP Worker", "Impressora", "<No name>"].map(ThreadKind::of);
        assert_eq!(
            kinds,
            [ThreadKind::Main, ThreadKind::Pool, ThreadKind::Worker, ThreadKind::Worker]
        );
        let frame = |name: &str, line: Option<u32>| Frame {
            id: 0,
            name: name.to_owned(),
            source: line.map(|line| ("Loja.cs".into(), line)),
        };
        let thread = |frames| Thread { id: 1, name: String::new(), kind: ThreadKind::Pool, frames };
        let own = thread(vec![frame("Sleep()", None), frame("Loja.Somar()", Some(20))]);
        assert_eq!(own.place(), "Loja.Somar(), linha 21");
        assert_eq!(thread(vec![frame("Sleep()", None)]).place(), "[Código externo]");
        assert_eq!(thread(Vec::new()).place(), "Não disponível");
    }
}
