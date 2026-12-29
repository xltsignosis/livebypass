use super::*;

pub(super) fn channel(input: &str) -> Result<String> {
    let s = input
        .trim()
        .trim_start_matches(['@', '#'])
        .to_ascii_lowercase();
    if !(1..=25).contains(&s.len()) || !s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        return Err("Escribe solo el nombre del canal de Twitch.");
    }
    Ok(s)
}

pub(super) fn login(job: &Job, id: &str) -> Result<()> {
    let http = agent()?;
    let scopes = "chat:read channel:read:stream_key";
    let device = request(
        http.post("https://id.twitch.tv/oauth2/device")
            .send_form(&[("client_id", id), ("scopes", scopes)]),
    )?;
    let code = field(&device, "device_code")?;
    let user = field(&device, "user_code")?;
    let mut delay = device["interval"].as_u64().unwrap_or(5).clamp(5, 60);
    let until = Instant::now()
        + Duration::from_secs(device["expires_in"].as_u64().unwrap_or(300).min(1800));
    job.check()?;
    job.note(format!("Autoriza en twitch.tv/activate · Código {user}"));
    let activation = field(&device, "verification_uri")
        .ok()
        .filter(|url| url.starts_with("https://www.twitch.tv/activate?"))
        .unwrap_or("https://www.twitch.tv/activate");
    let _ = webbrowser::open(activation);
    let tokens = loop {
        job.wait(delay * 1000)?;
        if Instant::now() >= until {
            return Err("Código caducado. Intenta vincular Twitch de nuevo.");
        }
        match http.post("https://id.twitch.tv/oauth2/token").send_form(&[
            ("client_id", id),
            ("scopes", scopes),
            ("device_code", code),
            ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
        ]) {
            Err(ureq::Error::Status(400, r)) => {
                let error = json_response(r)?;
                match error["message"].as_str().or(error["error"].as_str()) {
                    Some("authorization_pending") => continue,
                    Some("slow_down") => delay += 5,
                    _ => return Err(DENIED),
                }
            }
            response => break request(response)?,
        }
    };
    let token = field(&tokens, "access_token")?;
    let identity = request(
        http.get("https://id.twitch.tv/oauth2/validate")
            .set("Authorization", &format!("OAuth {token}"))
            .call(),
    )?;
    if identity["client_id"] != id {
        return Err(DENIED);
    }
    let login = channel(field(&identity, "login")?)?;
    let key = request(
        http.get("https://api.twitch.tv/helix/streams/key")
            .query("broadcaster_id", field(&identity, "user_id")?)
            .set("Client-Id", id)
            .set("Authorization", &format!("Bearer {token}"))
            .call(),
    )?;
    job.state
        .lock()
        .unwrap()
        .streams
        .push((login.clone(), field(&key["data"][0], "stream_key")?.into()));
    read(job, &login, Some(token))
}

