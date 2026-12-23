//! Debug session: breakpoints, stopped program, variables and stack.

mod breakpoints;
mod client;
mod datatip;
mod editor;
mod hot_reload;
mod run_to;
mod run_to_click;
mod session;
mod stops;
mod threads;
mod tips;
mod variables;

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    rc::Rc,
};

use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, SharedString, Task,
    component::input::{InputEvent, RopeExt as _},
};
use olaria_core::{
    config::settings::{AppDirs, DebuggerOptions},
    debug::{
        breakpoint::{Breakpoint, BreakpointId},
        dap::{DapClient, Netcoredbg},
        eval::Variable,
        hit_rules::Hits,
        modules::Module,
        visualize::Table,
    },
};

use crate::views::editor::DocumentPanel;
use datatip::DataTips;
use editor::{Marks, Values};
pub use editor::{breakpoint_icon, expression_at_cursor};
pub use run_to::{Destination, Trip};
use run_to_click::RunToClick;
use stops::Step;
use threads::Threads;
pub use threads::{Thread, ThreadKey};
use tips::Tip;
pub use tips::{Evaluated, Pin};
pub use variables::{Tree, VariableRow};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DebuggerEvent {
    /// The program stopped, or another stack frame or process was selected.
    ShowCode(PathBuf, (u32, u32)),
    /// The program stopped by itself: at a breakpoint, a step or an exception.
    Stopped,
    Log(String),
    /// It was not possible to debug the program.
    Failed(String),
    /// A text or a collection to show in its own tab.
    Visualize(SharedString, Visual),
    /// "Recarga Dinâmica" changed the program, or could not.
    Changed(Changed),
    /// How it ended, in words, and the process if it goes on without the debugger.
    Ended(SessionId, SharedString, Option<i64>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub id: i64,
    pub name: String,
    /// File and line, 0-based. `None` in code without source.
    pub source: Option<(PathBuf, u32)>,
}

/// A change applied to the program, or not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Changed {
    pub error: Option<String>,
    pub files: Vec<String>,
    pub milliseconds: u64,
    /// The program was waiting: what it was in the middle of goes on with the old code.
    pub is_stopped: bool,
}

/// What a visualizer shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Visual {
    Text(String),
    /// The rows and whether the collection has more than these.
    Table(Table, bool),
}

#[derive(Debug, Default)]
pub struct Stopped {
    /// Changes on each stop, and only then.
    stop: usize,
    threads: Threads,
    thread: i64,
    /// Why it stopped, when it is neither a breakpoint nor a step.
    pub reason: Option<SharedString>,
    pub frames: Vec<Frame>,
    pub frame: usize,
    autos: Vec<Variable>,
    locals: Vec<Variable>,
    children: HashMap<i64, Vec<Variable>>,
    watches: Vec<Variable>,
    /// The calls of the line: the name, and its line and UTF-16 column.
    calls: Vec<(String, (u32, u32))>,
    finding_calls: Option<Task<()>>,
}

impl Stopped {
    fn location(&self) -> Option<&(PathBuf, u32)> {
        self.frames.get(self.frame)?.source.as_ref()
    }

    fn frame_name(&self) -> Option<&str> {
        Some(&self.frames.get(self.frame)?.name)
    }
}

/// Tells the programs being debugged apart. Never reused.
pub type SessionId = usize;

/// A program being debugged: each one has its own `netcoredbg`.
pub struct Session {
    pub id: SessionId,
    pub name: SharedString,
    /// The process, once it is known.
    pub process: Option<i64>,
    /// Whether the changes to the code reach it.
    pub is_hot: bool,
    client: Rc<DapClient>,
    thread: Option<i64>,
    stopped: Option<Stopped>,
    exit_code: Option<i64>,
    /// Changes on each stop, to discard responses about the previous one.
    generation: usize,
    /// The values of the last stop, to tell what changed.
    seen: HashMap<String, String>,
    hits: Hits,
    /// The breakpoints by the number the debugger gave them.
    numbers: HashMap<i64, BreakpointId>,
    /// Line, 1-based, of the ones that have code. `0` in the functions.
    lines: HashMap<BreakpointId, i64>,
    /// The step the user asked for, until it ends.
    step: Option<Step>,
    /// Where the program is going, with "Executar até o Cursor".
    destination: Option<Destination>,
    pub modules: Vec<Module>,
    /// The threads the user marked.
    flagged: HashSet<i64>,
    _events: Task<()>,
}

impl Session {
    pub fn is_stopped(&self) -> bool {
        self.stopped.is_some()
    }
}

pub struct Debugger {
    tool: Netcoredbg,
    breakpoints: Vec<Breakpoint>,
    watches: Vec<String>,
    expanded: HashSet<String>,
    tip: Option<Tip>,
    pins: Vec<Pin>,
    immediate: Vec<Evaluated>,
    /// Numbers the sessions and their stops, the pinned tips and the lines of "Imediata".
    next_id: usize,
    sessions: Vec<Session>,
    /// The one in the panels and in the code.
    current: SessionId,
    /// Whether there was more than one program: from then on, each line says whose it is.
    has_several: bool,
    /// Where the next program stops first.
    next_destination: Option<Destination>,
    options: DebuggerOptions,
}

impl EventEmitter<DebuggerEvent> for Debugger {}

