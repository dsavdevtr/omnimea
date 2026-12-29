//! WebDAV as a remote copy of the vault (Nextcloud, ownCloud, Yandex Disk, rclone...): GET, and
//! PUT guarded by the ETag it replaces (If-Match), or by If-None-Match: * for the first write.
//! A server whose certificate the bundled roots do not vouch for (a self-signed Nextcloud) is
//! accepted when the user trusted that exact certificate by its SHA-256 fingerprint.
//! S3-compatible storage is the same exchange (GET; PUT with If-Match / If-None-Match; ETag),
//! signed with AWS Signature Version 4 instead of a password (`WebDav::s3`).

use crate::remote::Remote;
use base64ct::{Base64, Encoding};
use hmac::{Hmac, KeyInit, Mac};
use rustls::client::WebPkiServerVerifier;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, ClientConnection, DigitallySignedStruct, RootCertStore, SignatureScheme, StreamOwned};
use sbvault::Error;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::net::IpAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use ureq::http::Uri;
use ureq::unversioned::resolver::DefaultResolver;
use ureq::unversioned::transport::{
    Buffers, ConnectionDetails, Connector, Either, LazyBuffers, NextTimeout, TcpConnector, Transport, TransportAdapter,
};
use zeroize::Zeroizing;

/// Same limit as the vault reader.
const MAX_FILE: u64 = 256 << 20;

/// How requests prove who sends them.
enum Auth {
    /// `Basic …`, ready to send.
    Basic(Zeroizing<String>),
    /// S3: an access key, its secret and the region, for a SigV4 signature on every request.
    S3 { access: String, secret: Zeroizing<String>, region: String },
}

pub struct WebDav {
    url: String,
    host: String,
    /// `host[:port]` and the path as sent: what a SigV4 signature covers.
    authority: String,
    path: String,
    auth: Auth,
    agent: ureq::Agent,
    refused: Arc<Mutex<Option<String>>>,
}

fn invalid(m: impl Into<String>) -> Error {
    Error::Invalid(m.into())
}

fn net(e: impl std::fmt::Display) -> Error {
    Error::Io(std::io::Error::other(format!("WebDAV: {e}")))
}

/// This computer or the local network, where plain http is accepted.
fn local(host: &str) -> bool {
    let host = host.trim_start_matches('[').trim_end_matches(']');
    host.eq_ignore_ascii_case("localhost")
        || host.to_ascii_lowercase().ends_with(".local")
        || host.parse::<IpAddr>().is_ok_and(|ip| match ip {
            IpAddr::V4(v) => v.is_loopback() || v.is_private() || v.is_link_local(),
            IpAddr::V6(v) => v.is_loopback() || (v.segments()[0] & 0xfe00) == 0xfc00,
        })
}

impl WebDav {
    /// `url`: the vault file itself (`https://cloud.example.org/remote.php/dav/files/me/personal.sbvault`).
    /// Plain http only to this computer or the local network: the password must not cross the
    /// internet in the clear (the vault itself is encrypted either way).
    /// `cert`: the fingerprint (as `fingerprint` writes it) of a certificate the user trusted.
    pub fn new(url: &str, user: &str, password: &str, cert: Option<&str>) -> Result<WebDav, Error> {
        let auth = Zeroizing::new(format!("Basic {}", Base64::encode_string(format!("{user}:{password}").as_bytes())));
        Self::build(url, Auth::Basic(auth), cert)
    }

    /// An S3-compatible bucket (AWS, MinIO, Yandex Object Storage, Backblaze B2, Cloudflare R2...):
    /// `url` is the object itself, path style (`https://s3.example.com/bucket/personal.sbvault`) or
    /// virtual-hosted (`https://bucket.s3.eu-central-1.amazonaws.com/personal.sbvault`); `region`
    /// as the provider names it (`us-east-1`, `ru-central1`, `auto` for R2).
    pub fn s3(url: &str, access: &str, secret: &str, region: &str, cert: Option<&str>) -> Result<WebDav, Error> {
        if access.trim().is_empty() || secret.is_empty() || region.trim().is_empty() {
            return Err(invalid("S3 needs an access key, its secret and the region"));
        }
        let auth = Auth::S3 {
            access: access.trim().into(),
            secret: Zeroizing::new(secret.into()),
            region: region.trim().into(),
        };
        Self::build(url, auth, cert)
    }

