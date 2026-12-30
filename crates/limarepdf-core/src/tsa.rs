//! Asking a timestamp authority for a timestamp as a signature is made (RFC 3161, #249): a
//! request for the signature's value, sent over plain HTTP (`http.rs`), and the answer read
//! and checked before its token goes into the signature (`cms_write.rs`). The authority
//! signs what it answers, so plain HTTP loses nothing, and LimarePDF talks to no server over
//! HTTPS. Only the server the signer set is asked, only while signing and only when the
//! signer chose a timestamp; what it is sent is the digest of the signature's value and a
//! random number, nothing of the document.

use crate::asn1::{self, der_octets, der_oid, der_seq, der_uint, Tlv};
use crate::cms_check::{self, oid, DigestAlg, Fail};
use crate::http::{self, Server};
use crate::trust::Purpose;
use crate::Result;
use anyhow::anyhow;
use std::time::Duration;

/// How long asking a timestamp server may take, connecting included.
pub(crate) const LIMIT: Duration = Duration::from_secs(30);
/// The longest answer read: a token is a few kilobytes, its certificates included.
const MOST: usize = 1 << 20;
/// A timestamp request's media type, as it is sent (RFC 3161, 3.4).
const QUERY: &str = "application/timestamp-query";

/// Why no timestamp could be had, so nothing was signed (#249, Q2 A): the app offers to
/// sign without one, the command line fails with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TimestampFailed {
    /// The server, as [`TimestampServer::host`] names it.
    pub server: String,
    /// What went wrong, in words.
    pub why: String,
}

impl std::fmt::Display for TimestampFailed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "no timestamp could be had, so nothing was signed: {}",
            self.why
        )
    }
}

impl std::error::Error for TimestampFailed {}

/// A timestamp server, read from the address the signer set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TimestampServer {
    host: String,
    port: u16,
    /// The path asked, with its query if it has one; `/` at least.
    path: String,
}

impl TimestampServer {
    /// Reads `address`: `http://host[:port][/path]`, or the host and path without
    /// `http://`. An HTTPS address, another kind, a user name, no host or a port that isn't
    /// one are refused, saying why.
    pub fn parse(address: &str) -> Result<TimestampServer> {
        let a = address.trim();
        let rest = match a.split_once("://") {
            Some((scheme, rest)) if scheme.eq_ignore_ascii_case("http") => rest,
            Some((scheme, _)) if scheme.eq_ignore_ascii_case("https") => {
                return Err(anyhow!(
                    "LimarePDF asks timestamp servers over plain HTTP only (what they answer is \
                     signed, so nothing is lost): give the server's http:// address"
                ))
            }
            Some((scheme, _)) => {
                return Err(anyhow!(
                    "“{}” isn't a timestamp server's address: it should start with http://",
                    crate::display_line(scheme, 40)
                ))
            }
            None => a,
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
            return Err(anyhow!(
                "LimarePDF can't sign in to timestamp servers: give an address without a user name"
            ));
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
            return Err(anyhow!(
                "“{}” isn't a timestamp server's address",
                crate::display_line(a, 80)
            ));
        }
        let port = match port {
            None => 80,
            Some(p) => p.parse().ok().filter(|&p: &u16| p > 0).ok_or_else(|| {
                anyhow!(
                    "“{}” isn't a port number, in the timestamp server's address",
                    crate::display_line(p, 20)
                )
            })?,
        };
        Ok(TimestampServer {
            host: host.to_string(),
            port,
            path,
        })
    }

    /// The server's host, as messages and the signing window name it.
    pub fn host(&self) -> &str {
        &self.host
    }

    /// The address written in full, `http://` and all.
    pub fn address(&self) -> String {
        let port = if self.port == 80 {
            String::new()
        } else {
            format!(":{}", self.port)
        };
        format!("http://{}{port}{}", http::bracketed(&self.host), self.path)
    }

    /// The server as messages name it.
    fn who(&self) -> String {
        format!("the timestamp server {}", self.host)
    }
}

/// A timestamp token over `value` (a signature's value) from `server`, checked
/// ([`check_token`]). Each problem is a [`TimestampFailed`], in words.
pub(crate) fn timestamp(server: &TimestampServer, value: &[u8]) -> Result<Vec<u8>> {
    timestamp_within(server, value, LIMIT)
}

