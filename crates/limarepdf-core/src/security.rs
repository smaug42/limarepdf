//! Password protection (RC4-40, RC4-128, AES-128, AES-256) applied when a document is written.

use crate::{Pdf, Result};
use lopdf::encryption::crypt_filters::{Aes128CryptFilter, Aes256CryptFilter, CryptFilter};
use lopdf::{Document, EncryptionState, EncryptionVersion, Object, Permissions};
use std::collections::BTreeMap;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cipher {
    Rc4_40,
    Rc4_128,
    Aes128,
    Aes256,
}

/// Which actions remain allowed for users who open the file with the user password.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Restrictions {
    pub print: bool,
    pub print_high_quality: bool,
    pub modify: bool,
    pub copy: bool,
    pub annotate: bool,
    pub fill_forms: bool,
    pub assemble: bool,
}

impl Default for Restrictions {
    fn default() -> Self {
        Self {
            print: true,
            print_high_quality: true,
            modify: true,
            copy: true,
            annotate: true,
            fill_forms: true,
            assemble: true,
        }
    }
}

impl Restrictions {
    fn flags(&self) -> Permissions {
        let mut p = Permissions::empty();
        p.set(Permissions::PRINTABLE, self.print);
        p.set(
            Permissions::PRINTABLE_IN_HIGH_QUALITY,
            self.print && self.print_high_quality,
        );
        p.set(Permissions::MODIFIABLE, self.modify);
        p.set(Permissions::COPYABLE, self.copy);
        p.set(Permissions::ANNOTABLE, self.annotate);
        p.set(Permissions::FILLABLE, self.fill_forms);
        p.set(Permissions::ASSEMBLABLE, self.assemble);
        p
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Encryption {
    /// The open password; empty for a document that opens without one.
    pub user_password: String,
    /// The permissions password; empty for none, and then a random one, kept nowhere, is
    /// written each time ([`Encryption::state`]).
    pub owner_password: String,
    pub cipher: Cipher,
    pub restrictions: Restrictions,
}

impl Encryption {
    /// What lopdf encrypts `doc` with. An empty permissions password is never written: the
    /// file would open with the empty password whatever its open password, as its owner,
    /// whom the permissions don't bind. A random one is written in its place.
    pub(crate) fn state(&self, doc: &Document) -> Result<EncryptionState> {
        let perms = self.restrictions.flags();
        let random;
        let o = match self.owner_password.as_str() {
            "" => {
                random = random_password()?;
                random.as_str()
            }
            o => o,
        };
        let u = self.user_password.as_str();
        let version = match self.cipher {
            Cipher::Rc4_40 => EncryptionVersion::V1 {
                document: doc,
                owner_password: o,
                user_password: u,
                permissions: perms,
            },
            Cipher::Rc4_128 => EncryptionVersion::V2 {
                document: doc,
                owner_password: o,
                user_password: u,
                key_length: 128,
                permissions: perms,
            },
            Cipher::Aes128 => {
                let f: Arc<dyn CryptFilter> = Arc::new(Aes128CryptFilter);
                return Ok(EncryptionState::try_from(EncryptionVersion::V4 {
                    document: doc,
                    encrypt_metadata: true,
                    crypt_filters: BTreeMap::from([(b"StdCF".to_vec(), f)]),
                    stream_filter: b"StdCF".to_vec(),
                    string_filter: b"StdCF".to_vec(),
                    owner_password: o,
                    user_password: u,
                    permissions: perms,
                })?);
            }
            Cipher::Aes256 => {
                let f: Arc<dyn CryptFilter> = Arc::new(Aes256CryptFilter);
                let key = crate::pkcs12::random::<32>()?;
                return Ok(EncryptionState::try_from(EncryptionVersion::V5 {
                    encrypt_metadata: true,
                    crypt_filters: BTreeMap::from([(b"StdCF".to_vec(), f)]),
                    file_encryption_key: &key,
                    stream_filter: b"StdCF".to_vec(),
                    string_filter: b"StdCF".to_vec(),
                    owner_password: o,
                    user_password: u,
                    permissions: perms,
                })?);
            }
        };
        Ok(EncryptionState::try_from(version)?)
    }
}

/// A password nobody is told: 32 hexadecimal digits from the system's random source (128
/// bits), which every cipher's password rules take whole.
fn random_password() -> Result<String> {
    let bytes = crate::pkcs12::random::<16>()?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

impl Pdf {
    /// Protect the document with passwords when it is next saved (`None` removes protection).
    pub fn set_encryption(&mut self, enc: Option<Encryption>) {
        self.encryption = enc;
    }

    /// Whether `password` is the permissions password of the password-protected file this
    /// was read from (#251). Checked against its encryption dictionary, rebuilt from what
    /// was read (lopdf keeps no copy once it has decrypted the file) with its identifier.
    pub fn is_permissions_password(&self, password: &str) -> bool {
        let Some(dict) = (self.doc.encryption_state.as_ref()).and_then(|s| s.encode().ok()) else {
            return false;
        };
        let mut d = Document::new();
        let id = d.add_object(dict);
        d.trailer.set("Encrypt", Object::Reference(id));
        if let Ok(file_id) = self.doc.trailer.get(b"ID") {
            d.trailer.set("ID", file_id.clone());
        }
        d.authenticate_owner_password(password).is_ok()
    }

    /// The security settings of the password-protected file this was read from, and its
    /// security handler's revision, when they bind: unless `password` is its permissions
    /// password. `None` for a file that wasn't protected.
    pub(crate) fn binding_permissions(&self, password: Option<&str>) -> Option<(Permissions, i64)> {
        let state = self.doc.encryption_state.as_ref()?;
        if password.is_some_and(|p| self.is_permissions_password(p)) {
            return None;
        }
        Some((state.permissions(), state.revision()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::incremental::tests::{protected, protected_with, CIPHERS};

    /// The permissions password is told from the open password, with each cipher, and in a
    /// file that opens without a password (#251).
    #[test]
    fn the_permissions_password_is_known() {
        for cipher in CIPHERS {
            let p = Pdf::from_bytes(&protected(cipher, "open"), Some("open")).unwrap();
            assert!(p.is_permissions_password("owner"), "{cipher:?}");
            assert!(!p.is_permissions_password("open"), "{cipher:?}");
            assert!(!p.is_permissions_password("other"), "{cipher:?}");
            let p = Pdf::from_bytes(&protected(cipher, ""), None).unwrap();
            assert!(p.is_permissions_password("owner"), "{cipher:?}");
            assert!(!p.is_permissions_password(""), "{cipher:?}");
        }
        assert!(!Pdf::new().is_permissions_password("owner"));
    }

    /// A protected document written in full keeping its protection opens with the same
    /// passwords, with the same settings binding, which its permissions password lifts; a
    /// save writes it without (#251).
    #[test]
    fn a_whole_write_keeps_the_protection_it_was_read_with() {
        let settings = Restrictions {
            print: false,
            modify: false,
            ..Default::default()
        };
        for cipher in CIPHERS {
            let original = protected_with(cipher, "open", settings);
            let mut p = Pdf::from_bytes(&original, Some("open")).unwrap();
            let was = p.binding_permissions(Some("open")).unwrap();
            let kept = p.to_bytes_keeping_protection().unwrap();
            let e = Pdf::from_bytes(&kept, None).err().expect("protected");
            assert!(
                e.downcast_ref::<crate::NeedsPassword>().is_some(),
                "{cipher:?}"
            );
            for password in ["open", "owner"] {
                let back = Pdf::from_bytes(&kept, Some(password)).unwrap();
                assert_eq!(back.page_count(), 1, "{cipher:?}");
                assert!(back.is_permissions_password("owner"), "{cipher:?}");
                assert_eq!(
                    back.binding_permissions(Some("open")),
                    Some(was),
                    "{cipher:?}"
                );
                assert_eq!(back.binding_permissions(Some("owner")), None, "{cipher:?}");
            }
            let (allowed, _) = was;
            assert!(!allowed.contains(Permissions::PRINTABLE), "{cipher:?}");
            assert!(!allowed.contains(Permissions::MODIFIABLE), "{cipher:?}");
            let saved = p.to_bytes().unwrap();
            assert!(
                !Pdf::from_bytes(&saved, None).unwrap().encrypted(),
                "{cipher:?}"
            );
        }
    }
}