    fn build(url: &str, auth: Auth, cert: Option<&str>) -> Result<WebDav, Error> {
        let uri: Uri = url.parse().map_err(|_| invalid(format!("{url} is not a URL")))?;
        let host = uri.host().ok_or_else(|| invalid(format!("{url} has no server name")))?;
        // A login in the address would be kept and shown with it: it goes in the fields.
        if uri.authority().is_some_and(|a| a.as_str().contains('@')) {
            return Err(invalid("put the login and password in their fields, not in the address"));
        }
        match uri.scheme_str() {
            Some("https") => {}
            Some("http") if local(host) => {}
            Some("http") => {
                return Err(invalid(
                    "plain http only to this computer or the local network: use https (the password would \
                     cross the internet in the clear)",
                ));
            }
            _ => return Err(invalid(format!("{url}: use an https:// address"))),
        }
        let path = uri.path().to_ascii_lowercase();
        if !path.ends_with(".omnimea") && !path.ends_with(".sbvault") {
            return Err(invalid("the address of the vault file itself, ending in .omnimea"));
        }
        let pin = cert.map(|c| c.trim().to_ascii_uppercase());
        if pin
            .as_ref()
            .is_some_and(|c| c.len() != 95 || !c.split(':').all(|b| b.len() == 2 && u8::from_str_radix(b, 16).is_ok()))
        {
            return Err(invalid("the certificate fingerprint is not a SHA-256 one (32 hex bytes)"));
        }
        // As the request carries them: Host without its default port, the path S3 decodes to its key.
        let default = if uri.scheme_str() == Some("https") { ":443" } else { ":80" };
        let authority = uri
            .authority()
            .map(|a| a.as_str().strip_suffix(default).unwrap_or(a.as_str()).to_string())
            .unwrap_or_default();
        let path = uri.path().to_string();
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let roots = RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
        let roots =
            WebPkiServerVerifier::builder_with_provider(Arc::new(roots), provider.clone()).build().map_err(net)?;
        let refused = Arc::new(Mutex::new(None));
        let verifier = Arc::new(Verifier { roots, pin, refused: refused.clone() });
        let tls = ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(net)?
            .dangerous()
            .with_custom_certificate_verifier(verifier)
            .with_no_client_auth();
        // No redirects: a PUT redirected turns into a GET, which would read as written. No proxy
        // from the environment: plain http to the local network must not go through one.
        let config = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .max_redirects(0)
            .proxy(None)
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_global(Some(Duration::from_secs(120)))
            .build();
        let connector = TcpConnector::default().chain(Tls(Arc::new(tls)));
        let agent = ureq::Agent::with_parts(config, connector, DefaultResolver::default());
        Ok(WebDav { url: url.to_string(), host: host.to_string(), authority, path, auth, agent, refused })
    }

    pub fn host(&self) -> &str {
        &self.host
    }

