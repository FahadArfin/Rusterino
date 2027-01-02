<div align="center">

<img src="https://raw.githubusercontent.com/FahadArfin/Rusterino/main/site/logo.svg" width="64" alt="">

# Rusterino

**Twitch, Kick and YouTube live chat in one native Windows app.**

[![Windows desktop](https://github.com/FahadArfin/Rusterino/actions/workflows/windows.yml/badge.svg)](https://github.com/FahadArfin/Rusterino/actions/workflows/windows.yml)
[![Release](https://img.shields.io/github/v/release/FahadArfin/Rusterino?color=fc712c&label=Windows%20x64)](https://github.com/FahadArfin/Rusterino/releases/latest)
[![License](https://img.shields.io/badge/license-MIT-444444)](LICENSE)

**[Download for Windows ↓](https://github.com/FahadArfin/Rusterino/releases/latest/download/Rusterino.exe)** &nbsp; · &nbsp; [Visit the website](https://fahadarfin.github.io/Rusterino/) &nbsp; · &nbsp; [ZIP and checksums](https://github.com/FahadArfin/Rusterino/releases/latest)

[Get started](#start) &nbsp; / &nbsp; [Memory tests](#memory-tests) &nbsp; / &nbsp; [Shortcuts](#message-field-shortcuts) &nbsp; / &nbsp; [Accounts](#accounts) &nbsp; / &nbsp; [Build](#build)

<a href="https://raw.githubusercontent.com/FahadArfin/Rusterino/main/site/chat.png"><img width="48%" src="https://raw.githubusercontent.com/FahadArfin/Rusterino/main/site/chat.png" alt="Rusterino showing a highlighted mention and a reply button"></a>
<a href="https://raw.githubusercontent.com/FahadArfin/Rusterino/main/site/picker.png"><img width="48%" src="https://raw.githubusercontent.com/FahadArfin/Rusterino/main/site/picker.png" alt="The 7TV tab in Rusterino's emote picker"></a>

<sub>Rusterino on Windows with sample chat and real emote previews. Click either screenshot to enlarge.</sub>

</div>

## What you can do

- **Follow several streams.** Switch tabs or link the same streamer across services. Combine chats when signed in to all three platforms.
- **Catch a message before it scrolls away.** Adaptive pauses group busy chat into short batches. [Scroll up to read](https://raw.githubusercontent.com/FahadArfin/Rusterino/main/site/pause.png) and click the banner to catch up.
- **Reply without losing your place.** Mentions of your account light up in blue. Click a message for Reply and Copy, or use **Ctrl+↑ / ↓** to choose a message.
- **Find the emote everyone is using.** Search Twitch, 7TV, BTTV and FFZ in Twitch rooms. The gray trending suggestion stays available for two seconds after its last match by default, then fades out. Choose 1, 2, 3, 5 or 10 seconds under **Settings → Messages → Autocomplete hold**. Press **Tab** to insert an emote followed by a space. Keep typing or press **Enter** to send.

## Watch a Kick VOD with Twitch chat

Press **Ctrl+T** or click **+**, paste the public Twitch VOD link from the same broadcast, then press **Enter**. The first time, approve the optional 38 MiB [TwitchDownloaderCLI 1.56.7](https://github.com/lay295/TwitchDownloader/releases/tag/1.56.7) download from GitHub. Rusterino checks the package and executable hashes and runs the helper to fetch chat only. Close the replay tab to cancel. You can also paste another link into the replay time field.

Use only chats you have permission to download. This third-party integration depends on Twitch replay availability and can stop working if Twitch changes its service. Restricted, missing or expired chat may be unavailable. **Ctrl+O** opens a local TwitchDownloader JSON export or timestamped UTF-8 text like the [sample replay](replay-sample.txt).

Pause the video, enter the matching chat time in the bottom bar (for example `1:23:45`), and press **Enter** as you resume the video. Chat runs at 1×. Use **−5s** or **+5s** to adjust for different stream start times. If you pause or skip in Kick, pause the replay or enter a new time in Rusterino. The second clock value is the last message time.

**Resume later.** Paste the same Twitch link again to open the saved chat paused at your last position. Select **Resume** when the video is ready. Rusterino saves a compressed copy for 30 days from download. Reopening or moving the playhead does not extend that period. Cleanup runs at startup and hourly while the app is running. Local file imports stay separate.

Replay is read-only and never sends chat. It runs without a browser extension. The pasted link identifies the broadcast. You control the replay time manually. Only one replay is open at a time. Opening a new export replaces it. The importer supports up to one million messages and 512 MiB of indexed message data.

## Memory tests

Rusterino uses Rust 1.101.0 and native Windows controls. It runs without an embedded browser or video player.

### Three live Twitch chats in existing sessions

**Chatterino used 534.8 MiB more private RAM** (about 561 MB) in this three-minute sample. Its median was 26.8 times Rusterino’s.

| Signed-in client | Live tabs | Median private working set | Peak private working set |
| --- | ---: | ---: | ---: |
| Rusterino 0.2.20 | 3 | **20.7 MiB** | 22.0 MiB |
| Chatterino 2.5.6 | 3 | **555.5 MiB** | 582.1 MiB |

Both apps had the same three live channels. Chatterino had three additional offline tabs. The selected channels, settings and session ages differed. We measured private resident memory for each main process. The earlier tests below include shared memory.

[Three-minute results and method](https://github.com/FahadArfin/Rusterino/blob/main/BENCHMARKS.md#three-live-chats) · [Raw samples](https://fahadarfin.github.io/Rusterino/benchmarks/live-sessions.csv)

### Fresh guest profiles

| Twitch tabs | Rusterino | Chatterino | Lower median working set with Rusterino |
| ---: | ---: | ---: | ---: |
| 1 | **36.1 MiB** | 126.7 MiB | 72% |
| 3 | **38.3 MiB** | 153.7 MiB | 75% |

Median main-process working set on Windows 11. We ran Rusterino **v0.2.22** and Chatterino **v2.5.6** together as guests for two minutes per scenario, sampling the last 90 seconds. These short tests exclude helper processes and don't predict long sessions. The apps have different features and history limits.

[Guest results and limitations](https://github.com/FahadArfin/Rusterino/blob/main/BENCHMARKS.md) · [Raw measurements](https://raw.githubusercontent.com/FahadArfin/Rusterino/main/site/benchmarks/memory.csv) · [Run the test](https://raw.githubusercontent.com/FahadArfin/Rusterino/main/site/benchmarks/measure.ps1)

### Four Twitch tabs, signed in and guest

| Profile | Rusterino | Chatterino |
| --- | ---: | ---: |
| Signed in | **41.2 MiB** | 327.6 MiB |
| Guest | **41.5 MiB** | 161.9 MiB |

Each number is the median of 180 simultaneous, once-per-second samples per app. The signed-in Chatterino session had been running about three minutes longer. Profile settings and caches also differed, so this test cannot isolate the cost of signing in.

[Four-tab method and peak samples](https://github.com/FahadArfin/Rusterino/blob/main/BENCHMARKS.md#four-tab-comparison) · [Four-tab CSV](https://raw.githubusercontent.com/FahadArfin/Rusterino/main/site/benchmarks/four-tabs.csv)

## Start

Save `Rusterino.exe` in a writable folder and open it. Check the [release notes](https://github.com/FahadArfin/Rusterino/releases/latest) for Windows publisher signature status. Click **+** or press **Ctrl+T** to add a channel. Choose Twitch or Kick, type a channel name and press **Enter**. For YouTube, [configure the API](#accounts) first, then paste a live watch URL.

- Hover over **•••** beside the window close button to reveal minimize and maximize. Drag the empty title bar to move the window.
- **Ctrl+Tab** switches channels. **Ctrl+W** closes the active tab. You can also middle-click a tab to close it or right-click for tab actions. **Ctrl+Shift+T** reopens the last closed tab with its drafts. Press again to restore up to eight tabs from this session, newest first.
- **Ctrl+wheel** or **Ctrl+plus/minus** adjusts text size. **Ctrl+0** resets zoom. Under **Settings → Appearance → Emote size**, **Auto** scales chat emotes with text between 40 and 72 px by default. Pick a fixed height from 20 to 80 px to size emotes independently.
- **Settings → Appearance → Badge size** lets you choose a fixed badge size from 12 to 48 px. **Auto** follows the text size between 22 and 36 px.
- Scroll up or press **Page Up** to pause while new messages keep arriving. Click **More messages below** or press **End** to glide back to live chat. Scroll up again to stop the glide. By default, each paused source keeps up to 350 previous messages and the latest 350 incoming messages.
- Open **Settings → Accounts** from the title bar gear to connect an account. Press **Enter** in the message field to send.
- Mentions appear in blue. Messages tagging your signed-in handle and Twitch replies to you stay highlighted in blue. Click a message to reveal Reply and Copy. Click the arrow, type your reply and press **Enter** to send. Press **Esc** to cancel without clearing your draft.
- Twitch replies show a **Replying to** line with the original author and a short excerpt. Click it to pause at the highlighted original if it is still in viewable history. Click **More messages below** to resume. Ordinary @mentions stay inline.
- Click **Thread** beside a Twitch reply or right-click the original message and choose **View thread**. The original and its direct and nested replies appear in chronological order, with new replies added as they arrive. Scroll to read, then press **Esc** or click the thread header to return. Only messages still in the visible chat buffer are available.
- In combined chat, replying switches the composer to the original platform and restores that platform’s draft. Twitch and Kick use the original message ID when available. YouTube and messages without a supported ID use a plain @mention of the sender. YouTube display names may differ from handles.
- Hover over the selected tab to see compact counts for the selected platform. The red eye shows viewers when available. The people icon counts distinct accounts seen chatting in the last five minutes, starting when you connect. A red dot means at least one linked stream reported a live viewer count. Counts refresh about once a minute and can be unavailable.
- Opening matching Twitch and Kick handles groups them in one tab. Right-click the tab to switch platforms or link another channel, including a YouTube live URL. Check that matching handles belong to the same streamer. You can close a single source from the menu.
- Sign in to all three platforms to use **Combine chats**. Each message has a platform icon. Enter sends only to the platform shown on the tab. Choose **Show** for another platform and combine again to change the destination. Drafts stay separate.

Ordinary launches remember channels, the selected tab and zoom in `%LOCALAPPDATA%\Rusterino\tabs.txt`. To try temporary channels, run `rusterino.exe twitch:xqc kick:xqc`. Messages and drafts stay in memory only.

## Twitch moderation

Timeouts leave earlier messages dimmed in chat and show the username and duration. New messages appear normally. Bans, direct deletions and chat clears still remove the affected messages from live and paused history.

## Twitch badges

Hover over an emote in chat to see the exact code the sender used. Hover over a badge beside a username to see its name. **Settings → Appearance → User badges** shows or hides them. Badge images load as messages become visible and share the bounded emote cache.

- Signed-in Twitch chat uses Twitch’s global and channel catalogs, including custom subscriber and Bits tiers. Guest chat uses a smaller public catalog.
- FrankerFaceZ moderator and VIP artwork takes precedence when a channel supplies it.
- 7TV community badges appear when the channel’s live event feed announces them. A viewer’s badge may be missing until their presence updates. Rusterino doesn’t look up each chatter individually.

## Viewer profiles

Click a sender’s **name** to open their profile. Click the **message text** for the usual Reply and Copy controls. The card shows recent messages from that account on the selected platform in this channel, newest first. Scroll with the wheel or arrow keys. Press **Esc** or click outside to close it.

Use the copy icons beside the name and ID, or choose **Reply** to respond in chat. **View profile** opens the provider’s page. Availability depends on the message. When signed in, Twitch can supply a profile picture, creation date and follower count. Subscription months come from chat badges when supplied. Kick and YouTube details vary.

History is limited to messages still in this channel’s memory buffers. Deleted and expired messages disappear. Rusterino does not fetch a viewer’s entire chat history or save a separate transcript.

## Settings

Click the title bar gear or press **Ctrl+,**. Use **Ctrl+F** to search across all categories, **Ctrl+Tab** to switch categories and **Tab** to move between rows. Adjust a value with **← / →** or activate a control with **Enter**. **Esc** clears a search, then closes Settings. Incoming messages continue to arrive while you browse.

- **Appearance** previews chat backgrounds, fonts, text size, spacing and badges.
- **Messages** controls mention highlighting, emote images, trending suggestions and chat pausing.
- **Buffers** adjusts wheel speed and history. Pick 100, 200, 350, 500 or 1,000 messages per buffer. Lowering the limit discards older messages immediately. A manual pause can hold an additional buffer per source.
- **Accounts** manages sign-in and API configuration. **Application** provides reconnect and update checks. Hover directly over **×** or click **…** to reveal minimize and maximize.

Settings save locally in `%LOCALAPPDATA%\Rusterino`. Appearance and chat preferences use `preferences.json`. Zoom stays with your saved tabs and pausing uses `pausing.json`.

## Message field shortcuts

- **Ctrl+A** selects all in the focused message, search or channel field. **Ctrl+C / X / V** copy, cut and paste. **Ctrl+Z** uses native undo.
- **Ctrl+Left / Right** move by word. Hold **Shift** to select with arrows or **Home / End**. **Ctrl+Backspace / Delete** remove the previous or next word, or the selection. **End** prioritizes a nonempty draft over resuming chat.
- **Enter** or **Shift+Enter** sends. **Ctrl+Enter** sends and keeps the text. **Up / Down** recall sent or selected messages and return to your draft.
- **Ctrl+Up / Down** step through reply targets on the current sending platform. **Esc** cancels a reply.
- **Ctrl+E** opens or closes the emote picker. **Tab / Shift+Tab** cycle emote completions.

## Browse and insert emotes

Click the **smiley** in the message field. The picker opens above your draft while chat continues. Switching channels changes the available emotes. Twitch and Kick load separate catalogs. YouTube chat uses the text supplied by the API and has no custom emote catalog yet.

| To | Action |
| --- | --- |
| Complete an emoji in chat | To search emoji you’ve picked or pasted, type a colon and at least two letters, such as `:cry`. Use ↑ or ↓ to choose, then **Tab** or click to insert. **Esc** dismisses suggestions. |
| Find an emoji | Select **Emoji** on any platform. Browse categories or search by name, shortcode (such as `:sob:`) or pasted emoji. Click or press **Enter** to insert it. **Shift+click** keeps the picker open. |
| Find an emote | Search for any part of its name in **All**. In a Twitch channel, select **Twitch**, **7TV**, **BTTV** or **FFZ** to narrow the results. |
| Preview | Hover over an emote to see its image, name and provider. Supported animations play within the memory budget. |
| Insert | Click an emote to place its code at the cursor or replace selected text. **Shift+click** keeps the picker open for more. **Esc** closes it. |
| Save a favorite | Right-click the emote or click the star in the preview. Repeat to remove it. |
| Find a Twitch command | Type **/** at the start of a draft. Read the descriptions, then press **Tab** or click to insert the selected command. **Esc** closes the list. |
| Mention someone | Type `@` for recent chatters in the channel you’re sending to. Filter by handle or display name, then use ↑ / ↓ and **Tab**, or click to insert. **Esc** dismisses the list. |
| Complete an emote | For emotes you’ve picked or pasted, type a prefix of at least three characters such as `pepe` to preview matching channel and global emotes. Use ↑ or ↓ to choose, **Tab** or click to insert, and **Esc** to dismiss. **Tab** and **Shift+Tab** cycle through matching prefixes after insertion. |

Double-click anywhere in the message field to select the entire draft. Type an exact emote name and press **Space**, or accept a suggestion with **Tab**, to see the image or animation in your draft. First-time names work too. Press **Backspace** after an emote or emoji to remove it and its trailing space in one step. **Ctrl+Z** restores it. Use **←** or **→** to skip a whole emote or emoji and one trailing space. Click inside an emote to edit its code. Hold **Shift** while pressing **←** or **→** to select whole emotes and emoji. Reverse direction to shrink the selection. **Ctrl+Arrow** keeps its standard word navigation. Suggestions remember the last 64 distinct picks and pastes locally, starting with this version. Use the picker to search the full catalog. Selecting or completing an emote never sends the message. Review your draft and press **Enter** when ready. Some channel emotes require a subscription or other permissions even when their artwork is visible. Kick messages send emote names as text. We haven't verified how the official client displays those names after posting.

**Favorites** and **Recently used** show only emotes available in the current channel. Rusterino stores identifiers for up to 128 favorites and 64 recent emotes in `%LOCALAPPDATA%\Rusterino\emote-library.json`. The recent row shows up to seven matches.

## Adaptive chat pausing

Open **Settings → Messages → Adaptive pause**. The setting applies to all tabs and is saved in `%LOCALAPPDATA%\Rusterino\pausing.json`. **Balanced** is the default. Choose **Off** for normal continuous scrolling.

| Live messages in the last second | Light | Balanced | Relaxed |
| --- | ---: | ---: | ---: |
| 1–5 | Continuous | Continuous | Continuous |
| 6–15 | 100 ms | 180 ms | 250 ms |
| 16–39 | 400 ms | 800 ms | 1.2 s |
| 40–79 | 650 ms | 1.2 s | 1.8 s |
| 80+ | 1 s | 2 s | 2.5 s |

Five matching messages within a second can trigger a longer break. Incoming messages continue to arrive, then scroll into view together. Combined tabs count all displayed sources. Polling services may deliver several messages at once.

**Pause on hover** is independent and off by default. Rest the pointer over a message for a quarter second to hold incoming chat until you move away. Scroll up to take manual control. **End** returns to live chat.

## Twitch slash commands

Type **/** to browse commands. **Tab** fills in the command. For **/ban** and **/timeout**, the recent chatter list opens automatically. Start typing a name with or without **@**, then press **Tab** to insert it. For **/timeout**, choose **10s**, **1m**, **5m** or **10m**, or type a custom duration. Press **Enter** to review the moderation action.

| Example | What it does |
| --- | --- |
| /me waves | Sends an action message |
| /timeout @name 30s spam | Times someone out for 30 seconds. Omitting the duration defaults to 600 seconds. |
| /ban @name spam | Bans someone indefinitely. The reason is optional. |
| /unban @name | Removes a ban or timeout |

Customize **Settings → Messages → Timeout durations → Edit** by entering one duration per line in your preferred order, then click **Save**. Use seconds, minutes, hours or days (e.g. **30s**, **15m**, **2h**, **1d**). Values range from 1 second to 14 days. Plain numbers mean seconds. Equivalent entries keep the first format. Clear the list to hide the dropdown, or choose **Restore defaults** and save.\n\nAfter the ban username or timeout duration, choose a reason with **Tab** or click, type your own, or press **Esc** to skip. **Enter** opens the confirmation. To customize both commands, go to **Settings → Messages → Moderation reasons → Edit**. Put one reason per line in your preferred order and click **Save**. Clear the list to disable suggestions or use **Restore defaults** to start over.

For moderation, select **Settings → Accounts → Twitch moderation → Authorize**. This optional Twitch sign-in requests the additional **moderator:manage:banned_users** permission and replaces the active Twitch login on success. You must be a moderator or broadcaster in the destination channel. Check the account, user and channel in the confirmation before approving. Moderation commands go directly to Twitch’s moderation API and never appear as ordinary chat messages.

## Live Tab suggestions

When one emote or short message dominates the current chat, the empty composer shows it in gray. Press **Tab** to put it in your draft, then **Enter** to send. **Esc** hides the current suggestion. You can ignore it and type normally. Suggestions never overwrite a draft or enter the copy history.

The app counts the latest live message from each of the last 24 distinct accounts within six seconds. A known emote needs four accounts and at least 20% support. Short text needs five accounts and 30%. Both need a lead of two accounts. A message containing just one distinct known emote votes for that emote even with extra words. The suggestion omits those words. Initial history, local echoes and system notices are excluded. The hint disappears when fewer than two supporters remain in the last 2.5 seconds on Twitch, 3.5 seconds on Kick or 5.5 seconds on YouTube. The longer intervals allow for polling.

## Copy and reuse messages

- Click a message to select its text without the username. Double-click to copy immediately.
- Drag to select whole words across lines or messages, then press Ctrl+C. Emotes copy as their text codes. Press Esc to clear the highlight.
- Right-click a message and choose **Reduce spam from @name** to hide repeated copies from that account in this channel. A 30-second gap ends a live burst. **Show repeats** restores copies still in the buffer. The choice lasts until you close the channel or exit.
- Right-click for **Copy message**, **Copy with username**, or **Insert into draft**. Ctrl+V pastes into the composer when chat has focus.
- After selecting a message or while typing in the composer, press ↑ for older selections and ↓ for newer ones. Moving past the newest restores your draft. If you edit a recalled message, that edit becomes your new draft the next time you browse. Nothing is sent automatically.
- The app remembers 50 distinct selections across tabs in memory until you exit. Line breaks become spaces for recall. Selections beyond the 900-unit Windows edit limit can still be copied. Sending has a separate 450-byte limit.

## Updates

Successful pushes to main publish a Windows release. By default, Rusterino checks GitHub Releases at startup and every 15 minutes. Under **Settings → Application → Update checks**, choose 5, 15 or 30 minutes, 1, 4 or 24 hours, **Startup only**, or **Manual only**. A new interval starts when you select it. **Check now** works in every mode. The status shows the installed version and whether it is up to date. When a newer build is available, click **Update** beside its version to download, verify and restart. Below the button, Rusterino shows the last check and the next automatic check in local time. Failed checks are marked. Hover over the **green ↑** beside the settings gear to see changes since your installed version, newest first. Use the mouse wheel over the arrow or preview to read longer lists. Click the arrow to install and restart. Starting with v0.2.74, the updater restores unsent text to its original platform and channel using an encrypted temporary file. Check reply targets again after restarting. Older builds require clearing drafts first. The app verifies the executable against the SHA-256 digest returned by GitHub over HTTPS and runs its startup test before replacing the current file. This trusts the repository and GitHub. The updater does not independently verify publisher identity. The previous executable remains next to it with the suffix `.previous`.

Users of 0.1 need to download once and sign in again. Their saved tabs and zoom carry forward. Run one copy per profile when updating.

## Accounts

Open **Settings → Accounts** and choose a provider. When that service is configured, Rusterino opens its official consent page in your default browser. Approve access and return to Rusterino. A regular browser login alone does not link your account.

If the app says a client ID is missing, that service has not been configured for this release. To use your own developer registration, choose **API settings** and save the corresponding values in `%LOCALAPPDATA%\Rusterino\providers.json`. Environment variables override local settings, which override bundled public IDs. Do not enter account passwords. Keep this plaintext file private.


Rusterino stores access and refresh tokens separately using Windows DPAPI for this user on this PC. The app attempts to renew expiring sessions. Revoked grants, provider policies, or a changed client ID may require signing in again. Signing out removes the saved login. Revoke grants on the provider website if needed.

| Service | Setup |
| --- | --- |
| Twitch | Guest viewing works immediately. Official Windows releases from v0.2.19 include the public client ID. Choose **Settings → Accounts → Twitch → Sign in**, authorize Rusterino in your browser and return to the app. Leave `TWITCH_CLIENT_ID` blank unless you want your own registration. Older registrations can use device activation with `"TWITCH_DEVICE_FLOW": "1"` in API settings. |
| Kick | Guest viewing polls recent messages every three seconds and can miss messages. Local sign-in uses `KICK_CLIENT_ID` and `KICK_CLIENT_SECRET`. |
| YouTube | Guest viewing requires `YOUTUBE_API_KEY`. For sign-in use a Desktop OAuth client with `YOUTUBE_CLIENT_ID`. If your client requires a secret, set `YOUTUBE_CLIENT_SECRET` locally. [Chat polling](https://developers.google.com/youtube/data/reference/rest/v3/liveChatMessages/list) consumes project quota. |

### Registering Rusterino

**Twitch**

1. Verify your email and enable two-factor authentication in [Security and Privacy](https://www.twitch.tv/settings/security). Refresh [Twitch Applications](https://dev.twitch.tv/console/apps) after enabling it and choose **Register Your Application**.
2. Enter a unique name, select the relevant category and choose **Public**. Enter `http://localhost:43896/callback` in the first **OAuth Redirect URLs** field. Leave exactly one row. **Add** creates another field, and an empty row can cause an [HTTPS warning](https://discuss.dev.twitch.com/t/unable-to-use-localhost-are-redirect-url-for-oauth-implicit-grant-flow/61951). Remove any blank row, complete verification and choose **Create**.
3. Choose **Manage** and copy the public **Client ID**. Rusterino uses [authorization code with PKCE](https://dev.twitch.tv/docs/authentication/getting-tokens-oauth/#pkce-enhanced-authorization-code-grant-flow) for `chat:read` and `chat:edit`. No client secret is required.

**YouTube**

1. Create or select a [Google Cloud project](https://console.cloud.google.com/) and enable [YouTube Data API v3](https://console.cloud.google.com/apis/library/youtube.googleapis.com).
2. Configure [Google Auth Platform](https://console.cloud.google.com/auth/overview) branding and audience. For personal testing choose External and add your Google account as a test user. Configure the scope `https://www.googleapis.com/auth/youtube.force-ssl` for chat posting.
3. Under [Clients](https://console.cloud.google.com/auth/clients) choose **Create client** and **Desktop app**. Copy the public client ID. The [loopback redirect](https://developers.google.com/identity/protocols/oauth2/native-app) uses a random port. For general availability, publish the OAuth app and complete any required verification.

**Kick**

1. Enable two-factor authentication. In [Kick Developer settings](https://kick.com/settings/developer), create an app and use `http://127.0.0.1:43897/callback` for the redirect URL.
2. Save the client ID and secret on your own machine only. Rusterino requests `chat:write` and `user:read`. [Kick requires a secret for exchange and refresh](https://docs.kick.com/getting-started/generating-tokens-oauth2-flow). A shared public Kick login needs a hosted token service, which this release does not include.

**Public builds** — The repository owner can add `RUSTERINO_TWITCH_CLIENT_ID` and `RUSTERINO_YOUTUBE_CLIENT_ID` as [GitHub Actions repository variables](https://github.com/FahadArfin/Rusterino/settings/variables/actions). The next Windows build includes those public IDs. Never add a secret or token to either variable. Run the **Windows desktop** workflow on main to publish a fresh build after changing variables.


Signing in or reconnecting restarts the relevant feeds and can clear chat history. Twitch shows outgoing local echoes without server delivery confirmation. This prototype has been exercised with guest Twitch and Kick. OAuth, sending and the YouTube API still need account-backed validation.

## Design and limits

[Twitch IRC](https://dev.twitch.tv/docs/chat/irc/) over TLS supplies native emote ranges, names and colors. Signed-in Twitch requests use Helix. Guest lookups use the public channel name with DecAPI for viewer counts and the public channel ID with `emotes.adamcy.pl` for native channel emotes. The app can also fall back to the public emote directory when Helix is unavailable. These third-party lookups receive no Twitch login token. Twitch channels also load global and channel catalogs from 7TV and BetterTTV, including FrankerFaceZ via BetterTTV. [Chatterino's service list](https://wiki.chatterino.com/Third_party_services/) informed these choices. Guest services can change without notice.

The picker loads visible emotes on demand. Chat and the picker reuse compressed artwork from `%LOCALAPPDATA%\Rusterino\emote-cache` across restarts. The disk cache holds up to 64 MiB or 2,048 files, whichever comes first. Files unused for 30 days expire. Close Rusterino and delete that folder to clear it. First-time loads still need the network.

GIF and animated WebP emotes, including wide 7TV images, share a 4 MB budget for extra frames. Longer animations can skip frames to preserve timing. Very large files or an exhausted budget can still produce a shorter loop or a still image. No zero-width stacking, badge parity, moderation tools, video or side-by-side splits yet.

The default history is 350 messages per source. Combined chat uses the same display limit. The app supports eight sources, up to 192 cached images and bounded worker queues. The working set varies with resolution, channel activity and emotes and can exceed the 50 MB target.

## Build

On Windows with Visual Studio C++ Build Tools and rustup, run `cargo test --locked` then `cargo build --locked --release`. Run `target\release\rusterino.exe --self-test` for a short native window smoke test. The optional `cargo test --release live -- --ignored --nocapture` requires active public chats and internet access. The GitHub-hosted Windows runner builds, tests, launches and packages every push.

## Verify a download

From the download folder, use [GitHub CLI](https://docs.github.com/en/actions/how-tos/secure-your-work/use-artifact-attestations/use-artifact-attestations) to check the build provenance of a new release before running it.

```powershell
gh attestation verify Rusterino.exe -R FahadArfin/Rusterino
```

For the ZIP, substitute `Rusterino-Windows-x64.zip`. Verify that the source is the Windows desktop workflow on main. GitHub provenance connects the file to the workflow. Windows separately checks Authenticode signatures. Neither check guarantees software is harmless.

### Maintainer setup for Windows signing

For SignPath, follow the [code signing policy](CODE_SIGNING.md#maintainer-configuration). The following steps apply only to Microsoft Artifact Signing.

1. Create a [Microsoft Artifact Signing account](https://learn.microsoft.com/en-us/azure/artifact-signing/quickstart), complete Public Trust identity validation and create a Public Trust certificate profile.
2. Configure an Entra application for [GitHub OIDC](https://github.com/Azure/login#login-with-openid-connect-oidc-recommended) restricted to `repo:FahadArfin/Rusterino:ref:refs/heads/main`. Grant [Artifact Signing Certificate Profile Signer](https://learn.microsoft.com/en-us/azure/artifact-signing/tutorial-assign-roles) only on that profile.
3. Set Actions repository variables `AZURE_CLIENT_ID`, `AZURE_TENANT_ID`, `AZURE_SUBSCRIPTION_ID`, `SIGNING_ENDPOINT`, `SIGNING_ACCOUNT` and `SIGNING_PROFILE`. Set `WINDOWS_SIGNING` to `enabled` last. No private keys or client secrets are needed in GitHub.
4. Run Windows desktop on main. The signing job timestamps the EXE, checks its signature and rebuilds the ZIP and hashes. Once enabled, a failed signing job blocks publication. Verify the downloaded file with `Get-AuthenticodeSignature .\Rusterino.exe` and check the publisher.

## License and policies

[MIT license](LICENSE) · [Privacy policy and uninstall instructions](PRIVACY.md) · [Code signing policy](CODE_SIGNING.md)

The MIT license covers Rusterino's own code. Dependencies and third-party emotes retain their respective licenses and rights. The website includes [Space Grotesk under the SIL Open Font License](https://github.com/FahadArfin/Rusterino/blob/main/site/fonts/LICENSE).
