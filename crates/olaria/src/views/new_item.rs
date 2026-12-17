//! "Adicionar novo item": categories on the left, models in the middle, preview on the right and
//! the name below, like the "Add New Item" of Visual Studio. Only shows data and emits events.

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
    dotnet::items::{Category, ItemTemplate, TemplateId},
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
    category: Category,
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
        let subscriptions = [
            cx.subscribe(&search, |this, _, event: &InputEvent, cx| match event {
                InputEvent::Change => this.filter(cx),
                InputEvent::PressEnter { .. } => this.create(cx),
                InputEvent::Focus | InputEvent::Blur => {}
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
        let category =
            offers.first().map(|offer| offer.template.category).unwrap_or(Category::Code);
        let mut this = Self {
            offers,
            category,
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
        this.filter(cx);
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

    /// Categories that have at least one model in this project.
    fn categories(&self) -> Vec<Category> {
        let offered =
            |category: &Category| self.offers.iter().any(|o| o.template.category == *category);
        Category::ALL.into_iter().filter(offered).collect()
    }

    /// A search looks at every model; without one, only the chosen category.
    fn filter(&mut self, cx: &mut Context<Self>) {
        let query = self.search.read(cx).value().trim().to_lowercase();
        let keep = |offer: &Offer| match query.is_empty() {
            true => offer.template.category == self.category,
            false => offer.template.label.to_lowercase().contains(&query),
        };
        let before = self.selected();
        self.shown = (0..self.offers.len()).filter(|&index| keep(&self.offers[index])).collect();
        self.selected = 0;
        if self.selected() != before {
            self.on_model_changed(cx);
        }
        cx.notify();
    }

    fn choose_category(&mut self, category: Category, window: &mut Window, cx: &mut Context<Self>) {
        self.category = category;
        self.search.update(cx, |search, cx| search.set_value("", window, cx));
        self.filter(cx);
    }

    fn choose(&mut self, position: usize, window: &mut Window, cx: &mut Context<Self>) {
        if position >= self.shown.len() || position == self.selected {
            return;
        }
        self.selected = position;
        self.on_model_changed_in(window, cx);
    }

    fn on_model_changed(&mut self, cx: &mut Context<Self>) {
        self.ask_preview(cx);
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

fn icon_for(template: &ItemTemplate) -> AppIcon {
    match template.category {
        Category::Code | Category::Test => AppIcon::DocumentText,
        Category::Data => AppIcon::Braces,
        Category::Web => AppIcon::Globe,
        Category::Config => AppIcon::Wrench,
    }
}

impl Render for NewItemView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (border, muted) = (theme.border, theme.muted_foreground);
        let searching = !self.search.read(cx).value().trim().is_empty();
        let categories = self.categories().into_iter().map(|category| {
            let current = category == self.category && !searching;
            Button::new(SharedString::from(format!("category-{}", category.label())))
                .ghost()
                .w_full()
                .h(ui(30.))
                .justify_start()
                .label(category.label())
                .accessibility_label(category.label())
                .when(current, |button| button.selected(true).font_semibold())
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.choose_category(category, window, cx);
                }))
        });
        let teal = accents(cx).teal;
        let models = self.shown.iter().enumerate().map(|(position, &index)| {
            let template = self.offers[index].template;
            let current = position == self.selected;
            Button::new(("model", position))
                .ghost()
                .w_full()
                .h(ui(32.))
                .rounded(cx.theme().radius)
                .accessibility_label(template.label)
                .when(current, |button| {
                    button.selected(true).border_1().border_color(cx.theme().primary)
                })
                .on_click(cx.listener(move |this, _, window, cx| this.choose(position, window, cx)))
                .child(
                    h_flex()
                        .w_full()
                        .gap_2()
                        .child(Icon::new(icon_for(template)).small().text_color(
                            match template.extension {
                                ".cs" => teal,
                                _ => muted,
                            },
                        ))
                        .child(div().flex_1().min_w_0().truncate().child(template.label))
                        .child(div().text_xs().text_color(muted).child(template.extension)),
                )
        });
        let name = self.name(cx);
        let warning = windows_warning(name.rsplit('/').next().unwrap_or(&name));
        v_flex()
            .id("new-item")
            .w_full()
            .capture_key_down(cx.listener(Self::on_key))
            .child(
                h_flex()
                    .gap_3()
                    .pb_3()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(muted)
                            .child(self.location.clone()),
                    )
                    .child(
                        div().w(ui(240.)).child(
                            Input::new(&self.search)
                                .id("new-item-search")
                                .aria_label("Buscar modelo")
                                .prefix(Icon::new(IconName::Search).small()),
                        ),
                    ),
            )
            .child(
                h_flex()
                    .h(ui(380.))
                    .items_start()
                    .border_1()
                    .border_color(border)
                    .rounded(cx.theme().radius)
                    .child(
                        v_flex()
                            .w(ui(150.))
                            .h_full()
                            .p_1()
                            .gap_0p5()
                            .border_r_1()
                            .border_color(border)
                            .children(categories),
                    )
                    .child(
                        v_flex()
                            .id("new-item-models")
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .p_1()
                            .gap_0p5()
                            .border_r_1()
                            .border_color(border)
                            .children(models)
                            .when(self.shown.is_empty(), |list| {
                                list.child(
                                    div()
                                        .p_2()
                                        .text_color(muted)
                                        .child("Nenhum modelo corresponde."),
                                )
                            })
                            .overflow_y_scrollbar(),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .p_3()
                            .gap_2()
                            .child(
                                div().text_xs().font_semibold().text_color(muted).child("Prévia"),
                            )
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
                            ),
                    ),
            )
            .child(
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
                                h_flex().gap_2().child(div().font_semibold().child("Nome")).child(
                                    div().flex_1().child(
                                        Input::new(&self.name)
                                            .id("new-item-name")
                                            .aria_label("Nome"),
                                    ),
                                ),
                            )
                            .children(self.error.clone().map(|error| {
                                div().pl(ui(44.)).text_color(cx.theme().danger).child(error)
                            }))
                            .when(self.error.is_none() && warning, |column| {
                                column.child(
                                    div()
                                        .pl(ui(44.))
                                        .text_color(cx.theme().warning)
                                        .child(WINDOWS_WARNING),
                                )
                            })
                            .when(self.error.is_none() && !warning, |column| {
                                column.child(
                                    div()
                                        .pl(ui(44.))
                                        .text_color(muted)
                                        .child("Dica: Modelos/Pedido.cs cria a pasta que faltar."),
                                )
                            }),
                    )
                    .child(
                        Button::new("new-item-cancel")
                            .outline()
                            .label("Cancelar")
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(NewItemEvent::Cancel))),
                    )
                    .child(
                        Button::new("new-item-create")
                            .primary()
                            .label("Adicionar")
                            .min_w(px(0.))
                            .on_click(cx.listener(|this, _, _, cx| this.create(cx))),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use olaria_core::dotnet::items::{catalog, template};

    #[test]
    fn icons_follow_the_category() {
        assert_eq!(icon_for(template(TemplateId::Class)), AppIcon::DocumentText);
        assert_eq!(icon_for(template(TemplateId::Json)), AppIcon::Braces);
        assert_eq!(icon_for(template(TemplateId::Html)), AppIcon::Globe);
        assert_eq!(icon_for(template(TemplateId::GitIgnore)), AppIcon::Wrench);
        assert!(!catalog().is_empty());
    }
}
