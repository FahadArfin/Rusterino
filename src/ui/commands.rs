use super::*;
use serde_json::{Value, json};

pub(super) const COMMANDS: &[(&str, &str)] = &[
    ("/me", "Send an action in chat"),
    ("/timeout", "Mute a user for a set time"),
    ("/ban", "Ban a user until unbanned"),
    ("/unban", "Lift a ban or timeout"),
];

const DURATIONS: &[(&str, &str)] = &[
    ("10s", "10 seconds"),
    ("1m", "1 minute"),
    ("5m", "5 minutes"),
    ("10m", "10 minutes"),
];

#[derive(Clone, Copy, PartialEq)]
pub(super) enum List {
    Commands,
    Duration,
    Reason,
}
impl List {
    fn rows(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::Commands => COMMANDS,
            Self::Duration => DURATIONS,
            Self::Reason => &[],
        }
    }
    pub(super) fn row(self, index: usize, reasons: &[String]) -> Option<(&str, &str)> {
        match self {
            Self::Reason => reasons.get(index).map(|s| (s.as_str(), "")),
            _ => self.rows().get(index).copied(),
        }
    }
    pub(super) fn matches(self, prefix: &str, reasons: &[String]) -> Vec<usize> {
        if self == Self::Reason {
            return reasons
                .iter()
                .enumerate()
                .filter_map(|(i, r)| r.to_lowercase().contains(prefix).then_some(i))
                .collect();
        }
        self.rows()
            .iter()
            .enumerate()
            .filter_map(|(i, (name, _))| name.starts_with(prefix).then_some(i))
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

fn duration(word: &str) -> Option<u32> {
    let (number, scale) = match word.as_bytes().last()? {
        b'm' | b'M' => (&word[..word.len() - 1], 60),
        b's' | b'S' => (&word[..word.len() - 1], 1),
        _ => (word, 1),
    };
    let seconds = number.parse::<u32>().ok()?.checked_mul(scale)?;
    (1..=1_209_600).contains(&seconds).then_some(seconds)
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
                .ok_or("Usage • /timeout @user 10s or 5m [reason]")?;
            Action::Timeout(seconds)
        }
        "/unban" => Action::Unban,
        _ => return Err("Unknown command • Type / to see available commands"),
    };
    let target = user.strip_prefix('@').unwrap_or(user);
    if !valid_user(user) {
        return Err(match action {
            Action::Timeout(_) => "Usage • /timeout @user [seconds] [reason]",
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
    assert_eq!(List::Commands.matches("/", &[]), [0, 1, 2, 3]);
    assert_eq!(List::Commands.matches("/ti", &[]), [1]);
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
    for ((label, _), seconds) in DURATIONS.iter().zip([10, 60, 300, 600]) {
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
    assert!(List::Reason.matches("", &[]).is_empty());
}
