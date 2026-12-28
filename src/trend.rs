use crate::chat::{Line, Site};
use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

const WINDOW: Duration = Duration::from_secs(6);
const MAX_USERS: usize = 24;

// A suggestion must fit in full in the composer. Never offer commands,
// links, mentions, or control characters from untrusted chat.
fn candidate<'a>(line: &'a Line, icons: &HashMap<String, String>) -> Option<&'a str> {
    let text = line.text.trim();
    // A caption can support a single known emote, but never insert the caption.
    let mut emotes = text
        .split_whitespace()
        .filter(|w| line.icons.contains_key(*w) || icons.contains_key(*w));
    let emote = emotes
        .next()
        .filter(|first| emotes.all(|word| word == *first));
    let value = emote.unwrap_or(text);

    if value.len()>128 || value.chars().count()>48 || !value.chars().any(|c|c.is_alphanumeric()||c as u32>=0x1f000)
        || value.starts_with(['!','/','.','\\']) || value.contains(['@','/','\\','.'])
        || value.chars().any(|c|c.is_control()||matches!(c,'\u{200b}'..='\u{200f}'|'\u{2028}'..='\u{202e}'|'\u{2060}'..='\u{206f}'|'\u{feff}')){
        return None
    }
    Some(value)
}

pub fn winner<'a, I>(
    lines: I,
    icons: &HashMap<String, String>,
    site: Site,
    now: Instant,
) -> Option<&'a str>
where
    I: IntoIterator<Item = &'a Line>,
    I::IntoIter: DoubleEndedIterator,
{
    // Leave enough time for the next poll on non-streaming providers.
    let quiet = Duration::from_millis(match site {
        Site::Twitch => 2500,
        Site::Kick => 3500,
        Site::YouTube => 5500,
    });
    let mut users = HashSet::new();
    let mut counts = HashMap::<&str, (usize, usize, bool)>::new();
    for l in lines.into_iter().rev() {
        let Some((at, user)) = &l.live else { continue };
        let age = now.saturating_duration_since(*at);
        if age >= WINDOW {
            break;
        }
        // Count the latest message per account, including ordinary conversation
        // in the denominator so a handful of repeats in a busy room stays quiet.
        if user.is_empty() || !users.insert(user) {
            continue;
        }
        if let Some(text) = candidate(l, icons) {
            let (votes, fresh, emote) = counts.entry(text).or_default();
            *emote |= l.icons.contains_key(text) || icons.contains_key(text);
            *votes += 1;
            *fresh += usize::from(age < quiet);
        }
        if users.len() == MAX_USERS {
            break;
        }
    }
    let (&best, &(n, fresh, emote)) = counts.iter().max_by_key(|(_, v)| v.0)?;
    let (min, percent) = if emote { (4, 20) } else { (5, 30) };
    if n < min
        || fresh < 2
        || n * 100 < users.len() * percent
        || counts
            .iter()
            .any(|(&other, &(m, _, _))| other != best && m + 2 > n)
    {
        return None;
    }
    Some(best)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    fn batch(t: Instant, start: usize, count: usize, text: &str) -> VecDeque<Line> {
        (start..start + count)
            .map(|i| Line {
                live: Some((t, i.to_string())),
                text: text.into(),
                ..Default::default()
            })
            .collect()
    }
    fn pick(lines: &VecDeque<Line>, t: Instant) -> Option<&str> {
        winner(lines, &HashMap::new(), Site::Twitch, t)
    }
    #[test]
    fn one_account_and_backlog_do_not_count() {
        let t = Instant::now();
        let mut lines = batch(t, 0, 4, "Kappa");
        for _ in 0..40 {
            lines.extend(batch(t, 0, 1, "Kappa"));
            lines.push_back(Line::note("Kappa"))
        }
        assert!(pick(&lines, t).is_none());
        lines.extend(batch(t, 4, 1, "Kappa"));
        assert_eq!(pick(&lines, t), Some("Kappa"));
    }
    #[test]
    fn competing_crowds_and_random_chat() {
        let t = Instant::now();
        let mut lines = batch(t, 0, 5, "LET'S GO");
        lines.extend(batch(t, 5, 4, "Pog"));
        assert!(pick(&lines, t).is_none());
        lines.extend(batch(t, 9, 1, "LET'S GO"));
        assert_eq!(pick(&lines, t), Some("LET'S GO"));
        for i in 10..22 {
            lines.extend(batch(t, i, 1, &format!("user {i}")))
        }
        assert!(pick(&lines, t).is_none());
    }
    #[test]
    fn quiet_and_lone_repeater_expire() {
        let t = Instant::now();
        let mut lines = batch(t, 0, 10, "Pog");
        let later = t + Duration::from_millis(2500);
        assert!(pick(&lines, later).is_none());
        assert_eq!(
            winner(&lines, &HashMap::new(), Site::Kick, later),
            Some("Pog")
        );
        lines.extend(batch(later, 1, 1, "Pog"));
        assert!(pick(&lines, later).is_none());
        assert!(pick(&lines, t + WINDOW).is_none());
    }
    #[test]
    fn captioned_emote_burst_in_fast_chat() {
        let t = Instant::now();
        let icons = HashMap::from([("LUL".to_owned(), String::new())]);
        let mut lines = batch(t, 0, 50, "older");
        for i in 50..69 {
            lines.extend(batch(t, i, 1, &format!("other {i}")));
        }
        for (i, text) in ["LUL", "LUL wow", "OFC LUL OFC LUL", "LUL"]
            .iter()
            .enumerate()
        {
            lines.extend(batch(t, 69 + i, 1, text));
        }
        assert_eq!(winner(&lines, &icons, Site::Twitch, t), None);
        lines.extend(batch(t, 73, 1, "LUL"));
        assert_eq!(winner(&lines, &icons, Site::Twitch, t), Some("LUL"));
        let mut small = batch(t, 0, 3, "LUL");
        assert_eq!(winner(&small, &icons, Site::Twitch, t), None);
        small.extend(batch(t, 3, 1, "LUL"));
        assert_eq!(winner(&small, &icons, Site::Twitch, t), Some("LUL"));
    }
    #[test]
    fn repeated_emote_and_unsafe_inputs() {
        let t = Instant::now();
        let mut lines = batch(t, 0, 3, "LUL LUL");
        lines.extend(batch(t, 3, 2, "LUL"));
        let icons = HashMap::from([("LUL".to_owned(), String::new())]);
        assert_eq!(winner(&lines, &icons, Site::Twitch, t), Some("LUL"));
        for text in [
            "/ban someone",
            "!command",
            "test.com",
            "@user",
            "hey\nthere",
            "text\u{202e}hidden",
        ] {
            assert!(pick(&batch(t, 0, 20, text), t).is_none());
        }
    }
}
