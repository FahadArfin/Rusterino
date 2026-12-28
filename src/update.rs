use crate::chat::{HTTP, Result, s};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{fs, io::Write, path::Path, process::Command};

const API: &str = "https://api.github.com/repos/FahadArfin/Rusterino/releases/latest";
const BASE: &str = "https://github.com/FahadArfin/Rusterino/releases/download/";
const ASSET: &str = "Rusterino.exe";
const FAIL: &str = "Update failed • try again or download from GitHub";
pub fn build() -> u64 {
    option_env!("RUSTERINO_BUILD")
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}
#[derive(Clone)]
pub struct Release {
    pub number: u64,
    url: String,
    hash: String,
}
fn parse(v: &Value, current: u64) -> Result<Option<Release>> {
    let tag = s(&v["tag_name"]);
    let n = tag
        .strip_prefix("v0.2.")
        .and_then(|x| x.parse::<u64>().ok())
        .ok_or(FAIL)?;
    if n <= current {
        return Ok(None);
    }
    let url = format!("{BASE}v0.2.{n}/{ASSET}");
    let asset = v["assets"]
        .as_array()
        .ok_or(FAIL)?
        .iter()
        .find(|a| s(&a["name"]) == ASSET && s(&a["browser_download_url"]) == url)
        .ok_or(FAIL)?;
    let hash = s(&asset["digest"])
        .strip_prefix("sha256:")
        .filter(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or(FAIL)?;
    Ok(Some(Release {
        number: n,
        url,
        hash: hash.into(),
    }))
}
pub fn check() -> Result<Option<Release>> {
    let v = HTTP
        .get(API)
        .header("User-Agent", "Rusterino-Windows")
        .call()
        .map_err(|_| FAIL)?
        .body_mut()
        .read_json()
        .map_err(|_| FAIL)?;
    parse(&v, build())
}
fn verified(bytes: &[u8], hash: &str) -> bool {
    bytes.starts_with(b"MZ") && format!("{:x}", Sha256::digest(bytes)) == hash
}
pub fn download(r: &Release) -> Result<Vec<u8>> {
    let bytes = HTTP
        .get(&r.url)
        .header("User-Agent", "Rusterino-Windows")
        .call()
        .map_err(|_| FAIL)?
        .body_mut()
        .with_config()
        .limit(24_000_000)
        .read_to_vec()
        .map_err(|_| FAIL)?;
    if !verified(&bytes, &r.hash) {
        return Err("Update verification failed • current app kept");
    }
    Ok(bytes)
}
pub fn install(bytes: &[u8], args: &[String]) -> Result<()> {
    let exe = std::env::current_exe().map_err(|_| FAIL)?;
    replace(&exe, bytes, |path| {
        Command::new(path).args(args).spawn().map(|_| ())
    })
}
fn replace(
    exe: &Path,
    bytes: &[u8],
    launch: impl FnOnce(&Path) -> std::io::Result<()>,
) -> Result<()> {
    let fail = "Update blocked • run from a writable folder";
    let mut nonce = [0; 8];
    getrandom::fill(&mut nonce).map_err(|_| FAIL)?;
    let tmp = exe.with_extension(format!("{}.exe", u64::from_le_bytes(nonce)));
    let backup = exe.with_extension("exe.previous");
    let mut file = fs::File::create_new(&tmp).map_err(|_| fail)?;
    let written = file.write_all(bytes).and_then(|_| file.sync_all());
    drop(file);
    let result = (|| {
        written.map_err(|_| fail)?;
        let status = Command::new(&tmp)
            .arg("--self-test")
            .status()
            .map_err(|_| FAIL)?;
        if !status.success() {
            return Err("New build failed startup test");
        }
        // Windows permits renaming a running image. Retain the previous version for recovery.
        fs::rename(exe, &backup).map_err(|_| fail)?;
        if fs::rename(&tmp, exe).and_then(|_| launch(exe)).is_err() {
            fs::rename(&backup, exe).map_err(|_| "Restore the .previous file in the app folder")?;
            return Err(FAIL);
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}
#[test]
fn pinned_asset_and_newer_build() {
    let mut v = serde_json::json!({"tag_name":"v0.2.12","assets":[{"name":ASSET,"browser_download_url":format!("{BASE}v0.2.12/{ASSET}"),"digest":format!("sha256:{:x}",Sha256::digest(b"MZtest"))}]});
    let r = parse(&v, 11).unwrap().unwrap();
    assert!(verified(b"MZtest", &r.hash));
    assert!(!verified(b"MZbad", &r.hash));
    assert!(parse(&v, 12).unwrap().is_none());
    assert!(parse(&v, 13).unwrap().is_none());
    v["assets"][0]["browser_download_url"] = "https://example.com/Rusterino.exe".into();
    assert!(parse(&v, 11).is_err());
}

#[test]
#[ignore = "Requires a published Windows release. Runs only inside a disposable test directory."]
fn public_upgrade() {
    let release = check().unwrap().unwrap();
    let bytes = download(&release).unwrap();
    let dir = std::env::temp_dir().join(format!("rusterino-test-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let exe = dir.join("Portable app.exe");
    let backup = exe.with_extension("exe.previous");
    let old = std::env::current_exe().unwrap();
    fs::copy(&old, &exe).unwrap();
    let mut child = Command::new(&exe)
        .args(["--ignored", "--exact", "update::hold"])
        .spawn()
        .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(400));
    assert!(child.try_wait().unwrap().is_none());
    replace(&exe, &bytes, |path| {
        assert!(Command::new(path).arg("--self-test").status()?.success());
        Ok(())
    })
    .unwrap();
    assert!(verified(&fs::read(&exe).unwrap(), &release.hash));
    assert_eq!(
        fs::metadata(&old).unwrap().len(),
        fs::metadata(&backup).unwrap().len()
    );
    child.wait().unwrap();
    fs::remove_file(&backup).unwrap();
    fs::copy(&old, &exe).unwrap();
    assert!(
        replace(&exe, &bytes, |_| Err(std::io::Error::other(
            "simulated launch failure"
        )))
        .is_err()
    );
    assert_eq!(fs::read(&exe).unwrap(), fs::read(old).unwrap());
    fs::remove_file(exe).unwrap();
    fs::remove_dir(dir).unwrap();
}
#[test]
#[ignore = "Disposable process for exercising Windows image replacement"]
fn hold() {
    std::thread::sleep(std::time::Duration::from_secs(6))
}
