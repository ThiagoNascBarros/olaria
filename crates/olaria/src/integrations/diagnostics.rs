//! What the program being debugged uses while it runs (OLARIA-055): memory, processor, counters and
//! snapshots of the memory.

use std::{
    path::{Path, PathBuf},
    rc::Rc,
    time::Duration,
};

use gpui_kit::{AppContext as _, Context, Entity, SharedString, Subscription, Task};
use olaria_core::{
    diagnostics::{
        counters::Counters,
        heap::Snapshot,
        sampler::{Sample, Sampler},
        tools::{Counting, Toolbox},
    },
    dotnet::Dotnet,
};

use super::debugger::{Debugger, SessionId};

/// Interval between measures.
const INTERVAL: Duration = Duration::from_millis(500);
/// How many measures the charts keep: two minutes.
const MAX_SAMPLES: usize = 240;

/// Whether the tools of .NET are there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Tools {
    Missing,
    Installing(SharedString),
    Ready,
    Failed(SharedString),
}

/// Something that happened, for the charts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    /// The program stopped: at a breakpoint, a step or an exception.
    Stop,
    Collection,
}

/// A snapshot of the memory and when it was taken, in seconds of the session.
#[derive(Debug, Clone)]
pub struct Taken {
    pub at: f64,
    pub snapshot: Rc<Snapshot>,
}

/// The measures of a program.
#[derive(Clone, Default)]
pub struct Measures {
    pub name: SharedString,
    process: i64,
    /// Seconds running, without the time it was stopped.
    pub seconds: f64,
    /// When each measure was made, and what it says.
    pub samples: Vec<(f64, Sample)>,
    pub marks: Vec<(f64, Mark)>,
    pub snapshots: Vec<Taken>,
    pub counters: Counters,
    pub is_over: bool,
}

pub struct Diagnostics {
    debugger: Entity<Debugger>,
    toolbox: Toolbox,
    dotnet: Dotnet,
    /// Where the reports are kept.
    folder: PathBuf,
    tools: Tools,
    session: Option<SessionId>,
    was_stopped: bool,
    measures: Option<Measures>,
    taking: Option<Task<()>>,
    /// Why the last snapshot failed.
    problem: Option<SharedString>,
    installing: Option<Task<()>>,
    counting: Option<Task<()>>,
    /// Whether someone is looking at the counters.
    wants_counters: bool,
    sampling: Option<Task<()>>,
    _watching: Subscription,
}

impl Diagnostics {
    pub fn new(
        debugger: Entity<Debugger>,
        toolbox: Toolbox,
        dotnet: Dotnet,
        root: &Path,
        cx: &mut Context<Self>,
    ) -> Self {
        let watching = cx.observe(&debugger, |this, _, cx| this.follow(cx));
        Self {
            debugger,
            tools: if toolbox.is_installed() { Tools::Ready } else { Tools::Missing },
            toolbox,
            dotnet,
            folder: root.join(".olaria/diagnostics"),
            session: None,
            was_stopped: false,
            measures: None,
            taking: None,
            problem: None,
            installing: None,
            counting: None,
            wants_counters: false,
            sampling: None,
            _watching: watching,
        }
    }

    pub fn tools(&self) -> &Tools {
        &self.tools
    }

    pub fn toolbox(&self) -> (Toolbox, Dotnet) {
        (self.toolbox.clone(), self.dotnet.clone())
    }

    pub fn measures(&self) -> Option<&Measures> {
        self.measures.as_ref()
    }

    pub fn is_taking(&self) -> bool {
        self.taking.is_some()
    }

    pub fn problem(&self) -> Option<&SharedString> {
        self.problem.as_ref()
    }

    /// Whether the program can answer: a stopped one cannot.
    pub fn is_running(&self) -> bool {
        self.session.is_some() && !self.was_stopped
    }

    /// Follows the program in the panels of the debugger.
    fn follow(&mut self, cx: &mut Context<Self>) {
        let debugger = self.debugger.read(cx);
        let session = debugger.session();
        let found = session.and_then(|it| Some((it.id, it.process?, it.name.clone())));
        let is_stopped = session.is_some_and(|session| session.is_stopped());
        let id = found.as_ref().map(|(id, ..)| *id);
        if id != self.session {
            self.session = id;
            self.was_stopped = false;
            (self.sampling, self.counting, self.taking) = (None, None, None);
            match found {
                Some((_, process, name)) => self.start(process, name, cx),
                None => _ = self.measures.as_mut().map(|measures| measures.is_over = true),
            }
            cx.notify();
        }
        if is_stopped != self.was_stopped {
            self.was_stopped = is_stopped;
            if let Some(measures) = self.measures.as_mut().filter(|_| is_stopped) {
                measures.marks.push((measures.seconds, Mark::Stop));
            }
            cx.notify();
        }
    }

    fn start(&mut self, process: i64, name: SharedString, cx: &mut Context<Self>) {
        self.problem = None;
        self.measures = Some(Measures { name, process, ..Measures::default() });
        let mut sampler = Sampler::new(process);
        self.sampling = Some(cx.spawn(async move |this, cx| {
            loop {
                let Some(sample) = sampler.sample() else { return };
                if this.update(cx, |this, cx| this.add_sample(sample, cx)).is_err() {
                    return;
                }
                cx.background_executor().timer(INTERVAL).await;
            }
        }));
        if self.wants_counters {
            self.count(cx);
        }
    }

