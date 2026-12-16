//! Downloading a pack (tdesktop `Ui::Emoji::Loader`, a `BlobLoader`).
//!
//! Blocking and bounded: the UI runs it on the background executor and
//! reads [`Progress`] to draw the row's percentage and to cancel (tdesktop
//! destroys the loader when the box closes).
#![deny(clippy::indexing_slicing)]

use std::path::Path;

use sha2::{Digest, Sha256};

use super::catalog::{EmojiSetId, set_dir};
pub use crate::spell_download::{DownloadError, Progress};

/// Only HTTPS on GitHub is fetched; the release redirects to its asset host
/// and the hash check vets what arrives.
pub fn is_allowed_url(url: &str) -> bool {
    url.strip_prefix("https://github.com/shinycake/quill/releases/download/")
        .is_some_and(|rest| !rest.contains("..") && !rest.contains('@'))
}

/// Check `zip` against the pack's hash and install it into
/// `<app_root>/emoji-sets/<key>`.
pub fn install(app_root: &Path, id: EmojiSetId, zip: &[u8]) -> Result<(), String> {
    if !id.is_downloadable() {
        return Err("Unknown emoji set.".into());
    }
    let hash = Sha256::digest(zip);
    let hex: String = hash.iter().map(|b| format!("{b:02x}")).collect();
    if hex != id.sha256() {
        return Err("The downloaded emoji set is damaged. Retry.".into());
    }
    super::pack::unpack(zip, &set_dir(app_root, id)).map_err(|e| e.to_string())
}

/// Install a pack zip from disk. A zip matching an official pack's SHA-256
/// installs as that set (for machines that can't reach GitHub releases);
/// any other valid sprite-pack zip installs as [`EmojiSetId::Custom`].
pub fn install_file(app_root: &Path, file: &Path) -> Result<EmojiSetId, String> {
    use std::io::Read;

    use super::catalog::MAX_PACK_BYTES;
    use super::pack::UnpackError;

    const NOT_A_PACK: &str = "That file isn't a valid Quill emoji pack.";
    let mut zip = Vec::new();
    std::fs::File::open(file)
        .and_then(|f| f.take(MAX_PACK_BYTES + 1).read_to_end(&mut zip))
        .map_err(|_| "Couldn't read that file.")?;
    if zip.len() as u64 > MAX_PACK_BYTES {
        return Err(NOT_A_PACK.into());
    }
    let hash = Sha256::digest(&zip);
    let hex: String = hash.iter().map(|b| format!("{b:02x}")).collect();
    if let Some(id) = EmojiSetId::DOWNLOADABLE
        .into_iter()
        .find(|id| id.sha256() == hex)
    {
        install(app_root, id, &zip)?;
        return Ok(id);
    }
    super::pack::unpack_custom(&zip, &set_dir(app_root, EmojiSetId::Custom)).map_err(|err| {
        match err {
            UnpackError::Invalid => NOT_A_PACK.into(),
            UnpackError::Io(io) => format!("Couldn't save the emoji set: {io}"),
        }
    })?;
    Ok(EmojiSetId::Custom)
}

/// Remove the installed custom emoji pack and reset the saved choice to
/// [`EmojiSetId::System`] if custom was active.
pub fn remove_custom(app_root: &Path) -> std::io::Result<()> {
    super::pack::remove(&set_dir(app_root, EmojiSetId::Custom))?;
    if super::catalog::load_current(app_root) == EmojiSetId::Custom {
        super::catalog::save_current(app_root, EmojiSetId::System)?;
    }
    Ok(())
}

#[cfg(all(feature = "ui", target_arch = "wasm32"))]
fn fetch(_url: &str, _progress: &Progress) -> Result<Vec<u8>, DownloadError> {
    Err(DownloadError::from(
        "Emoji set downloads are unavailable in the web demo.",
    ))
}

#[cfg(all(feature = "ui", not(target_arch = "wasm32")))]
fn fetch(url: &str, progress: &Progress) -> Result<Vec<u8>, DownloadError> {
    use std::io::Read;
    use std::sync::atomic::Ordering;

    use super::catalog::MAX_PACK_BYTES;

    if !is_allowed_url(url) {
        return Err("Unexpected emoji set address.".into());
    }
    let agent = ureq::Agent::config_builder()
        .https_only(true)
        .max_redirects(5)
        .timeout_global(Some(std::time::Duration::from_secs(300)))
        .build()
        .new_agent();
    let mut response = agent
        .get(url)
        .header("User-Agent", format!("Quill/{}", crate::version::APP))
        .call()
        .map_err(|err| match err {
            ureq::Error::StatusCode(404) => {
                DownloadError::from("This emoji set isn't available yet.")
            }
            _ => DownloadError::from(
                "Couldn't download the emoji set. Check your connection and retry.",
            ),
        })?;
    let mut reader = response.body_mut().as_reader().take(MAX_PACK_BYTES + 1);
    let mut out = Vec::new();
    let mut chunk = [0u8; 32 * 1024];
    loop {
        if progress.is_cancelled() {
            return Err(DownloadError::Cancelled);
        }
        let n = reader
            .read(&mut chunk)
            .map_err(|_| DownloadError::from("The download was interrupted. Retry."))?;
        if n == 0 {
            break;
        }
        out.extend_from_slice(chunk.get(..n).unwrap_or_default());
        progress.received.fetch_add(n as u64, Ordering::Relaxed);
        if out.len() as u64 > MAX_PACK_BYTES {
            return Err("The emoji set is larger than expected.".into());
        }
    }
    Ok(out)
}

