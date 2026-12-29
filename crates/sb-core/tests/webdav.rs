//! The WebDAV remote against a small server of this test (ETag, If-Match, If-None-Match, Basic
//! auth: what Nextcloud and the others do for one file), and against `rclone serve webdav` when
//! rclone is installed.

use sb_core::remote::{self, Remote};
use sb_core::webdav::WebDav;
use sbvault::{Device, Kdf, Unlock, Vault};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct File {
    bytes: Option<Vec<u8>>,
    version: u32,
}

/// One request per connection; the file lives at /dav/v.sbvault, the login is me:secret.
fn server() -> (String, Arc<Mutex<File>>) {
    serve(None)
}

/// The same over TLS with this certificate when `tls` is set.
fn serve(tls: Option<Arc<rustls::ServerConfig>>) -> (String, Arc<Mutex<File>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let scheme = if tls.is_some() { "https" } else { "http" };
    let url = format!("{scheme}://{}/dav/v.sbvault", listener.local_addr().unwrap());
    let file = Arc::new(Mutex::new(File::default()));
    let f = file.clone();
    std::thread::spawn(move || {
        for s in listener.incoming().flatten() {
            // A client refusing the certificate ends its connection: the server goes on.
            let _ = match &tls {
                Some(c) => handle(rustls::StreamOwned::new(rustls::ServerConnection::new(c.clone()).unwrap(), s), &f),
                None => handle(s, &f),
            };
        }
    });
    (url, file)
}

fn handle(s: impl Read + Write, f: &Mutex<File>) -> std::io::Result<()> {
    {
        {
            let mut r = BufReader::new(s);
            let mut line = String::new();
            r.read_line(&mut line)?;
            let (method, path) = {
                let mut p = line.split_whitespace();
                (p.next().unwrap_or_default().to_string(), p.next().unwrap_or_default().to_string())
            };
            let mut headers = std::collections::HashMap::new();
            loop {
                let mut h = String::new();
                r.read_line(&mut h)?;
                if h.trim().is_empty() {
                    break;
                }
                if let Some((k, v)) = h.split_once(':') {
                    headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
                }
            }
            let mut body = vec![0; headers.get("content-length").map_or(0, |l| l.parse().unwrap())];
            r.read_exact(&mut body)?;
            let mut file = f.lock().unwrap();
            let tag = format!("\"v{}\"", file.version);
            // S3: a SigV4 header for key AKID over host, payload hash and date, the hash the body's.
            let h = |k: &str| headers.get(k).map(String::as_str).unwrap_or_default();
            let payload: String =
                <sha2::Sha256 as sha2::Digest>::digest(&body).iter().map(|b| format!("{b:02x}")).collect();
            let s3 = h("authorization").starts_with("AWS4-HMAC-SHA256 Credential=AKID/")
                && h("authorization")
                    .contains("/eu-1/s3/aws4_request, SignedHeaders=host;x-amz-content-sha256;x-amz-date, Signature=")
                && h("x-amz-content-sha256") == payload
                && h("x-amz-date").len() == 16;
            let (status, out, etag): (u16, Vec<u8>, Option<String>) =
                if !s3 && headers.get("authorization").map(String::as_str) != Some("Basic bWU6c2VjcmV0") {
                    (401, vec![], None)
                } else if path == "/moved.sbvault" {
                    (301, vec![], None)
                } else if path != "/dav/v.sbvault" {
                    (409, vec![], None)
                } else if method == "GET" {
                    match &file.bytes {
                        Some(b) => (200, b.clone(), Some(tag)),
                        None => (404, vec![], None),
                    }
                } else if method == "PUT" {
                    let ok = match (headers.get("if-match"), headers.get("if-none-match")) {
                        (Some(m), _) => file.bytes.is_some() && *m == tag,
                        (None, Some(n)) if n == "*" => file.bytes.is_none(),
                        _ => true,
                    };
                    if ok {
                        file.bytes = Some(body);
                        file.version += 1;
                        (201, vec![], Some(format!("\"v{}\"", file.version)))
                    } else {
                        (412, vec![], None)
                    }
                } else {
                    (405, vec![], None)
                };
            drop(file);
            let mut s = r.into_inner();
            let mut etag = etag.map(|t| format!("ETag: {t}\r\n")).unwrap_or_default();
            if status == 301 {
                etag += "Location: /dav/v.sbvault\r\n";
            }
            write!(s, "HTTP/1.1 {status} X\r\n{etag}Content-Length: {}\r\nConnection: close\r\n\r\n", out.len())?;
            s.write_all(&out)?;
            s.flush()
        }
    }
}

