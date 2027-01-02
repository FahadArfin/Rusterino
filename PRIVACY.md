# Rusterino privacy policy

Effective December 28, 2026 · Windows desktop app

Rusterino connects directly to chat and content providers. The project runs no chat relay, advertising, analytics or crash reporting service. Network services can see your IP address, request time and the resources requested. They apply their own retention policies.

## What leaves your computer

- Opening or restoring tabs requests channels, videos, chat, emotes and viewer information from [Twitch](https://www.twitch.tv/p/en/legal/privacy-notice/), [Kick](https://kick.com/privacy-policy) or [YouTube and Google](https://policies.google.com/privacy). Signing in uses the provider's browser flow. The app sends credentials such as OAuth tokens to the corresponding provider to access your account. Sending a message shares its text and any reply information with the selected platform and potentially everyone in chat.
- Optional Twitch moderation sign-in requests permission to manage bans and timeouts. Confirmed moderation actions send the channel, moderator, target account, action and any duration or reason directly to Twitch. Command suggestions are local.
- Chat and the emote picker can trigger automatic lookups using channel names, IDs or emote IDs. Services include [7TV](https://7tv.app/legal/privacy), [BetterTTV](https://betterttv.com/privacy) including FrankerFaceZ emotes, Twitch and Kick content servers, [emotes.adamcy.pl](https://emotes.adamcy.pl/) and [DecAPI](https://decapi.me/) for Twitch viewer counts. Close the channel to stop ongoing chat lookups. Guest use still makes network requests.
- Twitch badge artwork uses Twitch’s channel and global badge catalogs, FrankerFaceZ channel overrides and 7TV channel events. The channel ID is shared with FrankerFaceZ and 7TV. If the Twitch global catalog is unavailable or you are signed out, Rusterino requests a public global badge list from [Twitch Insights](https://twitchinsights.net/). It sends no Twitch login to these third parties. Hiding badges hides the images but does not stop catalog or event requests.
- Opening a viewer card can request that account’s public profile and follower count from Twitch or Kick and its image from the platform’s image host, including Google for YouTube. Message history comes from the existing in-memory channel buffers. **View profile** opens the platform website in your browser.
- The app checks [GitHub Releases](https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement) on request and, by default, at startup and every 15 minutes. You can change the frequency or disable automatic checks under **Settings → Application → Update checks**. When multiple builds behind, it also requests the published change history from GitHub and filters it locally. It downloads the executable when you choose to install it. Update requests do not include chat text, channel lists or streaming credentials.
- Signing happens during release preparation. The app does not send user data to SignPath.

## Local data and controls

Pasting a Twitch VOD link in the join or replay field and pressing Enter uses an optional third-party helper. After first-use approval, Rusterino downloads TwitchDownloaderCLI from GitHub and keeps it under `%LOCALAPPDATA%\Rusterino\helpers`. The helper requests public Twitch chat using the video ID. Rusterino does not pass it the URL query string, browser cookies or saved account tokens. The temporary JSON is removed after import. Interrupted downloads can leave temporary files in the helper folder. Close Rusterino and remove that folder to uninstall the helper and clear any leftovers.

Downloaded VODs are cached under `%LOCALAPPDATA%\Rusterino\vod-cache` by video ID. The compressed files contain timestamps, display names, chat text, name colors, Twitch emote codes and IDs, and your playback position. They are not encrypted. Position is saved on pause and close and approximately every 30 seconds during playback. Files expire 30 days after download. Rusterino checks for expired files at startup and hourly while running. Close the app and delete the vod-cache folder to clear it sooner. Local files you open manually are excluded.

VOD Replay reads the downloaded chat or a chat export you select and indexes messages in a temporary file on your PC. Windows removes it when the file handle closes. Rusterino does not upload the file or track browser playback. Displaying Twitch emotes can request images by ID from Twitch. Your original file stays in place.

Rusterino keeps drafts, live chat history, message recall and suggestions in memory. Copying text puts it on the Windows clipboard, where clipboard history or synchronization may retain it.

Under `%LOCALAPPDATA%\Rusterino`, the app saves the last update check time and whether it failed, tabs and zoom, appearance, chat history limits, pause settings, favorite and recent emote identifiers (including up to 64 picked or pasted emotes and emoji for autocomplete), and saved logins protected with Windows DPAPI. Optional `providers.json` API settings are plain text and may contain secrets. Keep this folder private. Settings persist across updates. When updating with unsent drafts, Rusterino temporarily saves draft text, platforms and channel names in a Windows DPAPI-encrypted file in this folder. It deletes the file after restoration. An interrupted update or failed restoration may leave an encrypted backup. Drafts are never sent automatically.

The `emote-cache` subfolder stores compressed public emote images for faster loading. Its contents may reveal which emotes you have seen. It excludes profile photos, chat messages and login credentials. The cache is limited to 64 MiB or 2,048 images and removes stale entries on startup after 30 days of inactivity. To clear it separately, close Rusterino and delete only `emote-cache`.

Use **Settings → Accounts → Sign out** to remove a saved login. Revoke access separately in the provider's account settings, including [Google permissions](https://myaccount.google.com/permissions). To erase local app data, exit Rusterino and delete its data folder. This does not remove messages already sent to a service. Use the service's own deletion tools.

## Uninstall and contact

Close Rusterino. Delete the portable executable, any adjacent update backup ending in `.previous`, downloaded archives and the data folder above. Remove any environment variables you set separately.

For general questions, contact the maintainer through [Rusterino issues](https://github.com/FahadArfin/Rusterino/issues). Issues are public. Never include tokens, private chats or settings files.
