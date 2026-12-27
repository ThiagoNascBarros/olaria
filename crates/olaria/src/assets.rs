//! Icons and fonts embedded in the executable.

use std::borrow::Cow;

use gpui_kit::{App, AssetSource, Result, SharedString, component::IconNamed};

macro_rules! app_icons {
    ($($name:ident => $file:literal,)*) => {
        /// Olaria's Fluent icons. The color comes from the surrounding text.
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum AppIcon { $($name,)* }

        impl IconNamed for AppIcon {
            fn path(self) -> SharedString {
                match self { $(Self::$name => concat!("icons/fluent-", $file, ".svg").into(),)* }
            }
        }

        const ICONS: &[(&str, &[u8])] = &[
            $((
                concat!("icons/fluent-", $file, ".svg"),
                include_bytes!(concat!("../assets/icons/fluent-", $file, ".svg")),
            ),)*
        ];
    };
}

app_icons! {
    ArrowLeft => "arrow-left",
    ArrowRight => "arrow-right",
    Branches => "square-multiple",
    Braces => "braces",
    Checkmark => "checkmark-circle",
    Console => "window-console",
    Delete => "delete",
    Dismiss => "dismiss",
    Document => "document",
    DocumentAdd => "document-add",
    DocumentFolder => "document-folder",
    DocumentText => "document-text",
    Compare => "column-single-compare",
    Error => "error-circle",
    Folder => "folder",
    FolderOpen => "folder-open",
    Info => "info",
    Moon => "weather-moon",
    Pin => "pin",
    PinOff => "pin-off",
    SplitVertical => "split-vertical",
    SplitHorizontal => "split-horizontal",
    WindowNew => "window-new",
    ArrowNext => "arrow-next",
    ArrowPrevious => "arrow-previous",
    Tabs => "tab-desktop",
    Project => "app-generic",
    Redo => "arrow-redo",
    Refresh => "arrow-clockwise",
    Save => "save",
    SaveAll => "save-multiple",
    Search => "search",
    Sun => "weather-sunny",
    Undo => "arrow-undo",
    Add => "add",
    Breakpoint => "breakpoint",
    BreakpointConditional => "breakpoint-conditional",
    RunTo => "arrow-next",
    Flag => "flag",
    FlagFilled => "flag-filled",
    Organization => "organization",
    BreakpointDisabled => "breakpoint-disabled",
    Tracepoint => "tracepoint",
    CurrentLine => "current-line",
    ArrowDown => "arrow-down",
    ArrowUp => "arrow-up",
    Beaker => "beaker",
    Branch => "branch",
    Bug => "bug",
    Clock => "clock",
    Comment => "comment",
    Cube => "cube",
    Fire => "fire",
    Globe => "globe",
    Pause => "pause",
    Play => "play",
    StepInto => "arrow-step-in",
    StepOut => "arrow-step-out",
    StepOver => "arrow-step-over",
    Stop => "stop",
    Sync => "arrow-sync",
    Subtract => "subtract",
    Wrench => "wrench",
    Cut => "cut",
    Copy => "copy",
    Paste => "clipboard-paste",
    SelectAll => "select-all-on",
    Rename => "rename",
    Format => "text-align-left",
    DocumentSearch => "document-search",
    ZoomIn => "zoom-in",
    ZoomOut => "zoom-out",
    Scale => "full-screen-maximize",
    Broom => "broom",
    Desktop => "desktop",
    Lightbulb => "lightbulb",
    Link => "link",
    Enter => "arrow-enter",
    Exit => "arrow-exit",
    SaveSync => "save-sync",
    Record => "record",
    Filter => "filter",
    Send => "send",
    PlayCircle => "play-circle",
    PanelBottom => "panel-bottom",
    Layer => "layer",
    Warning => "warning",
    CodeCs => "code-cs-rectangle",
    DocumentCs => "document-cs",
    PlugConnected => "plug-connected",
    PlugDisconnected => "plug-disconnected",
    NumberedList => "text-number-list-ltr",
    DocumentTable => "document-table",
    Code => "code",
    DocumentSettings => "document-settings",
    Mention => "mention",
    DocumentMention => "document-mention",
    DocumentGlobe => "document-globe",
    DocumentCss => "document-css",
    DocumentJavaScript => "document-javascript",
    GlobeArrow => "globe-arrow-forward",
    DocumentCode => "document-code",
    ReplaceNext => "arrow-swap",
    ReplaceAll => "arrow-repeat-all",
    PreserveCase => "text-change-case",
    TextWrap => "text-wrap",
    Whitespace => "text-paragraph",
    Ruler => "ruler",
    Highlight => "highlight",
    Map => "map",
    BracesCheckmark => "braces-checkmark",
    Settings => "settings",
    Reset => "arrow-counterclockwise",
    Home => "home",
    CollapseAll => "subtract-square-multiple",
    ShowAll => "document-multiple",
    Library => "library",
    Server => "server",
    Puzzle => "puzzle-piece",
    Unpin => "pin-off",
    Box => "box",
    TextBulletList => "text-bullet-list",
    TextBold => "text-bold",
    TextItalic => "text-italic",
    TextNumberList => "text-number-list-ltr",
    Eye => "eye",
    Archive => "archive",
    CloudArrowDown => "cloud-arrow-down",
    CloudArrowUp => "cloud-arrow-up",
    ArrowUpDown => "arrow-bidirectional-up-down",
    BranchFork => "branch-fork",
    Merge => "merge",
    ShieldQuestion => "shield-question",
    Person => "person",
    PersonKey => "person-key",
    ArchiveArrowBack => "archive-arrow-back",
    Tag => "tag",
    TagAdd => "tag-add",
    BranchCompare => "branch-compare",
    BranchRequest => "branch-request",
    Flash => "flash",
    NumberSymbol => "number-symbol",
    History => "history",
    PersonHistory => "person-clock",
    NumberRow => "number-row",
    Snippet => "code-block",
    ClipboardRing => "clipboard-multiple",
    SnippetManager => "code-text",
    Import => "arrow-import",
    Bookmark => "bookmark",
    BookmarkFilled => "bookmark-filled",
    Bookmarks => "bookmark-multiple",
    FolderAdd => "folder-add",
    TaskList => "task-list-square-ltr",
    ToggleAll => "toggle-multiple",
    Edit => "edit",
    Export => "arrow-export",
    DataTrending => "data-trending",
    Camera => "camera",
    TopSpeed => "top-speed",
    ArrowClockwise => "arrow-clockwise",
}

