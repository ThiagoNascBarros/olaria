//! "Adicionar novo item" in the layout of the "Add New Item" of Visual Studio: the tree of
//! template groups on the left, the models with their icons in the middle, search, description
//! and preview on the right, and the name below. Only shows data and emits events.

use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, InteractiveElement as _, IntoElement,
    KeyDownEvent, ParentElement as _, Render, SharedString, Styled as _, Subscription, Window,
    component::{
        ActiveTheme as _, Icon, IconName, Selectable as _, Sizable as _, StyledExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{Input, InputEvent, InputState},
        scroll::ScrollableElement as _,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    px,
};
use olaria_core::{
    dotnet::items::{Category, ItemTemplate, TemplateId, groups, in_group},
    files::{names::WINDOWS_WARNING, windows_warning},
};

use crate::{
    assets::AppIcon,
    theme::{accents, editor_background, ui},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NewItemEvent {
    /// The text of the model with this name is needed for [`NewItemView::set_preview`].
    Preview {
        template: TemplateId,
        name: String,
    },
    Create {
        template: TemplateId,
        name: String,
    },
    Cancel,
}

/// A model and the name it suggests in the destination folder.
#[derive(Debug, Clone)]
pub struct Offer {
    pub template: &'static ItemTemplate,
    pub suggested: String,
}

pub struct NewItemView {
    offers: Vec<Offer>,
    /// Node of the tree whose models are listed, such as `C#/Dados`.
    group: &'static str,
    /// Nodes with their children hidden.
    collapsed: Vec<&'static str>,
    /// Indexes into `offers` of the models on screen.
    shown: Vec<usize>,
    /// Position in `shown`.
    selected: usize,
    search: Entity<InputState>,
    name: Entity<InputState>,
    /// The name was typed by the user: choosing another model keeps it.
    name_edited: bool,
    /// Where the item goes, as the title shows it.
    location: SharedString,
    preview: SharedString,
    error: Option<SharedString>,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<NewItemEvent> for NewItemView {}

impl NewItemView {
    pub fn new(
        offers: Vec<Offer>,
        location: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let first = offers.first().map(|offer| offer.suggested.clone()).unwrap_or_default();
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Buscar modelo"));
        let name = cx.new(|cx| InputState::new(window, cx).default_value(first));
        let subscriptions =
            [
                cx.subscribe_in(&search, window, |this, _, event: &InputEvent, window, cx| {
                    match event {
                        InputEvent::Change => this.filter(window, cx),
                        InputEvent::PressEnter { .. } => this.create(cx),
                        InputEvent::Focus | InputEvent::Blur => {}
                    }
                }),
                cx.subscribe(&name, |this, _, event: &InputEvent, cx| match event {
                    InputEvent::Change => {
                        this.name_edited = true;
                        this.ask_preview(cx);
                    }
                    InputEvent::PressEnter { .. } => this.create(cx),
                    InputEvent::Focus | InputEvent::Blur => {}
                }),
            ];
        name.update(cx, |name, cx| {
            name.focus(window, cx);
            name.select_all(window, cx);
        });
        let mut this = Self {
            offers,
            group: "C#",
            collapsed: Vec::new(),
            shown: Vec::new(),
            selected: 0,
            search,
            name,
            name_edited: false,
            location: location.into(),
            preview: SharedString::default(),
            error: None,
            _subscriptions: subscriptions,
        };
        this.filter(window, cx);
        this
    }

    pub fn set_preview(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.preview = text.into();
        cx.notify();
    }

    pub fn set_error(&mut self, error: Option<String>, cx: &mut Context<Self>) {
        self.error = error.map(Into::into);
        cx.notify();
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub fn selected(&self) -> Option<TemplateId> {
        self.current().map(|offer| offer.template.id)
    }

    pub fn name(&self, cx: &gpui_kit::App) -> String {
        self.name.read(cx).value().trim().to_owned()
    }

    fn current(&self) -> Option<&Offer> {
        self.shown.get(self.selected).map(|&index| &self.offers[index])
    }

    /// Nodes of the tree with models in this project, without those inside a collapsed one.
    fn visible_groups(&self) -> Vec<&'static str> {
        let templates: Vec<_> = self.offers.iter().map(|offer| offer.template).collect();
        let hidden = |group: &&str| {
            self.collapsed
                .iter()
                .any(|closed| group.strip_prefix(closed).is_some_and(|rest| rest.starts_with('/')))
        };
        let all = groups(&templates);
        all.iter().copied().filter(|group| !hidden(group)).collect()
    }

    fn has_children(&self, group: &str) -> bool {
        let templates: Vec<_> = self.offers.iter().map(|offer| offer.template).collect();
        let below = format!("{group}/");
        groups(&templates).iter().any(|other| other.starts_with(&below))
    }

    /// A search looks at every model; without one, only the chosen category.
    fn filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = self.search.read(cx).value().trim().to_lowercase();
        let keep = |offer: &Offer| match query.is_empty() {
            true => in_group(offer.template, self.group),
            false => offer.template.label.to_lowercase().contains(&query),
        };
        let before = self.selected();
        self.shown = (0..self.offers.len()).filter(|&index| keep(&self.offers[index])).collect();
        self.selected = 0;
        // A new model suggests its name here too, as when the user picks it with the arrows.
        if self.selected() != before {
            self.on_model_changed_in(window, cx);
        }
        cx.notify();
    }

    /// Like the tree of Visual Studio: a click selects the node, and a click on the selected
    /// node opens or closes it.
    fn choose_group(&mut self, group: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        if group == self.group && self.has_children(group) {
            match self.collapsed.iter().position(|closed| *closed == group) {
                Some(index) => drop(self.collapsed.remove(index)),
                None => self.collapsed.push(group),
            }
        }
        self.group = group;
        self.search.update(cx, |search, cx| search.set_value("", window, cx));
        self.filter(window, cx);
    }

    fn choose(&mut self, position: usize, window: &mut Window, cx: &mut Context<Self>) {
        if position >= self.shown.len() || position == self.selected {
            return;
        }
        self.selected = position;
        self.on_model_changed_in(window, cx);
    }

    /// Another model suggests its own name, unless the user already typed one.
    fn on_model_changed_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.name_edited
            && let Some(suggested) = self.current().map(|offer| offer.suggested.clone())
        {
            self.name.update(cx, |name, cx| name.set_value(suggested, window, cx));
            // Setting the value counts as typing; it was not.
            self.name_edited = false;
        }
        self.ask_preview(cx);
        cx.notify();
    }

    fn ask_preview(&mut self, cx: &mut Context<Self>) {
        self.error = None;
        if let Some(template) = self.selected() {
            cx.emit(NewItemEvent::Preview { template, name: self.name(cx) });
        }
        cx.notify();
    }

    fn create(&mut self, cx: &mut Context<Self>) {
        if let Some(template) = self.selected() {
            cx.emit(NewItemEvent::Create { template, name: self.name(cx) });
        }
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let last = self.shown.len().saturating_sub(1);
        let position = match event.keystroke.key.as_str() {
            "down" if self.selected < last => self.selected + 1,
            "up" if self.selected > 0 => self.selected - 1,
            "escape" => {
                cx.emit(NewItemEvent::Cancel);
                return;
            }
            _ => return,
        };
        cx.stop_propagation();
        self.choose(position, window, cx);
    }
}

