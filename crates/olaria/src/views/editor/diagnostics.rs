//! "Ferramentas de Diagnóstico" (OLARIA-055): memory, processor, snapshots and counters of the
//! program being debugged.

use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, TestSupportExt as _, Window,
    component::{
        ActiveTheme as _, Disableable as _, Icon, Selectable as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        dock::{DockPlacement, PanelEvent, panel_handle},
        h_flex,
        menu::{DropdownMenu as _, PopupMenuItem},
        scroll::ScrollableElement as _,
        tooltip::Tooltip,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
};
use olaria_core::diagnostics::heap::{readable_count, readable_size};

use super::{
    EditorView,
    charts::Chart,
    table::{cell, line, tab_panel, wide_cell},
};
use crate::{
    assets::AppIcon,
    integrations::diagnostics::{Diagnostics, Mark, Measures, Tools},
};

const MEGABYTE: f64 = 1024. * 1024.;
/// How many types the lists show: the ones that matter come first.
const MAX_TYPES: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Summary,
    Memory,
    Counters,
}

pub struct DiagnosticsPanel {
    diagnostics: Entity<Diagnostics>,
    tab: Tab,
    /// The snapshot in the list of types, and the one it is compared with.
    selected: Option<usize>,
    compared: Option<usize>,
    focus: FocusHandle,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<PanelEvent> for DiagnosticsPanel {}

impl DiagnosticsPanel {
    pub fn new(diagnostics: Entity<Diagnostics>, cx: &mut Context<Self>) -> Self {
        diagnostics.update(cx, |diagnostics, cx| diagnostics.show_counters(true, cx));
        let watching = cx.observe(&diagnostics, |this, _, cx| this.follow(cx));
        let leaving = cx.on_release(|this, cx| {
            this.diagnostics.update(cx, |diagnostics, cx| diagnostics.show_counters(false, cx));
        });
        Self {
            diagnostics,
            tab: Tab::Summary,
            selected: None,
            compared: None,
            focus: cx.focus_handle(),
            _subscriptions: [watching, leaving],
        }
    }

    /// A new snapshot shows right away, compared with the one before it.
    fn follow(&mut self, cx: &mut Context<Self>) {
        let measures = self.diagnostics.read(cx).measures();
        let last = measures.and_then(|measures| measures.snapshots.len().checked_sub(1));
        let is_new = match (last, self.selected) {
            (Some(last), Some(selected)) => selected > last || self.newest() < Some(last),
            (last, selected) => last.is_some() != selected.is_some(),
        };
        if is_new {
            self.selected = last;
            self.compared = last.and_then(|last| last.checked_sub(1));
        }
        cx.notify();
    }

    /// The newest snapshot this panel knows of.
    fn newest(&self) -> Option<usize> {
        self.selected.max(self.compared)
    }

    fn render_summary(&self, measures: &Measures, cx: &mut Context<Self>) -> gpui_kit::Div {
        let samples = &measures.samples;
        let last = samples.last().map(|(_, sample)| *sample).unwrap_or_default();
        let first = samples.first().map_or(0., |(at, _)| *at);
        let range = (first, measures.seconds.max(first + 30.));
        let peak = samples.iter().map(|(_, sample)| sample.memory).max().unwrap_or_default();
        // A round number above the peak, so that the scale does not change all the time.
        let top = ((peak as f64 / MEGABYTE * 1.15 / 50.).ceil() * 50.).max(50.);
        let (stop, collection) = (cx.theme().danger, cx.theme().warning);
        let marks: Vec<_> = measures
            .marks
            .iter()
            .map(|(at, mark)| match mark {
                Mark::Stop => (*at, stop),
                Mark::Collection => (*at, collection),
            })
            .collect();
        let points = |value: fn(&olaria_core::diagnostics::sampler::Sample) -> f64| {
            samples.iter().map(|(at, sample)| (*at, value(sample))).collect::<Vec<_>>()
        };
        let state = match (measures.is_over, self.diagnostics.read(cx).is_running()) {
            (true, _) => ", encerrada",
            (_, false) => ", programa parado",
            _ => "",
        };
        let memory = Chart {
            id: "memory-chart",
            title: "Memória do processo (MB)",
            value: format!("{:.0}", last.memory as f64 / MEGABYTE).into(),
            points: points(|sample| sample.memory as f64 / MEGABYTE),
            top,
            range,
            color: cx.theme().primary,
            is_area: true,
            marks: marks.clone(),
        };
        let stops = marks.into_iter().filter(|(_, color)| *color == stop).collect();
        let cpu = Chart {
            id: "cpu-chart",
            title: "CPU (% de todos os processadores)",
            value: format!("{:.0}", last.cpu).into(),
            points: points(|sample| sample.cpu),
            top: 100.,
            range,
            color: cx.theme().info,
            is_area: false,
            marks: stops,
        };
        let legend = |color, text: &'static str| {
            h_flex().gap_1().child(div().w(gpui_kit::px(3.)).h_3().bg(color)).child(text)
        };
        v_flex()
            .px_3()
            .py_2()
            .gap_2()
            .child(format!("{}: {:.0} s{state}", measures.name, measures.seconds))
            .child(memory.render(cx))
            .child(cpu.render(cx))
            .child(
                h_flex()
                    .gap_4()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(legend(stop, "Parada do programa"))
                    .child(legend(collection, "Coleta de lixo")),
            )
    }

