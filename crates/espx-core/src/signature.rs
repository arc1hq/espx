use crate::error::Error;
use minisign_verify::{PublicKey, Signature};
use std::fs;
use std::io::Read;
use std::path::Path;

pub const PUBLIC_KEY: &str = "RWTox3xgMCp93HqVQ/j9m4/fzGUwLrGpkBYgfduLhiPiHLS2oAyCiye3";

pub const KEY_ID: &str = "DC7D2A30607CC7E8";

pub fn trusted_comment(version: &str, file: &str) -> String {
    format!("espx {version} {file}")
}

pub fn verify(path: &Path, signature: &str, version: &str) -> Result<(), Error> {
    verify_with(PUBLIC_KEY, path, signature, version)
}

pub fn verify_with(key: &str, path: &Path, signature: &str, version: &str) -> Result<(), Error> {
    let file = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let invalid = |reason: String| Error::SignatureInvalid {
        file: file.clone(),
        reason,
    };
    let key = PublicKey::from_base64(key).map_err(|error| invalid(error.to_string()))?;
    let signature = Signature::decode(signature)
        .map_err(|error| invalid(format!("the signature does not decode: {error}")))?;
    let mut verifier = key
        .verify_stream(&signature)
        .map_err(|error| invalid(error.to_string()))?;
    let mut reader = fs::File::open(path)?;
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        verifier.update(&buffer[..read]);
    }
    verifier
        .finalize()
        .map_err(|error| invalid(error.to_string()))?;
    let expected = trusted_comment(version, &file);
    if signature.trusted_comment() != expected {
        return Err(invalid(format!(
            "it was signed as `{}`, not `{expected}`",
            signature.trusted_comment()
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    const TEST_KEY: &str = include_str!("../../../tests/fixtures/release/test-key.pub");

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/release")
            .join(name)
    }

    fn test_key() -> &'static str {
        TEST_KEY.lines().nth(1).unwrap().trim()
    }

    fn signature_of(name: &str) -> String {
        fs::read_to_string(fixture(&format!("{name}.minisig"))).unwrap()
    }

    const ARCHIVE: &str = "espx-9.9.9-aarch64-apple-darwin.tar.gz";

    #[test]
    fn a_release_file_verifies_against_its_key_and_comment() {
        verify_with(
            test_key(),
            &fixture(ARCHIVE),
            &signature_of(ARCHIVE),
            "9.9.9",
        )
        .unwrap();
    }

    #[test]
    fn the_release_key_rejects_a_file_signed_by_another_key() {
        let error = verify(&fixture(ARCHIVE), &signature_of(ARCHIVE), "9.9.9").unwrap_err();
        assert!(matches!(error, Error::SignatureInvalid { .. }), "{error}");
    }

    #[test]
    fn a_signature_for_another_version_is_refused() {
        let error = verify_with(
            test_key(),
            &fixture(ARCHIVE),
            &signature_of(ARCHIVE),
            "9.9.8",
        )
        .unwrap_err();
        assert!(error.to_string().contains("espx 9.9.8"), "{error}");
    }

    #[test]
    fn a_tampered_file_is_refused() {
        let dir = std::env::temp_dir().join(format!("espx-signature-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let copy = dir.join(ARCHIVE);
        let mut bytes = fs::read(fixture(ARCHIVE)).unwrap();
        bytes[0] ^= 1;
        fs::write(&copy, bytes).unwrap();
        let error = verify_with(test_key(), &copy, &signature_of(ARCHIVE), "9.9.9").unwrap_err();
        assert!(matches!(error, Error::SignatureInvalid { .. }));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_garbled_signature_is_refused() {
        let error =
            verify_with(test_key(), &fixture(ARCHIVE), "not a signature", "9.9.9").unwrap_err();
        assert!(matches!(error, Error::SignatureInvalid { .. }));
    }

    #[test]
    fn the_compiled_key_has_its_id() {
        assert!(PublicKey::from_base64(PUBLIC_KEY).is_ok());
        assert_eq!(KEY_ID.len(), 16);
    }
}