/// Download set `id` and install it. A message is shown on the row; a
/// cancel shows nothing.
#[cfg(feature = "ui")]
pub fn download(app_root: &Path, id: EmojiSetId, progress: &Progress) -> Result<(), DownloadError> {
    let Some(url) = id.download_url() else {
        return Err(DownloadError::Message("Unknown emoji set.".into()));
    };
    let zip = fetch(&url, progress)?;
    if progress.is_cancelled() {
        return Err(DownloadError::Cancelled);
    }
    install(app_root, id, &zip).map_err(DownloadError::Message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_quill_release_urls() {
        for id in EmojiSetId::DOWNLOADABLE {
            let url = id.download_url().expect("url");
            assert!(is_allowed_url(&url));
        }
        assert!(!is_allowed_url(
            "http://github.com/shinycake/quill/releases/download/x.zip"
        ));
        assert!(!is_allowed_url(
            "https://github.com/evil/quill/releases/download/x.zip"
        ));
        assert!(!is_allowed_url(
            "https://github.com.evil.example/shinycake/quill/releases/download/x.zip"
        ));
    }

    #[test]
    fn a_hash_mismatch_installs_nothing() {
        let root = std::env::temp_dir().join(format!("quill-emoji-dl-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let err = install(&root, EmojiSetId::Noto, b"not the pack").unwrap_err();
        assert!(err.contains("damaged"));
        assert!(!set_dir(&root, EmojiSetId::Noto).exists());
        assert!(install(&root, EmojiSetId::System, b"").is_err());
        assert!(install(&root, EmojiSetId::Custom, b"").is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_file_that_is_no_pack_is_refused() {
        let root = std::env::temp_dir().join(format!("quill-emoji-file-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::create_dir_all(&root);
        let file = root.join("emoji-set-noto.zip");
        let _ = std::fs::write(&file, b"renamed holiday photo");
        let err = install_file(&root, &file).unwrap_err();
        assert!(err.contains("valid Quill emoji pack"));
        assert!(install_file(&root, &root.join("missing.zip")).is_err());
        assert!(!set_dir(&root, EmojiSetId::Noto).exists());
        assert!(!set_dir(&root, EmojiSetId::Custom).exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn custom_pack_installs_replaces_and_removes() {
        let root = std::env::temp_dir().join(format!("quill-emoji-custom-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::create_dir_all(&root);

        let webp = super::super::pack::tests::sample_webp();
        let cfg1 = r#"{"version":1,"name":"Pack One","cell":16,"columns":2,"rows":1,"sheets":1,"index":{"😀":[0,0]}}"#;
        let zip1 = super::super::pack::tests::zip_of(&[
            ("config.json", cfg1.as_bytes()),
            ("emoji_0.webp", &webp),
        ]);
        let path1 = root.join("one.zip");
        std::fs::write(&path1, &zip1).unwrap();
        assert_eq!(install_file(&root, &path1), Ok(EmojiSetId::Custom));
        let loaded = super::super::pack::SpritePack::load(&set_dir(&root, EmojiSetId::Custom))
            .expect("custom pack loaded");
        assert_eq!(loaded.name.as_deref(), Some("Pack One"));
        assert!(loaded.lookup("😀").is_some());

        // Installing a second custom zip replaces the first.
        let cfg2 = r#"{"version":1,"name":"Pack Two","cell":16,"columns":2,"rows":1,"sheets":1,"index":{"🚀":[0,0]}}"#;
        let zip2 = super::super::pack::tests::zip_of(&[
            ("folder/config.json", cfg2.as_bytes()),
            ("folder/emoji_0.webp", &webp),
        ]);
        let path2 = root.join("two.zip");
        std::fs::write(&path2, &zip2).unwrap();
        assert_eq!(install_file(&root, &path2), Ok(EmojiSetId::Custom));
        let loaded2 = super::super::pack::SpritePack::load(&set_dir(&root, EmojiSetId::Custom))
            .expect("replaced pack loaded");
        assert_eq!(loaded2.name.as_deref(), Some("Pack Two"));
        assert!(loaded2.lookup("🚀").is_some());
        assert!(loaded2.lookup("😀").is_none());

        // Saving custom as current and removing it resets current to System.
        super::super::catalog::save_current(&root, EmojiSetId::Custom).unwrap();
        remove_custom(&root).unwrap();
        assert!(!set_dir(&root, EmojiSetId::Custom).exists());
        assert_eq!(
            super::super::catalog::load_current(&root),
            EmojiSetId::System
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}

/// The real packs, built by `quill-tools/emoji-sets`: set
/// `QUILL_EMOJI_PACKS` to the folder with the zips and run with
/// `--ignored`.
#[cfg(test)]
mod built_packs {
    use super::*;

    #[test]
    #[ignore = "needs the built packs"]
    fn built_packs_match_the_catalog_and_install() {
        let Ok(dir) = std::env::var("QUILL_EMOJI_PACKS") else {
            return;
        };
        let root = std::env::temp_dir().join(format!("quill-emoji-built-{}", std::process::id()));
        for id in EmojiSetId::DOWNLOADABLE {
            let zip = std::fs::read(Path::new(&dir).join(format!("emoji-set-{}.zip", id.key())))
                .expect("pack");
            assert_eq!(zip.len() as u64, id.bytes(), "{id:?} size");
            let file = Path::new(&dir).join(format!("emoji-set-{}.zip", id.key()));
            assert_eq!(install_file(&root, &file), Ok(id), "{id:?} from a file");
            let pack = super::super::pack::SpritePack::load(&set_dir(&root, id)).expect("load");
            assert!(pack.len() >= 3900, "{id:?} has {} emoji", pack.len());
            for emoji in ["😀", "❤️", "👍🏽", "🇺🇸", "👨‍👩‍👧", "1️⃣"]
            {
                assert!(pack.lookup(emoji).is_some(), "{id:?} lacks {emoji}");
            }
        }
        let _ = std::fs::remove_dir_all(&root);
    }
}
