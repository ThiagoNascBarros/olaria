//! What the server says about the code while it is read and typed (OLARIA-041): inlay hints,
//! semantic colors, the signature of a call and the options that change them.

use std::{ops::Range, path::Path};

use anyhow::Result;
use gpui_kit::{
    App, Context, Task, Window,
    component::input::{InlayHintProvider, Rope, RopeExt as _},
};
use lsp_types::{Diagnostic, InlayHint, NumberOrString};
use olaria_core::language::{
    csharp::path_to_uri,
    lens::LensOptions,
    options::{AnalysisScope, HintDisplay, LanguageOptions, answer},
    razor::is_razor,
    semantic::{Legend, SemanticToken},
    signature::SignatureHelp,
};
use serde_json::{Value, json};

use super::{
    CSharp, cancellable,
    convert::{utf16_offset, utf16_position},
    provider::Provider,
    razor,
};
use crate::views::editor::{semantic::SemanticSource, signature_help::SignatureSource};

/// The options, and what the server and the keyboard say about them now.
pub(super) struct Insight {
    options: LanguageOptions,
    /// The token types of the server. `None` before it connects.
    legend: Option<Legend>,
    /// `Alt+F1` is down.
    hints_held: bool,
}

impl Insight {
    pub(super) fn new(options: LanguageOptions) -> Self {
        Self { options, legend: None, hints_held: false }
    }

    /// `initialized` is the server's answer to `initialize`.
    pub(super) fn connected(&mut self, initialized: &Value) {
        self.legend = Legend::from_capabilities(&initialized["capabilities"]);
    }

    pub(super) fn lens_options(&self) -> LensOptions {
        self.options.code_lens.clone()
    }

    pub(super) fn analysis(&self) -> AnalysisScope {
        self.options.analysis
    }

    /// The answer to `workspace/configuration`.
    pub(super) fn configuration(&self, params: &Value) -> Value {
        let items = params["items"].as_array().map(Vec::as_slice).unwrap_or_default();
        answer(items, &self.options).into()
    }

    fn shows_hints(&self) -> bool {
        match self.options.inlay_hints.display {
            HintDisplay::Always => true,
            HintDisplay::WhilePressed => self.hints_held,
            HintDisplay::Never => false,
        }
    }
}

impl CSharp {
    /// Applies new options without restarting the server, which asks for them again.
    pub fn set_options(&mut self, options: LanguageOptions, cx: &mut Context<Self>) {
        if self.insight.options == options {
            return;
        }
        let lenses = options.code_lens.clone();
        self.insight.options = options;
        for panel in self.panels() {
            panel.update(cx, |panel, cx| panel.set_lens_options(lenses.clone(), cx));
        }
        self.notify("workspace/didChangeConfiguration", json!({"settings": null}));
        self.follow_solution(cx);
        self.refresh_hints(cx);
        self.refresh_colors(cx);
    }

    pub(super) fn hold_hints(&mut self, held: bool, cx: &mut Context<Self>) {
        self.insight.hints_held = held;
        if self.insight.options.inlay_hints.display == HintDisplay::WhilePressed {
            self.refresh_hints(cx);
        }
    }

    /// Asks the hints of the open files again.
    pub(super) fn refresh_hints(&self, cx: &mut Context<Self>) {
        for panel in self.panels() {
            let editor = panel.read(cx).editor().clone();
            editor.update(cx, |editor, cx| editor.refresh(cx));
        }
    }

    pub(super) fn refresh_colors(&self, cx: &mut Context<Self>) {
        for panel in self.panels() {
            panel.update(cx, |panel, cx| panel.refresh_semantic(cx));
        }
    }

    /// Counts the references of the open files again.
    pub(super) fn refresh_lenses(&self, cx: &mut Context<Self>) {
        for panel in self.panels() {
            panel.update(cx, |panel, cx| panel.refresh_uses(cx));
        }
    }

    fn panels(&self) -> Vec<gpui_kit::Entity<crate::views::editor::DocumentPanel>> {
        self.documents.values().filter_map(|document| document.panel.upgrade()).collect()
    }
}

fn range_params(path: &Path, start: lsp_types::Position, end: lsp_types::Position) -> Value {
    json!({
        "textDocument": {"uri": path_to_uri(path)},
        "range": {"start": start, "end": end},
    })
}