    /// The fingerprint of the certificate the last refused connection showed: the user may trust it.
    pub fn refused_cert(&self) -> Option<String> {
        self.refused.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

/// `AB:CD:…`, as `openssl x509 -fingerprint -sha256` and the browsers show it.
pub fn fingerprint(der: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(der).iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(":")
}

/// The usual check against the bundled roots; failing that, the one certificate the user trusted.
#[derive(Debug)]
struct Verifier {
    roots: Arc<WebPkiServerVerifier>,
    pin: Option<String>,
    refused: Arc<Mutex<Option<String>>>,
}

impl ServerCertVerifier for Verifier {
    fn verify_server_cert(
        &self,
        cert: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        name: &ServerName<'_>,
        ocsp: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        self.roots.verify_server_cert(cert, intermediates, name, ocsp, now).or_else(|e| {
            let seen = fingerprint(cert);
            if self.pin.as_ref() == Some(&seen) {
                return Ok(ServerCertVerified::assertion());
            }
            // Offered for trust only if it would work trusted: the handshake is checked with the
            // certificate's key, which webpki cannot read from some (X.509 v1, bad encoding).
            if webpki::EndEntityCert::try_from(cert).is_ok() {
                *self.refused.lock().unwrap_or_else(|e| e.into_inner()) = Some(seen);
            }
            Err(e)
        })
    }

    // The handshake is signed with the certificate's key whichever way the certificate was accepted.
    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.roots.verify_tls12_signature(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.roots.verify_tls13_signature(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.roots.supported_verify_schemes()
    }
}

/// TLS with our verifier. ureq takes no custom verifier, so this is its rustls connector
/// (`ureq::unversioned::transport::RustlsConnector`) without the options this client does not use.
#[derive(Debug)]
struct Tls(Arc<ClientConfig>);

impl<In: Transport> Connector<In> for Tls {
    type Out = Either<In, TlsTransport>;

    fn connect(&self, details: &ConnectionDetails, chained: Option<In>) -> Result<Option<Self::Out>, ureq::Error> {
        let Some(transport) = chained else { return Ok(None) };
        if !details.needs_tls() || transport.is_tls() {
            return Ok(Some(Either::A(transport)));
        }
        let host = details.uri.host().unwrap_or_default().trim_start_matches('[').trim_end_matches(']');
        let name = ServerName::try_from(host).map_err(|_| ureq::Error::Tls("not a server name"))?.to_owned();
        let mut conn = ClientConnection::new(self.0.clone(), name)?;
        let mut sock = TransportAdapter::new(transport.boxed(), details.current_time.clone());
        sock.set_timeout(details.timeout);
        conn.complete_io(&mut sock)?;
        let buffers = LazyBuffers::new(details.config.input_buffer_size(), details.config.output_buffer_size());
        Ok(Some(Either::B(TlsTransport { buffers, stream: StreamOwned { conn, sock } })))
    }
}

struct TlsTransport {
    buffers: LazyBuffers,
    stream: StreamOwned<ClientConnection, TransportAdapter>,
}

impl std::fmt::Debug for TlsTransport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TlsTransport")
    }
}

impl Transport for TlsTransport {
    fn buffers(&mut self) -> &mut dyn Buffers {
        &mut self.buffers
    }

    fn transmit_output(&mut self, amount: usize, timeout: NextTimeout) -> Result<(), ureq::Error> {
        self.stream.get_mut().set_timeout(timeout);
        self.stream.write_all(&self.buffers.output()[..amount])?;
        Ok(())
    }

    fn await_input(&mut self, timeout: NextTimeout) -> Result<bool, ureq::Error> {
        self.stream.get_mut().set_timeout(timeout);
        let amount = self.stream.read(self.buffers.input_append_buf())?;
        self.buffers.input_appended(amount);
        Ok(amount > 0)
    }

    fn is_open(&mut self) -> bool {
        self.stream.get_mut().get_mut().is_open()
    }

    fn is_tls(&self) -> bool {
        true
    }
}

fn etag(r: &ureq::http::Response<ureq::Body>) -> Option<String> {
    r.headers().get("etag").and_then(|v| v.to_str().ok()).map(str::to_string)
}

fn refused(r: &ureq::http::Response<ureq::Body>) -> Error {
    match r.status().as_u16() {
        401 | 403 => invalid("WebDAV: the server did not accept the login or password"),
        409 => invalid("WebDAV: the folder for the file does not exist on the server"),
        300..=399 => {
            let to = r.headers().get("location").and_then(|v| v.to_str().ok()).unwrap_or("another address");
            invalid(format!("WebDAV: the server sends this address to {to}; use that address"))
        }
        s => net(format!("the server answered HTTP {s}")),
    }
}

impl WebDav {
    /// The headers that prove who sends a `method` request with this `body`.
    fn auth_headers(&self, method: &str, body: &[u8]) -> Vec<(&'static str, String)> {
        match &self.auth {
            Auth::Basic(b) => vec![("Authorization", b.to_string())],
            Auth::S3 { access, secret, region } => {
                let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
                let date = amz_date(now);
                let payload = hex(&Sha256::digest(body));
                let auth = sigv4(method, &self.authority, &self.path, &[], &payload, &date, access, secret, region);
                vec![("x-amz-date", date), ("x-amz-content-sha256", payload), ("Authorization", auth)]
            }
        }
    }
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// `20130524T000000Z` for Unix seconds (UTC).
fn amz_date(secs: u64) -> String {
    let (days, rest) = (secs / 86400, secs % 86400);
    // Civil date from days since 1970-01-01 (H. Hinnant's algorithm).
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}{month:02}{day:02}T{:02}{:02}{:02}Z", rest / 3600, rest % 3600 / 60, rest % 60)
}

/// `%20` -> a space: the bytes a path segment stands for.
fn unpercent(s: &str) -> Vec<u8> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match (b[i] == b'%').then(|| s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())).flatten() {
            Some(c) => (out.push(c), i += 3),
            None => (out.push(b[i]), i += 1),
        };
    }
    out
}

