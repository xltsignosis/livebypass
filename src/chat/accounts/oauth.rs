use super::*;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use sha2::{Digest, Sha256};
use std::{io::Read, net::TcpListener};
use url::Url;

pub(super) const KICK_CALLBACK: &str = "http://localhost:38947/kick";
const GOOGLE_TOKEN: &str = "https://oauth2.googleapis.com/token";

pub(super) fn google_file(path: &std::path::Path) -> Result<Config> {
    let file = std::fs::File::open(path).map_err(|_| "No se pudo leer el archivo.")?;
    let v: Value = serde_json::from_reader(file.take(65536))
        .map_err(|_| "Elige un JSON de escritorio de Google.")?;
    let c = &v["installed"];
    let id = field(c, "client_id").map_err(|_| "Google requiere un cliente de escritorio.")?;
    if !id.ends_with(".apps.googleusercontent.com") {
        return Err(INVALID);
    }
    Ok(Config {
        id: id.into(),
        secret: field(c, "client_secret")?.into(),
    })
}
fn random() -> String {
    URL_SAFE_NO_PAD.encode(rand::random::<[u8; 32]>())
}
fn parse_callback(line: &str, expected: &Url, state: &str) -> Option<Result<String>> {
    let mut parts = line.split_whitespace();
    if parts.next()? != "GET" {
        return None;
    }
    let path = parts.next()?;
    if !path.starts_with('/') || path.starts_with("//") {
        return None;
    }
    let url = expected.join(path).ok()?;
    if url.origin() != expected.origin() || url.path() != expected.path() {
        return None;
    }
    let mut states = url.query_pairs().filter(|(k, _)| k == "state");
    if states.next()?.1 != state || states.next().is_some() {
        return None;
    }
    Some(
        url.query_pairs()
            .find(|(k, v)| k == "code" && !v.is_empty())
            .map(|(_, v)| v.into_owned())
            .ok_or(DENIED),
    )
}
fn code(job: &Job, listener: TcpListener, redirect: &Url, state: &str) -> Result<String> {
    listener.set_nonblocking(true).map_err(|_| NETWORK)?;
    let deadline = Instant::now() + Duration::from_secs(180);
    while Instant::now() < deadline {
        job.check()?;
        let (mut conn, _) = match listener.accept() {
            Ok(c) => c,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                job.wait(100)?;
                continue;
            }
            Err(_) => return Err(NETWORK),
        };
        conn.set_read_timeout(Some(Duration::from_secs(2)))
            .map_err(|_| NETWORK)?;
        let mut line = String::new();
        if BufReader::new((&conn).take(8192))
            .read_line(&mut line)
            .is_err()
        {
            continue;
        }
        let result = parse_callback(&line, redirect, state);
        let (status, msg) = if matches!(result, Some(Ok(_))) {
            ("200 OK", "Respuesta recibida. Vuelve a LiveBypass.")
        } else {
            ("400 Bad Request", "Solicitud no valida o cancelada.")
        };
        let _=write!(conn,"HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\nCache-Control: no-store\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{msg}",msg.len());
        if let Some(out) = result {
            return out;
        }
    }
    Err("Se agotó el tiempo para autorizar la cuenta.")
}
pub(super) fn login(job: &Job, http: &ureq::Agent, cfg: &Config) -> Result<Value> {
    let kick = job.platform == 3;
    let listener =
        TcpListener::bind(("127.0.0.1", if kick { 38947 } else { 0 })).map_err(|_| {
            "La redirección local no está disponible. Cierra otra instancia y vuelve a intentar."
        })?;
    let redirect = if kick {
        KICK_CALLBACK.into()
    } else {
        format!(
            "http://127.0.0.1:{}/",
            listener.local_addr().map_err(|_| NETWORK)?.port()
        )
    };
    let state = random();
    let verifier = random();
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let mut url = Url::parse(if kick {
        "https://id.kick.com/oauth/authorize"
    } else {
        "https://accounts.google.com/o/oauth2/v2/auth"
    })
    .unwrap();
    url.query_pairs_mut().extend_pairs([
        ("client_id", cfg.id.as_str()),
        ("response_type", "code"),
        ("redirect_uri", &redirect),
        ("state", &state),
        ("code_challenge", &challenge),
        ("code_challenge_method", "S256"),
        (
            "scope",
            if kick {
                "channel:read"
            } else {
                "https://www.googleapis.com/auth/youtube.readonly"
            },
        ),
    ]);
    if !kick {
        url.query_pairs_mut()
            .append_pair("access_type", "offline")
            .append_pair("prompt", "consent");
    }
    job.check()?;
    webbrowser::open(url.as_str()).map_err(|_| "No se pudo abrir el navegador.")?;
    job.note("Autoriza el acceso en tu navegador.");
    let code = code(job, listener, &Url::parse(&redirect).unwrap(), &state)?;
    job.check()?;
    request(
        http.post(if kick {
            "https://id.kick.com/oauth/token"
        } else {
            GOOGLE_TOKEN
        })
        .send_form(&[
            ("grant_type", "authorization_code"),
            ("code", &code),
            ("code_verifier", &verifier),
            ("redirect_uri", &redirect),
            ("client_id", &cfg.id),
            ("client_secret", &cfg.secret),
        ]),
    )
}
pub(super) fn refresh(http: &ureq::Agent, cfg: &Config, token: &str) -> Result<Value> {
    request(http.post(GOOGLE_TOKEN).send_form(&[
        ("grant_type", "refresh_token"),
        ("client_id", &cfg.id),
        ("client_secret", &cfg.secret),
        ("refresh_token", token),
    ]))
}
pub(super) fn kick(job: &Job, cfg: Config) -> Result<()> {
    let http = agent()?;
    let tokens = login(job, &http, &cfg)?;
    let token = field(&tokens, "access_token")?;
    let deadline = Instant::now()
        + Duration::from_secs(tokens["expires_in"].as_u64().unwrap_or(3600).min(86400));
    while Instant::now() < deadline {
        job.check()?;
        let data = request(
            http.get("https://api.kick.com/public/v1/channels")
                .set("Authorization", &format!("Bearer {token}"))
                .call(),
        )?;
        let channel = &data["data"][0];
        let slug = field(channel, "slug")?;
        let live = channel["stream"]["is_live"] == true;
        job.note(format!(
            "Kick · {slug} · {}",
            if live {
                "En directo"
            } else {
                "Cuenta vinculada"
            }
        ));
        job.wait(60000)?;
    }
    Err("La sesión de Kick caducó. Vuelve a vincular la cuenta.")
}