impl InlayHintProvider for Provider {
    fn inlay_hints(
        &self,
        text: &Rope,
        range: Range<usize>,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<Result<Vec<InlayHint>>> {
        let shows = self.service.read_with(cx, |service, _| service.insight.shows_hints());
        if !shows.unwrap_or(false) {
            return Task::ready(Ok(Vec::new()));
        }
        let Some(client) = self.client(text, cx) else { return Task::ready(Ok(Vec::new())) };
        let (start, end) = (utf16_position(text, range.start), utf16_position(text, range.end));
        let params = range_params(&self.path, start, end);
        let request = cancellable(client, "textDocument/inlayHint", params);
        let text = text.clone();
        let options = self.service.read_with(cx, |service, _| service.insight.options.clone()).ok();
        let options = options.filter(|_| is_razor(&self.path)).map(|it| it.inlay_hints);
        cx.spawn(async move |_| {
            let hints: Option<Vec<InlayHint>> = serde_json::from_value(request.await?)?;
            let mut hints = hints.unwrap_or_default();
            hints.retain_mut(|hint| {
                let at = utf16_offset(&text, hint.position);
                // The editor counts characters, not UTF-16 units.
                hint.position = text.offset_to_position(at);
                options.as_ref().is_none_or(|options| {
                    let line = text.slice_line(hint.position.line as usize).to_string();
                    let column = at - text.line_start_offset(hint.position.line as usize);
                    razor::shows_hint(hint.kind, &line, column, options)
                })
            });
            Ok(hints)
        })
    }
}

impl SemanticSource for Provider {
    fn semantic_tokens(
        &self,
        text: &Rope,
        lines: Range<usize>,
        cx: &mut App,
    ) -> Option<Task<Result<Vec<SemanticToken>>>> {
        let (colors, legend) = self
            .service
            .read_with(cx, |service, _| {
                let legend = match is_razor(&self.path) {
                    true => &service.razor.legend,
                    false => &service.insight.legend,
                };
                (service.insight.options.semantic_colors, legend.clone())
            })
            .ok()?;
        if !colors {
            return Some(Task::ready(Ok(Vec::new())));
        }
        let (legend, client) = (legend?, self.client(text, cx)?);
        let end = match lines.end < text.lines_len() {
            true => lsp_types::Position::new(lines.end as u32, 0),
            false => utf16_position(text, text.len()),
        };
        let params = range_params(&self.path, lsp_types::Position::new(lines.start as u32, 0), end);
        let request = cancellable(client, "textDocument/semanticTokens/range", params);
        Some(cx.spawn(async move |_| Ok(legend.decode(&request.await?))))
    }
}

impl SignatureSource for Provider {
    fn signature_help(
        &self,
        text: &Rope,
        offset: usize,
        cx: &mut App,
    ) -> Option<Task<Result<Option<SignatureHelp>>>> {
        let request = self.ask("textDocument/signatureHelp", text, offset, cx)?;
        Some(cx.spawn(async move |_| Ok(SignatureHelp::parse(&request.await?))))
    }
}

/// The editor draws the message as Markdown: the message is escaped and an error of the compiler
/// gets a link to its page.
pub(super) fn with_code_link(mut item: Diagnostic) -> Diagnostic {
    let mut message = String::with_capacity(item.message.len());
    for c in item.message.chars() {
        if matches!(c, '\\' | '`' | '*' | '_' | '[' | ']' | '<' | '>' | '#' | '~' | '|') {
            message.push('\\');
        }
        message.push(c);
    }
    if let Some(NumberOrString::String(code)) = &item.code {
        let number = code.strip_prefix("CS").filter(|number| {
            !number.is_empty() && number.chars().all(|digit| digit.is_ascii_digit())
        });
        message = match number {
            Some(number) => format!(
                "[{code}](https://learn.microsoft.com/dotnet/csharp/misc/cs{number}): {message}"
            ),
            None => format!("{code}: {message}"),
        };
    }
    item.message = message;
    item
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(code: &str, message: &str) -> String {
        with_code_link(Diagnostic {
            code: Some(NumberOrString::String(code.into())),
            message: message.into(),
            ..Diagnostic::default()
        })
        .message
    }

    #[test]
    fn compiler_errors_link_to_their_page() {
        assert_eq!(
            message("CS0103", "O nome 'x' não existe"),
            "[CS0103](https://learn.microsoft.com/dotnet/csharp/misc/cs0103): O nome 'x' não existe"
        );
        assert_eq!(message("IDE0005", "Uso"), "IDE0005: Uso");
    }

    #[test]
    fn generic_types_in_a_message_are_not_markup() {
        assert!(message("CS0029", "List<T_1>").ends_with(r"List\<T\_1\>"));
    }

    #[test]
    fn hints_show_only_while_held_in_that_mode() {
        let mut options = LanguageOptions::default();
        options.inlay_hints.display = HintDisplay::WhilePressed;
        let mut insight = Insight::new(options);
        assert!(!insight.shows_hints());
        insight.hints_held = true;
        assert!(insight.shows_hints());
        insight.options.inlay_hints.display = HintDisplay::Never;
        assert!(!insight.shows_hints());
    }
}
