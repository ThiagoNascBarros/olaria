//! The diagnostic port of the .NET runtime: a Unix socket with one request for each connection.
//!
//! <https://github.com/dotnet/diagnostics/blob/main/documentation/design-docs/ipc-protocol.md>

use std::io::{self, Read, Write};

const MAGIC: &[u8; 14] = b"DOTNET_IPC_V1\0";
const HEADER: usize = 20;
/// The command set of the answers, and the command of the good ones.
const SERVER: u8 = 0xFF;
const OK: u8 = 0;

/// Command sets and commands.
pub const RESUME_RUNTIME: (u8, u8) = (4, 1);
pub const SET_VARIABLE: (u8, u8) = (4, 3);

/// Sends a request and reads its answer.
pub fn ask(
    stream: &mut (impl Read + Write),
    (set, command): (u8, u8),
    payload: &[u8],
) -> io::Result<Vec<u8>> {
    let size = u16::try_from(HEADER + payload.len())
        .map_err(|_| io::Error::other("o pedido ao .NET é grande demais"))?;
    let mut message = MAGIC.to_vec();
    message.extend(size.to_le_bytes());
    message.extend([set, command, 0, 0]);
    message.extend(payload);
    stream.write_all(&message)?;
    let mut header = [0; HEADER];
    stream.read_exact(&mut header)?;
    if &header[..MAGIC.len()] != MAGIC {
        return Err(io::Error::other("o .NET respondeu algo desconhecido"));
    }
    let size = usize::from(u16::from_le_bytes([header[14], header[15]]));
    let mut body = vec![0; size.saturating_sub(HEADER)];
    stream.read_exact(&mut body)?;
    if (header[16], header[17]) == (SERVER, OK) {
        return Ok(body);
    }
    let code = body.first_chunk().map_or(0, |code| u32::from_le_bytes(*code));
    Err(io::Error::other(format!("o .NET recusou o pedido (0x{code:08X})")))
}

/// A text: how many UTF-16 units, with the zero at the end, and the units.
pub fn text(value: &str) -> Vec<u8> {
    let units: Vec<u16> = value.encode_utf16().chain([0]).collect();
    let size = u32::try_from(units.len()).unwrap_or(u32::MAX);
    let mut bytes = size.to_le_bytes().to_vec();
    bytes.extend(units.iter().flat_map(|unit| unit.to_le_bytes()));
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixStream;

    #[test]
    fn asks_and_reads_the_answer() {
        let (mut mine, mut theirs) = UnixStream::pair().unwrap();
        let runtime = std::thread::spawn(move || {
            let mut request = [0; HEADER + 8];
            theirs.read_exact(&mut request).unwrap();
            assert_eq!(request[14..18], [28, 0, 4, 3]);
            assert_eq!(request[20..], [2, 0, 0, 0, b'a', 0, 0, 0]);
            theirs.write_all(b"DOTNET_IPC_V1\0\x16\0\xFF\0\0\0hi").unwrap();
            theirs.read_exact(&mut request[..HEADER]).unwrap();
            theirs.write_all(b"DOTNET_IPC_V1\0\x18\0\xFF\xFF\0\0\x84\x13\x13\x80").unwrap();
        });
        assert_eq!(ask(&mut mine, SET_VARIABLE, &text("a")).unwrap(), b"hi");
        let refused = ask(&mut mine, RESUME_RUNTIME, &[]).unwrap_err();
        assert!(refused.to_string().contains("0x80131384"));
        runtime.join().unwrap();
    }
}
