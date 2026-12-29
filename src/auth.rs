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
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| match key {
            "TWITCH_CLIENT_ID" => option_env!("RUSTERINO_TWITCH_CLIENT_ID")
                .unwrap_or_default()
                .trim()
                .into(),
            "YOUTUBE_CLIENT_ID" => option_env!("RUSTERINO_YOUTUBE_CLIENT_ID")
                .unwrap_or_default()
                .trim()
                .into(),
            _ => String::new(),
        })
}
pub(crate) fn open(uri: &str) -> Result<()> {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    let url = uri.encode_utf16().chain([0]).collect::<Vec<_>>();
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            std::ptr::null(),
            url.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1,
        ) as isize
    };
    if result <= 32 {
        Err("Couldn't open your browser. Check Windows default apps.")
    } else {
        Ok(())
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
fn twitch_scope(moderation: bool) -> &'static str {
    if moderation {
        "chat:read chat:edit moderator:manage:banned_users"
    } else {
        "chat:read chat:edit"
    }
}
pub fn login(site: Site, moderation: bool, notice: impl Fn(String)) -> Result<Login> {
    let setup = match site {
        Site::Twitch => "Twitch sign-in needs a public client ID in API settings.",
        Site::Kick => "Kick sign-in needs a client ID and secret in API settings.",
        Site::YouTube => "YouTube sign-in needs a Desktop client ID in API settings.",
    };
    let fail = "Authorization failed. Check app settings and try again.";
    let id = setting(&format!("{site:?}_CLIENT_ID").to_uppercase());
    if id.is_empty() {
        return Err(setup);
    }
    if site == Site::Twitch && setting("TWITCH_DEVICE_FLOW") == "1" {
        let scopes = twitch_scope(moderation);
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
        open(uri)?;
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
                return credentials(&res, &id, validate(t)?, "");
            }
            match s(&res["message"]) {
                "authorization_pending" => continue,
                "slow_down" => interval += 5,
                _ => return Err(fail),
            }
        }
        return Err("Activation expired");
    }
    let secret = setting(&format!("{site:?}_CLIENT_SECRET").to_uppercase());
    if site == Site::Kick && secret.is_empty() {
        return Err(setup);
    }
    let listener = TcpListener::bind((
        "127.0.0.1",
        match site {
            Site::Twitch => 43896,
            Site::Kick => 43897,
            Site::YouTube => 0,
        },
    ))
    .map_err(|_| "Callback port unavailable")?;
    listener.set_nonblocking(true).map_err(|_| fail)?;
    let redirect = redirect_uri(site, listener.local_addr().map_err(|_| fail)?.port());
    let mut random = [0; 64];
    getrandom::fill(&mut random).map_err(|_| fail)?;
    let state = URL_SAFE_NO_PAD.encode(&random[..32]);
    let verifier = URL_SAFE_NO_PAD.encode(&random[32..]);
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(&verifier));
    let url = authorization_url(site, &id, &redirect, &state, &challenge, moderation);
    notice(format!("Complete {site:?} sign-in in your browser"));
    open(url.as_str())?;
    let code = receive_callback(listener, &state)?;
    let mut form = vec![
        ("grant_type", "authorization_code"),
        ("client_id", id.as_str()),
        ("code", code.as_str()),
        ("redirect_uri", redirect.as_str()),
        ("code_verifier", verifier.as_str()),
    ];
    if site != Site::Twitch && !secret.is_empty() {
        form.push(("client_secret", secret.as_str()));
    }
    let res: Value = HTTP
        .post(token_endpoint(site))
        .send_form(form)
        .map_err(|_| fail)?
        .body_mut()
        .read_json()
        .map_err(|_| fail)?;
    if site == Site::Twitch {
        let name = validate(res["access_token"].as_str().ok_or(fail)?)?;
        return credentials(&res, &id, name, "");
    }
    let mut login = credentials(&res, &id, format!("{site:?} user"), "")?;
    resolve_handle(site, &mut login);
    Ok(login)
}
fn receive_callback(listener: TcpListener, state: &str) -> Result<String> {
    let start = Instant::now();
    while start.elapsed().as_secs() < 180 {
        let Ok((mut socket, _)) = listener.accept() else {
            thread::sleep(Duration::from_millis(100));
            continue;
        };
        // Windows can pass the listener's nonblocking mode to the accepted
        // socket before the browser has finished sending its request.
        if socket.set_nonblocking(false).is_err()
            || socket
                .set_read_timeout(Some(Duration::from_secs(2)))
                .is_err()
        {
            continue;
        }
        let mut buf = [0; 8192];
        let mut n = 0;
        while n < buf.len() {
            match socket.read(&mut buf[n..]) {
                Ok(0) | Err(_) => break,
                Ok(count) => n += count,
            }
            if buf[..n].windows(4).any(|w| w == b"\r\n\r\n") {
                break;
            }
        }
        let request = String::from_utf8_lossy(&buf[..n]);
        let Some(result) = callback(&request, state) else {
            let _ = socket.write_all(
                b"HTTP/1.1 400 Bad Request\r\nConnection: close\r\n\r\nInvalid sign-in request.",
            );
            continue;
        };
        let _=socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/plain; charset=utf-8\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\nReturn to Rusterino to check sign-in. You can close this tab.");
        drop(socket);
        return result;
    }
    Err("Login timed out")
}