    fn render_memory(&self, measures: &Measures, cx: &mut Context<Self>) -> gpui_kit::Div {
        let diagnostics = self.diagnostics.read(cx);
        let (is_taking, is_running) = (diagnostics.is_taking(), diagnostics.is_running());
        let can_take = is_running && *diagnostics.tools() == Tools::Ready;
        let problem = diagnostics.problem().cloned();
        let (border, danger) = (cx.theme().border, cx.theme().danger);
        let muted = cx.theme().muted_foreground;
        let bar = h_flex().flex_none().px_3().py_2().gap_2().child(
            Button::new("take-snapshot")
                .small()
                .outline()
                .icon(Icon::new(AppIcon::Camera))
                .label("Tirar instantâneo")
                .loading(is_taking)
                .disabled(is_taking || !can_take)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.diagnostics.update(cx, |it, cx| it.take_snapshot(cx));
                })),
        );
        let snapshots = &measures.snapshots;
        let rows: Vec<_> =
            (0..snapshots.len()).map(|it| self.render_taken(it, measures, cx)).collect();
        let empty = match (snapshots.is_empty(), is_running) {
            (false, _) => None,
            (_, true) => Some("Cada instantâneo conta os objetos da memória, por tipo."),
            (_, false) => Some("Continue o programa para tirar um instantâneo."),
        };
        let titles = taken_cells(["#", "Hora", "Objetos", "Heap"].map(SharedString::from));
        v_flex()
            .size_full()
            .child(bar)
            .children(problem.map(|text| div().px_3().pb_2().text_color(danger).child(text)))
            .children(empty.map(|text| div().px_3().text_color(muted).child(text)))
            .when(!snapshots.is_empty(), |panel| {
                panel
                    .child(titles.border_b_1().border_color(border).text_color(muted))
                    .children(rows)
                    .children(self.render_types(measures, cx))
            })
    }

    fn render_taken(
        &self,
        index: usize,
        measures: &Measures,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let snapshots = &measures.snapshots;
        let taken = &snapshots[index];
        let before = index.checked_sub(1).and_then(|before| snapshots.get(before));
        let (objects, bytes) = (taken.snapshot.objects, taken.snapshot.bytes);
        let growth = |now: u64, before: Option<u64>, shown: fn(u64) -> String| match before {
            Some(before) => format!("{} ({})", shown(now), signed(difference(now, before), shown)),
            None => shown(now),
        };
        let is_selected = self.selected == Some(index);
        let (active, hover) = (cx.theme().list_active, cx.theme().list_hover);
        taken_cells([
            (index + 1).to_string().into(),
            format!("{:.0} s", taken.at).into(),
            growth(objects, before.map(|it| it.snapshot.objects), readable_count).into(),
            growth(bytes, before.map(|it| it.snapshot.bytes), readable_size).into(),
        ])
        .id(("snapshot", index))
        .aria_label(format!("Instantâneo {}", index + 1))
        .when(is_selected, |row| row.bg(active))
        .when(!is_selected, |row| row.hover(move |row| row.bg(hover)))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.selected = Some(index);
            this.compared = index.checked_sub(1);
            cx.notify();
        }))
        .test_support()
    }

    /// The types of the chosen snapshot, or how much they grew.
    fn render_types(
        &self,
        measures: &Measures,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let selected = self.selected?;
        let now = &measures.snapshots.get(selected)?.snapshot;
        let before = self.compared.and_then(|it| Some(&measures.snapshots.get(it)?.snapshot));
        let rows: Vec<[SharedString; 3]> = match before {
            Some(before) => now
                .growth_since(before)
                .into_iter()
                .take(MAX_TYPES)
                .map(|it| {
                    let bytes = signed(it.bytes, readable_size);
                    [it.name.into(), signed(it.count, readable_count).into(), bytes.into()]
                })
                .collect(),
            None => now
                .types
                .iter()
                .take(MAX_TYPES)
                .map(|it| {
                    let count = readable_count(it.count);
                    [it.name.clone().into(), count.into(), readable_size(it.bytes).into()]
                })
                .collect(),
        };
        let (border, muted) = (cx.theme().border, cx.theme().muted_foreground);
        let label = match self.compared {
            Some(index) => SharedString::from(format!("Instantâneo {}", index + 1)),
            None => "Nenhum".into(),
        };
        let this = cx.entity();
        let (count, compared) = (measures.snapshots.len(), self.compared);
        let choice = Button::new("compare-with")
            .small()
            .outline()
            .label(label)
            .accessibility_label("Comparar com")
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                let others = (0..count).filter(|index| *index != selected).map(Some);
                for option in others.chain([None]) {
                    let this = this.clone();
                    let label = match option {
                        Some(index) => format!("Instantâneo {}", index + 1),
                        None => "Nenhum".to_owned(),
                    };
                    let item = PopupMenuItem::new(label).checked(option == compared);
                    menu = menu.item(item.on_click(move |_, _, cx| {
                        this.update(cx, |this, cx| {
                            this.compared = option;
                            cx.notify();
                        });
                    }));
                }
                menu
            });
        let titles = type_cells(["Tipo", "Contagem", "Tamanho"].map(SharedString::from));
        let rows = rows.into_iter().enumerate().map(|(index, cells)| {
            let label = format!("{}: {}, {}", cells[0], cells[1], cells[2]);
            let [name, count, bytes] = cells;
            let shown = without_namespaces(&name).into();
            type_cells([shown, count, bytes])
                .id(("type", index))
                .aria_label(label)
                .tooltip(move |window, cx| Tooltip::new(name.clone()).build(window, cx))
                .test_support()
        });
        Some(
            v_flex()
                .flex_1()
                .min_h_0()
                .child(
                    h_flex()
                        .flex_none()
                        .px_3()
                        .py_2()
                        .gap_2()
                        .border_t_1()
                        .border_color(border)
                        .child(format!("Comparar o {} com", selected + 1))
                        .child(choice),
                )
                .child(titles.border_b_1().border_color(border).text_color(muted))
                .child(v_flex().flex_1().min_h_0().overflow_y_scrollbar().children(rows)),
        )
    }
}