fn message(input: &str, room: &str) -> Option<Line> {
    let (tags, line) = if input.starts_with('@') {
        input.split_once(' ')?
    } else {
        ("", input)
    };
    let (prefix, rest) = line.strip_prefix(':')?.split_once(" PRIVMSG #")?;
    let (target, text) = rest.split_once(" :")?;
    if target != room || text.trim().is_empty() {
        return None;
    }
    let name = tags
        .trim_start_matches('@')
        .split(';')
        .find_map(|t| t.strip_prefix("display-name="))
        .filter(|n| !n.is_empty())
        .unwrap_or(prefix.split('!').next()?);
    Some(Line {
        platform: 1,
        name: name.chars().take(48).collect(),
        text: text.chars().filter(|c| !c.is_control()).take(500).collect(),
    })
}
fn session(job: &Job, room: &str, token: Option<&str>) -> Result<()> {
    let mut config = tungstenite::protocol::WebSocketConfig::default();
    config.max_message_size = Some(512 * 1024);
    config.max_frame_size = Some(512 * 1024);
    let (mut socket, _) = tungstenite::client::connect_with_config(
        "wss://irc-ws.chat.twitch.tv:443",
        Some(config),
        0,
    )
    .map_err(|_| NETWORK)?;
    let MaybeTlsStream::NativeTls(tls) = socket.get_ref() else {
        return Err(NETWORK);
    };
    tls.get_ref()
        .set_read_timeout(Some(Duration::from_secs(1)))
        .map_err(|_| NETWORK)?;
    tls.get_ref()
        .set_write_timeout(Some(Duration::from_secs(5)))
        .map_err(|_| NETWORK)?;
    let nick = if token.is_some() {
        room.to_owned()
    } else {
        format!("justinfan{}", rand::random_range(10000..9999999))
    };
    let pass = token
        .map(|s| format!("oauth:{s}"))
        .unwrap_or_else(|| "SCHMOOPIIE".into());
    job.check()?;
    for cmd in [
        "CAP REQ :twitch.tv/tags twitch.tv/commands".to_string(),
        format!("PASS {pass}"),
        format!("NICK {nick}"),
        format!("JOIN #{room}"),
    ] {
        socket
            .send(Message::Text(format!("{cmd}\r\n").into()))
            .map_err(|_| NETWORK)?;
    }
    let mut last = Instant::now();
    let started = last;
    let mut joined = false;
    let mut validated = last;
    loop {
        job.check()?;
        if let Some(token) = token {
            if validated.elapsed().as_secs() >= 3300 {
                request(
                    agent()?
                        .get("https://id.twitch.tv/oauth2/validate")
                        .set("Authorization", &format!("OAuth {token}"))
                        .call(),
                )?;
                validated = Instant::now();
            }
        }
        if last.elapsed().as_secs() > 400 || (!joined && started.elapsed().as_secs() > 18) {
            return Err(NETWORK);
        }
        match socket.read() {
            Ok(Message::Text(data)) => {
                last = Instant::now();
                for line in data.lines() {
                    if let Some(suffix) = line.strip_prefix("PING ") {
                        socket
                            .send(Message::Text(format!("PONG {suffix}\r\n").into()))
                            .map_err(|_| NETWORK)?;
                    } else if let Some(msg) = message(line, room) {
                        job.push(msg);
                    } else if line.contains(" RECONNECT") {
                        return Err(NETWORK);
                    } else if line.contains(" NOTICE * ") {
                        return Err("Twitch rechazó el acceso. Vuelve a vincular tu cuenta.");
                    } else if !joined
                        && (line.ends_with(&format!(" ROOMSTATE #{room}"))
                            || line.ends_with(&format!(" JOIN #{room}")))
                    {
                        joined = true;
                        job.active(true);
                        job.note(format!("Chat conectado · #{room}"));
                    }
                }
            }
            Err(tungstenite::Error::Io(e))
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
                ) =>
            {
                continue
            }
            Ok(Message::Close(_)) | Err(_) => return Err(NETWORK),
            _ => {}
        }
    }
}
pub(super) fn read(job: &Job, room: &str, token: Option<&str>) -> Result<()> {
    let mut delay = 2;
    loop {
        job.check()?;
        job.note(format!("Conectando a #{room}…"));
        match session(job, room, token) {
            Err(NETWORK) => {
                job.active(false);
                job.note(format!("Twitch sin conexión · Reintento en {delay} s"));
                job.wait(delay * 1000)?;
                delay = (delay * 2).min(60);
            }
            result => return result,
        }
    }
}
#[test]
#[ignore = "Reads public Twitch IRC, without posting messages"]
fn public_chat() {
    let inbox = Arc::new(Mutex::new(Inbox::default()));
    let mut accounts = Accounts::default();
    accounts.start(1, &inbox, |job| session(job, "twitch", None));
    for _ in 0..220 {
        thread::sleep(Duration::from_millis(100));
        if inbox.lock().unwrap().direct[1] {
            return;
        }
        let s = accounts.jobs[1].as_ref().unwrap().state.lock().unwrap();
        assert!(!s.ended, "{}", s.note);
    }
    panic!("Timeout waiting for Twitch");
}
#[test]
fn irc() {
    assert!(channel("fake\r\nJOIN #other").is_err());
    assert_eq!(channel(" @Test_2 ").unwrap(), "test_2");
    let l = message(
        "@display-name=Luna;id=2 :luna!u@h PRIVMSG #demo :¡Hola! :)",
        "demo",
    )
    .unwrap();
    assert_eq!((l.name.as_str(), l.text.as_str()), ("Luna", "¡Hola! :)"));
    assert!(message(":x!u@h PRIVMSG #otro :hola", "demo").is_none());
}
