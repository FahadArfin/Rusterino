//! Optional, version-pinned TwitchDownloaderCLI. Never pass a pasted URL or login to a process.
use super::*;
use sha2::{Digest, Sha256};
use std::{
    fs,
    os::windows::process::CommandExt,
    path::Path,
    process::{Command, Stdio},
    sync::Weak,
    time::Duration,
};
use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;

const PACKAGE: &str = "https://github.com/lay295/TwitchDownloader/releases/download/1.56.7/TwitchDownloaderCLI-1.56.7-Windows-x64.zip";
const ZIP_HASH: &str = "8d726dd16899c58cee30964fd6c0619740fc7b88999829bb5d2be2873d938793";
const EXE_HASH: &str = "e04b41a4eb30e5d9a31feefb3dc772cf6e082b0631512727986b4aff1996e308";
const EXE: &str = "TwitchDownloaderCLI.exe";
const INSTALL: &str = "Helper setup failed • Check GitHub access and free disk space";
const UNAVAILABLE: &str = "Chat unavailable • Check the VOD or open a local export";
const VERIFY: &str = "Helper verification failed • Nothing was run";

pub(super) fn parse(input: &str) -> Option<Result<String>> {
    let text = input.trim();
    let u = url::Url::parse(text)
        .or_else(|_| url::Url::parse(&format!("https://{text}")))
        .ok()?;
    if !matches!(u.host_str()?, "twitch.tv" | "www.twitch.tv" | "m.twitch.tv") {
        return None;
    }
    let mut parts = u.path().trim_end_matches('/').split('/');
    parts.next()?;
    if parts.next()? != "videos" {
        return None;
    }
    let id = parts.next().unwrap_or_default();
    Some(
        if matches!(u.scheme(), "http" | "https")
            && u.username().is_empty()
            && u.password().is_none()
            && u.port().is_none()
            && parts.next().is_none()
            && id.bytes().all(|b| b.is_ascii_digit())
            && id.parse::<u64>().is_ok_and(|n| n != 0)
        {
            Ok(id.to_owned())
        } else {
            Err("Use a Twitch VOD link like twitch.tv/videos/123456")
        },
    )
}

pub(super) fn directory() -> PathBuf {
    auth::dir().join("helpers").join("TwitchDownloader-1.56.7")
}
pub(super) fn installed(dir: &Path) -> bool {
    dir.join(EXE).is_file()
}

