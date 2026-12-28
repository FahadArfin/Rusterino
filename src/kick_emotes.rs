//! Kick's guest catalog is separate from its authenticated chat API. A failed
//! catalog request must not stop the chat feed or its observed native emotes.
use crate::{
    catalog::{Entry, Provider},
    chat::{Event, Site, get, s},
};
use serde_json::Value;
use std::{collections::HashMap, sync::mpsc::SyncSender};

pub fn catalog(channel: &str, tx: SyncSender<Event>) {
    let Some(slug) = Site::Kick.parse(channel) else {
        return;
    };
    if let Ok(groups) = get(&format!("https://kick.com/emotes/{slug}")) {
        let entries = parse(&slug, &groups);
        if !entries.is_empty() {
            let _ = tx.send(Event::Emotes(entries));
        }
    }
}

fn parse(slug: &str, groups: &Value) -> Vec<Entry> {
    let mut entries = Vec::new();
    for group in groups.as_array().into_iter().flatten() {
        // The response also includes channel playback details. Only retain
        // names and numeric image IDs for this channel and the two public sets.
        let channel = match s(&group["id"]) {
            "Global" | "Emoji" => false,
            _ if s(&group["slug"]).eq_ignore_ascii_case(slug) => true,
            _ => continue,
        };
        for emote in group["emotes"].as_array().into_iter().flatten() {
            let Some(id) = emote["id"].as_u64().filter(|id| *id > 0) else {
                continue;
            };
            let name = s(&emote["name"]);
            if name.is_empty()
                || name.len() > 96
                || !name
                    .chars()
                    .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-'))
            {
                continue;
            }
            entries.push(Entry {
                name: name.to_owned(),
                url: format!("https://files.kick.com/emotes/{id}/fullsize"),
                provider: Provider::Kick,
                channel,
            });
        }
    }
    entries
}

/// The official chat endpoint accepts plain content. Its schema does not
/// specify conversion to the private message feed's [emote:id:name] syntax.
/// Preserve the user's text, including spacing and case, when posting.
pub fn outbound(text: &str, _icons: &HashMap<String, String>) -> String {
    text.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn scopes_and_case_are_preserved() {
        let groups = json!([
            {"id":668,"slug":"xqc","emotes":[
                {"id":1082615,"name":"xqcl"},
                {"id":1082636,"name":"xqcL","subscribers_only":true}
            ]},
            {"id":"Global","emotes":[{"id":3753119,"name":"asmonSmash"}]},
            {"id":"Emoji","emotes":[{"id":1730752,"name":"emojiAngel"}]},
            {"id":999,"slug":"another","emotes":[{"id":999,"name":"unrelated"}]}
        ]);
        let entries = parse("xqc", &groups);
        assert_eq!(entries.len(), 4);
        assert!(entries.iter().all(|e| e.provider == Provider::Kick));
        assert!(entries[0].channel && entries[1].channel);
        assert!(!entries[2].channel && !entries[3].channel);
        assert_ne!(entries[0].name, entries[1].name);
        assert_eq!(
            entries[0].url,
            "https://files.kick.com/emotes/1082615/fullsize"
        );
    }

    #[test]
    fn malformed_codes_do_not_become_suggestions() {
        let groups = json!([{"id":"Global","emotes":[
            {"name":"valid","id":"invalid"},
            {"name":"bad\nname","id":1},
            {"name":"!command","id":2},
            {"name":"x","id":0},
            {"id":3}
        ]}]);
        assert!(parse("xqc", &groups).is_empty());
        let message = "xqcL  xqcl 😃";
        assert_eq!(outbound(message, &HashMap::new()), message);
    }

    #[test]
    #[ignore = "Reads Kick's live public catalog"]
    fn guest_catalog() {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        catalog("xqc", tx);
        let Event::Emotes(entries) = rx.recv().unwrap() else {
            panic!("unexpected catalog event")
        };
        assert!(entries.iter().any(|e| e.channel));
        assert!(entries.iter().any(|e| !e.channel));
        println!("{} Kick emotes", entries.len());
    }
}
