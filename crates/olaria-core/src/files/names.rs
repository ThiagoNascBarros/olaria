//! Which names a new file or folder may have.

use thiserror::Error;

/// Why a name was refused. The message is shown under the name field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum FileNameError {
    #[error("Digite um nome.")]
    Empty,
    #[error("O nome não pode ter /.")]
    Slash,
    #[error("Esse nome é reservado.")]
    Reserved,
    #[error("O nome é longo demais.")]
    TooLong,
    #[error("O nome não pode começar nem terminar com espaço.")]
    Spaces,
}

/// Largest name most Linux file systems accept, in bytes.
const MAX_NAME_BYTES: usize = 255;

/// Checks one component of a path, as typed by the user.
pub fn validate_file_name(name: &str) -> Result<(), FileNameError> {
    if name.trim().is_empty() {
        return Err(FileNameError::Empty);
    }
    if name.contains(['/', '\0']) {
        return Err(FileNameError::Slash);
    }
    if name == "." || name == ".." {
        return Err(FileNameError::Reserved);
    }
    if name.len() > MAX_NAME_BYTES {
        return Err(FileNameError::TooLong);
    }
    if name.starts_with(char::is_whitespace) || name.ends_with(char::is_whitespace) {
        return Err(FileNameError::Spaces);
    }
    Ok(())
}

/// Text of the warning for a name that works on Linux but not on Windows.
pub const WINDOWS_WARNING: &str = "Este nome não abre no Windows.";

/// Whether Windows refuses the name: reserved devices, forbidden characters or a trailing dot.
pub fn windows_warning(name: &str) -> bool {
    const DEVICES: [&str; 22] = [
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
        "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ];
    let stem = name.split('.').next().unwrap_or(name);
    DEVICES.iter().any(|device| stem.eq_ignore_ascii_case(device))
        || name.contains(['<', '>', ':', '"', '\\', '|', '?', '*'])
        || name.chars().any(|letter| u32::from(letter) < 32)
        || name.ends_with('.')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_each_case_of_the_table() {
        assert_eq!(validate_file_name(""), Err(FileNameError::Empty));
        assert_eq!(validate_file_name("   "), Err(FileNameError::Empty));
        assert_eq!(validate_file_name("a/b.cs"), Err(FileNameError::Slash));
        assert_eq!(validate_file_name("a\0b"), Err(FileNameError::Slash));
        assert_eq!(validate_file_name("."), Err(FileNameError::Reserved));
        assert_eq!(validate_file_name(".."), Err(FileNameError::Reserved));
        assert_eq!(validate_file_name(&"a".repeat(256)), Err(FileNameError::TooLong));
        assert_eq!(validate_file_name(" Pedido.cs"), Err(FileNameError::Spaces));
        assert_eq!(validate_file_name("Pedido.cs "), Err(FileNameError::Spaces));
    }

    #[test]
    fn accepts_ordinary_names() {
        for name in ["Pedido.cs", ".editorconfig", "Minha pasta", "ação.txt", &"a".repeat(255)] {
            assert_eq!(validate_file_name(name), Ok(()), "{name}");
        }
    }

    #[test]
    fn messages_are_in_portuguese() {
        assert_eq!(FileNameError::Empty.to_string(), "Digite um nome.");
        assert_eq!(FileNameError::Slash.to_string(), "O nome não pode ter /.");
        assert_eq!(FileNameError::Reserved.to_string(), "Esse nome é reservado.");
        assert_eq!(FileNameError::TooLong.to_string(), "O nome é longo demais.");
        assert_eq!(
            FileNameError::Spaces.to_string(),
            "O nome não pode começar nem terminar com espaço."
        );
    }

    #[test]
    fn windows_names_are_accepted_with_a_warning() {
        for name in ["CON", "con.txt", "a<b", "a:b.cs", "fim."] {
            assert_eq!(validate_file_name(name), Ok(()), "{name}");
            assert!(windows_warning(name), "{name}");
        }
        assert!(!windows_warning("Pedido.cs"));
        assert!(!windows_warning("Console.cs"));
    }
}
