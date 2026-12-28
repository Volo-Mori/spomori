use std::collections::HashMap;
use std::sync::Mutex;

use crate::error::CoreError;

pub trait SecureStore: Send + Sync {
    fn get_secret(&self, key: &str) -> Result<Option<String>, CoreError>;
    fn set_secret(&self, key: &str, value: &str) -> Result<(), CoreError>;
    fn delete_secret(&self, key: &str) -> Result<(), CoreError>;
}

/// In-memory SecureStore useful for tests or headless fallbacks.
#[derive(Default)]
pub struct MemorySecureStore {
    inner: Mutex<HashMap<String, String>>,
}

impl SecureStore for MemorySecureStore {
    fn get_secret(&self, key: &str) -> Result<Option<String>, CoreError> {
        Ok(self.inner.lock().unwrap().get(key).cloned())
    }

    fn set_secret(&self, key: &str, value: &str) -> Result<(), CoreError> {
        self.inner
            .lock()
            .unwrap()
            .insert(key.to_string(), value.to_string());
        Ok(())
    }

    fn delete_secret(&self, key: &str) -> Result<(), CoreError> {
        self.inner.lock().unwrap().remove(key);
        Ok(())
    }
}
