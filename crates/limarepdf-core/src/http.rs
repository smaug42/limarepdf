//! A small HTTP/1.1 client of LimarePDF's own, on the standard library alone: one request
//! posted, and its answer read whole within a deadline and up to a size. The printing
//! service is asked through it (`ipp.rs`), over CUPS's own socket or its port.

use crate::Result;
use anyhow::{anyhow, bail};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// Where a server listens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Server {
    /// A local socket, as CUPS's own.
    Socket(PathBuf),
    /// A host and its port.
    Host(String, u16),
}

impl Server {
    /// The server as a `Host` header names it.
    fn host_header(&self) -> String {
        match self {
            Server::Socket(_) => "localhost".to_string(),
            Server::Host(h, p) => format!("{}:{p}", bracketed(h)),
        }
    }
}

/// A request to post, and how its answer is waited for.
pub(crate) struct Post<'a> {
    /// Who answers, as messages name it ("the printing service").
    pub(crate) who: &'a str,
    pub(crate) server: &'a Server,
    pub(crate) path: &'a str,
    pub(crate) content_type: &'a str,
    pub(crate) body: &'a [u8],
    /// The time the whole exchange may take, connecting included.
    pub(crate) limit: Duration,
    /// The longest answer read, its head included.
    pub(crate) most: usize,
}

/// An answer, read whole.
#[derive(Debug)]
pub(crate) struct Answer {
    /// Its first line, as "HTTP/1.1 200 OK".
    pub(crate) status_line: String,
    /// Its status code; 0 when the first line doesn't give one.
    pub(crate) code: u16,
    headers: Vec<(String, String)>,
    /// Its body, put together when sent in chunks.
    pub(crate) body: Vec<u8>,
}

impl Answer {
    /// The value of the header `name` (in any case), if the answer has it.
    pub(crate) fn header(&self, name: &str) -> Option<&str> {
        (self.headers.iter())
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

/// `h` as it goes in a URI or a Host header: an IPv6 address in brackets.
pub(crate) fn bracketed(h: &str) -> String {
    if h.contains(':') {
        format!("[{h}]")
    } else {
        h.to_string()
    }
}

/// A connection to a server.
enum Conn {
    #[cfg(unix)]
    Socket(std::os::unix::net::UnixStream),
    Tcp(std::net::TcpStream),
}

impl Conn {
    fn open(who: &str, server: &Server, limit: Duration) -> Result<Conn> {
        let cannot = |e: std::io::Error| anyhow!("cannot reach {who}: {e}");
        match server {
            #[cfg(unix)]
            Server::Socket(p) => Ok(Conn::Socket(
                std::os::unix::net::UnixStream::connect(p).map_err(cannot)?,
            )),
            #[cfg(not(unix))]
            Server::Socket(_) => bail!("cannot reach {who}: no local sockets here"),
            Server::Host(h, port) => {
                use std::net::ToSocketAddrs;
                let addrs = (h.as_str(), *port).to_socket_addrs().map_err(cannot)?;
                let mut last = None;
                for a in addrs {
                    match std::net::TcpStream::connect_timeout(&a, limit) {
                        Ok(s) => return Ok(Conn::Tcp(s)),
                        Err(e) => last = Some(e),
                    }
                }
                Err(cannot(last.unwrap_or_else(|| {
                    std::io::Error::new(std::io::ErrorKind::NotFound, "no address")
                })))
            }
        }
    }
    /// Waits on each read and write for at most `d`.
    fn wait_at_most(&self, d: Duration) -> std::io::Result<()> {
        let d = Some(d.max(Duration::from_millis(1)));
        match self {
            #[cfg(unix)]
            Conn::Socket(s) => s.set_read_timeout(d).and(s.set_write_timeout(d)),
            Conn::Tcp(s) => s.set_read_timeout(d).and(s.set_write_timeout(d)),
        }
    }
}

impl Read for Conn {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            #[cfg(unix)]
            Conn::Socket(s) => s.read(buf),
            Conn::Tcp(s) => s.read(buf),
        }
    }
}

impl Write for Conn {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match self {
            #[cfg(unix)]
            Conn::Socket(s) => s.write(buf),
            Conn::Tcp(s) => s.write(buf),
        }
    }
    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            #[cfg(unix)]
            Conn::Socket(s) => s.flush(),
            Conn::Tcp(s) => s.flush(),
        }
    }
}

