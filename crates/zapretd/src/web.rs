//! The router's web interface: the desktop UI served to browsers in the home
//! network, and the same commands as the control socket over `POST /api`.
//!
//! Started only with `zapretd --web` (the OpenWrt init script). Guarded by:
//! - a random token in `<data>/web-token` (root only), sent by the page as
//!   `Authorization: Bearer`; the link with the token is printed by
//!   `iolitctl web` and carried in the URL fragment, which never reaches the
//!   server or its logs;
//! - private source addresses only (the WAN side is also closed by the
//!   router's firewall);
//! - no cookies and no CORS, so other sites cannot send commands; an `Origin`
//!   that is not this server is refused anyway;
//! - small fixed limits: headers, body, time and open connections.
//!
//! The server reads static files only from the program's `web` folder,
//! listed once at start; a request path is a key in that list, never a path.
use anyhow::{Context, Result, bail};
use std::{collections::HashMap, net::IpAddr, path::Path};
use zapret_core::api::DaemonCommand;

pub const PORT: u16 = zapret_core::WEB_PORT;
pub const TOKEN_FILE: &str = zapret_core::WEB_TOKEN;
const MAX_HEAD: usize = 8 * 1024;
const MAX_FILES: usize = 512;
const MAX_FILE: u64 = 4 * 1024 * 1024;

/// A request as far as this server cares.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Head {
    pub method: String,
    pub path: String,
    pub host: Option<String>,
    pub origin: Option<String>,
    pub authorization: Option<String>,
    pub content_length: usize,
}

/// Parses the request line and headers (everything before the blank line).
pub(crate) fn parse_head(head: &[u8]) -> Result<Head> {
    let text = std::str::from_utf8(head).context("Заголовки не в UTF-8")?;
    let mut lines = text.split("\r\n");
    let mut request = lines.next().unwrap_or_default().split(' ');
    let (Some(method), Some(target), Some(version), None) = (
        request.next(),
        request.next(),
        request.next(),
        request.next(),
    ) else {
        bail!("Неверная строка запроса");
    };
    if !version.starts_with("HTTP/1.") {
        bail!("Неподдерживаемая версия HTTP");
    }
    // The query is not used; the fragment never arrives.
    let path = target.split('?').next().unwrap_or_default().to_owned();
    if !path.starts_with('/') {
        bail!("Неверный путь");
    }
    let mut parsed = Head {
        method: method.to_owned(),
        path,
        host: None,
        origin: None,
        authorization: None,
        content_length: 0,
    };
    for line in lines.filter(|l| !l.is_empty()) {
        let (name, value) = line.split_once(':').context("Неверный заголовок")?;
        let value = value.trim().to_owned();
        match name.trim().to_ascii_lowercase().as_str() {
            "host" => parsed.host = Some(value),
            "origin" => parsed.origin = Some(value),
            "authorization" => parsed.authorization = Some(value),
            "content-length" => parsed.content_length = value.parse().context("Неверная длина")?,
            "transfer-encoding" => bail!("Передача частями не поддерживается"),
            _ => {}
        }
    }
    Ok(parsed)
}

/// Addresses of the home network and the router itself. 100.64.0.0/10 is
/// left out: it is the provider's side of carrier-grade NAT.
pub(crate) fn private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_private() || v4.is_loopback() || v4.is_link_local(),
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => private(IpAddr::V4(v4)),
            None => {
                v6.is_loopback()
                    || (v6.segments()[0] & 0xfe00) == 0xfc00
                    || (v6.segments()[0] & 0xffc0) == 0xfe80
            }
        },
    }
}

