//! The window "Módulos": the assemblies the programs loaded (OLARIA-053).

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
};

use gpui_kit::{
    AppContext as _, ClipboardItem, Context, Entity, EventEmitter, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, TestSupportExt as _, Window,
    component::{
        ActiveTheme as _,
        input::InputState,
        menu::{ContextMenuExt as _, PopupMenuItem},
    },
    prelude::FluentBuilder as _,
};
use olaria_core::debug::modules::{self, Module};

use super::table::{cell, line, search_bar, search_field, table, wide_cell};
use crate::integrations::debugger::Debugger;

/// Request to show a file in the file manager.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevealFile(pub PathBuf);

pub struct ModuleList {
    debugger: Entity<Debugger>,
    search: Entity<InputState>,
    versions: HashMap<PathBuf, SharedString>,
    /// The ones whose version is known or being read.
    asked: HashSet<PathBuf>,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<RevealFile> for ModuleList {}

impl ModuleList {
    pub fn new(debugger: Entity<Debugger>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (search, typing) = search_field(window, cx);
        let subscriptions = [cx.observe(&debugger, |_, _, cx| cx.notify()), typing];
        Self {
            debugger,
            search,
            versions: HashMap::new(),
            asked: HashSet::new(),
            _subscriptions: subscriptions,
        }
    }

    /// Reads the versions that are missing, away from the interface.
    fn read_versions(&mut self, cx: &mut Context<Self>) {
        let sessions = self.debugger.read(cx).sessions().iter();
        let paths = sessions.flat_map(|session| &session.modules).map(|module| &module.path);
        let missing: Vec<_> = paths.filter(|path| !self.asked.contains(*path)).cloned().collect();
        if missing.is_empty() {
            return;
        }
        self.asked.extend(missing.iter().cloned());
        let reading = cx.background_spawn(async move {
            let version = |path: PathBuf| {
                let version = modules::version(&path)?;
                Some((path, SharedString::from(version)))
            };
            missing.into_iter().filter_map(version).collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let found = reading.await;
            this.update(cx, |this, cx| {
                this.versions.extend(found);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn render_row(
        &self,
        index: usize,
        process: Option<SharedString>,
        module: &Module,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let path = SharedString::from(module.path.to_string_lossy().into_owned());
        let is_mine = module.is_mine();
        let texts = [
            module.name.clone().into(),
            process.clone().unwrap_or_default(),
            path.clone(),
            if is_mine { "Sim" } else { "Não" }.into(),
            if module.has_symbols { "Carregados" } else { "Não carregados" }.into(),
            self.versions.get(&module.path).cloned().unwrap_or_default(),
        ];
        let (this, file) = (cx.entity(), module.path.clone());
        let (hover, muted) = (cx.theme().list_hover, cx.theme().muted_foreground);
        cells(process.is_some(), texts)
            .id(("module", index))
            .aria_label(format!("Módulo {}", module.name))
            .when(!is_mine, |row| row.text_color(muted))
            .hover(move |row| row.bg(hover))
            .test_support()
            .context_menu(move |menu, _, _| {
                let (this, file, path) = (this.clone(), file.clone(), path.clone());
                menu.item(PopupMenuItem::new("Abrir pasta que contém").on_click(move |_, _, cx| {
                    this.update(cx, |_, cx| cx.emit(RevealFile(file.clone())));
                }))
                .item(PopupMenuItem::new("Copiar caminho completo").on_click(
                    move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(path.to_string()));
                    },
                ))
            })
    }
}

fn cells(has_several: bool, cells: [SharedString; 6]) -> gpui_kit::Div {
    let [name, process, path, mine, symbols, version] = cells;
    line(24.)
        .px_3()
        .child(cell(230., name))
        .when(has_several, |row| row.child(cell(120., process)))
        .child(wide_cell(path))
        .child(cell(130., mine))
        .child(cell(120., symbols))
        .child(cell(110., version))
}

impl Render for ModuleList {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.read_versions(cx);
        let search = self.search.read(cx).value();
        let debugger = self.debugger.read(cx);
        let has_several = debugger.sessions().len() > 1;
        let mut found: Vec<(Option<SharedString>, Module)> = debugger
            .sessions()
            .iter()
            .flat_map(|session| session.modules.iter().map(move |module| (session, module)))
            .filter(|(_, module)| module.matches(&search))
            .map(|(session, module)| (has_several.then(|| session.name.clone()), module.clone()))
            .collect();
        // The user's own first, in the order they were loaded.
        found.sort_by_key(|(_, module)| !module.is_mine());
        let empty = found.is_empty().then_some(match debugger.is_active() {
            true => "Nenhum módulo com este filtro.",
            false => "Inicie a depuração para ver os módulos.",
        });
        let rows: Vec<_> = found
            .into_iter()
            .enumerate()
            .map(|(index, (process, module))| self.render_row(index, process, &module, cx))
            .collect();
        let titles = ["Nome", "Processo", "Caminho", "Código do usuário", "Símbolos", "Versão"];
        let titles = cells(has_several, titles.map(SharedString::from));
        let bar = search_bar(&self.search, "module-search", "Buscar módulos", cx);
        table(bar, titles, rows, empty, cx)
    }
}
