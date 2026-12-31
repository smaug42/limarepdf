//! A small HTTP/1.1 client of LimarePDF's own, on the standard library alone: one request
//! posted or one address fetched, and its answer read whole within a deadline and up to a
//! size, redirects not followed. The printing service is asked through it (`ipp.rs`), over
//! CUPS's own socket or its port; timestamp servers (`tsa.rs`) and the servers that say
//! whether certificates were withdrawn (`revocation.rs`), over plain HTTP at the addresses
//! [`Address`] reads.

use crate::child::Waited;
use crate::Result;
use anyhow::{anyhow, bail};
use std::io::{Read, Write};
use std::net::SocketAddr;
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

/// An `http://` address: a host, a port and the path asked there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Address {
    pub(crate) host: String,
    pub(crate) port: u16,
    /// The path asked, with its query if it has one; `/` at least.
    pub(crate) path: String,
}

/// Why an address isn't one LimarePDF asks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum NotAsked {
    /// An `https://` address: LimarePDF asks over plain HTTP only.
    Https,
    /// Another kind of address, with what it starts with (empty when it names none).
    Scheme(String),
    /// A user name in it.
    UserName,
    /// No host, or a space in it.
    Unreadable,
    /// A port that isn't one, as written.
    Port(String),
}

impl Address {
    /// Reads `address`: `http://host[:port][/path]`, or, with `bare`, also the host and path
    /// without `http://`.
    pub(crate) fn parse(address: &str, bare: bool) -> std::result::Result<Address, NotAsked> {
        let a = address.trim();
        let rest = match a.split_once("://") {
            Some((scheme, rest)) if scheme.eq_ignore_ascii_case("http") => rest,
            Some((scheme, _)) if scheme.eq_ignore_ascii_case("https") => {
                return Err(NotAsked::Https)
            }
            Some((scheme, _)) => return Err(NotAsked::Scheme(scheme.to_string())),
            None if bare => a,
            None => return Err(NotAsked::Scheme(String::new())),
        };
        let (authority, path) = match rest.find(['/', '?']) {
            Some(at) => (&rest[..at], &rest[at..]),
            None => (rest, "/"),
        };
        let path = if path.starts_with('?') {
            format!("/{path}")
        } else {
            path.to_string()
        };
        if authority.contains('@') {
            return Err(NotAsked::UserName);
        }
        let (host, port) = match authority.strip_prefix('[') {
            Some(v6) => match v6.split_once(']') {
                Some((h, p)) => (h, p.strip_prefix(':')),
                None => (v6, None),
            },
            None => match authority.rsplit_once(':') {
                Some((h, p)) if !h.contains(':') => (h, Some(p)),
                _ => (authority, None),
            },
        };
        if host.is_empty()
            || host.contains(char::is_whitespace)
            || path.contains(char::is_whitespace)
        {
            return Err(NotAsked::Unreadable);
        }
        let port = match port {
            None => 80,
            Some(p) => (p.parse().ok().filter(|&p: &u16| p > 0))
                .ok_or_else(|| NotAsked::Port(p.to_string()))?,
        };
        Ok(Address {
            host: host.to_string(),
            port,
            path,
        })
    }

    /// The server it names.
    pub(crate) fn server(&self) -> Server {
        Server::Host(self.host.clone(), self.port)
    }

    /// The address written in full, `http://` and all.
    pub(crate) fn written(&self) -> String {
        let port = if self.port == 80 {
            String::new()
        } else {
            format!(":{}", self.port)
        };
        format!("http://{}{port}{}", bracketed(&self.host), self.path)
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
    /// The time the whole exchange may take, finding the server's address and connecting
    /// included.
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
    /// Connects to `server` by `deadline`, its name looked up by then too.
    fn open(server: &Server, deadline: Instant) -> std::io::Result<Conn> {
        match server {
            #[cfg(unix)]
            Server::Socket(p) => Ok(Conn::Socket(std::os::unix::net::UnixStream::connect(p)?)),
            #[cfg(not(unix))]
            Server::Socket(_) => Err(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "no local sockets here",
            )),
            Server::Host(h, port) => {
                use std::net::ToSocketAddrs;
                let host = (h.clone(), *port);
                let lookup = move || host.to_socket_addrs().map(Iterator::collect);
                let addrs = looked_up(lookup, deadline)?;
                let s = reach(&addrs, deadline, std::net::TcpStream::connect_timeout)?;
                Ok(Conn::Tcp(s))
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

/// The addresses `lookup` finds by `deadline`. A name lookup can't be stopped, so it runs on
/// a thread of its own, left to finish alone when the deadline passes first.
fn looked_up(
    lookup: impl FnOnce() -> std::io::Result<Vec<SocketAddr>> + Send + 'static,
    deadline: Instant,
) -> std::io::Result<Vec<SocketAddr>> {
    let left = deadline.saturating_duration_since(Instant::now());
    match crate::child::within(left, lookup) {
        Waited::Done(found) => found,
        Waited::TooSlow => Err(std::io::ErrorKind::TimedOut.into()),
        Waited::Lost => Err(std::io::Error::other("looking up its address failed")),
    }
}

/// The first of `addrs` that `connect` reaches by `deadline`, each tried in turn with an
/// equal share of the time left, so that one that never answers (an IPv6 address where the
/// network drops IPv6) leaves time for the next.
fn reach<T>(
    addrs: &[SocketAddr],
    deadline: Instant,
    mut connect: impl FnMut(&SocketAddr, Duration) -> std::io::Result<T>,
) -> std::io::Result<T> {
    let mut last = None;
    for (i, a) in addrs.iter().enumerate() {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(std::io::ErrorKind::TimedOut.into());
        }
        let ways = u32::try_from(addrs.len() - i).unwrap_or(u32::MAX);
        match connect(a, (left / ways).max(Duration::from_millis(1))) {
            Ok(s) => return Ok(s),
            Err(e) => last = Some(e),
        }
    }
    Err(last.unwrap_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "no address")))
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
    let head = format!(
        "POST {} HTTP/1.1\r\nHost: {}\r\nContent-Type: {}\r\nContent-Length: {}\r\n\
         Connection: close\r\n\r\n",
        p.path,
        p.server.host_header(),
        p.content_type,
        p.body.len()
    );
    exchange(p.who, p.server, &head, p.body, p.limit, p.most)
}

/// An address to fetch what is at, and how its answer is waited for.
pub(crate) struct Get<'a> {
    /// Who answers, as messages name it.
    pub(crate) who: &'a str,
    pub(crate) server: &'a Server,
    pub(crate) path: &'a str,
    /// The time the whole exchange may take, finding the server's address and connecting
    /// included.
    pub(crate) limit: Duration,
    /// The longest answer read, its head included.
    pub(crate) most: usize,
}

