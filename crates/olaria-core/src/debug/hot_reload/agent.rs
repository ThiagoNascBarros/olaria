//! Receives the changes that `dotnet watch` compiled.
//!
//! Without a debugger, a piece of `dotnet watch` inside the program receives and applies them. The
//! runtime refuses that while a debugger is attached, so Olaria takes the place of that piece and
//! hands the changes to the debugger. The format is the one of the SDK 10, whose greeting changed in
//! 10.0.300 and in 11.

use std::{
    io::{self, Read, Write},
    os::unix::net::UnixStream,
    thread,
    time::{Duration, Instant},
};

use super::port::socket_of;

const CONNECT_TIME: Duration = Duration::from_secs(10);
/// What the runtime of .NET 10 knows how to change.
const CAPABILITIES: &str = "Baseline AddMethodToExistingType AddStaticFieldToExistingType \
    AddInstanceFieldToExistingType NewTypeDefinition ChangeCustomAttributes UpdateParameters \
    GenericUpdateMethod GenericAddMethodToExistingType GenericAddFieldToExistingType AddFieldRva";
/// A larger piece is a sign that the format is another one.
const MAX_PIECE: usize = 256 * 1024 * 1024;

/// Version of the message with changes.
const UPDATE_VERSION: u8 = 4;
const ASSET_VERSION: u8 = 2;

/// What changed in one assembly.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Update {
    /// The identifier of the module, as the debugger writes it.
    pub module: String,
    pub metadata: Vec<u8>,
    pub il: Vec<u8>,
    pub symbols: Vec<u8>,
}

/// Connects to the pipe of `dotnet watch`, which may be still opening.
pub(super) fn connect(pipe: &str) -> io::Result<UnixStream> {
    let started = Instant::now();
    loop {
        match UnixStream::connect(socket_of(pipe)) {
            Err(_) if started.elapsed() < CONNECT_TIME => {
                thread::sleep(Duration::from_millis(50));
            }
            result => return result,
        }
    }
}

/// How the piece that Olaria replaces greets `dotnet watch`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Greeting {
    /// Only the version and what the runtime can do.
    Bare,
    /// The type of the message comes before, as in all the others. Since the SDK 10.0.300.
    Typed,
    /// It also says which process it is. Since the SDK 11.
    WithProcess,
}

impl Greeting {
    /// `piece` is the library that `dotnet watch` puts in the program.
    pub(super) fn of(piece: &[u8]) -> Self {
        let has = |name: &[u8]| piece.windows(name.len()).any(|it| it == name);
        if has(b"<ProcessId>k__BackingField") {
            Self::WithProcess
        } else if has(b"NamedPipeTransport") {
            // The class that writes the type before each message.
            Self::Typed
        } else {
            Self::Bare
        }
    }

    pub(super) fn message(self, process: i64) -> Vec<u8> {
        let mut message = match self {
            Self::Bare => vec![0],
            Self::Typed => vec![1, 0],
            Self::WithProcess => vec![1, 1],
        };
        if self == Self::WithProcess {
            message.extend(i32::try_from(process).unwrap_or_default().to_le_bytes());
        }
        write_text(&mut message, CAPABILITIES);
        message
    }
}

/// Applies each change with `apply` until `dotnet watch` closes the pipe.
pub(super) fn serve(
    stream: &mut (impl Read + Write),
    greeting: &[u8],
    mut apply: impl FnMut(Vec<Update>) -> Result<(), String>,
) -> io::Result<()> {
    stream.write_all(greeting)?;
    loop {
        let mut kind = [0];
        if stream.read(&mut kind)? == 0 {
            return Ok(());
        }
        match kind[0] {
            // Environment variables: they are for the program that is already running.
            1 => {
                for _ in 0..read_count(stream)? {
                    read_text(stream)?;
                    read_text(stream)?;
                }
                stream.write_all(&[2])?;
            }
            2 => {
                expect_version(stream, UPDATE_VERSION)?;
                let mut updates = Vec::new();
                for _ in 0..read_count(stream)? {
                    updates.push(read_update(stream)?);
                }
                read_byte(stream)?;
                answer(stream, apply(updates))?;
            }
            // A static file: ASP.NET reads it from the disk.
            3 => {
                expect_version(stream, ASSET_VERSION)?;
                read_text(stream)?;
                read_byte(stream)?;
                read_text(stream)?;
                read_piece(stream)?;
                read_byte(stream)?;
                answer(stream, Ok(()))?;
            }
            // The changes from before the program started are over.
            4 => {}
            other => return Err(unknown(&format!("mensagem {other}"))),
        }
    }
}

fn answer(stream: &mut impl Write, result: Result<(), String>) -> io::Result<()> {
    let mut bytes = vec![3, u8::from(result.is_ok())];
    match result {
        Ok(()) => bytes.extend(0_i32.to_le_bytes()),
        Err(message) => {
            bytes.extend(1_i32.to_le_bytes());
            write_text(&mut bytes, &message);
            // An error.
            bytes.push(2);
        }
    }
    stream.write_all(&bytes)
}

fn unknown(what: &str) -> io::Error {
    io::Error::other(format!("o dotnet watch deste SDK usa um formato desconhecido ({what})"))
}

fn expect_version(stream: &mut impl Read, expected: u8) -> io::Result<()> {
    match read_byte(stream)? {
        version if version == expected => Ok(()),
        version => Err(unknown(&format!("versão {version}"))),
    }
}

fn read_update(stream: &mut impl Read) -> io::Result<Update> {
    let mut id = [0; 16];
    stream.read_exact(&mut id)?;
    let update = Update {
        module: module_name(&id),
        metadata: read_piece(stream)?,
        il: read_piece(stream)?,
        symbols: read_piece(stream)?,
    };
    // The types that changed: the debugger finds them by itself.
    for _ in 0..read_count(stream)? {
        read_count(stream)?;
    }
    Ok(update)
}

