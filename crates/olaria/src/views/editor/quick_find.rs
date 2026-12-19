//! Quick find and replace bar, over the top right corner of the editor, as in Visual Studio.

use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString, Styled as _,
    Subscription, WeakEntity, Window,
    component::{
        ActiveTheme as _, Icon, IconName, Sizable as _,
        button::{Button, ButtonVariants as _, Toggle},
        h_flex,
        input::{Input, InputEvent, InputState},
        menu::{DropdownMenu as _, PopupMenuItem},
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
};
use olaria_core::editing::search::SearchQuery;

use crate::{
    actions::{
        CloseQuickFind, QuickReplaceAll, QuickReplaceNext, ToggleMatchCase, TogglePreserveCase,
        ToggleRegex, ToggleWholeWord,
    },
    assets::AppIcon,
    theme::ui,
};

/// How many searches and replacements the lists keep.
const HISTORY: usize = 20;

/// Where the bar looks, in the order of Visual Studio's list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum QuickScope {
    #[default]
    Document,
    Selection,
    OpenDocuments,
    Project,
    Solution,
}

impl QuickScope {
    pub const ALL: [Self; 5] =
        [Self::Document, Self::Selection, Self::OpenDocuments, Self::Project, Self::Solution];

    pub fn label(self) -> &'static str {
        match self {
            Self::Document => "Documento atual",
            Self::Selection => "Seleção",
            Self::OpenDocuments => "Todos os documentos abertos",
            Self::Project => "Projeto atual",
            Self::Solution => "Solução inteira",
        }
    }

    /// Searches more than the current document.
    pub fn is_many_files(self) -> bool {
        matches!(self, Self::OpenDocuments | Self::Project | Self::Solution)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuickFindEvent {
    /// The query, an option or the scope changed.
    Changed,
    Next,
    Previous,
    ReplaceNext,
    ReplaceAll,
    Close,
}

/// What the bar shows next to the arrows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum QuickStatus {
    #[default]
    Empty,
    /// Position of the current match, starting at 1, or 0 when the cursor is between matches.
    Count {
        current: usize,
        total: usize,
    },
    /// Matches in other files, counted when the user goes there.
    Elsewhere,
    Error(SharedString),
    /// After "Replace all" in the document.
    Replaced(usize),
}

