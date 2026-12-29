use super::*;
use serde_json::{Value, json};

pub(super) const COMMANDS: &[(&str, &str)] = &[
    ("/me", "Send an action in chat"),
    ("/timeout", "Mute a user for a set time"),
    ("/ban", "Ban a user until unbanned"),
    ("/unban", "Lift a ban or timeout"),
];

pub(super) fn default_durations() -> Vec<String> {
    ["10s", "1m", "5m", "10m"].map(String::from).into()
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum List {
    Commands,
    Duration,
    Reason,
}
impl List {
    pub(super) fn row(
        self,
        index: usize,
        prefs: &settings::Prefs,
    ) -> Option<(&str, std::borrow::Cow<'static, str>)> {
        match self {
            Self::Reason => prefs.reasons.get(index).map(|s| (s.as_str(), "".into())),
            Self::Duration => {
                let word = prefs.durations.get(index)?;
                let (n, unit) = duration_parts(word)?;
                Some((
                    word,
                    format!("{n} {}{}", unit.name, if n == 1 { "" } else { "s" }).into(),
                ))
            }
            Self::Commands => COMMANDS.get(index).map(|&(name, hint)| (name, hint.into())),
        }
    }
    pub(super) fn matches(self, prefix: &str, prefs: &settings::Prefs) -> Vec<usize> {
        let values = match self {
            Self::Reason => &prefs.reasons,
            Self::Duration => &prefs.durations,
            Self::Commands => {
                return COMMANDS
                    .iter()
                    .enumerate()
                    .filter_map(|(i, (name, _))| name.starts_with(prefix).then_some(i))
                    .collect();
            }
        };
        values
            .iter()
            .enumerate()
            .filter_map(|(i, value)| {
                let matched = if self == Self::Reason {
                    value.to_lowercase().contains(prefix)
                } else {
                    value.starts_with(prefix)
                };
                matched.then_some(i)
            })
            .collect()
    }
}

#[derive(Debug, PartialEq)]
enum Action {
    Ban,
    Timeout(u32),
    Unban,
}
#[derive(Debug, PartialEq)]
struct Request<'a> {
    target: &'a str,
    action: Action,
    reason: String,
}
pub(super) fn valid_user(word: &str) -> bool {
    let name = word.strip_prefix('@').unwrap_or(word);
    !name.is_empty()
        && name.len() <= 25
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

struct Unit {
    suffix: char,
    name: &'static str,
    scale: u32,
}
const UNITS: [Unit; 4] = [
    Unit {
        suffix: 's',
        name: "second",
        scale: 1,
    },
    Unit {
        suffix: 'm',
        name: "minute",
        scale: 60,
    },
    Unit {
        suffix: 'h',
        name: "hour",
        scale: 3600,
    },
    Unit {
        suffix: 'd',
        name: "day",
        scale: 86400,
    },
];

fn duration_parts(word: &str) -> Option<(u32, &'static Unit)> {
    let last = word.chars().next_back()?.to_ascii_lowercase();
    let (number, unit) = if last.is_ascii_digit() {
        (word, &UNITS[0])
    } else {
        let unit = UNITS.iter().find(|unit| unit.suffix == last)?;
        (&word[..word.len() - 1], unit)
    };
    if !number.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n = number.parse::<u32>().ok()?;
    (1..=1_209_600)
        .contains(&n.checked_mul(unit.scale)?)
        .then_some((n, unit))
}
fn duration(word: &str) -> Option<u32> {
    let (n, unit) = duration_parts(word)?;
    Some(n * unit.scale)
}

pub(super) fn duration_lines(text: &str) -> std::result::Result<Vec<String>, usize> {
    let mut values = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for (index, line) in text.lines().enumerate() {
        let word = line.trim();
        if word.is_empty() {
            continue;
        }
        let (n, unit) = duration_parts(word).ok_or(index + 1)?;
        if seen.insert(n * unit.scale) {
            values.push(format!("{n}{}", unit.suffix));
        }
    }
    Ok(values)
}

// Match complete command arguments before treating the remainder as a reason.
pub(super) fn reason_prefix(text: &str) -> Option<&str> {
    let (cmd, rest) = text.trim_start().split_once(char::is_whitespace)?;
    let (user, rest) = rest.trim_start().split_once(char::is_whitespace)?;
    if !valid_user(user) {
        return None;
    }
    let reason = match cmd {
        "/ban" => rest,
        "/timeout" => {
            let (time, rest) = rest.trim_start().split_once(char::is_whitespace)?;
            duration(time)?;
            rest
        }
        _ => return None,
    };
    Some(reason.trim_start())
}

fn parse(text: &str) -> Result<Option<Request<'_>>> {
    let mut words = text.split_whitespace();
    let cmd = words.next().unwrap_or_default();
    let user = words.next().unwrap_or_default();
    if cmd == "/me" {
        return if user.is_empty() {
            Err("Usage • /me action")
        } else {
            Ok(None)
        };
    }
    let action = match cmd {
        "/ban" => Action::Ban,
        "/timeout" => {
            let seconds = duration(words.next().unwrap_or("600"))
                .ok_or("Use a duration from 1s to 14d, e.g. 30s, 5m, 2h or 1d")?;
            Action::Timeout(seconds)
        }
        "/unban" => Action::Unban,
        _ => return Err("Unknown command • Type / to see available commands"),
    };
    let target = user.strip_prefix('@').unwrap_or(user);
    if !valid_user(user) {
        return Err(match action {
            Action::Timeout(_) => "Usage • /timeout @user [duration] [reason]",
            Action::Ban => "Usage • /ban @user [reason]",
            Action::Unban => "Usage • /unban @user",
        });
    }
    let reason = words.collect::<Vec<_>>().join(" ");
    if action == Action::Unban && !reason.is_empty() {
        return Err("Usage • /unban @user");
    }
    if reason.chars().count() > 500 {
        return Err("Moderation reason exceeds 500 characters");
    }
    Ok(Some(Request {
        target,
        action,
        reason,
    }))
}