impl Debugger {
    pub fn new(dirs: &AppDirs) -> Self {
        Self {
            tool: Netcoredbg::new(&dirs.tools_dir()),
            breakpoints: Vec::new(),
            watches: Vec::new(),
            expanded: HashSet::new(),
            tip: None,
            pins: Vec::new(),
            immediate: Vec::new(),
            next_id: 0,
            sessions: Vec::new(),
            current: 0,
            has_several: false,
            next_destination: None,
            options: DebuggerOptions::default(),
        }
    }

    pub fn tool(&self) -> &Netcoredbg {
        &self.tool
    }

    /// The options apply to the programs that start from now on.
    pub fn set_options(&mut self, options: DebuggerOptions, cx: &mut Context<Self>) {
        self.options = options;
        for session in self.sessions.iter().filter(|session| session.is_hot) {
            session.hold_changes(!options.apply_on_save, cx);
        }
        cx.notify();
    }

    pub fn options(&self) -> DebuggerOptions {
        self.options
    }

    pub fn is_active(&self) -> bool {
        !self.sessions.is_empty()
    }

    /// The programs being debugged, in the order they started.
    pub fn sessions(&self) -> &[Session] {
        &self.sessions
    }

    /// The one in the panels and in the code.
    pub fn session(&self) -> Option<&Session> {
        self.sessions.iter().find(|session| session.id == self.current)
    }

    fn session_mut(&mut self) -> Option<&mut Session> {
        self.sessions.iter_mut().find(|session| session.id == self.current)
    }

    pub fn stopped(&self) -> Option<&Stopped> {
        self.session()?.stopped.as_ref()
    }

    /// Changes when the program moves and when another one is chosen.
    fn generation(&self) -> usize {
        self.session().map_or(0, |session| session.generation)
    }

    fn number(&mut self) -> usize {
        self.next_id += 1;
        self.next_id
    }

    /// Starts showing debugging in a document and tracking its edits.
    ///
    /// Call after enabling C# support: the code hover is the C# one while the program runs.
    pub fn attach(&mut self, panel: &Entity<DocumentPanel>, cx: &mut Context<Self>) {
        let path = panel.read(cx).document().path().to_path_buf();
        if path.extension().is_none_or(|extension| extension != "cs") {
            return;
        }
        let debugger = cx.weak_entity();
        let editor = panel.read(cx).editor().clone();
        let tips = cx.entity();
        let tips = cx.new(|cx| DataTips::new(tips, panel, cx));
        let debugger_now = cx.entity();
        let arrow = cx.new(|cx| RunToClick::new(debugger_now, panel, cx));
        panel.update(cx, |panel, cx| {
            panel.add_over_code(arrow, cx);
            panel.add_over_code(tips, cx);
        });
        let panel = panel.downgrade();
        let marks_panel = panel.clone();
        let mut previous = editor.update(cx, |editor, cx| {
            let marks = Marks { debugger: debugger.clone(), panel: panel.clone() };
            editor.create_line_decorations_collection(Rc::new(marks), cx);
            let lsp = editor.lsp_mut();
            let inner = lsp.hover_provider.take();
            let hints = lsp.inlay_hint_provider.take();
            let values = Rc::new(Values { debugger, panel: panel.clone(), inner, hints });
            lsp.hover_provider = Some(values.clone());
            lsp.inlay_hint_provider = Some(values);
            editor.text().clone()
        });
        cx.subscribe(&editor, move |this, editor, event: &InputEvent, cx| {
            if !matches!(event, InputEvent::Change) {
                return;
            }
            let text = editor.read(cx).text().clone();
            if text.lines_len() != previous.lines_len() {
                let Some(panel) = panel.upgrade() else { return };
                let path = panel.read(cx).document().path().to_path_buf();
                this.follow_edit(&path, &previous.to_string(), &text.to_string(), cx);
            }
            previous = text;
        })
        .detach();
        // The editor draws the markers and values, and it needs to know something changed.
        let debugger = cx.entity();
        editor.update(cx, |_, cx| {
            cx.observe(&debugger, |editor, _, cx| editor.refresh(cx)).detach();
        });
        // The scrollbar marks the lines with a breakpoint.
        if let Some(panel) = marks_panel.upgrade() {
            let lines = |debugger: &Self, path: &Path| -> Vec<usize> {
                let points = debugger.breakpoints.iter().filter(|point| point.path == path);
                points.map(|point| point.line).collect()
            };
            let disabled = |debugger: &Self, path: &Path| -> Vec<usize> {
                let points = debugger.breakpoints.iter();
                points.filter(|it| it.path == path && !it.enabled).map(|it| it.line).collect()
            };
            let (now, off) = (lines(self, &path), disabled(self, &path));
            panel.update(cx, |panel, cx| {
                panel.set_breakpoint_lines(now, cx);
                panel.set_disabled_breakpoints(off);
                cx.observe(&debugger, move |panel, debugger, cx| {
                    let path = panel.document().path().to_path_buf();
                    let debugger = debugger.read(cx);
                    let (found, off) = (lines(debugger, &path), disabled(debugger, &path));
                    let here = debugger.location().filter(|(at, _)| *at == path);
                    let calls = here.as_ref().map(|_| debugger.calls()).unwrap_or_default();
                    let names = calls.iter().map(|(name, _)| name.clone()).collect();
                    panel.set_calls(here.map_or(0, |(_, line)| line as usize), names);
                    panel.set_disabled_breakpoints(off);
                    panel.set_breakpoint_lines(found, cx);
                })
                .detach();
            });
        }
    }
}