/// The offer to download the tools of .NET, or how it is going.
pub(super) fn tools_notice<T>(
    diagnostics: &Entity<Diagnostics>,
    cx: &Context<T>,
) -> Option<impl IntoElement + use<T>> {
    let (text, button): (SharedString, _) = match diagnostics.read(cx).tools() {
        Tools::Ready => return None,
        Tools::Missing => {
            let text = "Instantâneos, contadores e o perfil de CPU usam as ferramentas oficiais \
                        do .NET (cerca de 120 MB, baixadas uma vez).";
            (text.into(), Some("Instalar"))
        }
        Tools::Installing(line) => (line.clone(), None),
        Tools::Failed(error) => {
            (format!("Não foi possível baixar: {error}").into(), Some("Tentar de novo"))
        }
    };
    let diagnostics = diagnostics.clone();
    let install = move |label| {
        Button::new("install-tools").small().primary().label(label).on_click(move |_, _, cx| {
            diagnostics.update(cx, |diagnostics, cx| diagnostics.install(cx));
        })
    };
    Some(
        h_flex()
            .id("tools-notice")
            .aria_label(text.clone())
            .flex_none()
            .px_3()
            .py_2()
            .gap_2()
            .bg(cx.theme().info.opacity(0.12))
            .border_b_1()
            .border_color(cx.theme().border)
            .child(div().flex_1().min_w_0().child(text))
            .children(button.map(install))
            .test_support(),
    )
}

/// `System.Collections.Generic.List<System.Byte[]>` as `List<Byte[]>`: the panel is narrow.
fn without_namespaces(name: &str) -> String {
    let mut short = String::new();
    let mut part = String::new();
    for letter in name.chars() {
        match letter {
            '.' => part.clear(),
            _ if letter.is_alphanumeric() || letter == '_' => part.push(letter),
            _ => {
                short.push_str(&std::mem::take(&mut part));
                short.push(letter);
            }
        }
    }
    short + &part
}