impl Request<'_> {
    fn body(&self, id: &str) -> Value {
        let mut data = json!({"user_id":id});
        if let Action::Timeout(seconds) = self.action {
            data["duration"] = json!(seconds);
        }
        if !self.reason.is_empty() {
            data["reason"] = json!(self.reason);
        }
        json!({"data":data})
    }
    fn execute(&self, channel: &str, login: &Login) -> Result<()> {
        let auth = format!("Bearer {}", login.token);
        let users: Value = HTTP
            .get("https://api.twitch.tv/helix/users")
            .header("Client-Id", &login.client)
            .header("Authorization", &auth)
            .query("login", channel)
            .query("login", &login.name)
            .query("login", self.target)
            .call()
            .map_err(|_| "Cannot look up Twitch accounts")?
            .body_mut()
            .read_json()
            .map_err(|_| "Invalid Twitch response")?;
        let id = |name: &str| {
            users["data"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|u| s(&u["login"]).eq_ignore_ascii_case(name))
                .and_then(|u| u["id"].as_str())
                .filter(|v| !v.is_empty())
                .ok_or("Twitch user not found")
        };
        let owner = id(channel)?;
        let moderator = id(&login.name)?;
        let target = id(self.target)?;
        let url = "https://api.twitch.tv/helix/moderation/bans";
        let response = if self.action == Action::Unban {
            HTTP.delete(url)
                .header("Client-Id", &login.client)
                .header("Authorization", &auth)
                .query("broadcaster_id", owner)
                .query("moderator_id", moderator)
                .query("user_id", target)
                .call()
        } else {
            HTTP.post(url)
                .header("Client-Id", &login.client)
                .header("Authorization", &auth)
                .query("broadcaster_id", owner)
                .query("moderator_id", moderator)
                .send_json(self.body(target))
        };
        match response {
            Ok(_) => Ok(()),
            Err(ureq::Error::StatusCode(401)) => {
                Err("Authorize Twitch moderation in Settings → Accounts")
            }
            Err(ureq::Error::StatusCode(403)) => Err("Moderator access required in this channel"),
            Err(ureq::Error::StatusCode(_)) => Err("Twitch rejected this moderation action"),
            Err(_) => Err("Result unknown • Check Twitch before retrying"),
        }
    }
}

