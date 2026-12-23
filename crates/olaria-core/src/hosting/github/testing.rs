//! A server that answers what each test recorded, in order.

use std::{
    io::{BufRead as _, BufReader, Read as _, Write as _},
    net::TcpListener,
    thread::JoinHandle,
};

pub struct Server {
    address: String,
    serving: JoinHandle<Vec<String>>,
}

impl Server {
    /// Each answer is for the request that starts like this.
    pub fn start<const N: usize>(answers: [(&str, u16, &str); N]) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let answers = answers.map(|(start, code, body)| (start.to_owned(), code, body.to_owned()));
        let serving = std::thread::spawn(move || {
            let mut requests = Vec::new();
            for (start, code, body) in answers {
                let (mut stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let (mut request, mut length) = (String::new(), 0);
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if let Some(size) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = size.trim().parse().unwrap();
                    }
                    request.push_str(&line);
                    if line == "\r\n" {
                        break;
                    }
                }
                let mut sent = vec![0; length];
                reader.read_exact(&mut sent).unwrap();
                request.push_str(&String::from_utf8(sent).unwrap());
                assert!(request.starts_with(&start), "esperava {start}, veio {request}");
                let size = body.len();
                write!(
                    stream,
                    "HTTP/1.1 {code} X\r\nContent-Length: {size}\r\nConnection: close\r\n\r\n{body}"
                )
                .unwrap();
                requests.push(request);
            }
            requests
        });
        Self { address, serving }
    }

    pub fn address(&self) -> String {
        self.address.clone()
    }

    /// The requests, after all the answers were given.
    pub fn finish(self) -> Vec<String> {
        self.serving.join().unwrap()
    }
}