#[test]
fn loopback_uses_os_assigned_port() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let addr = listener.local_addr().unwrap();
    let url = Url::parse(&format!("http://{addr}/")).unwrap();
    let job = Job {
        platform: 0,
        state: Default::default(),
        inbox: Default::default(),
        stop: AtomicBool::new(false),
        refresh: AtomicBool::new(false),
    };
    let worker = thread::spawn(move || {
        let mut client = TcpStream::connect(addr).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(4)))
            .unwrap();
        write!(
            client,
            "GET /?state=test&code=abc HTTP/1.1\r\nHost: {addr}\r\n\r\n"
        )
        .unwrap();
        let mut status = String::new();
        BufReader::new(client).read_line(&mut status).unwrap();
        assert!(status.contains("200 OK"));
    });
    assert_eq!(code(&job, listener, &url, "test").unwrap(), "abc");
    worker.join().unwrap();
}
#[test]
fn verifies_callback() {
    let url = Url::parse(KICK_CALLBACK).unwrap();
    assert_eq!(
        parse_callback("GET /kick?code=a%2Bb&state=ok HTTP/1.1", &url, "ok"),
        Some(Ok("a+b".into()))
    );
    for path in [
        "/?state=ok&code=x",
        "/kick?state=other&code=x",
        "/kick?state=ok&state=other&code=x",
        "//bad/kick?state=ok&code=x",
    ] {
        assert!(parse_callback(&format!("GET {path} HTTP/1.1"), &url, "ok").is_none());
    }
}
