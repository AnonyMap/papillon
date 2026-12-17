//! Sealed values live in the evaluator, including between saves. Only the server
//! installs a key. Browser-only samples have no trusted place to keep one.
use crate::{ExprError, Result};
use std::sync::Arc;

pub const MASK: &str = "********";
pub(crate) const TAG: &str = "$encryptedText";

/// Process monitors also return raw state (including multi-instance items).
/// Leave its JSON shape intact except for sealed values.
pub fn masked(mut value: serde_json::Value) -> serde_json::Value {
    use serde_json::Value as J;
    fn visit(v: &mut J) {
        match v {
            J::Object(m) if m.get(TAG).is_some_and(J::is_string) => *v = J::String(MASK.into()),
            J::Object(m) => m.values_mut().for_each(visit),
            J::Array(a) => a.iter_mut().for_each(visit),
            _ => {}
        }
    }
    visit(&mut value);
    value
}

#[derive(Clone)]
pub struct EncryptedText(pub(crate) Arc<str>);

impl std::fmt::Debug for EncryptedText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(MASK) }
}

#[cfg(not(target_arch = "wasm32"))]
pub use native::{configure, Rotation};

#[cfg(not(target_arch = "wasm32"))]
#[allow(deprecated)] // ring exposes this primitive through its legacy module.
pub(crate) fn equal(a: &str, b: &str) -> bool {
    ring::constant_time::verify_slices_are_equal(a.as_bytes(), b.as_bytes()).is_ok()
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn equal(_: &str, _: &str) -> bool { false }

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use super::*;
    use base64::{engine::general_purpose::STANDARD, Engine};
    use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM};
    use ring::rand::{SecureRandom, SystemRandom};
    use sha2::{Digest, Sha256};
    use std::sync::OnceLock;

    static KEY: OnceLock<LessSafeKey> = OnceLock::new();
    const CONTEXT: &[u8] = b"Papillon EncryptedText v1";

    const VERSION: u8 = 1;

    fn derive(secret: &str) -> LessSafeKey {
        let bytes = Sha256::new().chain_update(CONTEXT).chain_update(secret.as_bytes()).finalize();
        LessSafeKey::new(UnboundKey::new(&AES_256_GCM, &bytes).expect("SHA-256 supplies a 256-bit key"))
    }

    pub fn configure(secret: &str) {
        if secret.len() >= 16 { KEY.get_or_init(|| derive(secret)); }
    }

    /// Offline maintenance only. Keep the installed read key unchanged until restart.
    pub struct Rotation(LessSafeKey);

    impl Rotation {
        pub fn new(next: &str) -> Result<Self> {
            if next.len() < 16 { return Err(ExprError::new("New secret.key is too short")) }
            Ok(Self(derive(next)))
        }

        pub fn rewrap(&self, value: &EncryptedText) -> Result<EncryptedText> {
            EncryptedText::seal_with(&self.0, &value.open()?)
        }
    }

    fn key() -> Result<&'static LessSafeKey> {
        KEY.get().ok_or_else(|| ExprError::new("Encrypted Text needs secret.key"))
    }

    impl EncryptedText {
        pub(crate) fn seal(text: &str) -> Result<Self> {
            Self::seal_with(key()?, text)
        }

        fn seal_with(key: &LessSafeKey, text: &str) -> Result<Self> {
            let mut nonce = [0; 12];
            let failure = |_| ExprError::new("Could not encrypt Encrypted Text");
            SystemRandom::new().fill(&mut nonce).map_err(failure)?;
            let mut body = text.as_bytes().to_vec();
            key.seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), Aad::from(CONTEXT), &mut body).map_err(failure)?;
            Ok(Self(STANDARD.encode([&[VERSION], nonce.as_slice(), &body].concat()).into()))
        }

        /// For equality and the value slot of an authorized password control only.
        pub fn open(&self) -> Result<String> {
            let failure = || ExprError::new("Could not read Encrypted Text. Check secret.key on every node");
            let mut bytes = STANDARD.decode(self.0.as_bytes()).map_err(|_| failure())?;
            let Some((&mut VERSION, bytes)) = bytes.split_first_mut() else { return Err(failure()) };
            let (nonce, body) = bytes.split_at_mut_checked(12).ok_or_else(failure)?;
            let nonce = Nonce::try_assume_unique_for_key(nonce).map_err(|_| failure())?;
            let plain = key()?.open_in_place(nonce, Aad::from(CONTEXT), body).map_err(|_| failure())?;
            String::from_utf8(plain.to_vec()).map_err(|_| failure())
        }
    }
}

