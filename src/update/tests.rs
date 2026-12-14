use super::*;

const SHA256_ABC: &str = "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

fn release(tag: &str) -> Release {
    Release {
        tag_name: tag.into(),
        draft: false,
        prerelease: false,
        assets: vec![Asset {
            name: "PhoenixPrint-Setup.exe".into(),
            size: 3,
            digest: Some(SHA256_ABC.into()),
        }],
    }
}

#[test]
fn only_newer_stable_releases_qualify() {
    let current = Version::new(0, 2, 0);
    for tag in ["v0.1.0", "v0.2.0", "v0.2.0+build.2", "v0.3.0-rc.1"] {
        let mut candidate = release(tag);
        candidate.assets.clear();
        assert!(candidate.newer_than(&current).unwrap().is_none());
    }
    let mut candidate = release("v0.3.0");
    candidate.prerelease = true;
    assert!(candidate.newer_than(&current).unwrap().is_none());
    let mut draft = release("v0.3.0");
    draft.draft = true;
    assert!(draft.newer_than(&current).unwrap().is_none());
    let next = release("v0.10.0").newer_than(&current).unwrap().unwrap();
    assert_eq!(next.version, Version::new(0, 10, 0));
}

#[test]
fn rejects_unexpected_assets_and_missing_integrity_data() {
    let current = Version::new(0, 2, 0);
    let mut candidate = release("v0.3.0");
    candidate.assets[0].name = "Phoenix.Print.Installer.v0.3.0.exe".into();
    assert!(candidate.newer_than(&current).is_err());
    let mut unsigned = release("v0.3.0");
    unsigned.assets[0].digest = None;
    assert!(unsigned.newer_than(&current).is_err());
    assert!(release("v0.3.0/other").newer_than(&current).is_err());
}

#[test]
fn only_verified_bytes_are_available_for_installation() {
    let download = || {
        release("v0.3.0")
            .newer_than(&Version::new(0, 2, 0))
            .unwrap()
            .unwrap()
    };
    for body in [b"ab".as_slice(), b"abcd", b"abd"] {
        assert!(matches!(download().stage(body), Err(MISMATCH)));
    }
    let installer = download().stage(&b"abc"[..]).unwrap();
    let path = installer.directory.path().join(INSTALLER);
    assert_eq!(fs::read(&path).unwrap(), b"abc");
    assert!(File::options().write(true).open(&path).is_err());
    drop(installer);
    assert!(!path.exists());
}