/// Olaria's icons and, where they are missing, the ones the kit's components use.
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        match ICONS.iter().find(|(name, _)| *name == path) {
            Some((_, bytes)) => Ok(Some(Cow::Borrowed(bytes))),
            None => gpui_kit::assets::Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut names = gpui_kit::assets::Assets.list(path)?;
        names.extend(
            ICONS.iter().filter(|(name, _)| name.starts_with(path)).map(|(name, _)| (*name).into()),
        );
        Ok(names)
    }
}

pub fn load_fonts(cx: &App) -> Result<()> {
    cx.text_system().add_fonts(vec![
        Cow::Borrowed(include_bytes!("../assets/fonts/Inter-Regular.ttf")),
        Cow::Borrowed(include_bytes!("../assets/fonts/Inter-SemiBold.ttf")),
        Cow::Borrowed(include_bytes!("../assets/fonts/CascadiaCode-Regular.ttf")),
        Cow::Borrowed(include_bytes!("../assets/fonts/CascadiaCode-Bold.ttf")),
    ])
}

#[cfg(test)]
mod tests {
    use super::ICONS;

    #[test]
    fn every_icon_has_something_to_paint() {
        for (name, bytes) in ICONS {
            // At the root, `fill="none"` makes invisible every stroke without its own color.
            let root = String::from_utf8_lossy(bytes).split('>').next().unwrap_or("").to_owned();
            assert!(!root.contains(r#"fill="none""#), "{name}");
        }
    }
}
