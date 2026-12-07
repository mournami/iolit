use crate::{
    ProbeResult,
    targets::{Check, TargetList},
};
use std::{
    collections::HashMap,
    net::{IpAddr, SocketAddr},
    sync::Mutex,
    time::{Duration, Instant},
};
use tokio::net::UdpSocket;

/// Hosts the system DNS did not know, with the addresses a public resolver
/// gave. Selection runs the checks once per strategy; without this every round
/// would wait for the system DNS and DoH again (up to 17 s more per strategy).
/// Short enough that turning secure DNS on shows up in the next checks.
type AddressCache = HashMap<String, (Instant, Vec<SocketAddr>)>;
static DOH_CACHE: Mutex<Option<AddressCache>> = Mutex::new(None);
const DOH_CACHE_TTL: Duration = Duration::from_secs(5 * 60);

fn cached_addresses(host: &str) -> Option<Vec<SocketAddr>> {
    let cache = DOH_CACHE.lock().ok()?;
    let (at, addresses) = cache.as_ref()?.get(host)?;
    (at.elapsed() < DOH_CACHE_TTL).then(|| addresses.clone())
}

fn remember_addresses(host: &str, addresses: &[SocketAddr]) {
    if let Ok(mut cache) = DOH_CACHE.lock() {
        cache
            .get_or_insert_with(HashMap::new)
            .insert(host.to_owned(), (Instant::now(), addresses.to_vec()));
    }
}

/// Runs every check of `targets` in parallel; results sorted by id.
pub async fn run(targets: &TargetList) -> Vec<ProbeResult> {
    let mut tasks = tokio::task::JoinSet::new();
    for target in &targets.targets {
        let (id, name) = (target.id.clone(), target.name.clone());
        match target.check.clone() {
            Check::Https { url } => {
                tasks.spawn(async move { http_probe(&id, &name, &url).await });
            }
            Check::Stun { host, port } => {
                tasks.spawn(async move { stun_probe(&id, &name, &host, port).await });
            }
        }
    }
    let mut results = Vec::new();
    while let Some(result) = tasks.join_next().await {
        if let Ok(result) = result {
            results.push(result);
        }
    }
    results.sort_by(|a, b| a.id.cmp(&b.id));
    results
}

async fn http_probe(id: &str, name: &str, url: &str) -> ProbeResult {
    let start = Instant::now();
    let (result, warning) = get(url, None).await;
    ProbeResult {
        id: id.into(),
        name: name.into(),
        protocol: "HTTPS / TCP".into(),
        ok: result.is_ok(),
        latency_ms: start.elapsed().as_millis() as u64,
        detail: result.unwrap_or_else(|e| failure_detail(&e)),
        warning,
    }
}

/// One request, with the fallback for a DNS that does not know the host.
async fn get(
    url: &str,
    tls: Option<&rustls::ClientConfig>,
) -> (anyhow::Result<String>, Option<String>) {
    let mut warning = None;
    let host = reqwest::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_owned));
    // A host the system DNS recently failed goes straight to the known address.
    let known = host.as_deref().and_then(cached_addresses);
    let mut result = if known.is_some() {
        Err(anyhow::anyhow!("dns error: known from an earlier check"))
    } else {
        fetch(url, None, tls).await
    };
    // A DNS failure says nothing about DPI: ask a public resolver over HTTPS
    // and check the service by that address, so strategy selection measures
    // the bypass. The DNS problem is reported separately.
    if let Err(error) = &result
        && is_dns_failure(error)
        && let Some(host) = host
        && let Some(addresses) = match known {
            Some(addresses) => Some(addresses),
            None => resolve_over_https(&host).await,
        }
    {
        remember_addresses(&host, &addresses);
        result = match fetch(url, Some((&host, &addresses)), tls).await {
            Ok(detail) => {
                warning = Some(DNS_WARNING.to_owned());
                Ok(format!("{detail} · адрес получен через защищённый DNS"))
            }
            Err(e) => Err(e.context("системный DNS не знает адрес; по адресу из защищённого DNS")),
        };
    }
    (result, warning)
}

const DNS_WARNING: &str = "DNS этого компьютера не знает адрес сервиса, обычно его блокирует \
    провайдер. Обход работает, но браузер может не открыть сайт, пока не включён защищённый DNS.";

