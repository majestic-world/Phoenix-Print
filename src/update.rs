use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Read},
    os::windows::fs::OpenOptionsExt,
    ptr::null,
    sync::mpsc,
    thread,
    time::Duration,
};
use tempfile::TempDir;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
use windows::core::HSTRING;
use windows_sys::{
    Win32::{
        Foundation::HWND,
        Storage::FileSystem::FILE_SHARE_READ,
        UI::{Shell::ShellExecuteW, WindowsAndMessaging::*},
    },
    core::w,
};

const LATEST: &str = "https://api.github.com/repos/majestic-world/Phoenix-Print/releases/latest";
const DOWNLOADS: &str = "https://github.com/majestic-world/Phoenix-Print/releases/download";
const INSTALLER: &str = "PhoenixPrint-Setup.exe";
const CURRENT: &str = env!("CARGO_PKG_VERSION");
const INVALID: &str = "A versão publicada no GitHub não tem um instalador válido.";
const DOWNLOAD_FAILED: &str = "Não foi possível baixar o instalador. Tente novamente mais tarde.";
const SAVE_FAILED: &str = "Não foi possível salvar o instalador na pasta temporária do Windows.";
const MISMATCH: &str =
    "O instalador não corresponde ao arquivo publicado no GitHub. O download foi descartado.";

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    size: u64,
    digest: Option<String>,
}

struct Download {
    version: Version,
    size: u64,
    digest: String,
}

impl Release {
    fn newer_than(self, current: &Version) -> Result<Option<Download>, &'static str> {
        if self.draft || self.prerelease {
            return Ok(None);
        }
        let version =
            Version::parse(self.tag_name.strip_prefix('v').ok_or(INVALID)?).map_err(|_| INVALID)?;
        if !version.pre.is_empty() || !version.cmp_precedence(current).is_gt() {
            return Ok(None);
        }
        let asset = self
            .assets
            .into_iter()
            .find(|a| a.name == INSTALLER)
            .ok_or(INVALID)?;
        let digest = asset.digest.ok_or(INVALID)?;
        if !(1..=64 * 1024 * 1024).contains(&asset.size) || !digest.starts_with("sha256:") {
            return Err(INVALID);
        }
        Ok(Some(Download {
            version,
            size: asset.size,
            digest,
        }))
    }
}

pub struct Installer {
    version: Version,
    // Prevent writes and replacement from verification through ShellExecuteW.
    // Close the file before TempDir removes a declined or failed update.
    _lock: File,
    directory: TempDir,
}

impl Download {
    fn stage(self, body: impl Read) -> Result<Installer, &'static str> {
        let directory = tempfile::tempdir().map_err(|_| SAVE_FAILED)?;
        let path = directory.path().join(INSTALLER);
        let mut file = File::create_new(&path).map_err(|_| SAVE_FAILED)?;
        let bytes =
            io::copy(&mut body.take(self.size + 1), &mut file).map_err(|_| DOWNLOAD_FAILED)?;
        drop(file);
        if bytes != self.size {
            return Err(MISMATCH);
        }
        // Preserve the Internet zone for Windows' normal installer security checks.
        let mut zone = path.as_os_str().to_owned();
        zone.push(":Zone.Identifier");
        fs::write(zone, b"[ZoneTransfer]\r\nZoneId=3\r\n").map_err(|_| SAVE_FAILED)?;
        let mut file = File::options()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(&path)
            .map_err(|_| SAVE_FAILED)?;
        let mut hash = Sha256::new();
        io::copy(&mut file, &mut hash).map_err(|_| SAVE_FAILED)?;
        if format!("sha256:{:x}", hash.finalize()) != self.digest {
            return Err(MISMATCH);
        }
        Ok(Installer {
            version: self.version,
            _lock: file,
            directory,
        })
    }
}

type Outcome = Result<Option<Installer>, &'static str>;

fn check() -> Outcome {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .user_agent(concat!("Phoenix-Print/", env!("CARGO_PKG_VERSION")))
        .https_only(true)
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_global(Some(Duration::from_secs(90)))
        .tls_config(
            TlsConfig::builder()
                .provider(TlsProvider::NativeTls)
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .build()
        .into();
    let json = agent
        .get(LATEST)
        .call()
        .and_then(|mut response| {
            response
                .body_mut()
                .with_config()
                .limit(1024 * 1024)
                .read_to_vec()
        })
        .map_err(
            |_| "Não foi possível consultar as atualizações no GitHub. Tente novamente mais tarde.",
        )?;
    let release: Release = serde_json::from_slice(&json).map_err(|_| INVALID)?;
    let Some(download) = release.newer_than(&Version::parse(CURRENT).unwrap())? else {
        return Ok(None);
    };
    // Pin the repository and tag, even if another release becomes latest mid-download.
    let url = format!("{DOWNLOADS}/v{}/{INSTALLER}", download.version);
    let response = agent.get(&url).call().map_err(|_| DOWNLOAD_FAILED)?;
    download.stage(response.into_body().into_reader()).map(Some)
}

pub fn start(hwnd: HWND) -> mpsc::Receiver<Outcome> {
    let (send, receive) = mpsc::channel();
    let owner = hwnd as isize;
    thread::spawn(move || {
        if send.send(check()).is_ok() {
            unsafe {
                PostMessageW(owner as HWND, WM_NULL, 0, 0);
            }
        }
    });
    receive
}

// Return true only once Windows accepted the installer launch.
pub fn present(hwnd: HWND, result: Outcome) -> bool {
    let message = |text: &str, flags| unsafe {
        MessageBoxW(
            hwnd,
            HSTRING::from(text).as_ptr(),
            w!("Phoenix Print"),
            flags | MB_SETFOREGROUND,
        )
    };
    match result {
        Err(error) => {
            message(error, MB_ICONWARNING);
        }
        Ok(None) => {
            message(
                &format!("Não há atualizações disponíveis para o Phoenix Print {CURRENT}."),
                MB_ICONINFORMATION,
            );
        }
        Ok(Some(installer)) => {
            let prompt = format!(
                "O Phoenix Print {} foi baixado.\n\nFechar o Phoenix Print {CURRENT} e abrir o instalador agora?",
                installer.version
            );
            if message(&prompt, MB_YESNO | MB_DEFBUTTON2 | MB_ICONINFORMATION) == IDYES {
                let path = HSTRING::from(installer.directory.path().join(INSTALLER).as_path());
                let opened = unsafe {
                    ShellExecuteW(
                        hwnd,
                        w!("open"),
                        path.as_ptr(),
                        null(),
                        null(),
                        SW_SHOWNORMAL,
                    )
                };
                if opened as isize > 32 {
                    // Inno Setup still needs this file after the tray process exits.
                    let _ = installer.directory.keep();
                    return true;
                }
                message(
                    "O instalador não foi aberto. O Phoenix Print continuará em execução.",
                    MB_ICONWARNING,
                );
            }
        }
    }
    false
}

#[cfg(test)]
mod tests;
