//! Arquivos de texto abertos no editor, gravados na codificação e no fim de linha originais.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use crate::support::fs::write_atomic;

/// shortcut: limite de 20 MB; aumentar quando houver edição de arquivos grandes sob demanda.
pub(crate) const MAX_BYTES: u64 = 20 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum DocumentError {
    #[error("Não foi possível ler ou gravar {}: {source}", path.display())]
    Io { path: PathBuf, source: io::Error },
    #[error("{} não é um arquivo de texto.", .0.display())]
    NotText(PathBuf),
    #[error("{} é grande demais para o editor (limite de 20 MB).", .0.display())]
    TooLarge(PathBuf),
    #[error("{} foi alterado por outro programa depois de aberto.", .0.display())]
    ChangedOnDisk(PathBuf),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encoding {
    Utf8 { bom: bool },
    Utf16 { little_endian: bool },
}

impl Encoding {
    pub fn label(self) -> &'static str {
        match self {
            Self::Utf8 { bom: false } => "UTF-8",
            Self::Utf8 { bom: true } => "UTF-8 com BOM",
            Self::Utf16 { little_endian: true } => "UTF-16 LE",
            Self::Utf16 { little_endian: false } => "UTF-16 BE",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineEnding {
    Lf,
    CrLf,
}

impl LineEnding {
    pub fn label(self) -> &'static str {
        match self {
            Self::Lf => "LF",
            Self::CrLf => "CRLF",
        }
    }
}

/// O que fazer quando o arquivo mudou no disco depois de aberto.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IfChanged {
    Fail,
    Overwrite,
}

/// Identidade e formato de um arquivo aberto. O texto em edição fica com a interface.
#[derive(Debug, Clone)]
pub struct Document {
    path: PathBuf,
    encoding: Encoding,
    line_ending: LineEnding,
    disk_hash: u64,
}

impl Document {
    /// Como [`Document::open`], mas cria o arquivo vazio se ele não existe.
    pub fn open_or_create(path: &Path) -> Result<(Self, String), DocumentError> {
        match fs::File::create_new(path) {
            Err(source) if source.kind() != io::ErrorKind::AlreadyExists => {
                Err(DocumentError::Io { path: path.to_path_buf(), source })
            }
            _ => Self::open(path),
        }
    }

    /// Lê o arquivo e devolve o texto com linhas terminadas em `\n`.
    pub fn open(path: &Path) -> Result<(Self, String), DocumentError> {
        let io_error = |source| DocumentError::Io { path: path.to_path_buf(), source };
        let metadata = fs::metadata(path).map_err(io_error)?;
        if !metadata.is_file() {
            return Err(DocumentError::NotText(path.to_path_buf()));
        }
        if metadata.len() > MAX_BYTES {
            return Err(DocumentError::TooLarge(path.to_path_buf()));
        }
        let bytes = fs::read(path).map_err(io_error)?;
        let (encoding, text) =
            decode(&bytes).ok_or_else(|| DocumentError::NotText(path.to_path_buf()))?;

        // shortcut: arquivo com fins de linha misturados é gravado todo no mais comum; guardar o
        // de cada linha se isso gerar diferenças indesejadas no Git.
        let crlf = text.matches("\r\n").count();
        let line_ending = match crlf * 2 > text.matches('\n').count() {
            true => LineEnding::CrLf,
            false => LineEnding::Lf,
        };
        let text = if crlf > 0 { text.replace("\r\n", "\n") } else { text };
        let document =
            Self { path: path.to_path_buf(), encoding, line_ending, disk_hash: hash(&bytes) };
        Ok((document, text))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn encoding(&self) -> Encoding {
        self.encoding
    }

    pub fn line_ending(&self) -> LineEnding {
        self.line_ending
    }

    pub fn set_line_ending(&mut self, line_ending: LineEnding) {
        self.line_ending = line_ending;
    }

    /// Identifica o conteúdo do disco que este documento conhece.
    pub fn disk_hash(&self) -> u64 {
        self.disk_hash
    }

    /// Restaura um documento de outra sessão. Se o disco mudou desde então, salvar acusa.
    pub fn set_disk_hash(&mut self, hash: u64) {
        self.disk_hash = hash;
    }

    /// Grava o texto no formato original do arquivo.
    ///
    /// Com [`IfChanged::Fail`], recusa sobrescrever uma mudança externa. Uma gravação feita por
    /// outro programa no instante entre a conferência e a troca do arquivo ainda escapa.
    pub fn save(&mut self, text: &str, if_changed: IfChanged) -> Result<(), DocumentError> {
        let io_error = |source| DocumentError::Io { path: self.path.clone(), source };
        if if_changed == IfChanged::Fail {
            match fs::read(&self.path) {
                Ok(bytes) if hash(&bytes) != self.disk_hash => {
                    return Err(DocumentError::ChangedOnDisk(self.path.clone()));
                }
                // Um arquivo apagado por fora é recriado: não há conteúdo alheio a perder.
                Ok(_) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(io_error(error)),
            }
        }
        let bytes = encode(text, self.encoding, self.line_ending);
        write_atomic(&self.path, &bytes).map_err(io_error)?;
        self.disk_hash = hash(&bytes);
        Ok(())
    }
}

/// FNV-1a. Vai para o arquivo de sessão, então não pode mudar entre versões do Rust.
pub(crate) fn hash(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// Texto de um arquivo, ou `None` se ele for binário ou de codificação desconhecida.
pub(crate) fn decode_text(bytes: &[u8]) -> Option<String> {
    decode(bytes).map(|(_, text)| text)
}

fn decode(bytes: &[u8]) -> Option<(Encoding, String)> {
    let utf16 = |bytes: &[u8], read: fn([u8; 2]) -> u16| {
        let (pairs, rest) = bytes.as_chunks::<2>();
        let units = pairs.iter().map(|pair| read(*pair));
        rest.is_empty().then(|| char::decode_utf16(units).collect::<Result<String, _>>().ok())?
    };
    let (encoding, text) = match bytes {
        [0xEF, 0xBB, 0xBF, rest @ ..] => {
            (Encoding::Utf8 { bom: true }, str::from_utf8(rest).ok()?.to_owned())
        }
        [0xFF, 0xFE, rest @ ..] => {
            (Encoding::Utf16 { little_endian: true }, utf16(rest, u16::from_le_bytes)?)
        }
        [0xFE, 0xFF, rest @ ..] => {
            (Encoding::Utf16 { little_endian: false }, utf16(rest, u16::from_be_bytes)?)
        }
        _ => (Encoding::Utf8 { bom: false }, str::from_utf8(bytes).ok()?.to_owned()),
    };
    // Um byte nulo é UTF-8 válido, mas só aparece em arquivos binários.
    (!text.contains('\0')).then_some((encoding, text))
}

fn encode(text: &str, encoding: Encoding, line_ending: LineEnding) -> Vec<u8> {
    let converted;
    let text = match line_ending {
        LineEnding::Lf => text,
        LineEnding::CrLf => {
            converted = text.replace("\r\n", "\n").replace('\n', "\r\n");
            &converted
        }
    };
    match encoding {
        Encoding::Utf8 { bom: false } => text.as_bytes().to_vec(),
        Encoding::Utf8 { bom: true } => [b"\xEF\xBB\xBF", text.as_bytes()].concat(),
        Encoding::Utf16 { little_endian } => {
            let write = if little_endian { u16::to_le_bytes } else { u16::to_be_bytes };
            std::iter::once(0xFEFF).chain(text.encode_utf16()).flat_map(write).collect()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(bytes: &[u8]) -> tempfile::NamedTempFile {
        let file = tempfile::NamedTempFile::new().unwrap();
        fs::write(file.path(), bytes).unwrap();
        file
    }

    #[test]
    fn unchanged_text_saves_the_same_bytes() {
        let utf16: Vec<u8> = [0xFF, 0xFE]
            .into_iter()
            .chain("é\r\n".encode_utf16().flat_map(u16::to_le_bytes))
            .collect();
        let cases: [&[u8]; 6] =
            [b"", b"a\nb\n", b"a\r\nb\r\n", b"\xEF\xBB\xBFusing System;\r\n", b"sem fim", &utf16];
        for bytes in cases {
            let file = file(bytes);
            let (mut document, text) = Document::open(file.path()).unwrap();
            assert!(!text.contains('\r'));
            document.save(&text, IfChanged::Fail).unwrap();
            assert_eq!(fs::read(file.path()).unwrap(), bytes);
        }
    }

    #[test]
    fn binary_and_legacy_encodings_are_rejected() {
        for bytes in [&b"\x7fELF\0\0"[..], b"caf\xe9", b"\xFF\xFEa"] {
            let file = file(bytes);
            assert!(matches!(Document::open(file.path()), Err(DocumentError::NotText(_))));
        }
    }

    #[test]
    fn save_refuses_to_overwrite_external_change() {
        let file = file(b"original");
        let (mut document, _) = Document::open(file.path()).unwrap();
        fs::write(file.path(), "de outro programa").unwrap();

        let error = document.save("meu", IfChanged::Fail).unwrap_err();
        assert!(matches!(error, DocumentError::ChangedOnDisk(_)));
        assert_eq!(fs::read_to_string(file.path()).unwrap(), "de outro programa");

        document.save("meu", IfChanged::Overwrite).unwrap();
        document.save("meu 2", IfChanged::Fail).unwrap();
        assert_eq!(fs::read_to_string(file.path()).unwrap(), "meu 2");
    }

    #[test]
    fn save_recreates_deleted_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.cs");
        fs::write(&path, "a").unwrap();
        let (mut document, _) = Document::open(&path).unwrap();
        fs::remove_file(&path).unwrap();
        document.save("b", IfChanged::Fail).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "b");
    }
}