async fn fetch(
    url: &str,
    resolved: Option<(&str, &[SocketAddr])>,
    tls: Option<&rustls::ClientConfig>,
) -> anyhow::Result<String> {
    // A DPI block usually shows as a stalled TLS handshake, so every failing
    // check waits for the timeout; selection runs these once per strategy and
    // must stay under 3 minutes. 64 KB arrive well within 7 s on a working line.
    let mut client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(7))
        .connect_timeout(Duration::from_secs(4))
        .user_agent("Iolit/0.2 network-check");
    if let Some((host, addresses)) = resolved {
        client = client.resolve_to_addrs(host, addresses);
    }
    if let Some(tls) = tls {
        client = client.use_preconfigured_tls(tls.clone());
    }
    let mut response = client.build()?.get(url).send().await?;
    let status = response.status();
    if !status.is_success() {
        anyhow::bail!(
            "Сервис ответил HTTP {}. Полная работа не подтверждена.",
            status.as_u16()
        );
    }
    let mut bytes = 0;
    while let Some(chunk) = response.chunk().await? {
        bytes += chunk.len();
        if bytes >= 65536 {
            break;
        }
    }
    Ok(format!("TLS и HTTP работают · получено {bytes} байт"))
}

fn is_dns_failure(error: &anyhow::Error) -> bool {
    error
        .chain()
        .any(|cause| cause.to_string().to_ascii_lowercase().contains("dns error"))
}

/// DNS-over-HTTPS JSON API of public resolvers, reached by IP address so the
/// lookup itself needs no DNS. Only the fixed check host is sent.
const DOH_RESOLVERS: [&str; 2] = ["https://1.1.1.1/dns-query", "https://8.8.8.8/resolve"];

async fn resolve_over_https(host: &str) -> Option<Vec<SocketAddr>> {
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(5))
        .build()
        .ok()?;
    for resolver in DOH_RESOLVERS {
        let Ok(response) = client
            .get(resolver)
            .query(&[("name", host), ("type", "A")])
            .header("accept", "application/dns-json")
            .send()
            .await
        else {
            continue;
        };
        let Ok(text) = response.text().await else {
            continue;
        };
        let addresses = parse_doh_answer(&text);
        if !addresses.is_empty() {
            return Some(addresses);
        }
    }
    None
}

fn parse_doh_answer(text: &str) -> Vec<SocketAddr> {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else {
        return Vec::new();
    };
    value["Answer"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|record| record["type"] == 1)
        .filter_map(|record| record["data"].as_str()?.parse::<IpAddr>().ok())
        .map(|ip| SocketAddr::new(ip, 443))
        .collect()
}

/// Failure text with the underlying cause. reqwest's own message ("error
/// sending request for url") hides resets, timeouts, DNS and TLS errors.
/// OS and TLS error texts carry no IP addresses; the URL is a fixed target.
fn failure_detail(error: &anyhow::Error) -> String {
    let mut causes: Vec<String> = Vec::new();
    for cause in error.chain() {
        let text = cause.to_string();
        if causes.last() != Some(&text) {
            causes.push(text);
        }
    }
    // The top-level request message only repeats the URL of this check.
    if causes.len() > 1 && error.downcast_ref::<reqwest::Error>().is_some() {
        causes.remove(0);
    }
    let causes = causes.join(": ");
    let causes = causes.trim_end_matches('.');
    match network_cause(error) {
        Some(summary) => {
            format!("Проверка не прошла: {summary} ({causes}). Причина блокировки не установлена.")
        }
        None => format!("Проверка не прошла: {causes}. Причина блокировки не установлена."),
    }
}

fn network_cause(error: &anyhow::Error) -> Option<&'static str> {
    use std::io::ErrorKind;
    if error
        .downcast_ref::<reqwest::Error>()
        .is_some_and(reqwest::Error::is_timeout)
    {
        return Some("сервер не ответил вовремя");
    }
    for cause in error.chain() {
        if let Some(io) = cause.downcast_ref::<std::io::Error>() {
            match io.kind() {
                ErrorKind::ConnectionReset => return Some("соединение сброшено"),
                ErrorKind::ConnectionAborted => return Some("соединение прервано"),
                ErrorKind::ConnectionRefused => return Some("соединение отклонено"),
                ErrorKind::TimedOut => return Some("сервер не ответил вовремя"),
                ErrorKind::UnexpectedEof => return Some("соединение закрыто до ответа"),
                _ => {}
            }
        }
        let text = cause.to_string().to_ascii_lowercase();
        if text.contains("dns error") {
            return Some("не удалось получить адрес сервера (DNS)");
        }
        if text.contains("certificate") {
            return Some("сертификат сервера не прошёл проверку");
        }
    }
    None
}