/// [`timestamp`], given `limit` to answer in.
fn timestamp_within(server: &TimestampServer, value: &[u8], limit: Duration) -> Result<Vec<u8>> {
    let failed = |why: String| {
        anyhow::Error::new(TimestampFailed {
            server: server.host.clone(),
            why,
        })
    };
    let nonce = u64::from_be_bytes(crate::pkcs12::random::<8>()?);
    let who = server.who();
    let answer = http::post(&http::Post {
        who: &who,
        server: &Server::Host(server.host.clone(), server.port),
        path: &server.path,
        content_type: QUERY,
        body: &request(value, nonce),
        limit,
        most: MOST,
    })
    .map_err(|e| failed(format!("{e:#}")))?;
    let token = token_in(&who, &answer).map_err(failed)?;
    check_token(&who, &token, value, nonce).map_err(failed)?;
    Ok(token)
}

/// A timestamp request (RFC 3161 TimeStampReq) for `value`: its SHA-256 digest (written
/// with its NULL parameters, as OpenSSL writes it), `nonce`, and the authority's certificate
/// asked for, so that the token carries it.
fn request(value: &[u8], nonce: u64) -> Vec<u8> {
    let alg = der_seq(&[&der_oid(&oid::SHA256), &[asn1::NULL, 0]]);
    let imprint = der_seq(&[&alg, &der_octets(&DigestAlg::Sha256.hash(&[value]))]);
    der_seq(&[
        &der_uint(1),
        &imprint,
        &der_uint(nonce),
        &[0x01, 0x01, 0xff],
    ])
}

/// The token in `who`'s HTTP answer, once it granted one; why not, in words.
fn token_in(who: &str, answer: &http::Answer) -> std::result::Result<Vec<u8>, String> {
    match answer.code {
        200 => {}
        301 | 302 | 303 | 307 | 308 => {
            let to = answer.header("Location").unwrap_or("another address");
            return Err(format!(
                "{who} sent LimarePDF to {}, which isn't followed: set the address it gives \
                 instead, if it is a timestamp server's http:// address",
                crate::display_line(to, 80)
            ));
        }
        _ => {
            return Err(format!(
                "{who} answered “{}”",
                crate::display_line(&answer.status_line, 80)
            ))
        }
    }
    granted(who, &answer.body)
}

/// The token a timestamp reply (RFC 3161 TimeStampResp) grants; why there is none, in words:
/// the server's own if it gave any.
fn granted(who: &str, reply: &[u8]) -> std::result::Result<Vec<u8>, String> {
    let unreadable = |e: anyhow::Error| format!("{who}'s answer isn't a timestamp ({e})");
    let kids = (Tlv::read_all(reply).and_then(|t| t.expect(asn1::SEQUENCE, "TimeStampResp")))
        .and_then(|t| t.children())
        .map_err(unreadable)?;
    let Some(status) = kids.first() else {
        return Err(unreadable(anyhow!("no status")));
    };
    let parts = (status.expect(asn1::SEQUENCE, "PKIStatusInfo"))
        .and_then(|s| s.children())
        .map_err(unreadable)?;
    let code = (parts.first().ok_or_else(|| anyhow!("no status")))
        .and_then(|s| s.expect(asn1::INTEGER, "status")?.uint())
        .map_err(unreadable)?;
    // 0 granted, 1 granted with changes; the others give no token.
    if code <= 1 {
        let token = kids.get(1).ok_or_else(|| unreadable(anyhow!("no token")))?;
        return Ok(token.raw.to_vec());
    }
    let mut said: Vec<String> = Vec::new();
    for p in &parts[1..] {
        match p.tag {
            asn1::SEQUENCE => {
                let texts = p.children().unwrap_or_default();
                said.extend(texts.iter().filter_map(Tlv::text));
            }
            asn1::BIT_STRING => said.extend(failures(p.body)),
            _ => {}
        }
    }
    let what = match code {
        3 => "said to ask again later",
        _ => "refused to give a timestamp",
    };
    let said: Vec<String> = said.iter().map(|s| crate::display_line(s, 120)).collect();
    Err(if said.is_empty() {
        format!("{who} {what}")
    } else {
        format!("{who} {what}: {}", said.join("; "))
    })
}