    fn add_sample(&mut self, sample: Sample, cx: &mut Context<Self>) {
        let Some(measures) = self.measures.as_mut().filter(|_| !self.was_stopped) else { return };
        if !measures.samples.is_empty() {
            measures.seconds += INTERVAL.as_secs_f64();
        }
        measures.samples.push((measures.seconds, sample));
        let excess = measures.samples.len().saturating_sub(MAX_SAMPLES);
        measures.samples.drain(..excess);
        let first = measures.samples.first().map_or(0., |(at, _)| *at);
        measures.marks.retain(|(at, _)| *at >= first);
        cx.notify();
    }

    /// Downloads the tools. What needs no tool goes on without them.
    pub fn install(&mut self, cx: &mut Context<Self>) {
        if matches!(self.tools, Tools::Ready | Tools::Installing(_)) {
            return;
        }
        self.tools = Tools::Installing("Baixando as ferramentas do NuGet...".into());
        cx.notify();
        let (toolbox, dotnet) = self.toolbox();
        let (sender, lines) = async_channel::unbounded();
        // A thread of its own: the network can be slow, and background threads are few.
        let (finished, outcome) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let result = toolbox.install(&dotnet, &|line| _ = sender.try_send(line));
            finished.try_send(result).ok();
        });
        self.installing = Some(cx.spawn(async move |this, cx| {
            while let Ok(line) = lines.recv().await {
                let line = SharedString::from(line.trim().to_owned());
                this.update(cx, |this, cx| {
                    this.tools = Tools::Installing(line);
                    cx.notify();
                })
                .ok();
            }
            let Ok(result) = outcome.recv().await else { return };
            this.update(cx, |this, cx| {
                this.tools = match result {
                    Ok(()) => Tools::Ready,
                    Err(error) => Tools::Failed(error.to_string().into()),
                };
                if this.wants_counters {
                    this.count(cx);
                }
                cx.notify();
            })
            .ok();
        }));
    }

    /// The counters are only read while they are on the screen.
    pub fn show_counters(&mut self, shows: bool, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.wants_counters, shows) == shows {
            return;
        }
        self.counting = None;
        if shows {
            self.count(cx);
        }
    }

    fn count(&mut self, cx: &mut Context<Self>) {
        let process = self.measures.as_ref().filter(|it| !it.is_over).map(|it| it.process);
        let Some(process) = process.filter(|_| self.tools == Tools::Ready) else { return };
        let (toolbox, dotnet) = self.toolbox();
        self.counting = Some(cx.spawn(async move |this, cx| {
            let Ok(counting) = toolbox.count(&dotnet, process) else { return };
            read_counters(counting, cx, |text, cx| {
                this.update(cx, |this, cx| {
                    let Some(measures) = &mut this.measures else { return };
                    let collections = measures.counters.read(text);
                    if collections > 0 {
                        measures.marks.push((measures.seconds, Mark::Collection));
                    }
                    cx.notify();
                })
                .is_ok()
            })
            .await;
        }));
    }

    /// "Tirar instantâneo": what is in the memory right now.
    pub fn take_snapshot(&mut self, cx: &mut Context<Self>) {
        let Some(measures) = &self.measures else { return };
        if self.taking.is_some() || !self.is_running() || self.tools != Tools::Ready {
            return;
        }
        let (toolbox, dotnet) = self.toolbox();
        let (process, at, folder) = (measures.process, measures.seconds, self.folder.clone());
        self.problem = None;
        self.taking = Some(cx.spawn(async move |this, cx| {
            let taking = cx.background_spawn(async move {
                let file = report_file(&folder, "memoria", "gcdump")?;
                toolbox.snapshot(&dotnet, process, &file)
            });
            let taken = taking.await;
            this.update(cx, |this, cx| {
                this.taking = None;
                match (taken, &mut this.measures) {
                    (Ok(snapshot), Some(measures)) => {
                        measures.snapshots.push(Taken { at, snapshot: Rc::new(snapshot) });
                    }
                    (Err(error), _) => {
                        this.problem =
                            Some(format!("Não foi possível tirar o instantâneo: {error}").into());
                    }
                    _ => {}
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    /// Where the reports are kept.
    pub fn folder(&self) -> &Path {
        &self.folder
    }
}

/// Hands over what the tool writes until `on_text` returns `false`.
pub async fn read_counters<C: std::borrow::BorrowMut<gpui_kit::AsyncApp>>(
    mut counting: Counting,
    cx: &mut C,
    mut on_text: impl FnMut(&str, &mut gpui_kit::AsyncApp) -> bool,
) {
    loop {
        cx.borrow_mut().background_executor().timer(INTERVAL).await;
        let text = counting.read();
        if !on_text(&text, cx.borrow_mut()) {
            return;
        }
    }
}

/// Where a report goes. The folder is not for the repository.
pub fn report_file(folder: &Path, kind: &str, extension: &str) -> Result<PathBuf, String> {
    let write = || {
        std::fs::create_dir_all(folder)?;
        let ignore = folder.join(".gitignore");
        if !ignore.exists() {
            std::fs::write(ignore, "*\n")?;
        }
        Ok::<_, std::io::Error>(())
    };
    write().map_err(|error| error.to_string())?;
    let now = jiff::Zoned::now().strftime("%Y%m%d-%H%M%S");
    Ok(folder.join(format!("{kind}-{now}.{extension}")))
}
