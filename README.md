# Rusterino

**[Download Rusterino.exe for Windows x64](https://github.com/FahadArfin/Rusterino/releases/latest/download/Rusterino.exe)** · [ZIP and checksums](https://github.com/FahadArfin/Rusterino/releases/latest)

A Windows x64 chat prototype built in Rust 1.101.0. The window uses Win32 and GDI directly. There is no embedded browser, video player or background service.

## Start

Save `Rusterino.exe` in a writable folder and open it. The binary is unsigned. Click **+** or press **Ctrl+T** to add a channel. Choose Twitch or Kick, type a channel name and press **Enter**. For YouTube, [configure the API](#accounts) first, then paste a live watch URL.

- **Ctrl+Tab** switches channels. **Ctrl+W** closes the active tab. You can also middle-click a tab to close it or right-click for tab actions.
- **Ctrl+wheel** or **Ctrl+plus/minus** adjusts text and emote size. **Ctrl+0** resets zoom.
- Scroll up or press **Page Up** to pause while new messages keep arriving. Click **More messages below** or press **End** to glide back to live chat. Scroll up again to stop the glide. While paused, each source keeps up to 350 previous messages and the latest 350 incoming messages.
- Open **Sign in** in the title bar to connect an account. Press **Enter** in the message field to send.
- Mentions appear in blue. Messages tagging your signed-in handle and Twitch replies to you stay highlighted in blue. Hover over a message to reveal its reply arrow. Click the arrow to select a message and press **Enter** to reply. Moving the pointer away hides the arrow and keeps your reply active. Click the arrow again or press **Esc** to cancel without clearing your draft.
- In combined chat, replying switches the composer to the original platform and restores that platform’s draft. Twitch and Kick use the original message ID when available. YouTube and messages without a supported ID use a plain @mention of the sender. YouTube display names may differ from handles.
- Hover over the selected tab to see compact counts for the selected platform. The red eye shows viewers when available. The people icon counts distinct accounts seen chatting in the last five minutes, starting when you connect. A red dot means at least one linked stream reported a live viewer count. Counts refresh about once a minute and can be unavailable. Click the signal icon for channel status.
- Opening matching Twitch and Kick handles groups them in one tab. Right-click the tab to switch platforms or link another channel, including a YouTube live URL. Check that matching handles belong to the same streamer. You can close a single source from the menu.
- Sign in to all three platforms to use **Combine chats**. Each message has a platform icon. Enter sends only to the platform shown on the tab. Choose **Show** for another platform and combine again to change the destination. Drafts stay separate.

Ordinary launches remember channels, the selected tab and zoom in `%LOCALAPPDATA%\Rusterino\tabs.txt`. To try temporary channels, run `rusterino.exe twitch:xqc kick:xqc`. Messages and drafts stay in memory only.

## Browse and insert emotes

Click the **smiley** in the message field. The picker opens above your draft while chat continues. Switching channels changes the available emotes. Twitch and Kick load separate catalogs. YouTube chat uses the text supplied by the API and has no custom emote catalog yet.

| To | Action |
| --- | --- |
| Find an emote | Search for any part of its name in **All**. In a Twitch channel, select **Twitch**, **7TV**, **BTTV** or **FFZ** to narrow the results. |
| Preview | Hover over an emote to see its image, name and provider. Supported animations play within the memory budget. |
| Insert | Click an emote to place its code at the cursor or replace selected text. **Shift+click** keeps the picker open for more. **Esc** closes it. |
| Save a favorite | Right-click the emote or click the star in the preview. Repeat to remove it. |
| Complete a name | Type a prefix such as `kap` or `:kap` in your draft. **Tab** cycles through matching codes and **Shift+Tab** cycles backward. |

Selecting or completing an emote never sends the message. Review your draft and press **Enter** when ready. Some channel emotes require a subscription or other permissions even when their artwork is visible. Kick messages send emote names as text. We haven't verified how the official client displays those names after posting.

**Favorites** and **Recently used** show only emotes available in the current channel. Rusterino stores identifiers for up to 128 favorites and 64 recent emotes in `%LOCALAPPDATA%\Rusterino\emote-library.json`. The recent row shows up to seven matches.

## Live Tab suggestions

When one emote or short message dominates the current chat, the empty composer shows it in gray. Press **Tab** to put it in your draft, then **Enter** to send. **Esc** hides the current suggestion. You can ignore it and type normally. Suggestions never overwrite a draft or enter the copy history.

The app counts each account's latest live message over six seconds. A suggestion needs five accounts, at least 40% of recent participants and a lead of two accounts. Repetitions of a known emote count as one emote. Initial history, local echoes and system notices are excluded. The hint disappears when fewer than two supporters remain in the last 2.5 seconds on Twitch, 3.5 seconds on Kick or 5.5 seconds on YouTube. The longer intervals allow for polling.

## Copy and reuse messages

- Click a message to select its text without the username. Double-click to copy immediately.
- Drag to select whole words across lines or messages, then press Ctrl+C. Emotes copy as their text codes. Press Esc to clear the highlight.
- Right-click for **Copy message**, **Copy with username**, or **Insert into draft**. Ctrl+V pastes into the composer when chat has focus.
- After selecting a message or while typing in the composer, press ↑ for older selections and ↓ for newer ones. Moving past the newest restores your draft. If you edit a recalled message, that edit becomes your new draft the next time you browse. Nothing is sent automatically.
- The app remembers 50 distinct selections across tabs in memory until you exit. Line breaks become spaces for recall. Selections beyond the 900-unit Windows edit limit can still be copied. Sending has a separate 450-byte limit.

## Updates

Successful pushes to main publish a Windows release. Starting with 0.2, the app checks GitHub Releases on startup and every four hours. Open the account menu and select **Check for updates** to check immediately. Clear drafts first, then click **Update** in the title bar to install and restart. The app verifies the executable against the SHA-256 digest returned by GitHub over HTTPS and runs its startup test before replacing the current file. This trusts the repository and GitHub. The binary has no publisher signature. The previous executable remains next to it with the suffix `.previous`.

Users of 0.1 need to download once and sign in again. Their saved tabs and zoom carry forward. Run one copy per profile when updating.

## Accounts

Open **Sign in** or **Accounts** in the title bar and choose **API settings** to edit `%LOCALAPPDATA%\Rusterino\providers.json`. Fill in only the provider you need. These are your own developer application credentials. Do not enter account passwords. Keep this plaintext local file private. Environment variables with the same names override it. Save, then use the same menu to sign in or reconnect.

Rusterino stores access and refresh tokens separately using Windows DPAPI for this user on this PC. The app attempts to renew expiring sessions. Revoked grants, provider policies, or a changed client ID may require signing in again. Signing out removes the saved login. Revoke grants on the provider website if needed.

| Service | Setup |
| --- | --- |
| Twitch | Guest viewing works immediately. Register a **public** client in the [Twitch console](https://dev.twitch.tv/console/apps). Use http://localhost if registration requires a redirect. Set TWITCH_CLIENT_ID. Select Sign in to Twitch and approve the [device flow](https://dev.twitch.tv/docs/authentication/getting-tokens-oauth/) for chat:read and chat:edit in your browser. There is no Twitch client secret. |
| Kick | Guest viewing uses an unofficial recent-message endpoint, polled every three seconds. Fast chats may skip messages. For sending, register your own [Kick app](https://kick.com/settings/developer) with redirect http://127.0.0.1:43897/callback. Set KICK_CLIENT_ID and KICK_CLIENT_SECRET. [OAuth with PKCE](https://github.com/KickEngineering/KickDevDocs/blob/main/getting-started/generating-tokens-oauth2-flow.md) requests chat:write and user:read. Existing Kick users can sign out and back in to enable personal highlights. Never distribute the app secret. |
| YouTube | Enable YouTube Data API v3 in [Google Cloud](https://console.cloud.google.com/apis/credentials). Set YOUTUBE_API_KEY for public viewing or use a Desktop OAuth client with YOUTUBE_CLIENT_ID and YOUTUBE_CLIENT_SECRET. Add your account as a test user if required. Login requests youtube.force-ssl for chat posting. The [loopback callback](https://developers.google.com/identity/protocols/oauth2/native-app) uses a random local port. [Chat polling](https://developers.google.com/youtube/data/reference/rest/v3/liveChatMessages/list) consumes quota and respects the server interval. |

Signing in or reconnecting restarts the relevant feeds and can clear chat history. Twitch shows outgoing local echoes without server delivery confirmation. This prototype has been exercised with guest Twitch and Kick. OAuth, sending and the YouTube API still need account-backed validation.

## Design and limits

[Twitch IRC](https://dev.twitch.tv/docs/chat/irc/) over TLS supplies native emote ranges, names and colors. Signed-in Twitch requests use Helix. Guest lookups use the public channel name with DecAPI for viewer counts and the public channel ID with `emotes.adamcy.pl` for native channel emotes. The app can also fall back to the public emote directory when Helix is unavailable. These third-party lookups receive no Twitch login token. Twitch channels also load global and channel catalogs from 7TV and BetterTTV, including FrankerFaceZ via BetterTTV. [Chatterino's service list](https://wiki.chatterino.com/Third_party_services/) informed these choices. Guest services can change without notice.

The picker fetches images on demand for visible emotes. Small GIF and animated WebP emotes share a 4 MB budget for extra frames. Oversized emotes and exhausted budgets fall back to still images or shorter loops. No zero-width stacking, badge parity, moderation tools, video or side-by-side splits yet.

The app limits history to 350 messages per source, eight sources, 192 cached images and bounded worker queues. Combined chat shows the latest 350 messages. The working set varies with resolution, channel activity and emotes and can exceed the 50 MB target.

## Build

On Windows with Visual Studio C++ Build Tools and rustup, run `cargo test --locked` then `cargo build --locked --release`. Run `target\release\rusterino.exe --self-test` for a short native window smoke test. The optional `cargo test --release live -- --ignored --nocapture` requires active public chats and internet access. The GitHub-hosted Windows runner builds, tests, launches and packages every push.