// A failed profile request must not invalidate a usable chat session.
fn resolve_handle(site: Site, login: &mut Login) {
    let url = match site {
        Site::Twitch => return,
        Site::Kick => "https://api.kick.com/public/v1/users",
        Site::YouTube => {
            "https://youtube.googleapis.com/youtube/v3/channels?part=snippet&mine=true&fields=items(snippet(customUrl,title))"
        }
    };
    let Ok(mut response) = HTTP
        .get(url)
        .header("Authorization", format!("Bearer {}", login.token))
        .call()
    else {
        return;
    };
    let Ok(data) = response.body_mut().read_json::<Value>() else {
        return;
    };
    let snippet = &data["items"][0]["snippet"];
    let handle = if site == Site::Kick {
        data["data"][0]["name"].as_str()
    } else {
        snippet["customUrl"]
            .as_str()
            .filter(|v| v.starts_with('@'))
            .or_else(|| snippet["title"].as_str())
    };
    if let Some(name) = handle
        .map(|s| s.trim_start_matches('@'))
        .filter(|s| !s.is_empty() && !s.chars().any(char::is_control))
    {
        login.name = name.into();
    }
}

pub(crate) fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn credentials(v: &Value, id: &str, name: String, previous: &str) -> Result<Login> {
    let token = s(&v["access_token"]);
    if token.is_empty() {
        return Err("Sign in again • no access token");
    }
    let refresh = s(&v["refresh_token"]);
    Ok(Login {
        token: token.into(),
        name,
        client: id.into(),
        refresh: if refresh.is_empty() {
            previous.into()
        } else {
            refresh.into()
        },
        expires: now() + v["expires_in"].as_u64().unwrap_or(3600).min(365 * 86400),
    })
}