/// Pages loaded the way a browser does: a large greeting, several
/// connections at once, and enough data to notice a link that stalls after
/// the first kilobytes (a small answer never shows that).
const BROWSER_PAGES: [(&str, &str, &str); 3] = [
    (
        "youtube-browser",
        "YouTube как в браузере",
        "https://www.youtube.com/",
    ),
    (
        "discord-browser",
        "Discord как в браузере",
        "https://discord.com/",
    ),
    (
        "cloudflare-browser",
        "Загрузка с Cloudflare",
        "https://speed.cloudflare.com/__down?bytes=100000",
    ),
];
/// Tells which video server this connection gets: `<address> => <name> ...`.
const VIDEO_MAPPING: &str = "https://redirector.googlevideo.com/report_mapping?di=no";
const CONNECTIONS: usize = 3;
const THOROUGH_LIMIT: Duration = Duration::from_secs(10);

/// The second, stricter look selection takes at a strategy that passed every
/// check. Not shown as separate services; failures never name addresses.
pub async fn thorough() -> Vec<ProbeResult> {
    let Ok(tls) = crate::browser_tls::config() else {
        return Vec::new();
    };
    let mut tasks = tokio::task::JoinSet::new();
    for (id, name, url) in BROWSER_PAGES {
        let tls = tls.clone();
        tasks.spawn(async move {
            let start = Instant::now();
            let result = within(parallel(url, &tls)).await;
            extra(id, name, start, result)
        });
    }
    tasks.spawn(async move {
        let start = Instant::now();
        let result = within(video_server(&tls)).await;
        extra("youtube-video", "Видеосервер YouTube", start, result)
    });
    let mut results = tasks.join_all().await;
    results.sort_by(|a, b| a.id.cmp(&b.id));
    results
}

async fn within(check: impl Future<Output = anyhow::Result<()>>) -> anyhow::Result<()> {
    tokio::time::timeout(THOROUGH_LIMIT, check)
        .await
        .unwrap_or_else(|_| Err(std::io::Error::from(std::io::ErrorKind::TimedOut).into()))
}

/// Every one of several simultaneous connections must get the whole answer
/// (or its first 64 KB).
async fn parallel(url: &str, tls: &rustls::ClientConfig) -> anyhow::Result<()> {
    let mut tasks = tokio::task::JoinSet::new();
    for _ in 0..CONNECTIONS {
        let (url, tls) = (url.to_owned(), tls.clone());
        tasks.spawn(async move { get(&url, Some(&tls)).await.0 });
    }
    while let Some(result) = tasks.join_next().await {
        result??;
    }
    Ok(())
}

/// The checks above never touch the servers that send YouTube video.
async fn video_server(tls: &rustls::ClientConfig) -> anyhow::Result<()> {
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(7))
        .connect_timeout(Duration::from_secs(4))
        .use_preconfigured_tls(tls.clone())
        .build()?;
    let mapping = client
        .get(VIDEO_MAPPING)
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;
    // An answer in a new format says nothing about the strategy.
    let Some(host) = video_host(&mapping) else {
        return Ok(());
    };
    parallel(&format!("https://{host}/generate_204"), tls).await
}

fn video_host(mapping: &str) -> Option<String> {
    let name = mapping
        .lines()
        .next()?
        .split_once("=> ")?
        .1
        .split_whitespace()
        .next()?;
    let valid = name.len() <= 40
        && name.contains('-')
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    valid.then(|| format!("rr1---{name}.googlevideo.com"))
}

fn extra(id: &str, name: &str, start: Instant, result: anyhow::Result<()>) -> ProbeResult {
    ProbeResult {
        id: id.into(),
        name: name.into(),
        protocol: "HTTPS / TCP".into(),
        ok: result.is_ok(),
        latency_ms: start.elapsed().as_millis() as u64,
        // The video server's name tells the provider: only the kind of failure.
        detail: match result {
            Ok(()) => "Прошла".into(),
            Err(e) => network_cause(&e).unwrap_or("запрос не прошёл").into(),
        },
        warning: None,
    }
}

