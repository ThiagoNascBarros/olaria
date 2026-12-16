//! Painel "Lista de erros".

use std::{path::PathBuf, rc::Rc};

use gpui_kit::{
    App, Context, EventEmitter, FocusHandle, Focusable, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Window,
    component::{
        ActiveTheme as _, Icon, Sizable as _,
        button::{Button, ButtonVariants as _, Toggle},
        dock::{BasePanel, Panel, PanelControl, PanelEvent},
        h_flex, v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    px, uniform_list,
};
use olaria_core::language::problem::{Problem, Severity};

use crate::{
    assets::AppIcon,
    theme::{editor_background, ui},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenProblem(pub PathBuf, pub (u32, u32));

pub struct ProblemsPanel {
    root: PathBuf,
    all: Vec<Problem>,
    shown: Rc<Vec<Problem>>,
    hidden: Vec<Severity>,
    focus_handle: FocusHandle,
}

impl EventEmitter<OpenProblem> for ProblemsPanel {}
impl EventEmitter<PanelEvent> for ProblemsPanel {}

pub fn severity_icon(severity: Severity, cx: &App) -> (AppIcon, Hsla) {
    match severity {
        Severity::Error => (AppIcon::Error, cx.theme().danger),
        Severity::Warning => (AppIcon::Warning, cx.theme().warning),
        Severity::Info => (AppIcon::Info, cx.theme().info),
    }
}

impl ProblemsPanel {
    pub fn new(root: PathBuf, cx: &mut Context<Self>) -> Self {
        Self {
            root,
            all: Vec::new(),
            shown: Rc::default(),
            hidden: Vec::new(),
            focus_handle: cx.focus_handle(),
        }
    }

    pub fn set(&mut self, mut problems: Vec<Problem>, cx: &mut Context<Self>) {
        problems.sort_by(|a, b| {
            (a.severity, &a.path, a.position).cmp(&(b.severity, &b.path, b.position))
        });
        problems.dedup();
        if problems != self.all {
            self.all = problems;
            self.filter(cx);
        }
    }

    pub fn codes(&self) -> Vec<String> {
        self.all.iter().map(|problem| problem.code.clone()).collect()
    }

    pub fn count(&self, severity: Severity) -> usize {
        self.all.iter().filter(|problem| problem.severity == severity).count()
    }

    fn filter(&mut self, cx: &mut Context<Self>) {
        let shown = self.all.iter().filter(|problem| !self.hidden.contains(&problem.severity));
        self.shown = Rc::new(shown.cloned().collect());
        cx.notify();
    }

    fn render_filter(
        &self,
        severity: Severity,
        one: &'static str,
        many: &'static str,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let count = self.count(severity);
        let (icon, _) = severity_icon(severity, cx);
        Toggle::new(SharedString::from(one))
            .small()
            .icon(Icon::new(icon))
            .label(format!("{count} {}", if count == 1 { one } else { many }))
            .checked(!self.hidden.contains(&severity))
            .on_click(cx.listener(move |this, visible: &bool, _, cx| {
                this.hidden.retain(|hidden| *hidden != severity);
                if !visible {
                    this.hidden.push(severity);
                }
                this.filter(cx);
            }))
    }

    fn render_row(&self, index: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let problem = &self.shown[index];
        let (icon, color) = severity_icon(problem.severity, cx);
        let name = problem.path.strip_prefix(&self.root).unwrap_or(&problem.path);
        let name = name.display().to_string();
        let line = problem.position.0 + 1;
        // Uma mensagem com várias linhas quebraria a altura fixa da lista.
        let message = problem.message.lines().next().unwrap_or_default().to_owned();
        let open = OpenProblem(problem.path.clone(), problem.position);
        Button::new(("problem", index))
            .ghost()
            .w_full()
            .h(ui(26.))
            .px_3()
            .rounded(px(0.))
            .accessibility_label(format!("{} {message}, {name} linha {line}", problem.code))
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(open.clone())))
            .child(
                h_flex()
                    .w_full()
                    .gap_3()
                    .child(Icon::new(icon).small().text_color(color))
                    .child(div().flex_none().w(ui(72.)).child(problem.code.clone()))
                    .child(div().flex_1().min_w_0().truncate().child(message))
                    .child(
                        div()
                            .flex_none()
                            .max_w(ui(320.))
                            .truncate()
                            .text_color(cx.theme().muted_foreground)
                            .child(name),
                    )
                    .child(div().flex_none().w(ui(44.)).text_right().child(line.to_string())),
            )
    }
}

impl BasePanel for ProblemsPanel {
    fn panel_name(&self) -> &'static str {
        "problems"
    }

    fn closable(&self, _: &App) -> bool {
        false
    }
}

impl Panel for ProblemsPanel {
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        match self.count(Severity::Error) {
            0 => SharedString::from("Lista de erros"),
            count => format!("Lista de erros ({count})").into(),
        }
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        None
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl Focusable for ProblemsPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for ProblemsPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let list = uniform_list(
            "problems",
            self.shown.len(),
            cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                range.map(|index| this.render_row(index, cx)).collect::<Vec<_>>()
            }),
        );
        v_flex()
            .size_full()
            .bg(editor_background(cx))
            .track_focus(&self.focus_handle)
            .child(
                h_flex()
                    .flex_none()
                    .p_2()
                    .gap_2()
                    .child(self.render_filter(Severity::Error, "erro", "erros", cx))
                    .child(self.render_filter(Severity::Warning, "aviso", "avisos", cx))
                    .child(self.render_filter(Severity::Info, "mensagem", "mensagens", cx)),
            )
            .map(|panel| match self.shown.is_empty() {
                true => panel.child(
                    div()
                        .px_3()
                        .text_color(cx.theme().muted_foreground)
                        .child("Nenhum problema nos arquivos abertos."),
                ),
                false => panel.child(list.flex_1()),
            })
    }
}