struct Work(PathBuf);
impl Drop for Work {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
impl Work {
    fn new(root: &Path) -> Result<Self> {
        let path = root.join(format!(
            "download-{:016x}",
            getrandom::u64().map_err(|_| INSTALL)?
        ));
        fs::create_dir(&path).map_err(|_| INSTALL)?;
        Ok(Self(path))
    }
}
fn verified(path: &Path, hash: &str) -> Result<File> {
    // Hold a read-only handle through process creation to prevent replacement.
    let mut f = OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(path)
        .map_err(|_| VERIFY)?;
    let mut digest = Sha256::new();
    io::copy(&mut f, &mut digest).map_err(|_| VERIFY)?;
    if format!("{:x}", digest.finalize()) != hash {
        return Err(VERIFY);
    }
    Ok(f)
}
fn hidden(path: &Path, dir: &Path) -> Command {
    let mut cmd = Command::new(path);
    cmd.env_clear();
    for key in [
        "SystemRoot",
        "WINDIR",
        "TEMP",
        "TMP",
        "LOCALAPPDATA",
        "USERPROFILE",
        "APPDATA",
        "ProgramFiles",
        "ProgramData",
    ] {
        if let Some(value) = std::env::var_os(key) {
            cmd.env(key, value);
        }
    }
    cmd.current_dir(dir)
        .creation_flags(0x08000000)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    cmd
}
fn install(dir: &Path, work: &Path, owner: &Weak<()>) -> Result<()> {
    let zip = work.join("helper.zip");
    let mut response = HTTP
        .get(PACKAGE)
        .header("User-Agent", "Rusterino-Windows")
        .config()
        .timeout_global(Some(Duration::from_secs(180)))
        .build()
        .call()
        .map_err(|_| INSTALL)?;
    let mut reader = response.body_mut().as_reader();
    let mut file = File::create_new(&zip).map_err(|_| INSTALL)?;
    let mut buf = [0; 65536];
    let mut total = 0;
    loop {
        if owner.strong_count() == 0 {
            return Err(INSTALL);
        }
        let n = reader.read(&mut buf).map_err(|_| INSTALL)?;
        if n == 0 {
            break;
        }
        total += n;
        if total > 39_881_785 {
            return Err(VERIFY);
        }
        file.write_all(&buf[..n]).map_err(|_| INSTALL)?;
    }
    drop(file);
    let _lock = verified(&zip, ZIP_HASH)?;
    let mut system = [0u16; 512];
    let n = unsafe { GetSystemDirectoryW(system.as_mut_ptr(), system.len() as u32) } as usize;
    if n == 0 || n >= system.len() {
        return Err(INSTALL);
    }
    let tar = PathBuf::from(std::ffi::OsString::from_wide(&system[..n])).join("tar.exe");
    if !hidden(&tar, work)
        .args([
            "-xf",
            "helper.zip",
            EXE,
            "COPYRIGHT.txt",
            "THIRD-PARTY-LICENSES.txt",
        ])
        .status()
        .is_ok_and(|s| s.success())
    {
        return Err(INSTALL);
    }
    verified(&work.join(EXE), EXE_HASH)?;
    for name in ["COPYRIGHT.txt", "THIRD-PARTY-LICENSES.txt", EXE] {
        fs::rename(work.join(name), dir.join(name)).map_err(|_| INSTALL)?;
    }
    Ok(())
}
pub(super) fn cached(
    id: String,
    dir: PathBuf,
    allow_install: bool,
    path: PathBuf,
    owner: Weak<()>,
    status: Sender<&'static str>,
) -> Result<Archive> {
    if path.is_file() {
        let _ = status.send("Loading saved Twitch chat…");
        if let Ok(a) = store::restore(&path, &owner, auth::now()) {
            return Ok(a);
        }
        if owner.strong_count() == 0 {
            return Err(UNAVAILABLE);
        }
        // Preserve a fresh file on transient read failures. Successful saves replace it atomically.
        if !store::available(&path) {
            let _ = fs::remove_file(&path);
        }
    }
    let mut archive = fetch(id, dir, allow_install, owner.clone(), status.clone())?;
    let _ = status.send("Saving chat for offline replay…");
    // A full or read-only drive should not block playback of a valid download.
    let _ = store::save(&path, &mut archive, &owner, auth::now());
    Ok(archive)
}
fn fetch(
    id: String,
    dir: PathBuf,
    allow_install: bool,
    owner: Weak<()>,
    status: Sender<&'static str>,
) -> Result<Archive> {
    fs::create_dir_all(&dir).map_err(|_| INSTALL)?;
    let work = Work::new(&dir)?;
    if !installed(&dir) {
        if !allow_install {
            return Err(INSTALL);
        }
        let _ = status.send("Setting up TwitchDownloader • 38 MiB once");
        install(&dir, &work.0, &owner)?;
    }
    let exe = dir.join(EXE);
    let _lock = verified(&exe, EXE_HASH)?;
    if owner.strong_count() == 0 {
        return Err(UNAVAILABLE);
    }
    let _ = status.send("Downloading Twitch chat… • Close this tab to cancel");
    let path = work.0.join("chat.json");
    let mut child = hidden(&exe, &work.0)
        .args([
            "chatdownload",
            "--id",
            &id,
            "--threads",
            "2",
            "--collision",
            "Exit",
            "--output",
            "chat.json",
        ])
        .spawn()
        .map_err(|_| "Could not start TwitchDownloader")?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(s)) if s.success() => break,
            Ok(Some(_)) => return Err(UNAVAILABLE),
            Ok(None) if owner.strong_count() > 0 && start.elapsed() < Duration::from_secs(1200) => {
                thread::sleep(Duration::from_millis(150))
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("Chat download stopped • Try again or open a local export");
            }
        }
    }
    let _ = status.send("Indexing Twitch chat…");
    load(path, owner).map_err(|_| "No readable chat • Empty or oversized replay")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_extracts_twitch_video_ids() {
        for input in [
            "https://www.twitch.tv/videos/185592416?t=1h2m",
            " twitch.tv/videos/185592416/ ",
            "https://m.twitch.tv/videos/185592416#test",
        ] {
            assert_eq!(parse(input), Some(Ok("185592416".into())));
        }
        for bad in [
            "https://twitch.tv/videos/--help",
            "https://twitch.tv/videos/0",
            "twitch.tv/videos/1/extra",
            "https://example.com/videos/1",
            "https://twitch.tv@evil.invalid/videos/1",
            "twitch.tv/videos/1%20--output",
            "xqc",
            "12:00",
            "https://twitch.tv/xqc",
        ] {
            assert!(!matches!(parse(bad), Some(Ok(_))));
        }
    }

    #[test]
    #[ignore = "Downloads the pinned CLI and public TwitchDev chat"]
    fn public_replay() {
        let root = Work::new(&std::env::temp_dir()).unwrap();
        let owner = std::sync::Arc::new(());
        let id = "185592416".to_owned();
        let (tx, _) = channel();
        let a = fetch(
            id.clone(),
            root.0.clone(),
            true,
            std::sync::Arc::downgrade(&owner),
            tx.clone(),
        )
        .unwrap();
        assert!(a.index.len() > 1);
        assert_eq!(fs::read_dir(&root.0).unwrap().count(), 3);
        assert_eq!(
            fetch(
                id,
                root.0.clone(),
                false,
                std::sync::Arc::downgrade(&owner),
                tx
            )
            .unwrap()
            .index
            .len(),
            a.index.len()
        );
    }
}