fn kdf() -> Kdf {
    Kdf { m_kib: 19456, t: 2, p: 1, ..Kdf::default() }
}
const PW: Unlock<'static> = Unlock::Password { password: "password one", keyfile: None };

/// A self-signed server (a home Nextcloud): refused until its certificate is trusted by
/// fingerprint, then read and written; a different fingerprint does not open it.
#[test]
fn self_signed_certificate_trusted_by_fingerprint() {
    use rustls::pki_types::pem::PemObject;
    use rustls::pki_types::{CertificateDer, PrivateKeyDer};
    let cert = CertificateDer::from_pem_slice(include_bytes!("data/self-signed.crt")).unwrap();
    let key = PrivateKeyDer::from_pem_slice(include_bytes!("data/self-signed.key")).unwrap();
    let fp = sb_core::webdav::fingerprint(&cert);
    assert_eq!(fp, "AF:31:AD:C0:E3:93:8B:82:31:0B:0C:45:A4:43:EF:2D:50:3C:40:4C:9F:60:9A:C6:0E:FE:EB:78:15:3E:02:07");
    let config = rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![cert], key)
        .unwrap();
    let (url, _) = serve(Some(Arc::new(config)));

    let dav = WebDav::new(&url, "me", "secret", None).unwrap();
    assert!(dav.get().is_err());
    assert_eq!(dav.refused_cert().as_deref(), Some(fp.as_str()));
    let other = WebDav::new(&url, "me", "secret", Some(&["00"; 32].join(":"))).unwrap();
    assert!(other.get().is_err() && other.refused_cert().as_deref() == Some(fp.as_str()));
    assert!(WebDav::new(&url, "me", "secret", Some("AF:31")).is_err(), "not a SHA-256 fingerprint");

    let dav = WebDav::new(&url, "me", "secret", Some(&fp.to_lowercase())).unwrap();
    assert!(dav.get().unwrap().is_none());
    let tag = dav.put(b"vault", None).unwrap().unwrap();
    assert_eq!(dav.get().unwrap().unwrap(), (b"vault".to_vec(), tag));
    assert!(dav.refused_cert().is_none());
}

/// A server with a public certificate still opens through the bundled roots (needs the internet).
#[test]
#[ignore]
fn public_certificate() {
    let dav = WebDav::new("https://www.google.com/v.sbvault", "me", "secret", None).unwrap();
    assert!(dav.get().unwrap().is_none());
    assert!(dav.refused_cert().is_none());
}