/// Posts `p`'s body and returns the answer, whatever its status, all within its limit.
pub(crate) fn post(p: &Post) -> Result<Answer> {
    let who = p.who;
    let deadline = Instant::now() + p.limit;
    let left = || deadline.saturating_duration_since(Instant::now());
    let too_slow = || anyhow!("{who} didn't answer within {} seconds", p.limit.as_secs());
    let head = format!(
        "POST {} HTTP/1.1\r\nHost: {}\r\nContent-Type: {}\r\nContent-Length: {}\r\n\
         Connection: close\r\n\r\n",
        p.path,
        p.server.host_header(),
        p.content_type,
        p.body.len()
    );
    let mut conn = Conn::open(who, p.server, p.limit)?;
    let lost = |e: std::io::Error| match e.kind() {
        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut => too_slow(),
        _ => anyhow!("{who} stopped answering: {e}"),
    };
    conn.wait_at_most(left()).map_err(lost)?;
    conn.write_all(head.as_bytes()).map_err(lost)?;
    conn.write_all(p.body).map_err(lost)?;
    let mut reply = Vec::new();
    let mut buf = [0u8; 16 << 10];
    loop {
        if left().is_zero() {
            return Err(too_slow());
        }
        // macOS refuses to change the waits of a socket whose other end has closed, as CUPS
        // closes it after answering (BUG-48): the wait set before still ends by the deadline,
        // so what is left of the answer is read on.
        match conn.wait_at_most(left()) {
            Err(e) if e.kind() != std::io::ErrorKind::InvalidInput => return Err(lost(e)),
            _ => {}
        }
        let n = match conn.read(&mut buf) {
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(lost(e)),
        };
        if n == 0 {
            break;
        }
        reply.extend_from_slice(&buf[..n]);
        if reply.len() > p.most {
            bail!("{who}'s answer is too long");
        }
    }
    read_answer(who, &reply)
}

/// The HTTP answer `reply`, from `who`, read whole: its body by its length, in chunks, or to
/// the end. A body that is cut short is refused when the status is a success; another
/// status is given with what body could be read.
pub(crate) fn read_answer(who: &str, reply: &[u8]) -> Result<Answer> {
    let short = || anyhow!("{who}'s answer was cut short");
    let split = reply.windows(4).position(|w| w == b"\r\n\r\n");
    let split = split.ok_or_else(short)?;
    let head = String::from_utf8_lossy(&reply[..split]);
    let rest = &reply[split + 4..];
    let mut lines = head.lines();
    let status_line = lines.next().unwrap_or_default().to_string();
    let code = (status_line.split_whitespace().nth(1))
        .and_then(|c| c.parse().ok())
        .unwrap_or(0);
    let headers: Vec<(String, String)> = lines
        .filter_map(|l| {
            let (k, v) = l.split_once(':')?;
            Some((k.trim().to_string(), v.trim().to_string()))
        })
        .collect();
    let mut answer = Answer {
        status_line,
        code,
        headers,
        body: Vec::new(),
    };
    let chunked = answer
        .header("Transfer-Encoding")
        .is_some_and(|v| v.eq_ignore_ascii_case("chunked"));
    // A length that isn't a number is read past, to the end.
    let length = (answer.header("Content-Length")).and_then(|v| v.parse::<usize>().ok());
    let body = if chunked {
        dechunked(rest).ok_or_else(short)
    } else {
        match length {
            Some(n) if rest.len() >= n => Ok(rest[..n].to_vec()),
            Some(_) => Err(short()),
            None => Ok(rest.to_vec()),
        }
    };
    match body {
        Ok(b) => answer.body = b,
        Err(e) if (200..300).contains(&answer.code) => return Err(e),
        Err(_) => {}
    }
    Ok(answer)
}

/// A body sent in chunks, put together; `None` when it is cut short.
fn dechunked(mut rest: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    loop {
        let end = rest.windows(2).position(|w| w == b"\r\n")?;
        let size = String::from_utf8_lossy(&rest[..end]);
        let size = size.split(';').next().unwrap_or_default().trim();
        let n = usize::from_str_radix(size, 16).ok()?;
        rest = &rest[end + 2..];
        if n == 0 {
            return Some(out);
        }
        out.extend_from_slice(rest.get(..n)?);
        rest = rest.get(n + 2..)?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_are_read_by_length_in_chunks_or_to_the_end() {
        let read = |r: &[u8]| read_answer("the server", r);
        let a = read(b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nabcXYZ").unwrap();
        assert_eq!((a.code, &a.body[..]), (200, &b"abc"[..]));
        let chunked = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n2;x=y\r\nde\r\n0\r\n\r\n";
        assert_eq!(read(chunked).unwrap().body, b"abcde");
        let a = read(b"HTTP/1.0 200 OK\r\ncontent-type: x/y\r\n\r\nto the end").unwrap();
        assert_eq!(
            (&a.body[..], a.header("Content-Type")),
            (&b"to the end"[..], Some("x/y"))
        );
        let a = read(b"HTTP/1.1 403 Forbidden\r\n\r\n").unwrap();
        assert_eq!(
            (a.code, a.status_line.as_str()),
            (403, "HTTP/1.1 403 Forbidden")
        );
        let moved =
            b"HTTP/1.1 301 Moved\r\nLocation: http://b.example/\r\nContent-Length: 99\r\n\r\n";
        let a = read(moved).unwrap();
        assert_eq!(
            (a.code, a.header("location")),
            (301, Some("http://b.example/"))
        );
        for cut in [
            &b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nabc"[..],
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n9\r\nabc",
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nzz\r\nabc",
            b"HTTP/1.1 200 OK\r\n",
        ] {
            let e = read(cut).unwrap_err().to_string();
            assert_eq!(e, "the server's answer was cut short");
        }
    }
}
