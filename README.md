# Rusterino

**[Download Rusterino.exe for Windows x64](https://github.com/FahadArfin/Rusterino/releases/latest/download/Rusterino.exe)** · [ZIP and checksums](https://github.com/FahadArfin/Rusterino/releases/latest)

A Windows x64 chat prototype built in Rust 1.101.0. The window uses Win32 and GDI directly. There is no embedded browser, video player or background service.

## Start

Save Rusterino.exe in a writable folder and open it. The binary is unsigned. Choose Twitch or Kick, type a channel name and press Enter. For YouTube choose YouTube and paste a live watch URL after configuring the API. Join more channels for separate tabs. Close a tab with ×.

- Ctrl+T or Ctrl+L focuses the channel box. Ctrl+Tab switches tabs. Ctrl+W closes a tab.
- Ctrl+wheel or Ctrl+plus/minus adjusts chat text and emotes. Ctrl+0 or clicking the percentage resets zoom.
- Scroll or use Page Up to pause. End returns to live chat. Enter in the lower field sends a signed-in message.
- Ordinary launches remember channels, selected tab and zoom under %LOCALAPPDATA%\Rusterino\tabs.txt. To try temporary channels, run `rusterino.exe twitch:xqc kick:xqc`. Messages and drafts are kept in memory only.
- New messages slide upward over 185 ms. Scrolling back pauses the motion.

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

Successful pushes to main publish a Windows release. Starting with 0.2, the app checks GitHub Releases on startup and every four hours. Use **Accounts → Check for updates** to check immediately. Click **Update** beside the zoom controls to install and restart. Clear drafts first. The app verifies the executable against the SHA-256 digest returned by GitHub over HTTPS and runs its startup test before replacing the current file. This trusts the repository and GitHub. It is not a publisher signature. The previous executable remains next to it with the suffix .previous.

Users of 0.1 need to download once and sign in again. Their saved tabs and zoom carry forward. Run one copy per profile when updating.

## Accounts

Choose **Accounts → API settings** to create and edit %LOCALAPPDATA%\Rusterino\providers.json. Fill in only the provider you need. These are your own developer application credentials. Do not enter account passwords. Keep this plaintext local file private. Environment variables with the same names override it. Save, then use Accounts to sign in or reconnect. Access and refresh tokens are stored separately using Windows DPAPI for this user on this PC. The app attempts to renew expiring sessions. Revoked grants, provider policies, or a changed client ID may require signing in again. Sign out removes the saved login. Revoke grants on the provider website if needed.

| Service | Setup |
| --- | --- |
| Twitch | Guest viewing works immediately. Register a **public** client in the [Twitch console](https://dev.twitch.tv/console/apps). Use http://localhost if registration requires a redirect. Set TWITCH_CLIENT_ID. Select Sign in to Twitch and approve the [device flow](https://dev.twitch.tv/docs/authentication/getting-tokens-oauth/) for chat:read and chat:edit in your browser. There is no Twitch client secret. |
| Kick | Guest viewing uses an unofficial recent-message endpoint, polled every three seconds. Fast chats may skip messages. For sending, register your own [Kick app](https://kick.com/settings/developer) with redirect http://127.0.0.1:43897/callback. Set KICK_CLIENT_ID and KICK_CLIENT_SECRET. [OAuth with PKCE](https://github.com/KickEngineering/KickDevDocs/blob/main/getting-started/generating-tokens-oauth2-flow.md) requests chat:write. Never distribute the app secret. |
| YouTube | Enable YouTube Data API v3 in [Google Cloud](https://console.cloud.google.com/apis/credentials). Set YOUTUBE_API_KEY for public viewing or use a Desktop OAuth client with YOUTUBE_CLIENT_ID and YOUTUBE_CLIENT_SECRET. Add your account as a test user if required. Login requests youtube.force-ssl for chat posting. The [loopback callback](https://developers.google.com/identity/protocols/oauth2/native-app) uses a random local port. [Chat polling](https://developers.google.com/youtube/data/reference/rest/v3/liveChatMessages/list) consumes quota and respects the server interval. |

Signing in or reconnecting restarts the relevant feeds and clears their in-memory history. Twitch shows outgoing local echoes without server delivery confirmation. This prototype has been exercised with guest Twitch and Kick. OAuth, sending and the YouTube API still need account-backed validation.

## Design and limits

[Chatterino's service list](https://wiki.chatterino.com/Third_party_services/) informed the provider choices. [Twitch IRC](https://dev.twitch.tv/docs/chat/irc/) over TLS supplies native emote ranges, names, and colors. Twitch channels also load global and channel 7TV, BetterTTV and FrankerFaceZ catalogs. Images are fetched on demand. Kick native emote markers are supported. Small GIF and animated WebP emotes play with a 4 MB shared budget for extra frames. Oversized emotes and exhausted budgets fall back to still images or shorter loops. No zero-width stacking, badge parity, moderation tools, video or side-by-side splits yet. Guest services can change without notice.

The app limits history to 350 messages per tab, eight tabs, 192 cached images and bounded worker queues. Working set varies with resolution, channel activity and emotes. A sub-50 MB target is a measurement goal, not a hard cap.

## Build

On Windows with Visual Studio C++ Build Tools and rustup, run `cargo test --locked` then `cargo build --locked --release`. Run `target\release\rusterino.exe --self-test` for a short native window smoke test. The optional `cargo test --release live -- --ignored --nocapture` requires active public chats and internet access. The GitHub-hosted Windows runner builds, tests, launches and packages every push.