/// A .NET GUID: the first three parts are little-endian.
fn module_name(id: &[u8; 16]) -> String {
    const ORDER: [usize; 16] = [3, 2, 1, 0, 5, 4, 7, 6, 8, 9, 10, 11, 12, 13, 14, 15];
    let mut name = String::new();
    for (at, byte) in ORDER.iter().filter_map(|index| id.get(*index)).enumerate() {
        if [4, 6, 8, 10].contains(&at) {
            name.push('-');
        }
        name.push_str(&format!("{byte:02x}"));
    }
    name
}

fn read_byte(stream: &mut impl Read) -> io::Result<u8> {
    let mut byte = [0];
    stream.read_exact(&mut byte)?;
    Ok(byte[0])
}

fn read_count(stream: &mut impl Read) -> io::Result<usize> {
    let mut bytes = [0; 4];
    stream.read_exact(&mut bytes)?;
    usize::try_from(u32::from_le_bytes(bytes)).map_err(io::Error::other)
}

fn read_exactly(stream: &mut impl Read, size: usize) -> io::Result<Vec<u8>> {
    if size > MAX_PIECE {
        return Err(unknown("tamanho"));
    }
    let mut bytes = vec![0; size];
    stream.read_exact(&mut bytes)?;
    Ok(bytes)
}

fn read_piece(stream: &mut impl Read) -> io::Result<Vec<u8>> {
    let size = read_count(stream)?;
    read_exactly(stream, size)
}

/// A text: its size, 7 bits in each byte, and the UTF-8.
fn read_text(stream: &mut impl Read) -> io::Result<String> {
    let mut size = 0_usize;
    for shift in (0..35).step_by(7) {
        let byte = read_byte(stream)?;
        size |= usize::from(byte & 0x7F) << shift;
        if byte < 0x80 {
            break;
        }
    }
    Ok(String::from_utf8_lossy(&read_exactly(stream, size)?).into_owned())
}

fn write_text(bytes: &mut Vec<u8>, text: &str) {
    let mut size = text.len();
    while size > 0x7F {
        bytes.push((size & 0x7F) as u8 | 0x80);
        size >>= 7;
    }
    bytes.push(size as u8);
    bytes.extend(text.as_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hands_over_the_changes_and_answers() {
        let (mut mine, mut watch) = UnixStream::pair().unwrap();
        let serving = thread::spawn(move || {
            let mut seen = Vec::new();
            serve(&mut mine, &Greeting::Bare.message(7), |updates| {
                seen.extend(updates);
                if seen.len() > 1 { Err("não deu".into()) } else { Ok(()) }
            })
            .unwrap();
            seen
        });
        assert_eq!(read_byte(&mut watch).unwrap(), 0);
        assert!(read_text(&mut watch).unwrap().starts_with("Baseline AddMethodToExistingType "));

        let mut environment = vec![1, 1, 0, 0, 0];
        write_text(&mut environment, "NOME");
        write_text(&mut environment, &"v".repeat(200));
        watch.write_all(&environment).unwrap();
        assert_eq!(read_byte(&mut watch).unwrap(), 2);

        let mut update = vec![4, 2, 4, 1, 0, 0, 0];
        update.extend(0_u8..16);
        for piece in [&b"meta"[..], b"il", b"pdb"] {
            update.extend((piece.len() as u32).to_le_bytes());
            update.extend(piece);
        }
        update.extend([1, 0, 0, 0, 7, 0, 0, 2, 0]);
        watch.write_all(&update).unwrap();
        let mut good = [0; 6];
        watch.read_exact(&mut good).unwrap();
        assert_eq!(good, [3, 1, 0, 0, 0, 0]);

        watch.write_all(&update[1..]).unwrap();
        let mut bad = [0; 6];
        watch.read_exact(&mut bad).unwrap();
        assert_eq!(bad, [3, 0, 1, 0, 0, 0]);
        assert_eq!(read_text(&mut watch).unwrap(), "não deu");
        assert_eq!(read_byte(&mut watch).unwrap(), 2);
        drop(watch);
        let seen = serving.join().unwrap();
        assert_eq!(seen[0].module, "03020100-0504-0706-0809-0a0b0c0d0e0f");
        assert_eq!(
            (seen[0].metadata.as_slice(), seen[0].il.as_slice()),
            (&b"meta"[..], &b"il"[..])
        );
    }

    #[test]
    fn greets_as_each_sdk_expects() {
        let greetings = [
            (&b"..PipeListener\0Log.."[..], Greeting::Bare, &[0][..]),
            (b"..NamedPipeTransport\0Log..", Greeting::Typed, &[1, 0]),
            (
                b"..NamedPipeTransport\0<ProcessId>k__BackingField..",
                Greeting::WithProcess,
                &[1, 1, 4, 1, 0, 0],
            ),
        ];
        for (piece, greeting, start) in greetings {
            assert_eq!(Greeting::of(piece), greeting);
            let message = greeting.message(260);
            let mut capabilities = message.strip_prefix(start).unwrap();
            assert_eq!(read_text(&mut capabilities).unwrap(), CAPABILITIES);
            assert!(capabilities.is_empty());
        }
    }

    #[test]
    fn another_format_is_refused() {
        let (mut mine, mut watch) = UnixStream::pair().unwrap();
        watch.write_all(&[2, 9]).unwrap();
        let error = serve(&mut mine, &[], |_| Ok(())).unwrap_err();
        assert!(error.to_string().contains("versão 9"));
    }
}
