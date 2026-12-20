//! The SDK item of the status bar: the installed SDKs, the one in use and where it comes from.

use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement as _, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, TestSupportExt as _,
    component::{
        ActiveTheme as _, Icon, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        menu::{DropdownMenu as _, PopupMenuItem},
    },
    div,
};
use olaria_core::dotnet::global_json::{DOWNLOAD, SdkChoice};

use super::{EditorEvent, EditorView};
use crate::assets::AppIcon;

pub const NEWEST: &str = "Usar o mais novo instalado";

/// "global.json em ~/projetos/Loja" or "mais novo instalado".
fn source(choice: &SdkChoice) -> String {
    let Some(pinned) = choice.pinned.as_ref().filter(|_| choice.is_pinned()) else {
        return "mais novo instalado".into();
    };
    let folder = pinned.path.parent().unwrap_or(&pinned.path);
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    let shown = match home.as_deref().and_then(|home| folder.strip_prefix(home).ok()) {
        Some(rest) => format!("~/{}", rest.display()),
        None => folder.display().to_string(),
    };
    format!("global.json em {shown}")
}

impl EditorView {
    pub fn set_sdk(&mut self, sdk: Option<SdkChoice>, cx: &mut Context<Self>) {
        self.sdk = sdk;
        cx.notify();
    }

    pub fn sdk(&self) -> Option<&SdkChoice> {
        self.sdk.as_ref()
    }

    pub(super) fn render_sdk(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let choice = self.sdk.clone()?;
        let this = cx.entity();
        if let Some(missing) = choice.missing() {
            let warning = format!("O global.json pede o SDK {missing}, que não está instalado");
            let red = cx.theme().danger;
            let download = Button::new("baixar-sdk")
                .link()
                .xsmall()
                .label("Baixar")
                .on_click(|_, _, cx| cx.open_url(DOWNLOAD));
            return Some(
                h_flex()
                    .gap_1()
                    .text_color(red)
                    .child(Icon::new(AppIcon::Warning).xsmall())
                    .child(
                        div()
                            .id("sdk-ausente")
                            .aria_label(warning.clone())
                            .test_support()
                            .child(SharedString::from(warning)),
                    )
                    .child(download)
                    .child(self.sdk_button(&choice, "SDK", this))
                    .into_any_element(),
            );
        }
        let effective = choice.effective.clone().unwrap_or_default();
        Some(self.sdk_button(&choice, &format!(".NET {effective}"), this).into_any_element())
    }

    fn sdk_button(
        &self,
        choice: &SdkChoice,
        label: &str,
        this: gpui_kit::Entity<Self>,
    ) -> impl gpui_kit::IntoElement + use<> {
        let tip = format!("SDK do .NET: {}", source(choice));
        let installed = choice.installed.clone();
        let effective = choice.effective.clone();
        let pinned = choice.is_pinned();
        let source = source(choice);
        Button::new("sdk")
            .xsmall()
            .ghost()
            .icon(Icon::new(AppIcon::Cube).xsmall())
            .label(label.to_owned())
            .tooltip(tip)
            .accessibility_label(format!("Escolher o SDK do .NET, em {label}"))
            .dropdown_menu(move |mut menu, _, _| {
                menu = menu.label(format!("SDKs instalados ({source})"));
                for sdk in installed.clone() {
                    let this = this.clone();
                    let checked = effective.as_deref() == Some(sdk.version.as_str());
                    let version = sdk.version.clone();
                    menu = menu.item(
                        PopupMenuItem::new(format!(".NET {}", sdk.version))
                            .checked(checked)
                            .on_click(move |_, _, cx| {
                                let version = version.clone();
                                this.update(cx, |_, cx| {
                                    cx.emit(EditorEvent::SdkChosen(Some(version)))
                                });
                            }),
                    );
                }
                let newest = this.clone();
                menu.separator()
                    .item(PopupMenuItem::new(NEWEST).checked(!pinned).on_click(move |_, _, cx| {
                        newest.update(cx, |_, cx| cx.emit(EditorEvent::SdkChosen(None)));
                    }))
                    .link("Baixar outro SDK...", DOWNLOAD)
            })
    }
}
