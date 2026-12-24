use crate::auth::{digest::encode_sha256_digest, lock::RwLockRecover};
use async_trait::async_trait;
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::{Arc, RwLock};
use thiserror::Error;
use uuid::Uuid;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Session {
    pub id: String,
    pub account_id: String,
    pub device_id: String,
    pub created_at: DateTime<Utc>,
    pub last_active: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    /// Set for an access without a browser. Such a session is only reachable
    /// with its bearer token, a browser session only with its cookie.
    #[serde(default)]
    pub access_name: Option<String>,
    #[serde(skip, default)]
    pub(crate) cookie_max_age_seconds: i64,
}

impl Session {
    pub fn is_expired(&self) -> bool {
        Utc::now() > self.expires_at
    }

    pub fn cookie_max_age_seconds(&self) -> i64 {
        self.cookie_max_age_seconds.max(0)
    }

    pub(crate) fn refresh_cookie_max_age(&mut self, now: DateTime<Utc>) {
        self.cookie_max_age_seconds = self
            .expires_at
            .signed_duration_since(now)
            .num_seconds()
            .max(0);
    }
}

pub const SESSION_TTL_ENV: &str = "AUTH_SESSION_TTL_SECONDS";
pub const DEFAULT_SESSION_TTL_SECONDS: i64 = 30 * 24 * 60 * 60;
pub const MIN_SESSION_TTL_SECONDS: i64 = 60 * 60;
pub const MAX_SESSION_TTL_SECONDS: i64 = 90 * 24 * 60 * 60;
/// An access is set up once and used unattended, so it lasts as long as any
/// session may.
pub const ACCESS_TTL_SECONDS: i64 = MAX_SESSION_TTL_SECONDS;
pub const MAX_ACCESSES_PER_ACCOUNT: usize = 20;
const ACCESS_ID_PREFIX: &str = "access:";