fn difference(now: u64, before: u64) -> i64 {
    let signed = |value: u64| i64::try_from(value).unwrap_or(i64::MAX);
    signed(now) - signed(before)
}

fn signed(value: i64, shown: fn(u64) -> String) -> String {
    let sign = if value < 0 { "-" } else { "+" };
    format!("{sign}{}", shown(value.unsigned_abs()))
}

fn taken_cells([number, time, objects, bytes]: [SharedString; 4]) -> gpui_kit::Div {
    line(24.)
        .px_3()
        .child(cell(12., number))
        .child(cell(34., time))
        .child(wide_cell(objects))
        .child(cell(128., bytes))
}

fn type_cells([name, count, bytes]: [SharedString; 3]) -> gpui_kit::Div {
    line(24.).px_3().child(wide_cell(name)).child(cell(70., count)).child(cell(80., bytes))
}

/// The names and the values of the counters.
pub(super) fn counter_rows(rows: Vec<(&'static str, String)>) -> gpui_kit::Div {
    v_flex().w_full().py_1().children(rows.into_iter().map(|(label, value)| {
        line(26.)
            .px_3()
            .child(wide_cell(label.into()))
            .child(value.clone())
            .id(label)
            .aria_label(format!("{label}: {value}"))
            .test_support()
    }))
}

tab_panel!(DiagnosticsPanel, "diagnostics", "Diagnóstico");

impl Focusable for DiagnosticsPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for DiagnosticsPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tabs = [
            (Tab::Summary, "diagnostics-summary", "Resumo"),
            (Tab::Memory, "diagnostics-memory", "Uso de Memória"),
            (Tab::Counters, "diagnostics-counters", "Contadores"),
        ];
        let tabs = tabs.map(|(tab, id, label)| {
            Button::new(id).small().ghost().label(label).selected(self.tab == tab).on_click(
                cx.listener(move |this, _, _, cx| {
                    this.tab = tab;
                    cx.notify();
                }),
            )
        });
        let muted = cx.theme().muted_foreground;
        let hint = |text: &'static str| div().px_3().py_2().text_color(muted).child(text);
        let measures = self.diagnostics.read(cx).measures().cloned();
        let content = match (self.tab, measures) {
            (_, None) => hint("Inicie a depuração (F5) para medir o programa."),
            (Tab::Summary, Some(measures)) => self.render_summary(&measures, cx),
            (Tab::Memory, Some(measures)) => self.render_memory(&measures, cx),
            (Tab::Counters, Some(measures)) => match measures.counters.rows() {
                rows if rows.is_empty() => {
                    hint("Os contadores aparecem alguns segundos depois que o programa roda.")
                }
                rows => counter_rows(rows),
            },
        };
        v_flex()
            .size_full()
            .track_focus(&self.focus)
            .child(
                h_flex()
                    .flex_none()
                    .px_2()
                    .py_1()
                    .gap_1()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .children(tabs),
            )
            .children(tools_notice(&self.diagnostics, cx))
            .child(div().flex_1().min_h_0().child(content))
    }
}

impl EditorView {
    /// "Mostrar Ferramentas de Diagnóstico": beside the code.
    pub fn show_diagnostics(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let open = self.diagnostics_panel.as_ref().and_then(|panel| panel.upgrade());
        let panel = open.unwrap_or_else(|| {
            let panel = cx.new(|cx| DiagnosticsPanel::new(self.diagnostics.clone(), cx));
            self.diagnostics_panel = Some(panel.downgrade());
            self.dock.update(cx, |dock, cx| {
                let handle = panel_handle(panel.clone());
                dock.add_panel_view(handle, DockPlacement::Right, None, window, cx);
            });
            panel
        });
        self.show_panel(&panel, DockPlacement::Right, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortens_the_names_of_types() {
        let name = "System.Collections.Generic.Dictionary<System.String,Loja.Forno+Peca[]>";
        assert_eq!(without_namespaces(name), "Dictionary<String,Forno+Peca[]>");
        assert_eq!(without_namespaces("Forno"), "Forno");
    }

    #[test]
    fn differences_have_a_sign() {
        assert_eq!(signed(difference(3, 5), readable_count), "-2");
        assert_eq!(signed(difference(5, 3), readable_count), "+2");
    }
}