/// The Fluent icon closest to the one Visual Studio shows for the model.
fn icon_for(template: &ItemTemplate) -> AppIcon {
    match template.id {
        TemplateId::Class
        | TemplateId::Record
        | TemplateId::Struct
        | TemplateId::StaticClass
        | TemplateId::ApiController
        | TemplateId::MvcController => AppIcon::CodeCs,
        TemplateId::Interface => AppIcon::PlugConnected,
        TemplateId::Enum => AppIcon::NumberedList,
        TemplateId::EmptyCode => AppIcon::DocumentCs,
        TemplateId::Resources => AppIcon::DocumentTable,
        TemplateId::Json | TemplateId::GlobalJson => AppIcon::Braces,
        TemplateId::Xml => AppIcon::Code,
        TemplateId::Text => AppIcon::DocumentText,
        TemplateId::AppSettings | TemplateId::EditorConfig => AppIcon::DocumentSettings,
        TemplateId::RazorComponent => AppIcon::Mention,
        TemplateId::RazorPage | TemplateId::MvcView => AppIcon::DocumentMention,
        TemplateId::Html => AppIcon::DocumentGlobe,
        TemplateId::Css => AppIcon::DocumentCss,
        TemplateId::JavaScript => AppIcon::DocumentJavaScript,
        TemplateId::Http => AppIcon::GlobeArrow,
        TemplateId::TestClass => AppIcon::Beaker,
        TemplateId::GitIgnore => AppIcon::Branch,
        TemplateId::NugetConfig => AppIcon::Cube,
        TemplateId::BuildProps | TemplateId::BuildTargets => AppIcon::DocumentCode,
    }
}