/// Compares the bearer token without exiting early on the first difference.
pub(crate) fn authorized(header: Option<&str>, token: &str) -> bool {
    let Some(given) = header.and_then(|h| h.strip_prefix("Bearer ")) else {
        return false;
    };
    let (a, b) = (given.trim().as_bytes(), token.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// A page of this server may send `Origin: http://<Host>`; anything else
/// comes from another site.
pub(crate) fn same_origin(head: &Head) -> bool {
    match (&head.origin, &head.host) {
        (None, _) => true,
        (Some(origin), Some(host)) => *origin == format!("http://{host}"),
        (Some(_), None) => false,
    }
}

/// Commands the router's page may not send: they act on the machine the
/// window runs on, which here is the router, not the person's computer.
pub(crate) fn allowed(command: &DaemonCommand) -> Result<()> {
    match command {
        DaemonCommand::UpdateApp => bail!("Iolit на роутере обновляется архивом: install.sh"),
        DaemonCommand::SetTelegramProxy { .. } => {
            bail!("Прокси для Telegram на роутере пока не поддерживается")
        }
        DaemonCommand::SetSecureDns { .. } => {
            bail!("Защищённый DNS на роутере настраивается в самом OpenWrt")
        }
        _ => Ok(()),
    }
}

/// Reads the token, creating it (32 random bytes, hex, mode 0600) if absent.
pub fn token(data: &Path) -> Result<String> {
    let file = data.join(TOKEN_FILE);
    match std::fs::read_to_string(&file) {
        Ok(text) if text.trim().len() == 64 => return Ok(text.trim().to_owned()),
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| anyhow::anyhow!("Нет случайных чисел: {e}"))?;
    let token = hex::encode(bytes);
    let fresh = data.join(format!("{TOKEN_FILE}.new"));
    {
        use std::io::Write;
        #[cfg(unix)]
        use std::os::unix::fs::OpenOptionsExt;
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        options.mode(0o600);
        options.open(&fresh)?.write_all(token.as_bytes())?;
    }
    std::fs::rename(&fresh, &file)?;
    Ok(token)
}

/// Static files of the `web` folder: request path → (content type, bytes).
pub(crate) fn load_files(root: &Path) -> Result<HashMap<String, (&'static str, Vec<u8>)>> {
    fn walk(
        root: &Path,
        dir: &Path,
        files: &mut HashMap<String, (&'static str, Vec<u8>)>,
    ) -> Result<()> {
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            let path = entry.path();
            if kind.is_dir() {
                walk(root, &path, files)?;
            } else if kind.is_file() {
                if files.len() >= MAX_FILES {
                    bail!("Слишком много файлов интерфейса");
                }
                if entry.metadata()?.len() > MAX_FILE {
                    bail!("Слишком большой файл интерфейса: {}", path.display());
                }
                let relative = path.strip_prefix(root)?;
                let key = format!(
                    "/{}",
                    relative
                        .components()
                        .map(|c| c.as_os_str().to_string_lossy())
                        .collect::<Vec<_>>()
                        .join("/")
                );
                files.insert(key, (content_type(&path), std::fs::read(&path)?));
            }
        }
        Ok(())
    }
    let mut files = HashMap::new();
    walk(root, root, &mut files)?;
    if !files.contains_key("/index.html") {
        bail!("В папке интерфейса нет index.html");
    }
    Ok(files)
}

fn content_type(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
    {
        "html" => "text/html; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "json" => "application/json",
        _ => "application/octet-stream",
    }
}

/// The page may only load itself; it talks to this server and nowhere else.
pub(crate) const CSP: &str = "default-src 'self'; connect-src 'self'; img-src 'self' data:; style-src 'self' 'unsafe-inline'; script-src 'self'; font-src 'self'; object-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

/// A complete HTTP/1.1 response that closes the connection.
pub(crate) fn response(
    status: &str,
    content_type: &str,
    extra: &[(&str, &str)],
    body: &[u8],
) -> Vec<u8> {
    let mut head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\nX-Frame-Options: DENY\r\n",
        body.len()
    );
    for (name, value) in extra {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str("\r\n");
    let mut out = head.into_bytes();
    out.extend_from_slice(body);
    out
}

#[cfg(target_os = "linux")]
pub(crate) use server::serve;

#[cfg(target_os = "linux")]
mod server {
    use super::*;
    use crate::{engine::Engine, service::Daemon};
    use std::{sync::Arc, time::Duration};
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::{TcpListener, TcpStream},
        sync::{Semaphore, watch},
    };
    use zapret_core::api::ApiResponse;

    const MAX_CONNECTIONS: usize = 32;
    const TIMEOUT: Duration = Duration::from_secs(20);
    const LINGER: Duration = Duration::from_secs(2);

    /// Serves until `shutdown` turns true. Fails only if it cannot start.
    pub(crate) async fn serve<E: Engine + 'static>(
        daemon: Arc<Daemon<E>>,
        web: &Path,
        data: &Path,
        mut shutdown: watch::Receiver<bool>,
    ) -> Result<()> {
        let files = Arc::new(load_files(web).context("Интерфейс для браузера не загрузился")?);
        let token = Arc::new(token(data)?);
        let listener = TcpListener::bind(("0.0.0.0", PORT))
            .await
            .with_context(|| format!("Порт {PORT} занят"))?;
        eprintln!("Веб-интерфейс Iolit на порту {PORT}");
        let slots = Arc::new(Semaphore::new(MAX_CONNECTIONS));
        tokio::spawn(async move {
            loop {
                let (stream, peer) = tokio::select! {
                    r = listener.accept() => match r { Ok(r) => r, Err(_) => continue },
                    _ = shutdown.changed() => break,
                };
                if !private(peer.ip()) {
                    continue; // dropped without a word
                }
                let Ok(slot) = slots.clone().try_acquire_owned() else {
                    continue;
                };
                let (daemon, files, token) = (daemon.clone(), files.clone(), token.clone());
                tokio::spawn(async move {
                    let _slot = slot;
                    let mut stream = stream;
                    let _ =
                        tokio::time::timeout(TIMEOUT, client(&mut stream, &daemon, &files, &token))
                            .await;
                    let _ = tokio::time::timeout(LINGER, close(stream)).await;
                });
            }
        });
        Ok(())
    }

    /// Ends the reply with FIN and reads what the browser still sends.
    /// Closing a socket with unread input makes the kernel answer with RST,
    /// and the browser then drops the response it has not read yet.
    async fn close(mut stream: TcpStream) {
        if stream.shutdown().await.is_err() {
            return;
        }
        let mut sink = [0u8; 4096];
        while matches!(stream.read(&mut sink).await, Ok(n) if n > 0) {}
    }

    async fn client<E: Engine + 'static>(
        stream: &mut TcpStream,
        daemon: &Daemon<E>,
        files: &HashMap<String, (&'static str, Vec<u8>)>,
        token: &str,
    ) -> Result<()> {
        let mut buf = Vec::with_capacity(1024);
        let end = loop {
            if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                break i;
            }
            if buf.len() > MAX_HEAD {
                return reply(stream, "431 Request Header Fields Too Large", b"").await;
            }
            let mut chunk = [0u8; 2048];
            let n = stream.read(&mut chunk).await?;
            if n == 0 {
                return Ok(());
            }
            buf.extend_from_slice(&chunk[..n]);
        };
        let Ok(head) = parse_head(&buf[..end]) else {
            return reply(stream, "400 Bad Request", b"").await;
        };
        let mut body = buf[end + 4..].to_vec();
        match (head.method.as_str(), head.path.as_str()) {
            ("GET" | "HEAD", path) => {
                let key = if path == "/" { "/index.html" } else { path };
                let Some((kind, bytes)) = files.get(key) else {
                    return reply(stream, "404 Not Found", b"").await;
                };
                let cache = if key == "/index.html" {
                    "no-cache"
                } else {
                    "max-age=3600"
                };
                let body: &[u8] = if head.method == "HEAD" { b"" } else { bytes };
                let out = response(
                    "200 OK",
                    kind,
                    &[("Content-Security-Policy", CSP), ("Cache-Control", cache)],
                    body,
                );
                stream.write_all(&out).await?;
                Ok(())
            }
            ("POST", "/api") => {
                if !same_origin(&head) {
                    return reply(stream, "403 Forbidden", b"").await;
                }
                if !authorized(head.authorization.as_deref(), token) {
                    // Slows down guessing; a 256-bit token needs no more.
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    return reply(stream, "401 Unauthorized", b"").await;
                }
                if head.content_length > zapret_core::ipc::MAX_MESSAGE {
                    return reply(stream, "413 Content Too Large", b"").await;
                }
                while body.len() < head.content_length {
                    let mut chunk = [0u8; 4096];
                    let n = stream.read(&mut chunk).await?;
                    if n == 0 {
                        return Ok(());
                    }
                    body.extend_from_slice(&chunk[..n]);
                }
                body.truncate(head.content_length);
                let result = match serde_json::from_slice::<DaemonCommand>(&body) {
                    Ok(command) => match allowed(&command) {
                        Ok(()) => daemon.dispatch(command).await,
                        Err(e) => Err(e),
                    },
                    Err(e) => Err(e.into()),
                };
                let answer = match result {
                    Ok(data) => ApiResponse {
                        ok: true,
                        data: Some(data),
                        error: None,
                    },
                    Err(e) => ApiResponse {
                        ok: false,
                        data: None,
                        error: Some(e.to_string()),
                    },
                };
                let out = response(
                    "200 OK",
                    "application/json",
                    &[("Cache-Control", "no-store")],
                    &serde_json::to_vec(&answer)?,
                );
                stream.write_all(&out).await?;
                Ok(())
            }
            _ => reply(stream, "405 Method Not Allowed", b"").await,
        }
    }

    async fn reply(stream: &mut TcpStream, status: &str, body: &[u8]) -> Result<()> {
        stream
            .write_all(&response(status, "text/plain; charset=utf-8", &[], body))
            .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn head(text: &str) -> Head {
        parse_head(text.as_bytes()).unwrap()
    }

    #[test]
    fn request_head_is_parsed_strictly() {
        let h = head(
            "POST /api?x=1 HTTP/1.1\r\nHost: 192.168.1.1:8089\r\nAuthorization: Bearer abc\r\nContent-Length: 17\r\nOrigin: http://192.168.1.1:8089",
        );
        assert_eq!(h.method, "POST");
        assert_eq!(h.path, "/api");
        assert_eq!(h.content_length, 17);
        assert_eq!(h.authorization.as_deref(), Some("Bearer abc"));
        assert!(same_origin(&h));
        assert!(parse_head(b"GET / HTTP/2\r\n").is_err());
        assert!(parse_head(b"GET relative HTTP/1.1\r\n").is_err());
        assert!(parse_head(b"GET / HTTP/1.1 extra\r\n").is_err());
        assert!(parse_head(b"POST /api HTTP/1.1\r\nTransfer-Encoding: chunked").is_err());
        assert!(parse_head(b"POST /api HTTP/1.1\r\nContent-Length: -1").is_err());
    }

    #[test]
    fn other_sites_and_wrong_tokens_are_refused() {
        let h = head("POST /api HTTP/1.1\r\nHost: 192.168.1.1:8089\r\nOrigin: http://evil.example");
        assert!(!same_origin(&h));
        assert!(!same_origin(&head(
            "POST /api HTTP/1.1\r\nOrigin: http://x"
        )));
        assert!(same_origin(&head("POST /api HTTP/1.1\r\nHost: a")));
        let token = "ab".repeat(32);
        assert!(authorized(Some(&format!("Bearer {token}")), &token));
        assert!(!authorized(
            Some(&format!("Bearer {}", "ac".repeat(32))),
            &token
        ));
        assert!(!authorized(Some("Bearer ab"), &token));
        assert!(!authorized(Some(&token), &token));
        assert!(!authorized(None, &token));
    }

    #[test]
    fn only_home_network_addresses_are_served() {
        for ok in [
            "192.168.1.20",
            "10.0.0.5",
            "172.16.3.4",
            "127.0.0.1",
            "169.254.1.1",
            "fd12::1",
            "fe80::1",
            "::1",
            "::ffff:192.168.1.2",
        ] {
            assert!(private(ok.parse().unwrap()), "{ok}");
        }
        for bad in [
            "8.8.8.8",
            "100.64.1.1",
            "172.32.0.1",
            "2a00:1450::1",
            "::ffff:8.8.8.8",
        ] {
            assert!(!private(bad.parse().unwrap()), "{bad}");
        }
    }

    #[test]
    fn router_page_cannot_act_on_the_router_itself() {
        assert!(allowed(&DaemonCommand::UpdateApp).is_err());
        assert!(allowed(&DaemonCommand::SetTelegramProxy { enabled: true }).is_err());
        assert!(allowed(&DaemonCommand::Enable).is_ok());
    }

    #[test]
    fn token_is_created_once_and_private() {
        let data = tempfile::tempdir().unwrap();
        let first = token(data.path()).unwrap();
        assert_eq!(first.len(), 64);
        assert_eq!(token(data.path()).unwrap(), first);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(data.path().join(TOKEN_FILE))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    #[test]
    fn static_files_are_a_fixed_list() {
        let web = tempfile::tempdir().unwrap();
        std::fs::create_dir(web.path().join("assets")).unwrap();
        std::fs::write(web.path().join("index.html"), "<!doctype html>").unwrap();
        std::fs::write(web.path().join("assets/app.js"), "1").unwrap();
        let files = load_files(web.path()).unwrap();
        assert_eq!(files.len(), 2);
        assert_eq!(files["/assets/app.js"].0, "text/javascript; charset=utf-8");
        assert!(!files.contains_key("/../index.html"));
        assert!(!files.contains_key("/assets/../index.html"));
        let empty = tempfile::tempdir().unwrap();
        assert!(load_files(empty.path()).is_err());
    }
}
