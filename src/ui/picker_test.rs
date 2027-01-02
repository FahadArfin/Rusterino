//! Native, offline startup checks for the picker and the actual Windows EDIT fields.
use super::*;
use crate::catalog::{Entry, Provider};

fn entry(name: &str, provider: Provider, channel: bool) -> Entry {
    Entry {
        name: name.into(),
        // This check walks the model and controls without starting image workers.
        url: format!("fixture:{name}"),
        provider,
        channel,
    }
}

fn visible(a: &App) -> Vec<usize> {
    let mut ids = Vec::new();
    for row in &a.picker.grid.rows {
        if let super::grid::Row::Cells { items, .. } = row {
            ids.extend_from_slice(items);
        }
    }
    ids.sort_unstable();
    ids.dedup();
    ids
}

pub(super) unsafe fn check(a: &mut App) {
    assert!(a.testing);
    a.rooms[0].catalog.extend(vec![
        entry("PogCat", Provider::Seven, true),
        entry("PogDog", Provider::Ffz, true),
        entry("Kappa", Provider::Twitch, false),
        entry("Wave", Provider::Bttv, false),
    ]);

    let input = a.input;
    set(input, "😄 edit tail");
    SendMessageW(input, 0xb1, 3, 7); // Select "edit" in UTF-16.
    let mut bounds = RECT::default();
    GetClientRect(a.hw, &mut bounds);
    a.click(bounds.right - EMOTE_BUTTON_WIDTH / 2, bounds.bottom - 17);
    assert!(a.picker.open);
    set(a.search, "pOG");
    a.refresh_picker();
    assert_eq!(visible(a), [0, 1]);
    a.filter_picker(Some(Provider::Seven));
    a.refresh_picker();
    assert_eq!(visible(a), [0]);
    set(a.search, "absent");
    a.refresh_picker();
    assert!(visible(a).is_empty());
    set(a.search, "");
    a.filter_picker(None);
    a.refresh_picker();
    assert_eq!(visible(a), [0, 1, 2, 3]);

    a.favorite_emote(0);
    assert!(a.library.favorite(&a.rooms[0].catalog.items[0]));
    assert_eq!(read(input), "😄 edit tail");
    a.choose_emote(2, true);
    assert!(a.picker.open);
    assert_eq!(read(input), "😄 Kappa tail");
    a.choose_emote(3, false);
    assert!(!a.picker.open);
    assert_eq!(read(input), "😄 Kappa Wave tail");
    assert_eq!(a.library.recent(&a.rooms[0].catalog.items), [3, 2]);

    set(input, "😄 :pO");
    SendMessageW(input, 0xb1, 6, 6);
    assert!(!a.complete_emote(false));
    a.learn_paste("PogCat PogDog");
    SendMessageW(input, 0xb1, 6, 6);
    for (reverse, expected) in [(false, "PogCat"), (false, "PogDog"), (true, "PogCat")] {
        assert!(a.complete_emote(reverse));
        assert_eq!(read(input).trim_end(), format!("😄 {expected}"));
    }
    set(input, "unmatched");
    SendMessageW(input, 0xb1, 9, 9);
    assert!(!a.complete_emote(false));
    assert_eq!(read(input), "unmatched");

    // A different room with a matching catalog revision must not reuse this grid.
    let (cmd, _sent) = sync_channel(1);
    let (_events, rx) = sync_channel(1);
    let mut other = Room::with_channels(Site::Twitch, "second".into(), cmd, rx);
    other
        .catalog
        .extend(vec![entry("Other", Provider::Seven, true)]);
    a.rooms.push(other);
    a.open_picker();
    set(a.search, "");
    a.refresh_picker();
    assert_eq!(visible(a), [0, 1, 2, 3]);
    a.select(1);
    assert!(a.picker.open);
    a.refresh_picker();
    assert_eq!(visible(a), [0]);
    assert!(!a.library.favorite(&a.rooms[1].catalog.items[0]));
    assert!(a.library.recent(&a.rooms[1].catalog.items).is_empty());
    a.close_picker();
    a.select(0);
    assert_eq!(read(input), "unmatched");
    a.open_picker();
    a.favorite_emote(0);
    assert!(!a.library.favorite(&a.rooms[0].catalog.items[0]));
    // Use the last tab's actual click target, then exercise the native EDIT
    // selection, keep-open insertion and keyboard acceptance.
    let top = (bounds.bottom - COMPOSER_HEIGHT - 8 - 506).max(91);
    assert!(a.picker_click(bounds.right - 55, top + 77, false));
    assert!(!visible(a).is_empty());
    set(a.search, ":sob:");
    a.refresh_picker();
    let id = a.picker.grid.hit(0, 0).unwrap();
    assert_eq!(grid::EMOJI[id].name, "😭");
    a.favorite_emote(id);
    assert!(a.library.favorite(&grid::EMOJI[id]));
    set(input, "a replace b");
    SendMessageW(input, 0xb1, 2, 9);
    a.choose_emote(id, true);
    assert!(a.picker.open);
    assert_eq!(read(input), "a 😭 b");
    set(a.search, "😂");
    a.refresh_picker();
    assert!(a.picker_key(13));
    assert_eq!(read(input), "a 😭 😂 b");
    assert_eq!(a.library.recent(&grid::EMOJI).len(), 2);
    a.close_picker();
    set(input, ":smile");
    SendMessageW(input, 0xb1, 6, 6);
    a.refresh_suggestions();
    assert!(!a.suggestions.visible());
    // Exercise the native paste boundary without changing the user's clipboard.
    let start = composer::before(input, WM_PASTE, 0);
    SendMessageW(input, 0xc2, 1, wide(" 😢").as_ptr() as isize);
    composer::after(input, WM_PASTE, start);
    a.take_paste();
    set(input, "😄 :cry tail");
    SendMessageW(input, 0xb1, 7, 7);
    assert!(a.refresh_suggestions());
    assert!(a.key_with_modifiers(40, false, false));
    assert!(a.key_with_modifiers(38, false, false));
    assert!(a.key_with_modifiers(9, false, false));
    assert_eq!(read(input), "😄 😢 tail");
    assert!(!a.suggestions.visible());
    set(input, ":sob");
    SendMessageW(input, 0xb1, 4, 4);
    assert!(a.key_with_modifiers(27, false, false));
    assert!(!a.refresh_suggestions());
    assert!(!a.suggestions.visible());
    assert_eq!(read(input), ":sob");
    set(input, ":cry");
    SendMessageW(input, 0xb1, 4, 4);
    assert!(a.refresh_suggestions());
    assert!(a.suggestion_click(40, 640 - COMPOSER_HEIGHT - 6 - 6 - 36 + 10, 640, 640));
    assert_eq!(read(input), "😭 ");
    let dc = GetDC(input);
    a.draw_inline(dc);
    assert_eq!(read(input), "😭 ");
    ReleaseDC(input, dc);
    set(input, "😄 PePe tail");
    SendMessageW(input, 0xb1, 7, 7);
    a.refresh_suggestions();
    assert!(!a.suggestions.visible());
    a.rooms[0].catalog.extend(vec![
        entry("pepeJam", Provider::Seven, true),
        entry("PepeWave", Provider::Twitch, false),
    ]);
    a.refresh_suggestions();
    assert!(!a.suggestions.visible());
    a.learn_paste("pepeJam PepeWave");
    assert!(a.refresh_suggestions());
    assert!(a.key_with_modifiers(40, false, false));
    a.rooms[0]
        .catalog
        .extend(vec![entry("pepeDance", Provider::Seven, true)]);
    assert!(a.key_with_modifiers(9, false, false));
    assert_eq!(read(input), "😄 PepeWave tail");
    assert!(!a.suggestions.visible());
    assert!(a.complete_emote(false));
    assert_eq!(read(input), "😄 pepeJam tail");
    set(input, "pepe");
    SendMessageW(input, 0xb1, 4, 4);
    assert!(a.key_with_modifiers(9, false, false));
    assert_eq!(read(input), "pepeJam ");
    a.cache.fixture_image("fixture:pepeJam");
    let dc = GetDC(input);
    assert_eq!(a.draw_inline(dc), 1);
    SendMessageW(input, 0xb1, 3, 3);
    assert_eq!(a.draw_inline(dc), 0);
    assert_eq!(read(input), "pepeJam ");
    ReleaseDC(input, dc);
    assert!(!a.backspace_inline());
    SendMessageW(input, 0xb1, 0, 3);
    assert!(!a.backspace_inline());
    SendMessageW(input, 0xb1, 8, 8);
    assert!(a.backspace_inline());
    assert_eq!(read(input), "");
    SendMessageW(input, WM_UNDO, 0, 0);
    assert_eq!(read(input), "pepeJam ");
    for (left, right, expected) in [
        ("😄 pepeJam ", "tail", "😄 tail"),
        ("pepeJam pepeJam", "", "pepeJam "),
        ("hello😭👩‍💻", "!", "hello😭!"),
        ("👍🏽 ", "", ""),
    ] {
        set(input, &format!("{left}{right}"));
        let pos = left.encode_utf16().count();
        SendMessageW(input, 0xb1, pos, pos as isize);
        assert!(a.backspace_inline());
        assert_eq!(read(input), expected);
    }
    for text in ["that ", "pepeJam  ", "pepeDance", "pepeJam!"] {
        set(input, text);
        SendMessageW(input, 0xb1, text.len(), text.len() as isize);
        assert!(!a.backspace_inline());
    }
    for (before, token, after) in [
        ("😄 ", "pepeJam ", "tail"),
        ("pepeJam ", "pepeJam", ""),
        ("hi😭", "👩‍💻", "👍🏽!"),
        ("", "👍🏽", "😭"),
    ] {
        let draft = format!("{before}{token}{after}");
        set(input, &draft);
        let pos = before.encode_utf16().count();
        SendMessageW(input, 0xb1, pos, pos as isize);
        assert!(a.arrow_inline(true, false));
        let end = before.len() + token.len();
        assert_eq!(completion::selection(input, &draft), Some(end..end));
        assert!(a.arrow_inline(false, false));
        assert_eq!(
            completion::selection(input, &draft),
            Some(before.len()..before.len())
        );
        assert_eq!(read(input), draft);
    }
    let draft = "x pepeJam 👩‍💻!";
    set(input, draft);
    SendMessageW(input, 0xb1, 2, 2);
    let end = draft.len() - 1;
    for (right, expected) in [
        (true, 2..10),
        (true, 2..end),
        (true, 2..draft.len()),
        (false, 2..end),
        (false, 2..10),
        (false, 2..2),
    ] {
        assert!(a.arrow_inline(right, true));
        assert_eq!(completion::selection(input, draft), Some(expected));
    }
    SendMessageW(input, 0xb1, 10, 10);
    for (right, expected) in [
        (false, 2..10),
        (false, 1..10),
        (true, 2..10),
        (true, 10..10),
    ] {
        assert!(a.arrow_inline(right, true));
        assert_eq!(completion::selection(input, draft), Some(expected));
    }
    assert_eq!(read(input), draft);
    set(input, "pepeJam tail");
    SendMessageW(input, 0xb1, 3, 3);
    assert!(a.arrow_inline(true, false));
    assert_eq!(completion::selection(input, "pepeJam tail"), Some(8..8));
    assert!(!a.arrow_inline(true, false));
    SendMessageW(input, 0xb1, 0, 7);
    assert!(!a.arrow_inline(false, false));
    assert!(!a.arrow_inline(true, false));
    set(input, "pepeJam!");
    SendMessageW(input, 0xb1, 0, 0);
    assert!(!a.arrow_inline(true, false));
    // A first-time manual code is still ordinary text until Space. Rendering
    // it must not opt it into the personalized dropdown.
    a.rooms[0]
        .catalog
        .extend(vec![entry("monkaE", Provider::Seven, true)]);
    a.cache.fixture_image("fixture:monkaE");
    let dc = GetDC(input);
    set(input, "monkaE");
    SendMessageW(input, 0xb1, 6, 6);
    assert_eq!(a.draw_inline(dc), 0);
    SendMessageW(input, WM_CHAR, 32, 1);
    assert_eq!(read(input), "monkaE ");
    assert_eq!(a.draw_inline(dc), 1);
    assert!(a.inline_animating);
    assert!(a.backspace_inline());
    assert_eq!(read(input), "");
    assert_eq!(a.draw_inline(dc), 0);
    assert!(!a.inline_animating);
    set(input, "mon");
    SendMessageW(input, 0xb1, 3, 3);
    a.refresh_suggestions();
    assert!(!a.suggestions.visible());
    set(input, "");
    let now = Instant::now();
    let old = std::mem::take(&mut a.rooms[0].lines);
    for id in 0..6 {
        a.rooms[0].lines.push_back(Line {
            live: Some((now, id.to_string())),
            text: "monkaE".into(),
            ..Default::default()
        });
    }
    a.refresh_preview(now);
    PREVIEW.with_borrow_mut(|p| p.advance(now + std::time::Duration::from_millis(200)));
    draw_preview(input, dc);
    assert!(a.accept_preview());
    assert_eq!(read(input), "monkaE ");
    a.refresh_suggestions();
    assert!(!a.suggestions.visible());
    assert_eq!(a.draw_inline(dc), 1);
    SendMessageW(input, WM_CHAR, 'x' as usize, 1);
    assert_eq!(read(input), "monkaE x");
    a.rooms[0]
        .catalog
        .extend(vec![entry("LOL", Provider::Seven, true)]);
    a.cache.fixture_image("fixture:LOL");
    a.learn_paste("LOL");
    set(input, "LOL next");
    SendMessageW(input, 0xb1, 4, 4);
    assert_eq!(a.draw_inline(dc), 1);
    let height = a.prefs.emote_height(a.size);
    assert!(composer_height() >= height + 8);
    assert_eq!(read(input), "LOL next");
    assert!(a.backspace_inline());
    assert_eq!(read(input), "next");
    a.draw_inline(dc);
    a.rooms[0].lines = old;
    ReleaseDC(input, dc);
    let draft = "yo why 😄 pepeJam";
    set(input, draft);
    SendMessageW(input, WM_LBUTTONDBLCLK, 1, (10 << 16) | 40);
    SendMessageW(input, WM_LBUTTONUP, 0, (10 << 16) | 40);
    assert_eq!(completion::selection(input, draft), Some(0..draft.len()));
    assert!(!a.backspace_inline());
    SendMessageW(input, WM_CHAR, 8, 1);
    assert_eq!(read(input), "");
    SendMessageW(input, WM_UNDO, 0, 0);
    assert_eq!(read(input), draft);
    set(input, "pep");
    SendMessageW(input, 0xb1, 3, 3);
    assert!(a.key_with_modifiers(27, false, false));
    a.rooms[0]
        .catalog
        .extend(vec![entry("pepeHappy", Provider::Seven, true)]);
    assert!(!a.refresh_suggestions());
    assert!(!a.suggestions.visible());
    let old_lines = std::mem::take(&mut a.rooms[0].lines);
    let old_held = std::mem::take(&mut a.rooms[0].held);
    for (i, name) in [
        "River",
        "CloudNine",
        "PixelPete",
        "SunnySide",
        "Nova",
        "Luna",
    ]
    .into_iter()
    .enumerate()
    {
        a.rooms[0].lines.push_back(Line {
            name: name.into(),
            sender_login: name.to_lowercase(),
            seq: i as u64 + 1,
            moderator: i == 5,
            subscriber: i == 3,
            ..Default::default()
        });
    }
    set(input, "@");
    SendMessageW(input, 0xb1, 1, 1);
    assert!(a.refresh_suggestions());
    assert!(a.key_with_modifiers(40, false, false));
    a.rooms[0].lines.push_back(Line {
        name: "Guest".into(),
        seq: 7,
        ..Default::default()
    });
    assert!(a.key_with_modifiers(9, false, false));
    assert_eq!(read(input), "@Nova ");
    assert!(!a.suggestions.visible());
    set(input, "😄 @lU tail");
    SendMessageW(input, 0xb1, 6, 6);
    assert!(a.refresh_suggestions());
    assert!(a.suggestion_click(40, 640 - COMPOSER_HEIGHT - 24, 640, 640));
    assert_eq!(read(input), "😄 @Luna tail");
    set(input, "@ri");
    SendMessageW(input, 0xb1, 3, 3);
    assert!(a.key_with_modifiers(27, false, false));
    assert_eq!(read(input), "@ri");
    assert!(!a.refresh_suggestions());
    set(input, "/");
    SendMessageW(input, 0xb1, 1, 1);
    assert!(a.refresh_suggestions());
    assert!(a.suggestion_key(40));
    assert!(a.key_with_modifiers(9, false, false));
    assert_eq!(read(input), "/timeout ");
    assert!(a.suggestions.visible());
    assert!(a.key_with_modifiers(40, false, false));
    assert!(a.key_with_modifiers(9, false, false));
    assert_eq!(read(input), "/timeout @Luna ");
    assert!(a.suggestions.visible());
    assert!(a.key_with_modifiers(40, false, false));
    assert!(a.key_with_modifiers(40, false, false));
    assert!(a.key_with_modifiers(9, false, false));
    assert_eq!(read(input), "/timeout @Luna 5m ");
    assert!(a.suggestions.visible());
    assert!(a.key_with_modifiers(40, false, false));
    assert!(a.key_with_modifiers(9, false, false));
    assert_eq!(read(input), "/timeout @Luna 5m Harassment ");
    assert!(!a.suggestions.visible());
    set(input, "/b");
    SendMessageW(input, 0xb1, 2, 2);
    assert!(a.key_with_modifiers(9, false, false));
    assert_eq!(read(input), "/ban ");
    assert!(a.suggestions.visible());
    set(input, "/ban nov");
    SendMessageW(input, 0xb1, 8, 8);
    assert!(a.refresh_suggestions());
    assert!(a.suggestion_click(40, 640 - COMPOSER_HEIGHT - 24, 640, 640));
    assert_eq!(read(input), "/ban @Nova ");
    assert!(a.suggestions.visible());
    assert!(a.suggestion_click(40, 640 - COMPOSER_HEIGHT - 24 - 2 * 36, 640, 640));
    assert_eq!(read(input), "/ban @Nova Spoilers ");
    assert!(!a.suggestions.visible());
    set(input, "/timeout Nova ");
    SendMessageW(input, 0xb1, 14, 14);
    assert!(a.refresh_suggestions());
    assert!(a.suggestion_click(40, 640 - COMPOSER_HEIGHT - 24, 640, 640));
    assert_eq!(read(input), "/timeout Nova 10m ");
    assert!(a.key_with_modifiers(27, false, false));
    assert_eq!(read(input), "/timeout Nova 10m ");
    assert!(!a.refresh_suggestions());
    let old = std::mem::replace(&mut a.prefs.reasons, vec!["Repeated links".into()]);
    set(input, "/ban Nova rep");
    SendMessageW(input, 0xb1, 13, 13);
    assert!(a.key_with_modifiers(9, false, false));
    assert_eq!(read(input), "/ban Nova Repeated links ");
    assert!(!a.suggestions.visible());
    a.prefs.reasons = old;
    let original = std::mem::replace(
        &mut a.prefs.durations,
        vec!["30s".into(), "2h".into(), "1d".into()],
    );
    set(input, "/timeout Nova ");
    SendMessageW(input, 0xb1, 14, 14);
    assert!(a.refresh_suggestions());
    assert!(a.suggestion_key(40));
    assert!(a.suggestion_key(9));
    assert_eq!(read(input), "/timeout Nova 2h ");
    assert!(a.suggestion_key(9));
    assert_eq!(read(input), "/timeout Nova 2h Spam ");
    a.prefs.durations.clear();
    set(input, "/timeout Nova ");
    SendMessageW(input, 0xb1, 14, 14);
    a.refresh_suggestions();
    assert!(!a.suggestions.visible());
    a.prefs.durations = original;
    a.rooms[0].lines = old_lines;
    a.rooms[0].held = old_held;
    set(input, "/ba @Luna spam");
    SendMessageW(input, 0xb1, 3, 3);
    assert!(a.key_with_modifiers(9, false, false));
    assert_eq!(read(input), "/ban @Luna spam");
    a.send(false);
    assert_eq!(read(input), "/ban @Luna spam");
    set(input, "/timeout @Luna 0");
    a.send(false);
    assert_eq!(read(input), "/timeout @Luna 0");
    set(input, "/m");
    SendMessageW(input, 0xb1, 2, 2);
    assert!(a.refresh_suggestions());
    assert!(a.suggestion_click(40, 640 - COMPOSER_HEIGHT - 24, 640, 640));
    assert_eq!(read(input), "/me ");
    set(input, "unmatched");
    a.refresh_suggestions();
}