pub struct QuickFind {
    find: Entity<InputState>,
    replace: Entity<InputState>,
    match_case: bool,
    whole_word: bool,
    regex: bool,
    preserve_case: bool,
    replace_mode: bool,
    scope: QuickScope,
    status: QuickStatus,
    finds: Vec<String>,
    replacements: Vec<String>,
    focus_handle: FocusHandle,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<QuickFindEvent> for QuickFind {}

impl QuickFind {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let find = cx.new(|cx| InputState::new(window, cx).placeholder("Localizar"));
        let replace = cx.new(|cx| InputState::new(window, cx).placeholder("Substituir"));
        let subscriptions = [
            cx.subscribe(&find, |this, _, event: &InputEvent, cx| match event {
                InputEvent::Change => cx.emit(QuickFindEvent::Changed),
                InputEvent::PressEnter { shift, .. } => {
                    this.remember_find(cx);
                    cx.emit(if *shift { QuickFindEvent::Previous } else { QuickFindEvent::Next });
                }
                InputEvent::Focus | InputEvent::Blur => {}
            }),
            cx.subscribe(&replace, |this, _, event: &InputEvent, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    this.remember_replacement(cx);
                    cx.emit(QuickFindEvent::ReplaceNext);
                }
            }),
        ];
        Self {
            find,
            replace,
            match_case: false,
            whole_word: false,
            regex: false,
            preserve_case: false,
            replace_mode: false,
            scope: QuickScope::Document,
            status: QuickStatus::Empty,
            finds: Vec::new(),
            replacements: Vec::new(),
            focus_handle: cx.focus_handle(),
            _subscriptions: subscriptions,
        }
    }

    /// Shows the bar with the focus on the search field and its text selected. `text`, from the
    /// editor's selection or the word at the cursor, becomes the search.
    pub fn start(
        &mut self,
        replace_mode: bool,
        text: Option<String>,
        scope: QuickScope,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.replace_mode = replace_mode;
        self.scope = scope;
        self.find.update(cx, |find, cx| {
            if let Some(text) = text.filter(|text| !text.is_empty() && !text.contains('\n')) {
                find.set_value(text, window, cx);
            }
            find.focus(window, cx);
            find.select_all(window, cx);
        });
        cx.emit(QuickFindEvent::Changed);
        cx.notify();
    }

    /// Takes the search from another tab, when a search in many files moves on to this one.
    pub fn continue_with(
        &mut self,
        query: &SearchQuery,
        scope: QuickScope,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        (self.match_case, self.whole_word, self.regex, self.preserve_case) =
            (query.match_case, query.whole_word, query.regex, query.preserve_case);
        self.scope = scope;
        self.find.update(cx, |find, cx| find.set_value(query.text.clone(), window, cx));
        cx.notify();
    }

    pub fn is_replace_mode(&self) -> bool {
        self.replace_mode
    }

    pub fn scope(&self) -> QuickScope {
        self.scope
    }

    pub fn set_scope(&mut self, scope: QuickScope, cx: &mut Context<Self>) {
        if self.scope != scope {
            self.scope = scope;
            cx.emit(QuickFindEvent::Changed);
            cx.notify();
        }
    }

    pub fn query(&self, cx: &App) -> SearchQuery {
        SearchQuery {
            text: self.find.read(cx).value().into(),
            match_case: self.match_case,
            whole_word: self.whole_word,
            regex: self.regex,
            preserve_case: self.preserve_case,
            ..SearchQuery::default()
        }
    }

    pub fn replacement(&self, cx: &App) -> String {
        self.replace.read(cx).value().into()
    }

    pub fn set_status(&mut self, status: QuickStatus, cx: &mut Context<Self>) {
        if self.status != status {
            self.status = status;
            cx.notify();
        }
    }

    pub fn status(&self) -> &QuickStatus {
        &self.status
    }

    pub fn focus_find(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.find.update(cx, |find, cx| find.focus(window, cx));
    }

    /// Keeps the search in the history, as pressing Enter or going to a match does.
    pub fn remember_find(&mut self, cx: &App) {
        let text = self.find.read(cx).value().to_string();
        remember(&mut self.finds, text);
    }

    pub fn remember_replacement(&mut self, cx: &App) {
        self.remember_find(cx);
        let text = self.replace.read(cx).value().to_string();
        remember(&mut self.replacements, text);
    }

    fn toggle(&mut self, set: fn(&mut Self), cx: &mut Context<Self>) {
        set(self);
        cx.emit(QuickFindEvent::Changed);
        cx.notify();
    }

    fn toggle_button(
        &self,
        id: &'static str,
        label: &'static str,
        tooltip: &'static str,
        checked: bool,
        set: fn(&mut Self),
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        Toggle::new(id)
            .xsmall()
            .label(label)
            .tooltip(tooltip)
            .checked(checked)
            .on_click(cx.listener(move |this, _: &bool, _, cx| this.toggle(set, cx)))
    }

    fn icon_button(
        &self,
        id: &'static str,
        icon: AppIcon,
        tooltip: &'static str,
        event: QuickFindEvent,
        cx: &mut Context<Self>,
    ) -> Button {
        Button::new(id).ghost().xsmall().icon(Icon::new(icon)).tooltip(tooltip).on_click(
            cx.listener(move |this, _, _, cx| {
                if matches!(event, QuickFindEvent::ReplaceNext | QuickFindEvent::ReplaceAll) {
                    this.remember_replacement(cx);
                } else {
                    this.remember_find(cx);
                }
                cx.emit(event.clone());
            }),
        )
    }

    /// Recent entries of a field, if there are any.
    fn history_menu(
        &self,
        id: &'static str,
        field: Entity<InputState>,
        items: &[String],
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        if items.is_empty() {
            return None;
        }
        let items = items.to_vec();
        let this: WeakEntity<Self> = cx.entity().downgrade();
        Some(
            Button::new(id)
                .ghost()
                .xsmall()
                .icon(Icon::new(IconName::ChevronDown).size(ui(10.)))
                .tooltip("Buscas recentes")
                .dropdown_menu(move |mut menu, _, _| {
                    for text in &items {
                        let (field, this, text) = (field.clone(), this.clone(), text.clone());
                        let item =
                            PopupMenuItem::new(text.clone()).on_click(move |_, window, cx| {
                                field.update(cx, |field, cx| {
                                    field.set_value(text.clone(), window, cx)
                                });
                                this.update(cx, |_, cx| cx.emit(QuickFindEvent::Changed)).ok();
                            });
                        menu = menu.item(item);
                    }
                    menu
                }),
        )
    }

    fn render_scope(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let current = self.scope;
        let this = cx.entity().downgrade();
        Button::new("quick-scope")
            .ghost()
            .xsmall()
            .label(current.label())
            .accessibility_label(format!("Escopo: {}", current.label()))
            .tooltip("Onde procurar")
            .dropdown_menu(move |mut menu, _, _| {
                for scope in QuickScope::ALL {
                    let this = this.clone();
                    let item = PopupMenuItem::new(scope.label())
                        .checked(scope == current)
                        .on_click(move |_, _, cx| {
                            this.update(cx, |this, cx| this.set_scope(scope, cx)).ok();
                        });
                    menu = menu.item(item);
                }
                menu
            })
    }

    fn render_status(&self, cx: &App) -> Option<impl IntoElement + use<>> {
        let muted = cx.theme().muted_foreground;
        let text: SharedString = match &self.status {
            QuickStatus::Empty | QuickStatus::Error(_) => return None,
            QuickStatus::Count { total: 0, .. } => "Nenhum resultado".into(),
            QuickStatus::Count { current: 0, total } => format!("? de {total}").into(),
            QuickStatus::Count { current, total } => format!("{current} de {total}").into(),
            QuickStatus::Elsewhere => "Em outros arquivos".into(),
            QuickStatus::Replaced(1) => "1 substituída".into(),
            QuickStatus::Replaced(count) => format!("{count} substituídas").into(),
        };
        let none = matches!(self.status, QuickStatus::Count { total: 0, .. });
        Some(
            div()
                .text_xs()
                .when(none, |text| text.text_color(cx.theme().danger))
                .when(!none, |text| text.text_color(muted))
                .child(text),
        )
    }
}