pub(crate) fn protect(data: &[u8], encrypt: bool) -> Result<Vec<u8>> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{Foundation::LocalFree, Security::Cryptography::*};
    let fail = "Windows could not protect or restore this login";
    let input = CRYPT_INTEGER_BLOB {
        cbData: data.len() as u32,
        pbData: data.as_ptr().cast_mut(),
    };
    let mut out = CRYPT_INTEGER_BLOB::default();
    // DPAPI defaults to the current Windows user. Never prompt from a worker.
    unsafe {
        let ok = if encrypt {
            CryptProtectData(
                &input,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        } else {
            CryptUnprotectData(
                &input,
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        };
        if ok == 0 || out.pbData.is_null() {
            return Err(fail);
        }
        let bytes = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        LocalFree(out.pbData.cast());
        Ok(bytes)
    }
}
fn path(site: Site) -> PathBuf {
    dir().join(format!("{site:?}.dpapi"))
}
pub fn forget(site: Site) -> Result<()> {
    match fs::remove_file(path(site)) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        _ => Err("Could not remove saved login"),
    }
}
pub fn save(site: Site, l: &Login) -> Result<()> {
    let fail = "Unable to save login on this PC";
    let blob = protect(&serde_json::to_vec(l).map_err(|_| fail)?, true)?;
    let target = path(site);
    let tmp = target.with_extension(format!("{}.tmp", std::process::id()));
    fs::write(&tmp, blob)
        .and_then(|_| fs::rename(tmp, target))
        .map_err(|_| fail)
}
pub fn due(l: &Login) -> bool {
    !l.token.is_empty() && l.expires <= now() + 90
}
pub fn saved(site: Site) -> bool {
    path(site).exists()
}
pub fn restore(site: Site, old: Option<Login>) -> Result<Login> {
    let fail = "Session unavailable • retry or sign in again";
    let initial = old.is_none();
    let mut l = match old {
        Some(l) => l,
        None => serde_json::from_slice::<Login>(&protect(
            &fs::read(path(site)).map_err(|_| fail)?,
            false,
        )?)
        .map_err(|_| fail)?,
    };
    let id = setting(&format!("{site:?}_CLIENT_ID").to_uppercase());
    if id.is_empty() || id != l.client {
        return Err("App ID changed • sign in again");
    }
    if !due(&l) {
        if initial && site == Site::Twitch {
            l.name = validate(&l.token)?
        } else if initial {
            resolve_handle(site, &mut l);
        }
        return Ok(l);
    }
    if l.refresh.is_empty() {
        return Err("Session expired • sign in again");
    }
    let endpoint = token_endpoint(site);
    let secret = setting(&format!("{site:?}_CLIENT_SECRET").to_uppercase());
    let mut form = vec![
        ("grant_type", "refresh_token"),
        ("client_id", &id),
        ("refresh_token", &l.refresh),
    ];
    if site != Site::Twitch && !secret.is_empty() {
        form.push(("client_secret", &secret))
    }
    let data: Value = HTTP
        .post(endpoint)
        .send_form(form)
        .map_err(|_| fail)?
        .body_mut()
        .read_json()
        .map_err(|_| fail)?;
    let mut updated = credentials(&data, &id, l.name, &l.refresh)?;
    if site == Site::Twitch {
        updated.name = validate(&updated.token)?
    } else {
        resolve_handle(site, &mut updated);
    }
    Ok(updated)
}
#[test]
fn protected_roundtrip() {
    let value = b"test-only login";
    let mut blob = protect(value, true).unwrap();
    assert!(!blob.windows(value.len()).any(|v| v == value));
    assert_eq!(protect(&blob, false).unwrap(), value);
    let last = blob.len() - 1;
    blob[last] ^= 1;
    assert!(protect(&blob, false).is_err());
}
#[test]
fn rotated_tokens() {
    let v = serde_json::json!({"access_token":"new","expires_in":3600});
    let l = credentials(&v, "test", "test".into(), "old").unwrap();
    assert_eq!(l.refresh, "old");
    assert!(!due(&l));
    let v = serde_json::json!({"access_token":"next","refresh_token":"rotated"});
    assert_eq!(
        credentials(&v, "test", "test".into(), &l.refresh)
            .unwrap()
            .refresh,
        "rotated"
    );
}

fn redirect_uri(site: Site, port: u16) -> String {
    let host = if site == Site::Twitch {
        "localhost"
    } else {
        "127.0.0.1"
    };
    format!("http://{host}:{port}/callback")
}
fn token_endpoint(site: Site) -> &'static str {
    match site {
        Site::Twitch => "https://id.twitch.tv/oauth2/token",
        Site::Kick => "https://id.kick.com/oauth/token",
        Site::YouTube => "https://oauth2.googleapis.com/token",
    }
}
fn authorization_url(
    site: Site,
    id: &str,
    redirect: &str,
    state: &str,
    challenge: &str,
    moderation: bool,
) -> url::Url {
    let (endpoint, scope) = match site {
        Site::Twitch => (
            "https://id.twitch.tv/oauth2/authorize",
            twitch_scope(moderation),
        ),
        Site::Kick => (
            "https://id.kick.com/oauth/authorize",
            "chat:write user:read",
        ),
        Site::YouTube => (
            "https://accounts.google.com/o/oauth2/v2/auth",
            "https://www.googleapis.com/auth/youtube.force-ssl",
        ),
    };
    let mut url = url::Url::parse(endpoint).unwrap();
    url.query_pairs_mut().extend_pairs([
        ("response_type", "code"),
        ("scope", scope),
        ("client_id", id),
        ("redirect_uri", redirect),
        ("state", state),
        ("code_challenge", challenge),
        ("code_challenge_method", "S256"),
    ]);
    if site == Site::YouTube {
        url.query_pairs_mut()
            .append_pair("access_type", "offline")
            .append_pair("prompt", "consent");
    }
    url
}

