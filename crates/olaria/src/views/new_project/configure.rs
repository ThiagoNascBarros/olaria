//! Step 2, "Configurar seu novo projeto": name, place, solution and what will be created.

use std::path::{Path, PathBuf};

use gpui_kit::{
    AnyElement, App, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, TestSupportExt as _,
    component::{
        ActiveTheme as _, Disableable as _, Icon, StyledExt as _,
        button::Button,
        checkbox::Checkbox,
        h_flex,
        input::{Input, InputGroup, InputState},
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
};

use super::{NewProjectEvent, NewProjectView, chips};
use crate::{
    assets::AppIcon,
    theme::{accents, editor_background, ui},
    views::display_path,
};

impl NewProjectView {
    pub fn focus_name(&self, window: &mut gpui_kit::Window, cx: &mut Context<Self>) {
        self.name.update(cx, |name, cx| name.focus(window, cx));
    }

    /// Asks the files that `dotnet new --dry-run` would create for the current name.
    pub(super) fn ask_dry_run(&mut self, cx: &mut Context<Self>) {
        if self.step != super::Step::Configure || self.errors.name.is_some() {
            return;
        }
        let location = self.location(cx).unwrap_or_else(|| self.home.clone());
        if let Some(request) = self.request(location, cx) {
            cx.emit(NewProjectEvent::DryRun(request));
        }
    }

    /// Result of the dry run for `name`; an old answer for another name is ignored.
    pub fn set_dry_run(
        &mut self,
        name: String,
        files: Result<Vec<String>, SharedString>,
        cx: &mut Context<Self>,
    ) {
        if *self.name.read(cx).value() == name {
            self.dry_run = Some((name, files));
            cx.notify();
        }
    }

    pub fn dry_run_files(&self) -> Option<&[String]> {
        self.dry_run.as_ref()?.1.as_ref().ok().map(Vec::as_slice)
    }

    fn layout(&self, cx: &App) -> Option<olaria_core::dotnet::project::Layout> {
        let location = self.location(cx).unwrap_or_else(|| PathBuf::from("/"));
        let mut layout = self.request(location, cx)?.layout();
        if let Some(adding) = &self.adding {
            let name = self.name.read(cx).value().to_string();
            let extension = self.template()?.language.project_extension();
            layout.root = adding.root().to_path_buf();
            layout.solution_file = adding.solution_file.clone();
            layout.project_dir = layout.root.join(&name);
            layout.project_file = layout.project_dir.join(format!("{name}.{extension}"));
        }
        Some(layout)
    }

    fn render_preview(&self, cx: &App) -> AnyElement {
        let Some(layout) = self.layout(cx) else { return div().into_any_element() };
        let name_of =
            |path: &Path| path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let colors = accents(cx);
        let folder = |name| (AppIcon::Folder, colors.amber, name);
        let mut lines = vec![
            (0, folder(name_of(&layout.root))),
            (1, (AppIcon::Branches, colors.clay, name_of(&layout.solution_file))),
        ];
        let mut depth = 1;
        if layout.project_dir != layout.root {
            lines.push((1, folder(name_of(&layout.project_dir))));
            depth = 2;
        }
        lines.push((depth, (AppIcon::Project, colors.teal, name_of(&layout.project_file))));
        let project_file = name_of(&layout.project_file);
        // The files of the dry run, without the project file already shown; folders first.
        let mut files: Vec<&String> = self
            .dry_run_files()
            .unwrap_or_default()
            .iter()
            .filter(|file| **file != project_file && !file.ends_with("proj"))
            .collect();
        files.sort_by_key(|file| (!file.contains('/'), file.to_lowercase()));
        let shown = files.len().min(12);
        for file in &files[..shown] {
            let icon = match file.rsplit('.').next() {
                Some("cs") => AppIcon::DocumentCs,
                Some("json") => AppIcon::Braces,
                Some("razor" | "cshtml") => AppIcon::DocumentMention,
                _ => AppIcon::DocumentText,
            };
            lines.push((depth, (icon, colors.teal, (*file).clone())));
        }
        if files.len() > shown {
            let more = format!("e mais {} arquivos", files.len() - shown);
            lines.push((depth, (AppIcon::DocumentText, cx.theme().muted_foreground, more)));
        }
        let typed = display_path(&layout.root, &self.home);

        v_flex()
            .p_4()
            .bg(editor_background(cx))
            .border_1()
            .border_color(cx.theme().border)
            .rounded(cx.theme().radius_lg)
            .child(
                div()
                    .pb_1()
                    .truncate()
                    .text_color(cx.theme().muted_foreground)
                    .child(format!("O projeto será criado em \"{typed}\"")),
            )
            .children(lines.into_iter().enumerate().map(|(row, (depth, (icon, color, name)))| {
                h_flex()
                    .id(("created", row))
                    .aria_label(name.clone())
                    .test_support()
                    .h(ui(26.))
                    .gap_2()
                    .pl(ui(depth as f32 * 20.))
                    .child(Icon::new(icon).text_color(color))
                    .child(div().min_w_0().truncate().child(name))
            }))
            .into_any_element()
    }

    pub(super) fn render_configure(&self, cx: &mut Context<Self>) -> AnyElement {
        let running = self.is_running();
        let input = |id: &'static str, label: &'static str, state: &Entity<InputState>, invalid| {
            InputGroup::new(SharedString::from(format!("{id}-group")))
                .input(Input::new(state).id(id).aria_label(label).disabled(running))
                .invalid(invalid)
                .bg(editor_background(cx))
        };
        let message = |error: Option<String>| error.map(SharedString::from);
        let name_error = message(self.errors.name.map(|error| error.to_string()));
        let location_error = message(self.errors.location.map(|error| error.to_string()));
        let solution_error = message(self.errors.solution.map(|error| error.to_string()));
        let adding = self.adding.as_ref().map(|adding| {
            let place = display_path(adding.root(), &self.home);
            let into = match &adding.folder {
                Some(folder) => format!(", na pasta de solução {folder}"),
                None => String::new(),
            };
            format!("Será adicionado à solução {}{into}, em {place}.", adding.solution_name())
        });
        let same_folder = Checkbox::new("same-folder")
            .label("Colocar a solução e o projeto no mesmo diretório")
            .checked(self.same_folder)
            .disabled(running)
            .on_change(cx.listener(|this, checked: &bool, _, cx| {
                this.same_folder = *checked;
                this.validate(cx);
            }));

        h_flex()
            .items_start()
            .flex_wrap()
            .gap_12()
            .child(
                v_flex()
                    .flex_1()
                    .min_w(ui(420.))
                    .max_w(ui(640.))
                    .gap_5()
                    .children(self.template().map(|template| {
                        v_flex()
                            .gap_1()
                            .child(div().text_base().font_semibold().child(format!(
                                "{} {}",
                                template.name,
                                template.language.label()
                            )))
                            .child(chips(template, cx))
                    }))
                    .child(field(
                        "Nome do projeto",
                        input("name", "Nome do projeto", &self.name, name_error.is_some()),
                        name_error,
                        cx,
                    ))
                    .children(adding.clone().map(|text| {
                        h_flex()
                            .gap_2()
                            .text_color(cx.theme().muted_foreground)
                            .child(Icon::new(AppIcon::Branches).text_color(accents(cx).clay))
                            .child(div().flex_1().min_w_0().child(text))
                    }))
                    .when(adding.is_none(), |form| {
                        form.child(field(
                            "Local",
                            h_flex()
                                .gap_2()
                                .child(div().flex_1().min_w_0().child(input(
                                    "location",
                                    "Local",
                                    &self.location,
                                    location_error.is_some(),
                                )))
                                .child(
                                    Button::new("browse")
                                        .outline()
                                        .label("...")
                                        .tooltip("Procurar pasta")
                                        .accessibility_label("Procurar pasta")
                                        .disabled(running)
                                        .on_click(cx.listener(|_, _, _, cx| {
                                            cx.emit(NewProjectEvent::Browse);
                                        })),
                                ),
                            location_error,
                            cx,
                        ))
                        .child(field(
                            "Nome da solução",
                            input(
                                "solution",
                                "Nome da solução",
                                &self.solution,
                                solution_error.is_some(),
                            )
                            .disabled(self.same_folder),
                            solution_error,
                            cx,
                        ))
                        .child(same_folder)
                    }),
            )
            .child(
                v_flex()
                    .w(ui(420.))
                    .gap_3()
                    .child(div().text_base().font_semibold().child("O que será criado"))
                    .child(self.render_preview(cx)),
            )
            .into_any_element()
    }
}

pub(super) fn error_line(message: SharedString, cx: &App) -> AnyElement {
    h_flex()
        .items_start()
        .gap_2()
        .text_color(cx.theme().danger)
        .child(Icon::new(AppIcon::Error).mt(ui(2.)))
        .child(div().flex_1().min_w_0().child(message))
        .into_any_element()
}

pub(super) fn field(
    label: &'static str,
    control: impl IntoElement,
    error: Option<SharedString>,
    cx: &App,
) -> AnyElement {
    v_flex()
        .gap_1p5()
        .child(div().font_semibold().child(label))
        .child(control)
        .children(error.map(|error| error_line(error, cx)))
        .into_any_element()
}