#[cfg(target_arch = "wasm32")]
impl EncryptedText {
    pub(crate) fn seal(_: &str) -> Result<Self> { Err(ExprError::new("Encrypted Text requires a server")) }
    pub fn open(&self) -> Result<String> { Err(ExprError::new("Encrypted Text requires a server")) }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::{Ctx, Env, NullHost, Value};
    use serde_json::json;

    #[test]
    fn sealed_round_trip_and_authentication() {
        configure("isolated expression engine test key");
        let plain = "Päss & <key> 42";
        let seal = || Value::text(plain).cast("{http://www.appian.com/ae/types/2009}EncryptedText").unwrap();
        let x = seal();
        let mut data = x.to_storage();
        assert_ne!(data, seal().to_storage());
        assert!(!format!("{x:?} {data}").contains(plain));
        assert_eq!(Value::from_json(&data), Value::text(MASK));
        let restored = Value::from_storage(&data);
        assert_eq!(restored.to_json(), json!(MASK));
        assert_eq!(restored.to_plain_json(), json!(MASK));
        assert_eq!(restored.clone().coerce("Text").unwrap(), restored);
        assert_eq!(restored.cast("Text").unwrap(), Value::text(MASK));
        let forged = Value::map([(TAG.into(), Value::text(data[TAG].as_str().unwrap()))].into());
        assert_eq!(Value::from_storage(&forged.to_storage()), Value::text(MASK));
        assert_eq!(Value::list(vec![restored.clone()]).to_json(), json!([MASK]));
        let env = Env::root();
        env.set("ri", "secret", restored);
        env.set("ri", "again", seal());
        env.set("ri", "check", Value::text(plain));
        let ctx = Ctx::new(&NullHost);
        for expr in ["ri!secret = ri!again", "ri!check = ri!secret", "ri!secret = ri!check",
            "ri!secret <> lower(ri!check)", "ri!secret <> text(ri!secret)"] {
            assert_eq!(ctx.run(expr, &env).unwrap(), Value::Bool(true), "{expr}");
        }
        assert_eq!(ctx.run("text(ri!secret, \"0.00\")", &env).unwrap(), Value::text(MASK));
        let compare = |n| format!("a!forEach(items:enumerate({n}),expression:ri!secret=text(fv!item))");
        assert!(Ctx::new(&NullHost).run(&compare(20), &env).is_ok());
        for expr in [compare(21), "ri!secret = a!forEach(enumerate(21),text(fv!item))".into(),
            "a!forEach(enumerate(11),ri!again=ri!secret)".into()] {
            let err = Ctx::new(&NullHost).run(&expr, &env).unwrap_err();
            assert!(err.to_string().contains("20 decryptions"), "{err}");
        }
        use base64::{engine::general_purpose::STANDARD, Engine};
        let mut bytes = STANDARD.decode(data[TAG].as_str().unwrap()).unwrap();
        assert_eq!(bytes[0], 1);
        bytes[0] = 2;
        let unknown = STANDARD.encode(&bytes);
        bytes[0] = 1;
        *bytes.last_mut().unwrap() ^= 1;
        let corrupt = STANDARD.encode(&bytes);
        for bad in [unknown.as_str(), corrupt.as_str(), "AA==", "invalid"] {
            data[TAG] = json!(bad);
            env.set("ri", "secret", Value::from_storage(&data));
            assert!(ctx.run("ri!secret = ri!check", &env).is_err());
        }
    }
}