#[test]
fn sync_through_webdav() {
    let (url, file) = server();
    let dav = WebDav::new(&url, "me", "secret", None).unwrap();
    assert_eq!(dav.get().unwrap(), None);

    let (mut a, _) = Vault::create("password one", None, &kdf(), Device::new("a")).unwrap();
    let host = a.add("host", vec![("name".into(), "nas".into())]).unwrap();
    assert!(remote::sync(&mut a, &dav).unwrap().wrote);

    // Another device starts from the server's copy and adds a record.
    let (bytes, tag) = dav.get().unwrap().unwrap();
    let mut b = Vault::open(&bytes, PW, Device::new("b")).unwrap();
    assert!(b.records().contains_key(&host));
    let theirs = b.add("host", vec![("name".into(), "router".into())]).unwrap();
    assert!(remote::sync(&mut b, &dav).unwrap().wrote);
    // A write with the old ETag is refused, nothing is written.
    let version = file.lock().unwrap().version;
    assert_eq!(dav.put(b"stale", Some(&tag)).unwrap(), None);
    assert_eq!(dav.put(b"stale", None).unwrap(), None, "the file exists");
    assert_eq!(file.lock().unwrap().version, version);

    // The first device gets the other's record.
    remote::sync(&mut a, &dav).unwrap();
    assert!(a.records().contains_key(&theirs));

    // A wrong password or folder is an error that says so.
    let bad = WebDav::new(&url, "me", "wrong", None).unwrap().get().unwrap_err();
    assert!(bad.to_string().contains("password"), "{bad}");
    let folder = WebDav::new(&url.replace("/dav/", "/nope/"), "me", "secret", None).unwrap();
    assert!(folder.put(b"x", None).unwrap_err().to_string().contains("folder"));
    // A redirect is not followed (a PUT would turn into a GET and read as written): it says where.
    let version = file.lock().unwrap().version;
    let moved = WebDav::new(&url.replace("/dav/v.sbvault", "/moved.sbvault"), "me", "secret", None).unwrap();
    let e = moved.put(b"x", None).unwrap_err().to_string();
    assert!(e.contains("/dav/v.sbvault"), "{e}");
    assert_eq!(file.lock().unwrap().version, version);
}

/// An S3 bucket: the same exchange, signed (SigV4) instead of a password.
#[test]
fn sync_through_s3() {
    let (url, file) = server();
    let s3 = WebDav::s3(&url, "AKID", "s3cret", "eu-1", None).unwrap();
    assert_eq!(s3.get().unwrap(), None);
    let (mut a, _) = Vault::create("password one", None, &kdf(), Device::new("a")).unwrap();
    a.add("host", vec![("name".into(), "nas".into())]).unwrap();
    assert!(remote::sync(&mut a, &s3).unwrap().wrote);
    assert_eq!(file.lock().unwrap().version, 1);
    assert!(s3.get().unwrap().is_some());
    assert!(WebDav::s3(&url, "AKID", "s3cret", "", None).is_err(), "a region is needed");
}

/// The same against rclone's WebDAV server, if rclone is installed (a real implementation).
#[test]
fn sync_through_rclone() {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("rclone-dav");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let Ok(child) = std::process::Command::new("rclone")
        .args(["serve", "webdav", "--addr", &format!("127.0.0.1:{port}"), "--user", "me", "--pass", "secret"])
        .arg(&dir)
        .stderr(std::process::Stdio::null())
        .spawn()
    else {
        return;
    };
    struct Kill(std::process::Child);
    impl Drop for Kill {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let _child = Kill(child);
    for _ in 0..100 {
        if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let dav = WebDav::new(&format!("http://127.0.0.1:{port}/v.sbvault"), "me", "secret", None).unwrap();
    let (mut a, _) = Vault::create("password one", None, &kdf(), Device::new("a")).unwrap();
    let host = a.add("host", vec![("name".into(), "nas".into())]).unwrap();
    assert!(remote::sync(&mut a, &dav).unwrap().wrote);
    let on_disk = std::fs::read(dir.join("v.sbvault")).unwrap();
    assert!(Vault::open(&on_disk, PW, Device::new("b")).unwrap().records().contains_key(&host));
    assert!(!remote::sync(&mut a, &dav).unwrap().wrote, "nothing new");
    // rclone ignores If-Match: another device writing an older copy replaces ours. The next
    // pass reads that, merges it, and puts back what it lacks.
    let older = dav.get().unwrap().unwrap().0;
    let router = a.add("host", vec![("name".into(), "router".into())]).unwrap();
    assert!(remote::sync(&mut a, &dav).unwrap().wrote);
    dav.put(&older, None).ok();
    std::fs::write(dir.join("v.sbvault"), &older).unwrap();
    assert!(remote::sync(&mut a, &dav).unwrap().wrote);
    let on_disk = std::fs::read(dir.join("v.sbvault")).unwrap();
    assert!(Vault::open(&on_disk, PW, Device::new("b")).unwrap().records().contains_key(&router));
}