fn remember(list: &mut Vec<String>, text: String) {
    if text.is_empty() {
        return;
    }
    list.retain(|item| *item != text);
    list.insert(0, text);
    list.truncate(HISTORY);
}

impl Focusable for QuickFind {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for QuickFind {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (popover, border, radius) = (cx.theme().popover, cx.theme().border, cx.theme().radius);
        let error = match &self.status {
            QuickStatus::Error(message) => Some(message.clone()),
            _ => None,
        };
        let find_history =
            self.history_menu("quick-find-history", self.find.clone(), &self.finds.clone(), cx);
        let replace_history = self.history_menu(
            "quick-replace-history",
            self.replace.clone(),
            &self.replacements.clone(),
            cx,
        );
        let find = Input::new(&self.find)
            .id("quick-find-text")
            .xsmall()
            .aria_label("Localizar")
            .when(error.is_some(), |input| input.border_color(cx.theme().danger))
            .when_some(find_history, |input, menu| input.suffix(menu));
        let replace_row = self.replace_mode.then(|| {
            h_flex()
                .gap_0p5()
                .child(
                    div().flex_1().min_w_0().child(
                        Input::new(&self.replace)
                            .id("quick-replace-text")
                            .xsmall()
                            .aria_label("Substituir")
                            .when_some(replace_history, |input, menu| input.suffix(menu)),
                    ),
                )
                .child(
                    Toggle::new("quick-preserve")
                        .xsmall()
                        .icon(Icon::new(AppIcon::PreserveCase))
                        .tooltip("Preservar maiúsculas (Alt+V)")
                        .checked(self.preserve_case)
                        .on_click(cx.listener(|this, _: &bool, _, cx| {
                            this.toggle(|this| this.preserve_case = !this.preserve_case, cx);
                        })),
                )
                .child(self.icon_button(
                    "quick-replace-next",
                    AppIcon::ReplaceNext,
                    "Substituir próximo (Alt+R)",
                    QuickFindEvent::ReplaceNext,
                    cx,
                ))
                .child(self.icon_button(
                    "quick-replace-all",
                    AppIcon::ReplaceAll,
                    "Substituir todos (Alt+A)",
                    QuickFindEvent::ReplaceAll,
                    cx,
                ))
        });
        let expand = Button::new("quick-expand")
            .ghost()
            .xsmall()
            .icon(Icon::new(match self.replace_mode {
                true => IconName::ChevronDown,
                false => IconName::ChevronRight,
            }))
            .tooltip(match self.replace_mode {
                true => "Só localizar (Ctrl+F)",
                false => "Mostrar substituir (Ctrl+H)",
            })
            .on_click(cx.listener(|this, _, _, cx| {
                this.replace_mode = !this.replace_mode;
                cx.notify();
            }));
        h_flex()
            .key_context("QuickFind")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|this, _: &ToggleMatchCase, _, cx| {
                this.toggle(|this| this.match_case = !this.match_case, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleWholeWord, _, cx| {
                this.toggle(|this| this.whole_word = !this.whole_word, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleRegex, _, cx| {
                this.toggle(|this| this.regex = !this.regex, cx);
            }))
            .on_action(cx.listener(|this, _: &TogglePreserveCase, _, cx| {
                this.toggle(|this| this.preserve_case = !this.preserve_case, cx);
            }))
            .on_action(cx.listener(|this, _: &QuickReplaceNext, _, cx| {
                if this.replace_mode {
                    this.remember_replacement(cx);
                    cx.emit(QuickFindEvent::ReplaceNext);
                }
            }))
            .on_action(cx.listener(|this, _: &QuickReplaceAll, _, cx| {
                if this.replace_mode {
                    this.remember_replacement(cx);
                    cx.emit(QuickFindEvent::ReplaceAll);
                }
            }))
            .on_action(cx.listener(|_, _: &CloseQuickFind, _, cx| cx.emit(QuickFindEvent::Close)))
            .w(ui(440.))
            .p_1p5()
            .gap_1()
            .items_start()
            .bg(popover)
            .border_1()
            .border_color(border)
            .rounded(radius)
            .shadow_md()
            .child(expand)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(
                        h_flex()
                            .gap_0p5()
                            .child(div().flex_1().min_w_0().child(find))
                            .child(self.toggle_button(
                                "quick-case",
                                "Aa",
                                "Diferenciar maiúsculas (Alt+C)",
                                self.match_case,
                                |this| this.match_case = !this.match_case,
                                cx,
                            ))
                            .child(self.toggle_button(
                                "quick-word",
                                "ab",
                                "Palavra inteira (Alt+W)",
                                self.whole_word,
                                |this| this.whole_word = !this.whole_word,
                                cx,
                            ))
                            .child(self.toggle_button(
                                "quick-regex",
                                ".*",
                                "Expressão regular (Alt+E)",
                                self.regex,
                                |this| this.regex = !this.regex,
                                cx,
                            )),
                    )
                    .children(replace_row)
                    .children(error.map(|message| {
                        div().text_xs().text_color(cx.theme().danger).child(message)
                    }))
                    .child(
                        h_flex()
                            .gap_1()
                            .child(self.render_scope(cx))
                            .child(div().flex_1())
                            .children(self.render_status(cx))
                            .child(self.icon_button(
                                "quick-previous",
                                AppIcon::ArrowUp,
                                "Anterior (Shift+F3)",
                                QuickFindEvent::Previous,
                                cx,
                            ))
                            .child(self.icon_button(
                                "quick-next",
                                AppIcon::ArrowDown,
                                "Próximo (F3)",
                                QuickFindEvent::Next,
                                cx,
                            ))
                            .child(
                                Button::new("quick-close")
                                    .ghost()
                                    .xsmall()
                                    .icon(Icon::new(AppIcon::Dismiss))
                                    .tooltip("Fechar (Esc)")
                                    .on_click(
                                        cx.listener(|_, _, _, cx| cx.emit(QuickFindEvent::Close)),
                                    ),
                            ),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_keeps_the_latest_twenty_without_repeats() {
        let mut list = Vec::new();
        for index in 0..25 {
            remember(&mut list, format!("busca {index}"));
        }
        remember(&mut list, "busca 20".into());
        remember(&mut list, String::new());
        assert_eq!(list.len(), HISTORY);
        assert_eq!(list[0], "busca 20");
        assert_eq!(list.iter().filter(|item| *item == "busca 20").count(), 1);
    }
}