impl App {
    // Only /me is sent to IRC. Consume moderation commands even on error.
    pub(super) unsafe fn handle_command(&mut self, text: &str) -> bool {
        let room = &self.rooms[self.active];
        if room.site != Site::Twitch {
            let first = text.split_whitespace().next().unwrap_or_default();
            if !COMMANDS
                .iter()
                .any(|(name, _)| name.eq_ignore_ascii_case(first))
            {
                return false;
            }
            self.say("Slash commands are available in Twitch chats");
            return true;
        }
        let request = match parse(text) {
            Err(msg) => {
                self.say(msg);
                return true;
            }
            Ok(None) => return false,
            Ok(Some(request)) => request,
        };
        let channel = room.name.clone();
        let login = self.logins[Site::Twitch as usize].clone();
        let action = match request.action {
            Action::Ban => format!("Ban @{} indefinitely", request.target),
            Action::Timeout(seconds) => {
                format!("Time out @{} for {seconds} seconds", request.target)
            }
            Action::Unban => format!("Lift the ban or timeout for @{}", request.target),
        };
        let mut prompt = format!("{action} in #{channel} as {}?", login.name);
        if !request.reason.is_empty() {
            prompt.push_str(&format!("\n\nReason: {}", request.reason));
        }
        if self.testing
            || MessageBoxW(
                self.hw,
                wide(&prompt).as_ptr(),
                wide("Twitch moderation").as_ptr(),
                MB_YESNO | MB_DEFBUTTON2,
            ) != IDYES
        {
            return true;
        }
        let tx = self.account_tx.clone();
        let text = text.to_owned();
        thread::spawn(move || {
            if let Ok(Some(request)) = parse(&text) {
                let result = request.execute(&channel, &login);
                let msg = match result {
                    Ok(()) => format!("#{channel} • {action} ✓"),
                    Err(error) => format!("#{channel} • {error}"),
                };
                let _ = tx.send(Account::Notice(msg));
            }
        });
        set(self.input, "");
        self.suggestions = Default::default();
        self.say("Sending moderation request…");
        true
    }
}

#[test]
fn command_validation() {
    assert_eq!(
        List::Commands.matches("/", &Default::default()),
        [0, 1, 2, 3]
    );
    assert_eq!(List::Commands.matches("/ti", &Default::default()), [1]);
    assert_eq!(parse("/me waves"), Ok(None));
    for invalid in [
        "/",
        "/me",
        "/ban",
        "/ban @@abc",
        "/timeout abc 0",
        "/timeout abc 1209601",
        "/timeout abc bad",
        "/unban a b",
        "/unknown",
    ] {
        assert!(parse(invalid).is_err());
    }
    let req = parse("/timeout @alice 15 repeated spam").unwrap().unwrap();
    assert_eq!(req.target, "alice");
    assert_eq!(
        req.body("42"),
        json!({"data":{"user_id":"42","duration":15,"reason":"repeated spam"}})
    );
    assert_eq!(
        parse("/timeout alice").unwrap().unwrap().action,
        Action::Timeout(600)
    );
    assert_eq!(
        parse("/ban alice").unwrap().unwrap().body("42"),
        json!({"data":{"user_id":"42"}})
    );
    assert_eq!(
        parse("/unban alice").unwrap().unwrap().action,
        Action::Unban
    );
}

#[test]
fn timeout_presets_and_limits() {
    for (label, seconds) in default_durations().iter().zip([10, 60, 300, 600]) {
        let text = format!("/timeout @user {label} repeated spam");
        let req = parse(&text).unwrap().unwrap();
        assert_eq!(req.body("42")["data"]["duration"], seconds);
        assert_eq!(req.reason, "repeated spam");
    }
    assert_eq!(duration("20160m"), Some(1209600));
    for invalid in [
        "0s",
        "0m",
        "20161m",
        "4294967295m",
        "1ms",
        "m",
        "-1s",
        "1.5m",
    ] {
        assert_eq!(duration(invalid), None);
    }
}

#[test]
fn reasons_only_after_valid_arguments() {
    assert_eq!(reason_prefix("/ban @user "), Some(""));
    assert_eq!(
        reason_prefix("/timeout user 10m Repeated l"),
        Some("Repeated l")
    );
    assert_eq!(reason_prefix("  /timeout  @user  60  "), Some(""));
    for draft in [
        "/timeout user ",
        "/timeout user 0 ",
        "/ban ",
        "/ban @user",
        "/me waves ",
        "/unban user ",
    ] {
        assert_eq!(reason_prefix(draft), None);
    }
    assert!(
        List::Reason
            .matches("nonexistent", &Default::default())
            .is_empty()
    );
}

#[test]
fn custom_timeouts() {
    assert_eq!(
        duration_lines(" 45 \n2H\n120m\n\n1D\n045s").unwrap(),
        ["45s", "2h", "1d"]
    );
    assert_eq!(duration_lines("30s\n\n0m"), Err(3));
    assert_eq!(duration_lines("1d\n15d"), Err(2));
    assert_eq!(duration_lines("1.5h"), Err(1));
    assert_eq!(duration("14d"), Some(1209600));
    assert_eq!(duration("337h"), None);
    assert_eq!(duration("999999999d"), None);
    assert_eq!(
        parse("/timeout Nova 2h Spam").unwrap().unwrap().body("42")["data"]["duration"],
        7200
    );
}