async fn stun_probe(id: &str, name: &str, host: &str, port: u16) -> ProbeResult {
    let start = Instant::now();
    let result = tokio::time::timeout(Duration::from_secs(6), async {
        let socket = UdpSocket::bind("0.0.0.0:0").await?;
        socket.connect((host, port)).await?;
        let mut message = [0u8; 20];
        message[1] = 1;
        message[4..8].copy_from_slice(&[0x21, 0x12, 0xa4, 0x42]);
        // Transaction IDs must be unpredictable enough to reject stale/unrelated responses.
        getrandom::fill(&mut message[8..20]).map_err(|e| std::io::Error::other(e.to_string()))?;
        socket.send(&message).await?;
        let mut buf = [0u8; 2048];
        let n = socket.recv(&mut buf).await?;
        if n < 20 || buf[..2] != [1, 1] || buf[4..20] != message[4..20] {
            return Err(std::io::Error::other("Неверный ответ STUN"));
        }
        Ok::<_, std::io::Error>(
            "Получен ответ STUN. Это подтверждает UDP, но не голосовой сеанс Discord.".to_string(),
        )
    })
    .await;
    let (ok, detail) = match result {
        Ok(Ok(s)) => (true, s),
        Ok(Err(e)) => (false, e.to_string()),
        Err(_) => (
            false,
            "Нет ответа STUN за 6 секунд. Причина не установлена.".into(),
        ),
    };
    ProbeResult {
        id: id.into(),
        name: name.into(),
        protocol: "UDP".into(),
        ok,
        latency_ms: start.elapsed().as_millis() as u64,
        detail,
        warning: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Error, ErrorKind};

    #[test]
    fn addresses_from_secure_dns_are_reused_between_rounds() {
        let address: SocketAddr = "203.0.113.7:443".parse().unwrap();
        assert!(cached_addresses("cache-test.invalid").is_none());
        remember_addresses("cache-test.invalid", &[address]);
        assert_eq!(cached_addresses("cache-test.invalid"), Some(vec![address]));
        assert!(cached_addresses("other.invalid").is_none());
    }

    #[test]
    fn failure_detail_names_the_underlying_cause() {
        let reset = anyhow::Error::new(Error::new(ErrorKind::ConnectionReset, "reset by peer"))
            .context("client error (Connect)");
        assert_eq!(
            failure_detail(&reset),
            "Проверка не прошла: соединение сброшено (client error (Connect): reset by peer). \
             Причина блокировки не установлена."
        );
        let eof = anyhow::Error::new(Error::new(ErrorKind::UnexpectedEof, "tls handshake eof"));
        assert!(failure_detail(&eof).contains("соединение закрыто до ответа"));
        let tls = anyhow::Error::new(Error::new(
            ErrorKind::InvalidData,
            "invalid peer certificate: UnknownIssuer",
        ));
        assert!(failure_detail(&tls).contains("сертификат сервера не прошёл проверку"));
        let status = anyhow::anyhow!("Сервис ответил HTTP 403. Полная работа не подтверждена.");
        assert!(is_dns_failure(
            &anyhow::anyhow!("dns error: host unknown").context("client error (Connect)")
        ));
        assert!(!is_dns_failure(&reset));
        assert_eq!(
            failure_detail(&status),
            "Проверка не прошла: Сервис ответил HTTP 403. Полная работа не подтверждена. \
             Причина блокировки не установлена."
        );
    }

    #[test]
    fn video_server_name_from_the_mapping() {
        let answer = "192.0.2.7 => example-city1 (192.0.2.0/24)\n";
        assert_eq!(
            video_host(answer).as_deref(),
            Some("rr1---example-city1.googlevideo.com")
        );
        assert_eq!(
            video_host("192.0.2.7 => sn-ab12cd (192.0.2.0/24)").as_deref(),
            Some("rr1---sn-ab12cd.googlevideo.com")
        );
        for other in ["", "no arrow", "x => evil.example/ (y)", "x => nodash (y)"] {
            assert_eq!(video_host(other), None, "{other}");
        }
    }

    /// Needs the internet: `cargo test -p zapret-core -- --ignored thorough`.
    #[tokio::test]
    #[ignore = "contacts Google, Discord and Cloudflare"]
    async fn thorough_checks_pass_without_blocking() {
        let results = thorough().await;
        for r in &results {
            eprintln!("{} {} {} ms: {}", r.id, r.ok, r.latency_ms, r.detail);
        }
        assert_eq!(results.len(), 4);
        assert!(results.iter().all(|r| r.ok));
    }

    #[test]
    fn doh_answer_keeps_ipv4_records_only() {
        let answer = r#"{"Status":0,"Answer":[
            {"name":"www.youtube.com","type":5,"data":"youtube-ui.l.google.com."},
            {"name":"youtube-ui.l.google.com","type":1,"data":"192.0.2.10"},
            {"name":"youtube-ui.l.google.com","type":1,"data":"192.0.2.11"}]}"#;
        assert_eq!(
            parse_doh_answer(answer),
            vec![
                "192.0.2.10:443".parse::<SocketAddr>().unwrap(),
                "192.0.2.11:443".parse().unwrap()
            ]
        );
        assert!(parse_doh_answer(r#"{"Status":3}"#).is_empty());
        assert!(parse_doh_answer("not json").is_empty());
    }
}
