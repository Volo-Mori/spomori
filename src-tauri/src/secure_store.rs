use keyring::Entry;
use spomori_core::error::CoreError;
use spomori_core::ports::SecureStore;

const SERVICE_NAME: &str = "app.spomori.desktop";

pub struct KeyringSecureStore;

impl SecureStore for KeyringSecureStore {
    fn get_secret(&self, key: &str) -> Result<Option<String>, CoreError> {
        let entry = Entry::new(SERVICE_NAME, key)
            .map_err(|e| CoreError::Internal(format!("keyring init: {e}")))?;
        match entry.get_password() {
            Ok(pw) => Ok(Some(pw)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(CoreError::Internal(format!("keyring get: {e}"))),
        }
    }

    fn set_secret(&self, key: &str, value: &str) -> Result<(), CoreError> {
        let entry = Entry::new(SERVICE_NAME, key)
            .map_err(|e| CoreError::Internal(format!("keyring init: {e}")))?;
        entry
            .set_password(value)
            .map_err(|e| CoreError::Internal(format!("keyring set: {e}")))
    }

    fn delete_secret(&self, key: &str) -> Result<(), CoreError> {
        let entry = Entry::new(SERVICE_NAME, key)
            .map_err(|e| CoreError::Internal(format!("keyring init: {e}")))?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(CoreError::Internal(format!("keyring delete: {e}"))),
        }
    }
}
