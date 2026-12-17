//! Conversões do terminal: cores do tema, teclas em bytes e endereços na linha.

use alacritty_terminal::vte::ansi::{Color, NamedColor};
use gpui_kit::{App, Hsla, Keystroke, Rgba, component::ActiveTheme as _};

use crate::theme::editor_background;

/// Cor do terminal na paleta do tema.
pub(super) fn resolve(color: Color, cx: &App) -> Hsla {
    let theme = cx.theme();
    let basic = |index: u8| match index % 8 {
        0 if index < 8 => theme.muted_foreground,
        0 => theme.muted_foreground,
        1 => theme.danger,
        2 => theme.success,
        3 => theme.warning,
        4 => theme.info,
        5 => theme.primary,
        6 => theme.cyan,
        _ => theme.foreground,
    };
    let rgb = |r: u8, g: u8, b: u8| {
        let part = |value: u8| f32::from(value) / 255.;
        Hsla::from(Rgba { r: part(r), g: part(g), b: part(b), a: 1. })
    };
    match color {
        Color::Spec(color) => rgb(color.r, color.g, color.b),
        Color::Indexed(index @ 0..=15) => basic(index),
        Color::Indexed(index @ 16..=231) => {
            // Cubo de 6x6x6 cores do padrão xterm.
            let level = |step: u8| if step == 0 { 0 } else { 55 + step * 40 };
            let index = index - 16;
            rgb(level(index / 36), level(index / 6 % 6), level(index % 6))
        }
        Color::Indexed(index) => {
            let gray = 8 + (index - 232) * 10;
            rgb(gray, gray, gray)
        }
        Color::Named(NamedColor::Background) => editor_background(cx),
        Color::Named(name) if (name as usize) < 16 => basic(name as u8),
        Color::Named(NamedColor::DimForeground) => theme.muted_foreground,
        Color::Named(name)
            if (NamedColor::DimBlack as usize..=NamedColor::DimWhite as usize)
                .contains(&(name as usize)) =>
        {
            basic((name as usize - NamedColor::DimBlack as usize) as u8).opacity(0.7)
        }
        Color::Named(_) => theme.foreground,
    }
}

/// Endereço web escrito na coluna, contada em letras.
pub(super) fn url_at(line: &str, column: usize) -> Option<&str> {
    let (offset, _) = line.char_indices().nth(column)?;
    let start = line[..offset].rfind(char::is_whitespace).map_or(0, |start| start + 1);
    let end = line[offset..].find(char::is_whitespace).map_or(line.len(), |end| offset + end);
    let word = line.get(start..end)?;
    let url = &word[word.find("http://").or_else(|| word.find("https://"))?..];
    Some(url.trim_end_matches(['.', ',', ';', ')', ']', '>', '"', '\'']))
}

/// Bytes que um terminal espera para uma tecla. `None` deixa a tecla para a janela.
pub(super) fn key_bytes(keystroke: &Keystroke, app_cursor: bool) -> Option<Vec<u8>> {
    let modifiers = keystroke.modifiers;
    if modifiers.platform {
        return None;
    }
    // Código do xterm para Shift, Alt e Ctrl combinados com teclas especiais.
    let code = 1
        + u8::from(modifiers.shift)
        + 2 * u8::from(modifiers.alt)
        + 4 * u8::from(modifiers.control);
    let arrow = |letter: char| match (code, app_cursor) {
        (1, true) => format!("\x1bO{letter}"),
        (1, false) => format!("\x1b[{letter}"),
        _ => format!("\x1b[1;{code}{letter}"),
    };
    let tilde = |number: u8| match code {
        1 => format!("\x1b[{number}~"),
        _ => format!("\x1b[{number};{code}~"),
    };
    let text = match keystroke.key.as_str() {
        "enter" => "\r".into(),
        "tab" if modifiers.shift => "\x1b[Z".into(),
        "tab" => "\t".into(),
        "escape" => "\x1b".into(),
        "backspace" if modifiers.control => "\x08".into(),
        "backspace" if modifiers.alt => "\x1b\x7f".into(),
        "backspace" => "\x7f".into(),
        "up" => arrow('A'),
        "down" => arrow('B'),
        "right" => arrow('C'),
        "left" => arrow('D'),
        "home" => arrow('H'),
        "end" => arrow('F'),
        "insert" => tilde(2),
        "delete" => tilde(3),
        "pageup" => tilde(5),
        "pagedown" => tilde(6),
        "space" if modifiers.control => "\0".into(),
        key if modifiers.control => {
            let mut chars = key.chars();
            let (Some(letter), None) = (chars.next(), chars.next()) else { return None };
            let byte = match letter.to_ascii_lowercase() {
                letter @ 'a'..='z' => letter as u8 - b'a' + 1,
                '[' => 0x1b,
                '\\' => 0x1c,
                ']' => 0x1d,
                _ => return None,
            };
            return Some(if modifiers.alt { vec![0x1b, byte] } else { vec![byte] });
        }
        _ => {
            let text = keystroke.key_char.clone()?;
            if modifiers.alt { format!("\x1b{text}") } else { text }
        }
    };
    Some(text.into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(keys: &'static str, text: Option<&str>) -> Option<String> {
        let mut keystroke = Keystroke::parse(keys).unwrap();
        keystroke.key_char = text.map(Into::into);
        key_bytes(&keystroke, false).map(|bytes| String::from_utf8(bytes).unwrap())
    }

    #[test]
    fn typed_text_keeps_accents() {
        assert_eq!(bytes("a", Some("ã")).as_deref(), Some("ã"));
        assert_eq!(bytes("alt-b", Some("b")).as_deref(), Some("\x1bb"));
        assert_eq!(bytes("f5", None), None);
    }

    #[test]
    fn control_keys_become_control_codes() {
        assert_eq!(bytes("ctrl-c", None).as_deref(), Some("\x03"));
        assert_eq!(bytes("ctrl-d", None).as_deref(), Some("\x04"));
        assert_eq!(bytes("enter", None).as_deref(), Some("\r"));
        assert_eq!(bytes("backspace", None).as_deref(), Some("\x7f"));
        assert_eq!(bytes("ctrl-left", None).as_deref(), Some("\x1b[1;5D"));
        assert_eq!(bytes("shift-tab", None).as_deref(), Some("\x1b[Z"));
    }

    #[test]
    fn finds_the_address_under_the_pointer() {
        let line = "olá: ouvindo em (http://localhost:5210). Pronto";
        assert_eq!(url_at(line, 25), Some("http://localhost:5210"));
        assert_eq!(url_at(line, 2), None);
        assert_eq!(url_at(line, 45), None);
        assert_eq!(url_at("", 0), None);
    }

    #[test]
    fn arrows_follow_the_application_mode() {
        let up = Keystroke::parse("up").unwrap();
        assert_eq!(key_bytes(&up, true).unwrap(), b"\x1bOA");
        assert_eq!(key_bytes(&up, false).unwrap(), b"\x1b[A");
    }
}