fn callback(request: &str, state: &str) -> Option<Result<String>> {
    let path = request
        .lines()
        .next()?
        .strip_prefix("GET ")?
        .split_whitespace()
        .next()?;
    let query = path.strip_prefix("/callback?")?;
    let params =
        url::form_urlencoded::parse(query.as_bytes()).collect::<std::collections::HashMap<_, _>>();
    if params.get("state")? != state {
        return None;
    }
    if params.contains_key("error") {
        return Some(Err("Sign-in declined or cancelled"));
    }
    Some(
        params
            .get("code")
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .ok_or("No authorization code received"),
    )
}

#[test]
fn browser_sign_in_routes() {
    for (site, host, port, redirect) in [
        (
            Site::Twitch,
            "id.twitch.tv",
            43896,
            "http://localhost:43896/callback",
        ),
        (
            Site::Kick,
            "id.kick.com",
            43897,
            "http://127.0.0.1:43897/callback",
        ),
        (
            Site::YouTube,
            "accounts.google.com",
            50441,
            "http://127.0.0.1:50441/callback",
        ),
    ] {
        assert_eq!(redirect_uri(site, port), redirect);
        let url = authorization_url(site, "fixture", redirect, "nonce", "challenge", false);
        assert_eq!(url.host_str(), Some(host));
        let q = url
            .query_pairs()
            .collect::<std::collections::HashMap<_, _>>();
        assert!(!q["scope"].contains("moderator:"));
        if site == Site::Twitch {
            let url = authorization_url(site, "fixture", redirect, "nonce", "challenge", true);
            assert!(
                url.query_pairs()
                    .any(|(k, v)| k == "scope" && v.contains("moderator:manage:banned_users"))
            );
        }
        assert_eq!(q["redirect_uri"], redirect);
        assert_eq!(q["code_challenge_method"], "S256");
        assert_eq!(q["state"], "nonce");
        assert!(!q.contains_key("client_secret") && !q.contains_key("code_verifier"));
    }
}
#[test]
fn callback_checks_state_and_decodes_code() {
    assert_eq!(
        callback("GET /callback?state=a&code=x%2By HTTP/1.1", "a"),
        Some(Ok("x+y".into()))
    );
    assert!(callback("GET /callback?state=b&code=x HTTP/1.1", "a").is_none());
    assert!(callback("GET /other?state=a&code=x HTTP/1.1", "a").is_none());
    assert!(
        callback("GET /callback?state=a&error=access_denied HTTP/1.1", "a")
            .unwrap()
            .is_err()
    );
}

#[test]
fn browser_loopback_ignores_unrelated_requests() {
    use std::net::TcpStream;
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let addr = listener.local_addr().unwrap();
    let worker = thread::spawn(move || receive_callback(listener, "fixture"));
    for (state, status) in [("other", "400"), ("fixture", "200")] {
        let mut socket = TcpStream::connect(addr).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        write!(socket, "GET /callback?state={state}").unwrap();
        thread::sleep(Duration::from_millis(120));
        write!(socket, "&code=sample HTTP/1.1\r\nHost: {addr}\r\n\r\n").unwrap();
        let mut response = String::new();
        socket.read_to_string(&mut response).unwrap();
        assert!(response.starts_with(&format!("HTTP/1.1 {status}")));
        assert!(!response.contains("sample"));
    }
    assert_eq!(worker.join().unwrap(), Ok("sample".into()));
}
