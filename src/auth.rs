use crate::chat::*;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    net::TcpListener,
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};
pub fn dir() -> PathBuf {
    let p =
        PathBuf::from(std::env::var_os("LOCALAPPDATA").expect("LOCALAPPDATA")).join("Rusterino");
    let _ = fs::create_dir_all(&p);
    p
}
pub fn settings() {
    let p = dir().join("providers.json");
    if !p.exists() {
        let _ = fs::write(
            &p,
            r#"{
  "TWITCH_CLIENT_ID": "",
  "KICK_CLIENT_ID": "",
  "KICK_CLIENT_SECRET": "",
  "YOUTUBE_API_KEY": "",
  "YOUTUBE_CLIENT_ID": "",
  "YOUTUBE_CLIENT_SECRET": ""
}"#,
        );
    }
    let _ = std::process::Command::new("notepad.exe").arg(p).spawn();
}
pub fn setting(key: &str) -> String {
    std::env::var(key)
        .ok()
        .or_else(|| {
            let v: Value =
                serde_json::from_slice(&fs::read(dir().join("providers.json")).ok()?).ok()?;
            Some(s(&v[key]).trim().to_owned())
        })
        .unwrap_or_default()
}
fn open(uri: &str) {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    let url = uri.encode_utf16().chain([0]).collect::<Vec<_>>();
    unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            std::ptr::null(),
            url.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1,
        );
    }
}
pub fn validate(token: &str) -> Result<String> {
    let err = "Sign in again • token validation failed";
    let v: Value = HTTP
        .get("https://id.twitch.tv/oauth2/validate")
        .header("Authorization", format!("OAuth {token}"))
        .call()
        .map_err(|_| err)?
        .body_mut()
        .read_json()
        .map_err(|_| err)?;
    if s(&v["client_id"]) != setting("TWITCH_CLIENT_ID") {
        return Err(err);
    }
    v["login"].as_str().map(String::from).ok_or(err)
}
pub fn login(site: Site, notice: impl Fn(String)) -> Result<Login> {
    let setup = "Open API settings and add your app credentials first.";
    let fail = "Authorization failed. Check app settings and try again.";
    let id = setting(&format!("{site:?}_CLIENT_ID").to_uppercase());
    if id.is_empty() {
        return Err(setup);
    }
    if site == Site::Twitch {
        let scopes = "chat:read chat:edit";
        let v: Value = HTTP
            .post("https://id.twitch.tv/oauth2/device")
            .send_form([("client_id", &*id), ("scopes", scopes)])
            .map_err(|_| fail)?
            .body_mut()
            .read_json()
            .map_err(|_| fail)?;
        let uri = s(&v["verification_uri"]);
        if !uri.starts_with("https://www.twitch.tv/activate")
            && !uri.starts_with("https://twitch.tv/activate")
        {
            return Err(fail);
        }
        notice(format!("Twitch activation code   {}", s(&v["user_code"])));
        open(uri);
        let start = Instant::now();
        let mut interval = v["interval"].as_u64().unwrap_or(5).max(5);
        while start.elapsed().as_secs() < v["expires_in"].as_u64().unwrap_or(300) {
            thread::sleep(Duration::from_secs(interval));
            let res: Value = HTTP
                .post("https://id.twitch.tv/oauth2/token")
                .config()
                .http_status_as_error(false)
                .build()
                .send_form([
                    ("client_id", &*id),
                    ("device_code", s(&v["device_code"])),
                    ("scopes", scopes),
                    ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
                ])
                .map_err(|_| fail)?
                .body_mut()
                .read_json()
                .map_err(|_| fail)?;
            if let Some(t) = res["access_token"].as_str() {
                return Ok(Login {
                    token: t.into(),
                    name: validate(t)?,
                });
            }
            match s(&res["message"]) {
                "authorization_pending" => continue,
                "slow_down" => interval += 5,
                _ => return Err(fail),
            }
        }
        return Err("Activation expired");
    }
    let kick = site == Site::Kick;
    let secret = setting(&format!("{site:?}_CLIENT_SECRET").to_uppercase());
    if secret.is_empty() {
        return Err(setup);
    }
    let listener = TcpListener::bind(("127.0.0.1", if kick { 43897 } else { 0 }))
        .map_err(|_| "Callback port unavailable")?;
    listener.set_nonblocking(true).map_err(|_| fail)?;
    let redirect = format!(
        "http://127.0.0.1:{}/callback",
        listener.local_addr().map_err(|_| fail)?.port()
    );
    let mut random = [0; 64];
    getrandom::fill(&mut random).map_err(|_| fail)?;
    let state = URL_SAFE_NO_PAD.encode(&random[..32]);
    let verifier = URL_SAFE_NO_PAD.encode(&random[32..]);
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(&verifier));
    let (endpoint, token_url, scope) = if kick {
        (
            "https://id.kick.com/oauth/authorize",
            "https://id.kick.com/oauth/token",
            "chat:write",
        )
    } else {
        (
            "https://accounts.google.com/o/oauth2/v2/auth",
            "https://oauth2.googleapis.com/token",
            "https://www.googleapis.com/auth/youtube.force-ssl",
        )
    };
    let mut url = url::Url::parse(endpoint).unwrap();
    url.query_pairs_mut().extend_pairs([
        ("response_type", "code"),
        ("scope", scope),
        ("client_id", &id),
        ("redirect_uri", &redirect),
        ("state", &state),
        ("code_challenge", &challenge),
        ("code_challenge_method", "S256"),
    ]);
    notice(format!("Complete {site:?} sign-in in your browser"));
    open(url.as_str());
    let start = Instant::now();
    while start.elapsed().as_secs() < 180 {
        let Ok((mut socket, _)) = listener.accept() else {
            thread::sleep(Duration::from_millis(100));
            continue;
        };
        socket.set_read_timeout(Some(Duration::from_secs(2))).ok();
        let mut buf = [0; 8192];
        let n = socket.read(&mut buf).unwrap_or(0);
        let request = String::from_utf8_lossy(&buf[..n]);
        let Some(path) = request
            .strip_prefix("GET ")
            .and_then(|r| r.split_whitespace().next())
        else {
            continue;
        };
        let Some(query) = path.strip_prefix("/callback?") else {
            continue;
        };
        let params = url::form_urlencoded::parse(query.as_bytes())
            .collect::<std::collections::HashMap<_, _>>();
        if params.get("state").map(|s| s.as_ref()) != Some(&state) {
            continue;
        }
        let _=socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nConnection: close\r\n\r\nReturn to Rusterino to check authorization.");
        drop(socket);
        let code = params.get("code").ok_or(fail)?;
        let res: Value = HTTP
            .post(token_url)
            .send_form([
                ("grant_type", "authorization_code"),
                ("client_id", &id),
                ("client_secret", &secret),
                ("code", code),
                ("redirect_uri", &redirect),
                ("code_verifier", &verifier),
            ])
            .map_err(|_| fail)?
            .body_mut()
            .read_json()
            .map_err(|_| fail)?;
        return Ok(Login {
            token: res["access_token"].as_str().ok_or(fail)?.into(),
            name: format!("{site:?} user"),
        });
    }
    Err("Login timed out")
}