/// Fetches what is at `g`'s path and returns the answer, whatever its status (a redirect
/// isn't followed), all within its limit.
pub(crate) fn get(g: &Get) -> Result<Answer> {
    let head = format!(
        "GET {} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n\r\n",
        g.path,
        g.server.host_header()
    );
    exchange(g.who, g.server, &head, &[], g.limit, g.most)
}

/// Sends `head` and `body` to `server` and reads the answer whole, all within `limit` and
/// up to `most` bytes.
fn exchange(
    who: &str,
    server: &Server,
    head: &str,
    body: &[u8],
    limit: Duration,
    most: usize,
) -> Result<Answer> {
    let deadline = Instant::now() + limit;
    let left = || deadline.saturating_duration_since(Instant::now());
    let too_slow = || anyhow!("{who} didn't answer within {} seconds", limit.as_secs());
    let mut conn = Conn::open(server, deadline).map_err(|e| match e.kind() {
        std::io::ErrorKind::TimedOut => too_slow(),
        _ => anyhow!("cannot reach {who}: {e}"),
    })?;
    let lost = |e: std::io::Error| match e.kind() {
        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut => too_slow(),
        _ => anyhow!("{who} stopped answering: {e}"),
    };
    conn.wait_at_most(left()).map_err(lost)?;
    conn.write_all(head.as_bytes()).map_err(lost)?;
    conn.write_all(body).map_err(lost)?;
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
        if reply.len() > most {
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

    /// A name lookup that never ends (a resolver that drops what it is asked) is given up at
    /// the deadline, as the rest of the exchange is.
    #[test]
    fn a_name_lookup_ends_at_the_deadline() {
        let start = Instant::now();
        let slow = || {
            std::thread::sleep(Duration::from_secs(3));
            Ok(Vec::new())
        };
        let e = looked_up(slow, start + Duration::from_millis(200)).unwrap_err();
        assert_eq!(e.kind(), std::io::ErrorKind::TimedOut);
        assert!(
            start.elapsed() < Duration::from_secs(1),
            "{:?}",
            start.elapsed()
        );
    }

    /// A server's addresses share its one deadline: one that never answers (an IPv6 address
    /// where the network drops IPv6) leaves time for the next.
    #[test]
    fn a_server_s_addresses_share_its_deadline() {
        let addrs: Vec<SocketAddr> = vec![
            "[2001:db8::1]:80".parse().unwrap(),
            "192.0.2.1:80".parse().unwrap(),
        ];
        let limit = Duration::from_millis(800);
        let start = Instant::now();
        let mut given = Vec::new();
        let reached = reach(&addrs, start + limit, |a, d| {
            given.push(d);
            if a.is_ipv6() {
                std::thread::sleep(d);
                return Err(std::io::ErrorKind::TimedOut.into());
            }
            Ok(*a)
        });
        assert_eq!(reached.unwrap(), addrs[1]);
        assert!(given[0] <= limit / 2, "{given:?}");
        assert!(start.elapsed() < limit, "{:?}", start.elapsed());
        // None reached: why the last one wasn't.
        let refused = |_: &SocketAddr, _| -> std::io::Result<()> {
            Err(std::io::ErrorKind::ConnectionRefused.into())
        };
        let e = reach(&addrs, Instant::now() + limit, refused).unwrap_err();
        assert_eq!(e.kind(), std::io::ErrorKind::ConnectionRefused);
    }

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