fn hmac(key: &[u8], data: &str) -> [u8; 32] {
    let mut m = <Hmac<Sha256> as KeyInit>::new_from_slice(key).expect("HMAC takes any key length");
    m.update(data.as_bytes());
    m.finalize().into_bytes().into()
}

/// The `Authorization` of an S3 request (AWS Signature Version 4): it signs the method, the path,
/// `host`, `extra` headers (lowercase names), `x-amz-content-sha256` and `x-amz-date`.
#[allow(clippy::too_many_arguments)]
fn sigv4(
    method: &str,
    authority: &str,
    path: &str,
    extra: &[(&str, &str)],
    payload: &str,
    date: &str,
    access: &str,
    secret: &str,
    region: &str,
) -> String {
    let mut headers: Vec<(&str, &str)> =
        vec![("host", authority), ("x-amz-content-sha256", payload), ("x-amz-date", date)];
    headers.extend_from_slice(extra);
    headers.sort();
    let names = headers.iter().map(|(n, _)| *n).collect::<Vec<_>>().join(";");
    let canonical_headers: String = headers.iter().map(|(n, v)| format!("{n}:{}\n", v.trim())).collect();
    // Each segment of the key encoded once as SigV4 wants it (only A-Z a-z 0-9 - _ . ~ as they are).
    let path: String = path
        .split('/')
        .map(|seg| {
            unpercent(seg)
                .iter()
                .map(|&b| {
                    if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
                        (b as char).to_string()
                    } else {
                        format!("%{b:02X}")
                    }
                })
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("/");
    let request = format!("{method}\n{path}\n\n{canonical_headers}\n{names}\n{payload}");
    let day = &date[..8];
    let scope = format!("{day}/{region}/s3/aws4_request");
    let to_sign = format!("AWS4-HMAC-SHA256\n{date}\n{scope}\n{}", hex(&Sha256::digest(request.as_bytes())));
    let key = Zeroizing::new(format!("AWS4{secret}"));
    let k = hmac(&hmac(&hmac(&hmac(key.as_bytes(), day), region), "s3"), "aws4_request");
    let signature = hex(&hmac(&k, &to_sign));
    format!("AWS4-HMAC-SHA256 Credential={access}/{scope}, SignedHeaders={names}, Signature={signature}")
}

impl Remote for WebDav {
    fn get(&self) -> Result<Option<(Vec<u8>, String)>, Error> {
        let mut req = self.agent.get(&self.url);
        for (n, v) in self.auth_headers("GET", &[]) {
            req = req.header(n, v);
        }
        let mut r = req.call().map_err(net)?;
        match r.status().as_u16() {
            404 => Ok(None),
            200 => {
                // Without an ETag, two devices writing at once could not be told apart.
                let tag = etag(&r).ok_or_else(|| invalid("WebDAV: the server gives no ETag for the file"))?;
                let bytes = r.body_mut().with_config().limit(MAX_FILE).read_to_vec().map_err(net)?;
                Ok(Some((bytes, tag)))
            }
            _ => Err(refused(&r)),
        }
    }

    fn put(&self, bytes: &[u8], tag: Option<&str>) -> Result<Option<String>, Error> {
        let mut req = self.agent.put(&self.url).header("Content-Type", "application/octet-stream");
        for (n, v) in self.auth_headers("PUT", bytes) {
            req = req.header(n, v);
        }
        let req = match tag {
            Some(t) => req.header("If-Match", t),
            None => req.header("If-None-Match", "*"),
        };
        let r = req.send(bytes).map_err(net)?;
        match r.status().as_u16() {
            200 | 201 | 204 => Ok(Some(etag(&r).unwrap_or_default())),
            412 => Ok(None),
            _ => Err(refused(&r)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// AWS's own example (S3 API reference, "Signature Calculations for the Authorization Header",
    /// GET Object with a Range header).
    /// A key with characters SigV4 encodes: signed as its encoded form, however the address wrote it.
    #[test]
    fn sigv4_encodes_the_key() {
        let sign = |path: &str| sigv4("GET", "h", path, &[], "x", "20130524T000000Z", "A", "S", "r");
        assert_eq!(sign("/b/my%20vault+1.sbvault"), sign("/b/my%20vault%2B1.sbvault"));
        assert_ne!(sign("/b/a.sbvault"), sign("/b/b.sbvault"));
        let dav = WebDav::s3("https://s3.example.com:443/b/v.sbvault", "A", "S", "r", None).unwrap();
        assert_eq!(dav.authority, "s3.example.com");
    }

    #[test]
    fn sigv4_matches_the_aws_example() {
        assert_eq!(amz_date(1_369_353_600), "20130524T000000Z");
        assert_eq!(amz_date(951_782_400 + 3_723), "20000229T010203Z");
        let empty = hex(&Sha256::digest(b""));
        let auth = sigv4(
            "GET",
            "examplebucket.s3.amazonaws.com",
            "/test.txt",
            &[("range", "bytes=0-9")],
            &empty,
            "20130524T000000Z",
            "AKIAIOSFODNN7EXAMPLE",
            "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
            "us-east-1",
        );
        assert_eq!(
            auth,
            "AWS4-HMAC-SHA256 Credential=AKIAIOSFODNN7EXAMPLE/20130524/us-east-1/s3/aws4_request, \
             SignedHeaders=host;range;x-amz-content-sha256;x-amz-date, \
             Signature=f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41"
        );
    }

    #[test]
    fn addresses() {
        let ok = |u: &str| WebDav::new(u, "u", "p", None).is_ok();
        assert!(ok("https://cloud.example.org/remote.php/dav/files/me/personal.sbvault"));
        assert!(ok("http://192.168.1.10/dav/v.sbvault") && ok("http://127.0.0.1:8080/v.sbvault"));
        assert!(ok("http://nas.local/v.sbvault") && ok("http://[::1]:80/v.sbvault"));
        assert!(!ok("http://cloud.example.org/v.sbvault"), "plain http over the internet");
        assert!(!ok("http://8.8.8.8/v.sbvault") && !ok("ftp://x/v.sbvault") && !ok("not a url"));
        assert!(!ok("https://cloud.example.org/remote.php/dav/files/me/"), "a folder, not the file");
        assert!(!ok("https://me:pw@cloud.example.org/v.sbvault"), "a login in the address");
    }

    /// A refused certificate is offered for trust only if webpki can check the handshake with it.
    #[test]
    fn offered_only_if_usable() {
        use rustls::pki_types::pem::PemObject;
        let dav = WebDav::new("https://old.test/v.sbvault", "u", "p", None).unwrap();
        let offered = |pem: &[u8]| {
            let cert = CertificateDer::from_pem_slice(pem).unwrap();
            let roots = WebPkiServerVerifier::builder_with_provider(
                Arc::new(RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() }),
                Arc::new(rustls::crypto::ring::default_provider()),
            )
            .build()
            .unwrap();
            let v = Verifier { roots, pin: None, refused: dav.refused.clone() };
            *dav.refused.lock().unwrap() = None;
            let name = ServerName::try_from("old.test").unwrap();
            assert!(v.verify_server_cert(&cert, &[], &name, &[], UnixTime::now()).is_err());
            dav.refused_cert().is_some()
        };
        assert!(offered(include_bytes!("../tests/data/self-signed.crt")));
        assert!(!offered(include_bytes!("../tests/data/v1.crt")), "X.509 v1");
    }
}