/// What a PKIFailureInfo (the contents of a DER BIT STRING) says, in words.
fn failures(body: &[u8]) -> Vec<String> {
    const WORDS: [(usize, &str); 8] = [
        (0, "it doesn't take the digest used"),
        (2, "the request isn't one it takes"),
        (5, "the request is malformed"),
        (14, "its clock can't be used now"),
        (15, "it doesn't give timestamps of the kind asked for"),
        (16, "it doesn't take what the request adds"),
        (17, "it can't give what was asked for"),
        (25, "it failed"),
    ];
    // The first content byte counts the unused bits; bit 0 is the first byte's highest.
    let bits = body.get(1..).unwrap_or_default();
    let set = |n: usize| bits.get(n / 8).is_some_and(|b| b & (0x80 >> (n % 8)) != 0);
    WORDS
        .iter()
        .filter(|(n, _)| set(*n))
        .map(|(_, w)| (*w).to_string())
        .collect()
}

/// Checks `token`, from `who`, as one for `value` asked with `nonce`: the authority's
/// signature over its timestamp information and the imprint (`cms_check`), the imprint a
/// SHA-256 digest as asked, the nonce sent back, an authority certificate meant for
/// timestamps alone, as RFC 3161 requires (the rule trust checking follows), and nothing
/// verifying would warn of: the certificate valid at the time given, an RSA key of 2048
/// bits at least, no SHA-1. A token that verifying warns of is no use to the signer.
fn check_token(
    who: &str,
    token: &[u8],
    value: &[u8],
    nonce: u64,
) -> std::result::Result<(), String> {
    let stamp = cms_check::check_timestamp(token, &[value]).map_err(|f| match f {
        Fail::Broken(why) => format!("{who}'s timestamp doesn't check: {why}"),
        Fail::CantCheck(why) => format!("{who}'s timestamp can't be checked: {why}"),
    })?;
    if stamp.digest != DigestAlg::Sha256 {
        return Err(format!(
            "{who}'s timestamp is made with {}, not the SHA-256 digest asked for",
            stamp.digest.name()
        ));
    }
    if stamp.nonce.as_deref() != Some(&der_uint(nonce)[..]) {
        return Err(format!(
            "{who}'s timestamp wasn't made for LimarePDF's request (its number differs)"
        ));
    }
    let unusable = |why: &str| Err(format!("{who}'s timestamp can't be used: {why}"));
    if let Some(why) = Purpose::Timestamping.leaf_use_problem(&stamp.authority) {
        return unusable(&why);
    }
    if !stamp.authority.valid_at(stamp.time) {
        return unusable("the timestamp authority's certificate isn't valid at the time it gives");
    }
    if let Some(bits) = cms_check::rsa_bits(&stamp.authority).filter(|&b| b < 2048) {
        return unusable(&format!(
            "the timestamp authority uses a short {bits}-bit RSA key; 2048 bits is the minimum \
             considered safe"
        ));
    }
    if stamp.sig_digest == DigestAlg::Sha1 {
        return unusable("it is signed with SHA-1, which is no longer safe against forgery");
    }
    Ok(())
}

/// What the `timestamp_reply` fuzz target reads (#249): `data` is a request's nonce (8
/// bytes, big-endian), the signature value it asked for (its length in 2 bytes, then the
/// value) and what came back. That is read as an HTTP answer, its reply and the token it
/// grants checked as signing checks them; then as a bare reply and as a bare token, so that
/// what changes inside them isn't first refused for HTTP's lengths. Gives what the HTTP
/// answer's token checked to, `None` when it granted none, for the tests that the target's
/// seeds go as far as signing does.
#[cfg(any(fuzzing, test))]
pub(crate) fn fuzz_reply(data: &[u8]) -> Option<std::result::Result<(), String>> {
    let (nonce, rest) = data.split_first_chunk::<8>()?;
    let (len, rest) = rest.split_first_chunk::<2>()?;
    let (value, answer) = rest.split_at_checked(usize::from(u16::from_be_bytes(*len)))?;
    let nonce = u64::from_be_bytes(*nonce);
    let who = "the timestamp server fuzz.example";
    if let Ok(token) = granted(who, answer) {
        let _ = check_token(who, &token, value, nonce);
    }
    let _ = check_token(who, answer, value, nonce);
    let token = token_in(who, &http::read_answer(who, answer).ok()?).ok()?;
    Some(check_token(who, &token, value, nonce))
}