impl NewItemView {
    fn tree(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let searching = !self.search.read(cx).value().trim().is_empty();
        let muted = cx.theme().muted_foreground;
        let rows = self.visible_groups().into_iter().map(|group| {
            let depth = group.matches('/').count();
            let label = group.rsplit('/').next().unwrap_or(group);
            let current = group == self.group && !searching;
            let chevron = self.has_children(group).then(|| match self.collapsed.contains(&group) {
                true => IconName::ChevronRight,
                false => IconName::ChevronDown,
            });
            Button::new(SharedString::from(format!("group-{group}")))
                .ghost()
                .w_full()
                .h(ui(26.))
                .justify_start()
                .accessibility_label(label)
                .when(current, |button| button.selected(true).font_semibold())
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.choose_group(group, window, cx);
                }))
                .child(
                    h_flex()
                        .w_full()
                        .gap_1()
                        .pl(ui(16. * depth as f32))
                        .child(div().w(ui(14.)).flex_none().children(
                            chevron.map(|icon| Icon::new(icon).xsmall().text_color(muted)),
                        ))
                        .child(label),
                )
        });
        v_flex()
            .id("new-item-groups")
            .w(ui(210.))
            .flex_none()
            .h_full()
            .p_1()
            .gap_px()
            .border_r_1()
            .border_color(cx.theme().border)
            .children(rows)
            .overflow_y_scrollbar()
    }

    fn models(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = accents(cx);
        let muted = cx.theme().muted_foreground;
        let rows = self.shown.iter().enumerate().map(|(position, &index)| {
            let template = self.offers[index].template;
            let current = position == self.selected;
            let color = match template.category {
                _ if template.extension == ".cs" => colors.teal,
                Category::Code | Category::Test => colors.teal,
                Category::Web => colors.blue,
                Category::Data => colors.olive,
                Category::Config => muted,
            };
            Button::new(("model", position))
                .ghost()
                .w_full()
                .h(ui(40.))
                .rounded(cx.theme().radius)
                .accessibility_label(template.label)
                .when(current, |button| {
                    button.selected(true).border_1().border_color(cx.theme().primary)
                })
                .on_click(cx.listener(move |this, _, window, cx| this.choose(position, window, cx)))
                .child(
                    h_flex()
                        .w_full()
                        .px_1()
                        .gap_3()
                        .child(Icon::new(icon_for(template)).size(ui(26.)).text_color(color))
                        .child(div().flex_1().min_w_0().truncate().child(template.label))
                        .child(div().text_color(muted).child("C#")),
                )
        });
        v_flex()
            .id("new-item-models")
            .flex_1()
            .min_w(ui(240.))
            .h_full()
            .p_1()
            .gap_px()
            .border_r_1()
            .border_color(cx.theme().border)
            .children(rows)
            .when(self.shown.is_empty(), |list| {
                list.child(div().p_2().text_color(muted).child("Nenhum modelo corresponde."))
            })
            .overflow_y_scrollbar()
    }

    /// Search on top, then the type, the description and the preview, as in Visual Studio.
    fn details(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (border, muted) = (theme.border, theme.muted_foreground);
        let description = self.current().map(|offer| offer.template.description());
        v_flex()
            .flex_basis(ui(300.))
            .flex_shrink(1.)
            .min_w(ui(180.))
            .h_full()
            .p_3()
            .gap_2()
            .child(
                Input::new(&self.search)
                    .id("new-item-search")
                    .aria_label("Buscar modelo")
                    .suffix(Icon::new(IconName::Search).small().text_color(muted)),
            )
            .child(h_flex().gap_1().child(div().text_color(muted).child("Tipo:")).child("C#"))
            .children(description.map(|text| div().whitespace_normal().child(text)))
            .child(div().pt_1().text_xs().font_semibold().text_color(muted).child("Prévia"))
            .child(
                div()
                    .id("new-item-preview")
                    .flex_1()
                    .w_full()
                    .p_2()
                    .bg(editor_background(cx))
                    .border_1()
                    .border_color(border)
                    .rounded(cx.theme().radius)
                    .font_family("Cascadia Code")
                    .text_xs()
                    .whitespace_normal()
                    .child(match self.preview.is_empty() {
                        true => SharedString::from("(arquivo vazio)"),
                        false => self.preview.clone(),
                    })
                    .overflow_y_scrollbar(),
            )
    }

    fn name_row(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let name = self.name(cx);
        let warning = windows_warning(name.rsplit('/').next().unwrap_or(&name));
        let note = |text: SharedString, color| div().pl(ui(52.)).text_color(color).child(text);
        let note = match (&self.error, warning) {
            (Some(error), _) => note(error.clone(), cx.theme().danger),
            (None, true) => note(WINDOWS_WARNING.into(), cx.theme().warning),
            (None, false) => note("Dica: Modelos/Pedido.cs cria a pasta que faltar.".into(), muted),
        };
        h_flex()
            .pt_3()
            .gap_3()
            .items_start()
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(
                        h_flex()
                            .gap_2()
                            .child(div().flex_none().font_semibold().child("Nome:"))
                            .child(div().flex_1().child(
                                Input::new(&self.name).id("new-item-name").aria_label("Nome"),
                            )),
                    )
                    .child(note),
            )
            .child(
                Button::new("new-item-create")
                    .primary()
                    .label("Adicionar")
                    .min_w(px(0.))
                    .on_click(cx.listener(|this, _, _, cx| this.create(cx))),
            )
            .child(
                Button::new("new-item-cancel")
                    .outline()
                    .label("Cancelar")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(NewItemEvent::Cancel))),
            )
    }
}

impl Render for NewItemView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        v_flex()
            .id("new-item")
            .w_full()
            .capture_key_down(cx.listener(Self::on_key))
            .child(div().pb_3().truncate().text_color(muted).child(self.location.clone()))
            .child(
                h_flex()
                    .h(ui(440.))
                    .items_start()
                    .border_1()
                    .border_color(border)
                    .rounded(cx.theme().radius)
                    .child(self.tree(cx))
                    .child(self.models(cx))
                    .child(self.details(cx)),
            )
            .child(self.name_row(cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use olaria_core::dotnet::items::{catalog, template};

    #[test]
    fn icons_follow_visual_studio() {
        assert_eq!(icon_for(template(TemplateId::Class)), AppIcon::CodeCs);
        assert_eq!(icon_for(template(TemplateId::ApiController)), AppIcon::CodeCs);
        assert_eq!(icon_for(template(TemplateId::Interface)), AppIcon::PlugConnected);
        assert_eq!(icon_for(template(TemplateId::RazorComponent)), AppIcon::Mention);
        assert_eq!(icon_for(template(TemplateId::EmptyCode)), AppIcon::DocumentCs);
        assert!(!catalog().is_empty());
    }
}
