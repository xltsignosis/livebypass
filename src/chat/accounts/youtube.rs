use super::*;
const ENDED: &str = "El chat terminó.";

fn list(http: &ureq::Agent, token: &str, resource: &str, params: &[(&str, &str)]) -> Result<Value> {
    let mut req = http
        .get(&format!(
            "https://youtube.googleapis.com/youtube/v3/{resource}"
        ))
        .set("Authorization", &format!("Bearer {token}"));
    for (k, v) in params {
        req = req.query(k, v);
    }
    match req.call() {
        Err(ureq::Error::Status(403, resp)) => {
            let v = json_response(resp)?;
            Err(match v["error"]["errors"][0]["reason"].as_str() {
                Some("liveChatDisabled") => "El chat de este directo está desactivado.",
                Some("liveChatEnded") => ENDED,
                Some("quotaExceeded" | "dailyLimitExceeded") => {
                    "Se agotó la cuota de YouTube Data API."
                }
                Some("liveStreamingNotEnabled") => "Activa las emisiones en directo en YouTube.",
                _ => "YouTube denegó el acceso. Revisa la API, los permisos y el canal.",
            })
        }
        r => request(r),
    }
}
fn items(v: &Value) -> impl Iterator<Item = &Value> {
    v["items"].as_array().into_iter().flatten()
}
fn message(v: &Value) -> Option<Line> {
    let text = field(&v["snippet"], "displayMessage").ok()?;
    let name = field(&v["authorDetails"], "displayName").ok()?;
    Some(Line {
        platform: 0,
        name: name.chars().filter(|c| !c.is_control()).take(48).collect(),
        text: text.chars().filter(|c| !c.is_control()).take(500).collect(),
    })
}
fn streams(v: &Value) -> Vec<(String, String)> {
    items(v)
        .filter_map(|s| {
            let key = field(&s["cdn"]["ingestionInfo"], "streamName").ok()?;
            let title = field(&s["snippet"], "title").unwrap_or("YouTube");
            Some((title.chars().take(60).collect(), key.to_string()))
        })
        .collect()
}
pub(super) fn connect(job: &Job, cfg: Config) -> Result<()> {
    let http = agent()?;
    let mut tokens = oauth::login(job, &http, &cfg)?;
    let refresh = tokens["refresh_token"].take();
    let mut issued = Instant::now();
    let mut channel = String::new();
    let mut chat = String::new();
    let mut page = String::new();
    let mut retries = 0;
    loop {
        job.check()?;
        if issued.elapsed().as_secs() + 90 >= tokens["expires_in"].as_u64().unwrap_or(3600) {
            tokens = oauth::refresh(
                &http,
                &cfg,
                refresh
                    .as_str()
                    .ok_or("Vuelve a iniciar sesión en Google.")?,
            )?;
            issued = Instant::now();
        }
        let token = field(&tokens, "access_token")?;
        let force = job.refresh.swap(false, Ordering::AcqRel);
        let step = (|| -> Result<u64> {
            if channel.is_empty() || force {
                let data = list(
                    &http,
                    token,
                    "channels",
                    &[("part", "snippet"), ("mine", "true")],
                )?;
                channel = field(&data["items"][0]["snippet"], "title")
                    .map_err(|_| "Esta cuenta no tiene canal de YouTube.")?
                    .to_owned();
                let v = list(
                    &http,
                    token,
                    "liveStreams",
                    &[
                        ("part", "snippet,cdn"),
                        ("mine", "true"),
                        ("maxResults", "50"),
                    ],
                )?;
                job.state.lock().unwrap().streams = streams(&v);
            }
            if chat.is_empty() || force {
                let v = list(
                    &http,
                    token,
                    "liveBroadcasts",
                    &[
                        ("part", "snippet"),
                        ("broadcastType", "all"),
                        ("broadcastStatus", "active"),
                    ],
                )?;
                let current = items(&v)
                    .find_map(|s| s["snippet"]["liveChatId"].as_str())
                    .unwrap_or("");
                if current != chat {
                    chat = current.into();
                    page.clear();
                }
                if chat.is_empty() {
                    job.active(false);
                    job.note(format!("{channel} · Esperando directo con chat"));
                    return Ok(45000);
                }
            }
            let mut params = vec![
                ("part", "id,snippet,authorDetails"),
                ("liveChatId", chat.as_str()),
                ("maxResults", "200"),
            ];
            if !page.is_empty() {
                params.push(("pageToken", &page));
            }
            let v = list(&http, token, "liveChat/messages", &params)?;
            let next = field(&v, "nextPageToken")?;
            job.active(true);
            job.note(format!("{channel} · Chat conectado"));
            for line in items(&v).filter_map(message) {
                job.push(line);
            }
            page = next.into();
            if !v["offlineAt"].is_null() {
                job.active(false);
                chat.clear();
                page.clear();
            }
            Ok(v["pollingIntervalMillis"]
                .as_u64()
                .unwrap_or(5000)
                .max(1000))
        })();
        let ms = match step {
            Err(ENDED) => {
                job.active(false);
                chat.clear();
                page.clear();
                job.note(format!("{channel} · Esperando otro directo"));
                45000
            }
            Ok(ms) => {
                retries = 0;
                ms
            }
            Err(NETWORK) if retries < 5 => {
                job.active(false);
                retries += 1;
                job.note("YouTube sin conexión · Reintentando…");
                2000 << retries
            }
            Err(e) => return Err(e),
        };
        let start = Instant::now();
        while start.elapsed().as_millis() < ms as u128 {
            if chat.is_empty() && job.refresh.load(Ordering::Acquire) {
                break;
            }
            job.wait(200)?;
        }
    }
}
#[test]
fn parses_youtube() {
    let data = json!({"items":[{"snippet":{"title":"Gaming"},"cdn":{"ingestionInfo":{"streamName":"demo"}}},{}]});
    assert_eq!(streams(&data), vec![("Gaming".into(), "demo".into())]);
    let msg = message(
        &json!({"snippet":{"displayMessage":"Hola"},"authorDetails":{"displayName":"Luna"}}),
    )
    .unwrap();
    assert_eq!(
        (msg.platform, msg.name.as_str(), msg.text.as_str()),
        (0, "Luna", "Hola")
    );
}