/// A stand-in timestamp authority for tests (core's own, and the app's and the command
/// line's through the `test-seams` feature): an HTTP server on 127.0.0.1 answering
/// timestamp requests as it is told, with tokens it signs with a key made as it starts.
#[cfg(any(test, feature = "test-seams"))]
pub mod timestamp_seam {
    use super::*;
    use crate::asn1::der;
    use crate::cms_write;
    use crate::ids::{stand_in_authority, UnlockedId};
    use std::io::{Read, Write};
    use std::net::{Ipv4Addr, TcpListener, TcpStream};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};

    /// How the stand-in answers a request.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub enum Answer {
        /// A token for the request, as a real authority gives it.
        Grant,
        /// The same, sent in chunks.
        GrantChunked,
        /// A token carrying its certificate `n` more times, a few hundred bytes each: enough
        /// of them make it larger than the room signing first keeps for it.
        GrantCarrying(usize),
        /// A refusal, in the authority's words and with a failure (an unknown digest).
        Refuse,
        /// A token for another value.
        WrongImprint,
        /// A token with another nonce than the request's.
        WrongNonce,
        /// A token from an authority whose certificate is a signer's, not for timestamps.
        NotForTimestamps,
        /// This HTTP status, with a page.
        Status(u16),
        /// A redirect to this address.
        Redirect(String),
        /// An answer longer than LimarePDF reads.
        TooLong,
        /// A page, not a timestamp reply.
        Junk,
        /// No answer: the connection is kept open until the stand-in is dropped.
        Silent,
    }

    /// A stand-in authority, serving until it is dropped.
    pub struct StandIn {
        port: u16,
        heard: Arc<Mutex<Vec<Vec<u8>>>>,
        sent: Arc<Mutex<Vec<Vec<u8>>>>,
        stop: Arc<AtomicBool>,
        thread: Option<std::thread::JoinHandle<()>>,
    }

    impl StandIn {
        /// Starts a stand-in answering each request with the next of `answers`, the last
        /// one again after that.
        pub fn start(answers: Vec<Answer>) -> StandIn {
            let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
            let port = listener.local_addr().unwrap().port();
            let heard = Arc::new(Mutex::new(Vec::new()));
            let sent = Arc::new(Mutex::new(Vec::new()));
            let stop = Arc::new(AtomicBool::new(false));
            let mut authority =
                stand_in_authority("LimarePDF stand-in timestamp authority", true).unwrap();
            let signer = stand_in_authority("LimarePDF stand-in signer", false).unwrap();
            let (h, a, s) = (heard.clone(), sent.clone(), stop.clone());
            let thread = std::thread::spawn(move || {
                for (n, conn) in listener.incoming().enumerate() {
                    if s.load(Ordering::SeqCst) {
                        break;
                    }
                    let Ok(mut conn) = conn else { continue };
                    let answer =
                        (answers.get(n).or(answers.last()).cloned()).unwrap_or(Answer::Grant);
                    let _ = conn.set_read_timeout(Some(Duration::from_secs(5)));
                    let Some(body) = read_request(&mut conn) else {
                        continue;
                    };
                    h.lock().unwrap().push(body.clone());
                    if answer == Answer::Silent {
                        while !s.load(Ordering::SeqCst) {
                            std::thread::sleep(Duration::from_millis(20));
                        }
                        break;
                    }
                    let reply = answer_for(&answer, &body, &mut authority, &signer, n as u64);
                    // Kept first, so that it is there once the answer is read.
                    a.lock().unwrap().push(reply.clone());
                    let _ = conn.write_all(&reply);
                }
            });
            StandIn {
                port,
                heard,
                sent,
                stop,
                thread: Some(thread),
            }
        }

        /// Its address, as a signer would set it.
        pub fn address(&self) -> String {
            format!("http://127.0.0.1:{}/tsr", self.port)
        }

        /// The bodies of the requests it was sent, in order.
        pub fn requests(&self) -> Vec<Vec<u8>> {
            self.heard.lock().unwrap().clone()
        }

        /// The whole HTTP answers it sent, in order: one for each request it answered.
        pub fn replies(&self) -> Vec<Vec<u8>> {
            self.sent.lock().unwrap().clone()
        }

        /// The `timestamp_reply` fuzz target's inputs for the `n`th request and the answer it
        /// was sent, with `value`, the signature value asked for: the request's nonce, the
        /// value's length and the value (as `fuzz_reply` reads them), then the whole answer,
        /// the reply in it, and the token in that, when there is one.
        pub fn fuzz_inputs(&self, n: usize, value: &[u8]) -> Vec<Vec<u8>> {
            let (asked, answer) = (&self.requests()[n], &self.replies()[n]);
            // TimeStampReq: its version and imprint, then the nonce.
            let kids = Tlv::read_all(asked).unwrap().children().unwrap();
            let nonce = kids[2..].iter().find(|t| t.tag == asn1::INTEGER);
            let nonce = nonce.unwrap().uint().unwrap().to_be_bytes();
            let length = u16::try_from(value.len()).unwrap().to_be_bytes();
            let head = [&nonce[..], &length, value].concat();
            let mut kept = vec![answer.clone()];
            if let Some(at) = answer.windows(4).position(|w| w == b"\r\n\r\n") {
                let body = &answer[at + 4..];
                kept.push(body.to_vec());
                let parts = Tlv::read_all(body).and_then(|t| t.children());
                kept.extend(parts.ok().and_then(|p| Some(p.get(1)?.raw.to_vec())));
            }
            kept.iter().map(|k| [&head[..], k].concat()).collect()
        }
    }

    impl Drop for StandIn {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::SeqCst);
            // Wakes the thread waiting for a connection.
            let _ = TcpStream::connect((Ipv4Addr::LOCALHOST, self.port));
            if let Some(t) = self.thread.take() {
                let _ = t.join();
            }
        }
    }

    /// A request's body, read by its length, once its head is.
    fn read_request(conn: &mut TcpStream) -> Option<Vec<u8>> {
        let mut got = Vec::new();
        let mut buf = [0u8; 4096];
        let head_end = loop {
            if let Some(at) = got.windows(4).position(|w| w == b"\r\n\r\n") {
                break at + 4;
            }
            let n = conn.read(&mut buf).ok().filter(|&n| n > 0)?;
            got.extend_from_slice(&buf[..n]);
        };
        let head = String::from_utf8_lossy(&got[..head_end]).to_ascii_lowercase();
        let length: usize = (head.lines())
            .find_map(|l| l.strip_prefix("content-length:"))
            .and_then(|v| v.trim().parse().ok())?;
        while got.len() < head_end + length {
            let n = conn.read(&mut buf).ok().filter(|&n| n > 0)?;
            got.extend_from_slice(&buf[..n]);
        }
        Some(got[head_end..head_end + length].to_vec())
    }

    /// The whole HTTP answer to `request` (a TimeStampReq's DER).
    fn answer_for(
        answer: &Answer,
        request: &[u8],
        authority: &mut UnlockedId,
        signer: &UnlockedId,
        serial: u64,
    ) -> Vec<u8> {
        let http = |status: &str, headers: &str, body: &[u8]| {
            let head = format!(
                "HTTP/1.1 {status}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            [head.as_bytes(), body].concat()
        };
        let reply = |token: Vec<u8>| der_seq(&[&der_seq(&[&der_uint(0)]), &token]);
        let ok = |body: &[u8]| {
            http(
                "200 OK",
                "Content-Type: application/timestamp-reply\r\n",
                body,
            )
        };
        let mint = |by: &UnlockedId, imprint: Option<Vec<u8>>, nonce: Option<Vec<u8>>| {
            token(by, request, imprint, nonce, serial)
        };
        match answer {
            Answer::Grant => ok(&reply(mint(authority, None, None))),
            Answer::GrantChunked => {
                let body = reply(mint(authority, None, None));
                let mut out = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec();
                for c in body.chunks(100) {
                    out.extend(format!("{:x}\r\n", c.len()).as_bytes());
                    out.extend(c);
                    out.extend(b"\r\n");
                }
                out.extend(b"0\r\n\r\n");
                out
            }
            Answer::GrantCarrying(n) => {
                authority.chain = vec![authority.cert.clone(); *n];
                let body = reply(mint(authority, None, None));
                authority.chain.clear();
                ok(&body)
            }
            Answer::Refuse => {
                let text = der_seq(&[&der(0x0c, b"request not accepted")]);
                // badAlg: bit 0, seven bits unused.
                let fail = der(asn1::BIT_STRING, &[7, 0x80]);
                ok(&der_seq(&[&der_seq(&[&der_uint(2), &text, &fail])]))
            }
            Answer::WrongImprint => {
                let alg = der_seq(&[&der_oid(&oid::SHA256), &[asn1::NULL, 0]]);
                let other = der_octets(&DigestAlg::Sha256.hash(&[b"another value"]));
                ok(&reply(mint(
                    authority,
                    Some(der_seq(&[&alg, &other])),
                    None,
                )))
            }
            Answer::WrongNonce => ok(&reply(mint(authority, None, Some(der_uint(7))))),
            Answer::NotForTimestamps => ok(&reply(mint(signer, None, None))),
            Answer::Status(code) => http(
                &format!("{code} Stand-in"),
                "Content-Type: text/html\r\n",
                b"<html>stand-in</html>",
            ),
            Answer::Redirect(to) => http("302 Found", &format!("Location: {to}\r\n"), b""),
            Answer::TooLong => ok(&vec![0; MOST + 1]),
            Answer::Junk => ok(b"<html>not a timestamp</html>"),
            Answer::Silent => Vec::new(),
        }
    }

    /// A token from `by` for `request`, with its imprint and nonce unless others are
    /// given: TSTInfo with an accuracy of a second, as real authorities write it, and a
    /// time to the millisecond.
    fn token(
        by: &UnlockedId,
        request: &[u8],
        imprint: Option<Vec<u8>>,
        nonce: Option<Vec<u8>>,
        serial: u64,
    ) -> Vec<u8> {
        // Version, imprint, then the policy asked for, the nonce and certReq, each optional.
        let kids = Tlv::read_all(request).unwrap().children().unwrap();
        let asked = kids[2..].iter().find(|t| t.tag == asn1::INTEGER);
        let imprint = imprint.unwrap_or_else(|| kids[1].raw.to_vec());
        let nonce = nonce.or_else(|| asked.map(|t| t.raw.to_vec()));
        let time = chrono::Utc::now().format("%Y%m%d%H%M%S%.3f").to_string();
        // DER writes no trailing zeros in the fraction (X.690 11.7).
        let time = time.trim_end_matches('0').trim_end_matches('.');
        let policy = der::asn1::ObjectIdentifier::new_unwrap("1.3.6.1.4.1.99999.1");
        let mut info = [
            der_uint(1),
            der_oid(&policy),
            imprint,
            der_uint(serial + 1),
            der(asn1::GENERALIZED_TIME, format!("{time}Z").as_bytes()),
            der_seq(&[&der_uint(1)]),
        ]
        .concat();
        info.extend(nonce.unwrap_or_default());
        let info = der(asn1::SEQUENCE, &info);
        cms_write::encapsulated(by, &oid::TST_INFO, &info).unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_read_as_plain_http() {
        let s = |a: &str| (TimestampServer::parse(a).ok()).map(|s| (s.host, s.port, s.path));
        let ok = |h: &str, p: u16, path: &str| Some((h.to_string(), p, path.to_string()));
        assert_eq!(
            s("http://timestamp.digicert.com"),
            ok("timestamp.digicert.com", 80, "/")
        );
        assert_eq!(
            s(" HTTP://tsa.example:8080/tsr "),
            ok("tsa.example", 8080, "/tsr")
        );
        assert_eq!(s("tsa.example/a/b?c=d"), ok("tsa.example", 80, "/a/b?c=d"));
        assert_eq!(s("tsa.example?c=d"), ok("tsa.example", 80, "/?c=d"));
        assert_eq!(s("http://[::1]:3180"), ok("::1", 3180, "/"));
        assert_eq!(s("127.0.0.1:9"), ok("127.0.0.1", 9, "/"));
        let refused = |a: &str, part: &str| {
            let e = TimestampServer::parse(a).unwrap_err().to_string();
            assert!(e.contains(part), "{a}: {e}");
        };
        refused("https://freetsa.org/tsr", "plain HTTP only");
        refused("ftp://tsa.example", "should start with http://");
        refused("http://user:pw@tsa.example", "can't sign in");
        refused("http://", "isn't a timestamp server's address");
        refused("http://tsa example", "isn't a timestamp server's address");
        refused("http://tsa.example:0", "isn't a port number");
        refused("http://tsa.example:99999", "isn't a port number");
        let t = TimestampServer::parse("tsa.example:8080/x").unwrap();
        assert_eq!(t.address(), "http://tsa.example:8080/x");
        assert_eq!(
            TimestampServer::parse("[::1]").unwrap().address(),
            "http://[::1]/"
        );
    }

    /// The request is RFC 3161's, as OpenSSL writes one: version 1, the SHA-256 imprint of
    /// the value with NULL parameters, the nonce, and the certificate asked for.
    #[test]
    fn the_request_asks_for_the_values_digest() {
        let r = request(b"value", 0x8000_0000_0000_0001);
        let kids = Tlv::read_all(&r).unwrap().children().unwrap();
        assert_eq!(kids.len(), 4);
        assert_eq!(kids[0].uint().unwrap(), 1);
        let mi = kids[1].children().unwrap();
        let alg = mi[0].children().unwrap();
        assert_eq!(alg[0].oid().unwrap(), oid::SHA256);
        assert_eq!(alg[1].tag, asn1::NULL);
        assert_eq!(mi[1].octets().unwrap(), DigestAlg::Sha256.hash(&[b"value"]));
        // A nonce with its top bit set is written positive.
        assert_eq!(kids[2].raw, [2, 9, 0, 0x80, 0, 0, 0, 0, 0, 0, 1]);
        assert_eq!(kids[3].raw, [1, 1, 0xff]);
    }

    /// A reply that grants nothing says why, in the server's words and the failure's.
    #[test]
    fn a_refusal_says_why() {
        let who = "the timestamp server t.example";
        let reply = |status: &[u8]| der_seq(&[&der_seq(&[status])]);
        let status = |n| der_uint(n);
        let text = asn1::der(asn1::SEQUENCE, &asn1::der(0x0c, b"policy not accepted"));
        // badAlg (bit 0) and timeNotAvailable (bit 14).
        let bits = asn1::der(asn1::BIT_STRING, &[1, 0x80, 0x02]);
        let refused = der_seq(&[&der_seq(&[&status(2), &text, &bits])]);
        let e = granted(who, &refused).unwrap_err();
        assert_eq!(
            e,
            "the timestamp server t.example refused to give a timestamp: policy not accepted; \
             it doesn't take the digest used; its clock can't be used now"
        );
        let e = granted(who, &reply(&status(3))).unwrap_err();
        assert_eq!(e, "the timestamp server t.example said to ask again later");
        let e = granted(who, &reply(&status(0))).unwrap_err();
        assert!(e.contains("isn't a timestamp (no token)"), "{e}");
        let e = granted(who, b"<html>").unwrap_err();
        assert!(e.starts_with("the timestamp server t.example's answer isn't a timestamp"));
        let token = der_seq(&[&der_oid(&oid::SIGNED_DATA)]);
        let ok = der_seq(&[&der_seq(&[&status(0)]), &token]);
        assert_eq!(granted(who, &ok).unwrap(), token);
    }

    const VALUE: &[u8] = b"the signature's value";

    /// Asks a stand-in authority answering with `answers` for a token over [`VALUE`],
    /// within `limit`; a failure is a [`TimestampFailed`], naming the server.
    fn ask(
        answers: Vec<Answer>,
        limit: Duration,
    ) -> (std::result::Result<Vec<u8>, String>, StandIn) {
        let s = StandIn::start(answers);
        (ask_at(&s.address(), limit), s)
    }

    fn ask_at(address: &str, limit: Duration) -> std::result::Result<Vec<u8>, String> {
        let server = TimestampServer::parse(address).unwrap();
        timestamp_within(&server, VALUE, limit).map_err(|e| {
            let f = e
                .downcast_ref::<TimestampFailed>()
                .expect("a TimestampFailed");
            assert_eq!(f.server, "127.0.0.1");
            f.why.clone()
        })
    }

    use timestamp_seam::{Answer, StandIn};

    /// A token granted, sent whole or in chunks, carrying more certificates or not, is
    /// taken: it is over the value, with the nonce the request sent and a time of now.
    #[test]
    fn granted_tokens_are_taken() {
        for a in [
            Answer::Grant,
            Answer::GrantChunked,
            Answer::GrantCarrying(3),
        ] {
            let (token, s) = ask(vec![a.clone()], LIMIT);
            let token = token.unwrap_or_else(|e| panic!("{a:?}: {e}"));
            let stamp = cms_check::check_timestamp(&token, &[VALUE]).unwrap();
            let asked = s.requests();
            assert_eq!(asked.len(), 1);
            let kids = Tlv::read_all(&asked[0]).unwrap().children().unwrap();
            assert_eq!(stamp.nonce.as_deref(), Some(kids[2].raw), "{a:?}");
            let carried = if a == Answer::GrantCarrying(3) { 4 } else { 1 };
            assert_eq!(stamp.certs.len(), carried, "{a:?}");
            let off = chrono::Utc::now() - stamp.time.with_timezone(&chrono::Utc);
            assert!(off.num_seconds().abs() < 60, "{a:?}: {off}");
        }
    }

    /// Every answer that gives no usable token is refused, saying why.
    #[test]
    fn other_answers_are_refused_saying_why() {
        let who = "the timestamp server 127.0.0.1";
        let cases = [
            (
                Answer::Refuse,
                format!(
                    "{who} refused to give a timestamp: request not accepted; it doesn't take \
                     the digest used"
                ),
            ),
            (
                Answer::WrongImprint,
                format!("{who}'s timestamp doesn't check: the timestamp is for different data"),
            ),
            (
                Answer::WrongNonce,
                format!(
                    "{who}'s timestamp wasn't made for LimarePDF's request (its number differs)"
                ),
            ),
            (
                Answer::NotForTimestamps,
                format!(
                    "{who}'s timestamp can't be used: the timestamp authority's certificate isn't \
                     meant for timestamps"
                ),
            ),
            (
                Answer::Status(500),
                format!("{who} answered “HTTP/1.1 500 Stand-in”"),
            ),
            (
                Answer::Redirect("https://tsa.example/tsr".into()),
                format!(
                    "{who} sent LimarePDF to https://tsa.example/tsr, which isn't followed: set \
                     the address it gives instead, if it is a timestamp server's http:// address"
                ),
            ),
            (Answer::TooLong, format!("{who}'s answer is too long")),
        ];
        for (a, why) in cases {
            let (got, _s) = ask(vec![a.clone()], LIMIT);
            assert_eq!(got.unwrap_err(), why, "{a:?}");
        }
        let (got, _s) = ask(vec![Answer::Junk], LIMIT);
        let got = got.unwrap_err();
        assert!(
            got.starts_with(&format!("{who}'s answer isn't a timestamp (")),
            "{got}"
        );
    }

    /// The stand-in's answers as the `timestamp_reply` fuzz target's inputs (its seeds) go as
    /// far as signing reads them: a granted token through every check, one that fails a check
    /// to it, and the other answers no further than signing goes.
    #[test]
    fn the_fuzz_targets_inputs_go_as_far_as_signing() {
        let first = |a: Answer| {
            let (_, s) = ask(vec![a], LIMIT);
            let inputs = s.fuzz_inputs(0, VALUE);
            (fuzz_reply(&inputs[0]), inputs.len())
        };
        for a in [
            Answer::Grant,
            Answer::GrantChunked,
            Answer::GrantCarrying(3),
        ] {
            assert_eq!(first(a.clone()).0, Some(Ok(())), "{a:?}");
        }
        // The whole answer, the reply in it, the token in that.
        assert_eq!(first(Answer::Grant).1, 3);
        for a in [
            Answer::WrongImprint,
            Answer::WrongNonce,
            Answer::NotForTimestamps,
        ] {
            assert!(matches!(first(a.clone()).0, Some(Err(_))), "{a:?}");
        }
        for a in [Answer::Refuse, Answer::Status(500), Answer::Junk] {
            assert_eq!(first(a.clone()).0, None, "{a:?}");
        }
    }

    /// A server that never answers is given up on at the limit, and one that isn't there
    /// at once.
    #[test]
    fn a_silent_or_missing_server_is_given_up_on() {
        let start = std::time::Instant::now();
        let (got, s) = ask(vec![Answer::Silent], Duration::from_secs(2));
        let got = got.unwrap_err();
        assert_eq!(
            got,
            "the timestamp server 127.0.0.1 didn't answer within 2 seconds"
        );
        assert!(start.elapsed() < Duration::from_secs(10));
        assert_eq!(s.requests().len(), 1, "the request was sent whole");
        drop(s);

        let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://127.0.0.1:{}/", free.local_addr().unwrap().port());
        drop(free);
        let got = ask_at(&address, LIMIT).unwrap_err();
        assert!(
            got.starts_with("cannot reach the timestamp server 127.0.0.1"),
            "{got}"
        );
    }
}
