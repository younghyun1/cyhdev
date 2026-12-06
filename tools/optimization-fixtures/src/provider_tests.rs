use std::process::Command;

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use ring::signature::{RSA_PKCS1_2048_8192_SHA256, RsaPublicKeyComponents};

use super::*;

/// The prepared runtime's key comes from `openssl genrsa -traditional`; the provider must
/// load it, publish its public half, and sign tokens that the public half verifies.
#[tokio::test]
async fn openssl_pkcs1_key_signs_tokens_its_jwk_verifies() -> anyhow::Result<()> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("oidc-key.pem");
    let status = Command::new("openssl")
        .args(["genrsa", "-traditional", "-out"])
        .arg(&path)
        .arg("2048")
        .status()?;
    anyhow::ensure!(status.success(), "openssl genrsa failed");
    let provider = Provider {
        key: Provider::from_pem(&std::fs::read_to_string(&path)?)?,
        codes: Mutex::new(BTreeMap::new()),
    };
    let jwk = provider.jwk();
    assert_eq!(jwk["kid"], KEY_ID);
    let decode = |member: &str| match jwk[member].as_str() {
        Some(value) => Ok(URL_SAFE_NO_PAD.decode(value)?),
        None => Err(anyhow::anyhow!("JWK lacks {member}")),
    };
    let public = RsaPublicKeyComponents {
        n: decode("n")?,
        e: decode("e")?,
    };
    let message = b"header.payload";
    let mut signature = vec![0; provider.key.public().modulus_len()];
    provider
        .key
        .sign(
            &RSA_PKCS1_SHA256,
            &SystemRandom::new(),
            message,
            &mut signature,
        )
        .map_err(|error| anyhow::anyhow!("{error}"))?;
    public
        .verify(&RSA_PKCS1_2048_8192_SHA256, message, &signature)
        .map_err(|error| anyhow::anyhow!("{error}"))?;
    assert!(Provider::from_pem("not a key").is_err());
    Ok(())
}