/// The stored id of an access. The token itself is never stored, and the id
/// does not open anything when it is presented as a cookie or as a token.
fn access_id(token: &str) -> String {
    let digest = Sha256::digest(token.as_bytes());
    format!("{ACCESS_ID_PREFIX}{}", encode_sha256_digest(digest))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SessionLifetime(Duration);

#[derive(Debug, Error, Eq, PartialEq)]
pub enum SessionLifetimeError {
    #[error("AUTH_SESSION_TTL_SECONDS must contain UTF-8 text")]
    NonUnicode,
    #[error("AUTH_SESSION_TTL_SECONDS must not be empty")]
    Empty,
    #[error("AUTH_SESSION_TTL_SECONDS must be an integer number of seconds: {0}")]
    Invalid(String),
    #[error("AUTH_SESSION_TTL_SECONDS must be between {min} and {max} seconds, got {value}")]
    OutOfRange { value: i64, min: i64, max: i64 },
}

impl SessionLifetime {
    pub fn from_seconds(seconds: i64) -> Result<Self, SessionLifetimeError> {
        if !(MIN_SESSION_TTL_SECONDS..=MAX_SESSION_TTL_SECONDS).contains(&seconds) {
            return Err(SessionLifetimeError::OutOfRange {
                value: seconds,
                min: MIN_SESSION_TTL_SECONDS,
                max: MAX_SESSION_TTL_SECONDS,
            });
        }
        Ok(Self(Duration::seconds(seconds)))
    }

    pub fn from_env() -> Result<Self, SessionLifetimeError> {
        match std::env::var(SESSION_TTL_ENV) {
            Ok(raw) => {
                let value = raw.trim();
                if value.is_empty() {
                    return Err(SessionLifetimeError::Empty);
                }
                let seconds = value
                    .parse::<i64>()
                    .map_err(|_| SessionLifetimeError::Invalid(raw))?;
                Self::from_seconds(seconds)
            }
            Err(std::env::VarError::NotPresent) => Self::from_seconds(DEFAULT_SESSION_TTL_SECONDS),
            Err(std::env::VarError::NotUnicode(_)) => Err(SessionLifetimeError::NonUnicode),
        }
    }

    pub fn duration(self) -> Duration {
        self.0
    }

    pub fn seconds(self) -> i64 {
        self.0.num_seconds()
    }
}

impl Default for SessionLifetime {
    fn default() -> Self {
        Self::from_seconds(DEFAULT_SESSION_TTL_SECONDS)
            .expect("default session lifetime must remain inside configured bounds")
    }
}

#[derive(Debug, Error)]
pub enum SessionBackendError {
    #[error("session backend unavailable")]
    Unavailable,
}

pub type SessionResult<T> = Result<T, SessionBackendError>;

#[derive(Clone)]
pub struct SessionStore {
    store: Arc<RwLock<HashMap<String, Session>>>,
    lifetime: SessionLifetime,
}

#[async_trait]
pub trait SessionOps: Send + Sync {
    async fn create(
        &self,
        account_id: String,
        existing_device_id: Option<String>,
    ) -> SessionResult<Session>;
    /// Counts and inserts in one step; `None` means the account already has
    /// `MAX_ACCESSES_PER_ACCOUNT` accesses.
    async fn create_access(
        &self,
        id: String,
        account_id: String,
        name: String,
    ) -> SessionResult<Option<Session>>;
    async fn get(&self, session_id: &str) -> SessionResult<Option<Session>>;
    async fn delete(&self, session_id: &str) -> SessionResult<()>;
    async fn touch(&self, session_id: &str) -> SessionResult<()>;
    async fn list_by_account(&self, account_id: &str) -> SessionResult<Vec<Session>>;
    async fn delete_by_device(&self, account_id: &str, device_id: &str) -> SessionResult<()>;
    async fn delete_all_by_account(&self, account_id: &str) -> SessionResult<()>;
}

#[derive(Clone)]
pub struct SessionBackend {
    inner: Arc<dyn SessionOps>,
}

impl Default for SessionBackend {
    fn default() -> Self {
        Self::new_in_memory()
    }
}

impl SessionBackend {
    pub fn new<T>(backend: T) -> Self
    where
        T: SessionOps + 'static,
    {
        Self {
            inner: Arc::new(backend),
        }
    }

    /// Build an in-memory backend with the compile-time default lifetime.
    /// Runtime environment configuration is parsed once at the application
    /// composition root and injected through `new_in_memory_with_lifetime`.
    pub fn new_in_memory() -> Self {
        Self::new(SessionStore::new())
    }

    pub fn new_in_memory_with_lifetime(lifetime: SessionLifetime) -> Self {
        Self::new(SessionStore::with_lifetime(lifetime))
    }

    pub async fn create(
        &self,
        account_id: String,
        existing_device_id: Option<String>,
    ) -> SessionResult<Session> {
        self.inner.create(account_id, existing_device_id).await
    }

    /// Sets up an access and returns its token, which is known only now.
    /// `None` means the account already has as many accesses as it may have.
    pub async fn create_access(
        &self,
        account_id: String,
        name: String,
    ) -> SessionResult<Option<(Session, String)>> {
        let token = format!("ct_{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
        let session = self
            .inner
            .create_access(access_id(&token), account_id, name)
            .await?;
        Ok(session.map(|session| (session, token)))
    }

    /// The browser session behind a cookie value.
    pub async fn get(&self, session_id: &str) -> SessionResult<Option<Session>> {
        let session = self.inner.get(session_id).await?;
        Ok(session.filter(|session| session.access_name.is_none()))
    }

    /// The access behind a bearer token.
    pub async fn get_access(&self, token: &str) -> SessionResult<Option<Session>> {
        let session = self.inner.get(&access_id(token)).await?;
        Ok(session.filter(|session| session.access_name.is_some()))
    }

    pub async fn delete_access(&self, token: &str) -> SessionResult<()> {
        self.inner.delete(&access_id(token)).await
    }

    pub async fn delete(&self, session_id: &str) -> SessionResult<()> {
        self.inner.delete(session_id).await
    }

    pub async fn touch(&self, session_id: &str) -> SessionResult<()> {
        self.inner.touch(session_id).await
    }

    pub async fn list_by_account(&self, account_id: &str) -> SessionResult<Vec<Session>> {
        self.inner.list_by_account(account_id).await
    }

    pub async fn delete_by_device(&self, account_id: &str, device_id: &str) -> SessionResult<()> {
        self.inner.delete_by_device(account_id, device_id).await
    }

    pub async fn delete_all_by_account(&self, account_id: &str) -> SessionResult<()> {
        self.inner.delete_all_by_account(account_id).await
    }
}

impl Default for SessionStore {
    fn default() -> Self {
        Self::new()
    }
}

impl SessionStore {
    /// Build a store with `SessionLifetime::default()`. This constructor does
    /// not read `AUTH_SESSION_TTL_SECONDS`; production startup validates that
    /// environment value once and injects the resulting lifetime explicitly.
    pub fn new() -> Self {
        Self::with_lifetime(SessionLifetime::default())
    }

    pub fn with_lifetime(lifetime: SessionLifetime) -> Self {
        Self {
            store: Arc::new(RwLock::new(HashMap::new())),
            lifetime,
        }
    }

    pub fn cleanup_expired(&self) {
        let mut store = self.store.write_recover();
        let now = Utc::now();
        store.retain(|_, session| session.expires_at > now);
    }

    pub fn create(&self, account_id: String, existing_device_id: Option<String>) -> Session {
        self.cleanup_expired();

        let session_id = Uuid::new_v4().to_string();
        let device_id = existing_device_id.unwrap_or_else(|| Uuid::new_v4().to_string());
        Self::insert(
            &mut self.store.write_recover(),
            session_id,
            account_id,
            device_id,
            None,
            self.lifetime.duration(),
        )
    }

    fn insert(
        store: &mut HashMap<String, Session>,
        id: String,
        account_id: String,
        device_id: String,
        access_name: Option<String>,
        lifetime: Duration,
    ) -> Session {
        let now = Utc::now();
        let session = Session {
            id: id.clone(),
            account_id,
            device_id,
            created_at: now,
            last_active: now,
            expires_at: now + lifetime,
            access_name,
            cookie_max_age_seconds: lifetime.num_seconds(),
        };

        store.insert(id, session.clone());

        session
    }

    pub fn get(&self, session_id: &str) -> Option<Session> {
        let session = {
            let store = self.store.read_recover();
            store.get(session_id).cloned()
        };

        match session {
            Some(mut session) if !session.is_expired() => {
                session.refresh_cookie_max_age(Utc::now());
                Some(session)
            }
            Some(_) => {
                let mut store = self.store.write_recover();
                store.remove(session_id);
                None
            }
            None => None,
        }
    }

    pub fn delete(&self, session_id: &str) {
        let mut store = self.store.write_recover();
        store.remove(session_id);
    }

    pub fn touch(&self, session_id: &str) {
        let now = Utc::now();

        // Optimistic read first to check if update is necessary
        let needs_update = {
            let store = self.store.read_recover();
            if let Some(session) = store.get(session_id) {
                // Only update if older than 5 minutes to prevent lock contention
                now.signed_duration_since(session.last_active) > Duration::minutes(5)
            } else {
                false
            }
        };

        if needs_update {
            let mut store = self.store.write_recover();
            if let Some(session) = store.get_mut(session_id) {
                session.last_active = now;
            }
        }
    }

    pub fn list_by_account(&self, account_id: &str) -> Vec<Session> {
        let store = self.store.read_recover();
        let now = Utc::now();
        store
            .values()
            .filter(|s| s.account_id == account_id && s.expires_at > now)
            .cloned()
            .map(|mut session| {
                session.refresh_cookie_max_age(now);
                session
            })
            .collect()
    }

    pub fn delete_by_device(&self, account_id: &str, device_id: &str) {
        let mut store = self.store.write_recover();
        store.retain(|_, s| !(s.account_id == account_id && s.device_id == device_id));
    }

    pub fn delete_all_by_account(&self, account_id: &str) {
        let mut store = self.store.write_recover();
        store.retain(|_, s| s.account_id != account_id);
    }
}

#[async_trait]
impl SessionOps for SessionStore {
    async fn create(
        &self,
        account_id: String,
        existing_device_id: Option<String>,
    ) -> SessionResult<Session> {
        Ok(SessionStore::create(self, account_id, existing_device_id))
    }

    async fn create_access(
        &self,
        id: String,
        account_id: String,
        name: String,
    ) -> SessionResult<Option<Session>> {
        self.cleanup_expired();
        let mut store = self.store.write_recover();
        let accesses = store
            .values()
            .filter(|session| session.account_id == account_id && session.access_name.is_some());
        if accesses.count() >= MAX_ACCESSES_PER_ACCOUNT {
            return Ok(None);
        }
        Ok(Some(Self::insert(
            &mut store,
            id,
            account_id,
            Uuid::new_v4().to_string(),
            Some(name),
            Duration::seconds(ACCESS_TTL_SECONDS),
        )))
    }

    async fn get(&self, session_id: &str) -> SessionResult<Option<Session>> {
        Ok(SessionStore::get(self, session_id))
    }

    async fn delete(&self, session_id: &str) -> SessionResult<()> {
        SessionStore::delete(self, session_id);
        Ok(())
    }

    async fn touch(&self, session_id: &str) -> SessionResult<()> {
        SessionStore::touch(self, session_id);
        Ok(())
    }

    async fn list_by_account(&self, account_id: &str) -> SessionResult<Vec<Session>> {
        Ok(SessionStore::list_by_account(self, account_id))
    }

    async fn delete_by_device(&self, account_id: &str, device_id: &str) -> SessionResult<()> {
        SessionStore::delete_by_device(self, account_id, device_id);
        Ok(())
    }

    async fn delete_all_by_account(&self, account_id: &str) -> SessionResult<()> {
        SessionStore::delete_all_by_account(self, account_id);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_produces_session_with_correct_account_id() {
        let store = SessionStore::new();
        let session = store.create("account-42".to_string(), None);
        assert_eq!(session.account_id, "account-42");
    }

    #[test]
    fn create_produces_unique_session_ids() {
        let store = SessionStore::new();
        let s1 = store.create("a".to_string(), None);
        let s2 = store.create("b".to_string(), None);
        assert_ne!(s1.id, s2.id);
    }

    #[test]
    fn create_preserves_device_id() {
        let store = SessionStore::new();
        let s1 = store.create("a".to_string(), Some("dev-123".to_string()));
        assert_eq!(s1.device_id, "dev-123");
    }

    #[test]
    fn get_returns_created_session() {
        let store = SessionStore::new();
        let session = store.create("account-1".to_string(), None);
        let retrieved = store.get(&session.id);
        assert!(retrieved.is_some());
        assert_eq!(retrieved.unwrap().account_id, "account-1");
    }

    #[test]
    fn get_returns_none_for_unknown_id() {
        let store = SessionStore::new();
        assert!(store.get("nonexistent-id").is_none());
    }

    #[test]
    fn delete_removes_session() {
        let store = SessionStore::new();
        let session = store.create("account-1".to_string(), None);
        store.delete(&session.id);
        assert!(store.get(&session.id).is_none());
    }

    #[test]
    fn list_by_account_returns_sessions() {
        let store = SessionStore::new();
        let _ = store.create("acc-1".to_string(), None);
        let _ = store.create("acc-1".to_string(), None);
        let _ = store.create("acc-2".to_string(), None);

        let sessions = store.list_by_account("acc-1");
        assert_eq!(sessions.len(), 2);
    }

    #[test]
    fn delete_by_device_removes_correct_sessions() {
        let store = SessionStore::new();
        let _s1 = store.create("acc-1".to_string(), Some("dev-A".to_string()));
        let _s2 = store.create("acc-1".to_string(), Some("dev-A".to_string()));
        let s3 = store.create("acc-1".to_string(), Some("dev-B".to_string()));

        store.delete_by_device("acc-1", "dev-A");

        let sessions = store.list_by_account("acc-1");
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].id, s3.id);
    }

    #[test]
    fn delete_all_by_account_removes_only_that_account() {
        let store = SessionStore::new();
        let _s1 = store.create("acc-1".to_string(), None);
        let _s2 = store.create("acc-1".to_string(), None);
        let s3 = store.create("acc-2".to_string(), None);

        store.delete_all_by_account("acc-1");

        assert_eq!(store.list_by_account("acc-1").len(), 0);
        assert_eq!(store.list_by_account("acc-2").len(), 1);
        assert!(store.get(&s3.id).is_some());
    }

    #[test]
    fn session_expires_at_uses_default_lifetime() {
        let store = SessionStore::with_lifetime(SessionLifetime::default());
        let before = Utc::now();
        let session = store.create("account-1".to_string(), None);
        let after = Utc::now();

        let expected_min = before + Duration::seconds(DEFAULT_SESSION_TTL_SECONDS);
        let expected_max = after + Duration::seconds(DEFAULT_SESSION_TTL_SECONDS);

        assert!(session.expires_at >= expected_min);
        assert!(session.expires_at <= expected_max);
    }

    #[test]
    fn configured_session_lifetime_is_used() {
        let lifetime = SessionLifetime::from_seconds(7_200).unwrap();
        let store = SessionStore::with_lifetime(lifetime);
        let before = Utc::now();
        let session = store.create("account-1".to_string(), None);
        let after = Utc::now();

        assert!(session.expires_at >= before + Duration::seconds(7_200));
        assert!(session.expires_at <= after + Duration::seconds(7_200));
    }

    #[test]
    fn session_lifetime_accepts_documented_bounds() {
        assert_eq!(
            SessionLifetime::from_seconds(MIN_SESSION_TTL_SECONDS)
                .unwrap()
                .seconds(),
            MIN_SESSION_TTL_SECONDS
        );
        assert_eq!(
            SessionLifetime::from_seconds(MAX_SESSION_TTL_SECONDS)
                .unwrap()
                .seconds(),
            MAX_SESSION_TTL_SECONDS
        );
    }

    #[test]
    fn session_lifetime_rejects_values_outside_bounds() {
        assert_eq!(
            SessionLifetime::from_seconds(MIN_SESSION_TTL_SECONDS - 1),
            Err(SessionLifetimeError::OutOfRange {
                value: MIN_SESSION_TTL_SECONDS - 1,
                min: MIN_SESSION_TTL_SECONDS,
                max: MAX_SESSION_TTL_SECONDS,
            })
        );
        assert_eq!(
            SessionLifetime::from_seconds(MAX_SESSION_TTL_SECONDS + 1),
            Err(SessionLifetimeError::OutOfRange {
                value: MAX_SESSION_TTL_SECONDS + 1,
                min: MIN_SESSION_TTL_SECONDS,
                max: MAX_SESSION_TTL_SECONDS,
            })
        );
    }

    #[test]
    fn get_removes_expired_session_from_store() {
        let store = SessionStore::with_lifetime(SessionLifetime::default());
        let session_id = "expired-session".to_string();
        let now = Utc::now();
        store.store.write_recover().insert(
            session_id.clone(),
            Session {
                id: session_id.clone(),
                account_id: "account-1".to_string(),
                device_id: "device-1".to_string(),
                created_at: now - Duration::hours(2),
                last_active: now - Duration::hours(2),
                expires_at: now - Duration::hours(1),
                access_name: None,
                cookie_max_age_seconds: 0,
            },
        );

        assert!(store.get(&session_id).is_none());
        assert!(!store.store.read_recover().contains_key(&session_id));
    }

    #[test]
    fn is_expired_returns_false_for_new_session() {
        let store = SessionStore::new();
        let session = store.create("account-1".to_string(), None);
        assert!(!session.is_expired());
    }
}

#[cfg(test)]
mod poison_recovery_tests {
    use super::*;
    use std::sync::Arc;
    use std::thread;

    fn poison_write_lock(lock: &Arc<RwLock<std::collections::HashMap<String, Session>>>) {
        let l = Arc::clone(lock);
        let _ = thread::spawn(move || {
            let _guard = l.write().unwrap();
            panic!("intentional poison");
        })
        .join();
    }

    #[test]
    fn session_store_recovers_from_poisoned_lock() {
        let store = SessionStore::new();
        let s1 = store.create("acc-1".to_string(), None);

        poison_write_lock(&store.store);
        assert!(store.store.write().is_err(), "lock should be poisoned");

        // create() must succeed after recovery.
        let s2 = store.create("acc-2".to_string(), None);
        assert_ne!(s1.id, s2.id);

        // Lock must be healthy after recovery.
        assert!(
            store.store.read().is_ok(),
            "lock should be healthy after recovery"
        );

        // Both sessions retrievable.
        assert!(store.get(&s1.id).is_some());
        assert!(store.get(&s2.id).is_some());
    }

    #[test]
    fn cleanup_expired_recovers_from_poisoned_lock() {
        let store = SessionStore::new();
        store.create("acc-1".to_string(), None);

        poison_write_lock(&store.store);

        // cleanup_expired must not panic on a poisoned lock.
        store.cleanup_expired();

        assert!(
            store.store.read().is_ok(),
            "lock should be healthy after cleanup recovery"
        );
    }
}
