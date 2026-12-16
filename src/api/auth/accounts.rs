use crate::infra::database::Failure;
use axum_login::{AuthUser, AuthnBackend};
use deadpool_postgres::Pool;
use sha2::{Digest, Sha256};
use tokio::io::{stdin, AsyncReadExt};

#[derive(Clone)]
pub(super) struct User {
    pub(super) email: String,
    password_hash: String,
    session_hash: [u8; 32],
}

impl std::fmt::Debug for User {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("User")
            .field("email", &self.email)
            .finish()
    }
}

impl AuthUser for User {
    type Id = String;

    fn id(&self) -> Self::Id {
        self.email.clone()
    }

    fn session_auth_hash(&self) -> &[u8] {
        &self.session_hash
    }
}

#[derive(Clone)]
pub(super) struct Accounts {
    pub(super) pool: Pool,
    pub(super) dummy_hash: String,
}

#[derive(serde::Deserialize)]
pub(super) struct Credentials {
    pub(super) email: String,
    pub(super) password: String,
}

impl AuthnBackend for Accounts {
    type User = User;
    type Credentials = Credentials;
    type Error = std::io::Error;

    async fn get_user(&self, email: &String) -> Result<Option<User>, Self::Error> {
        let db = self.pool.get().await.map_err(std::io::Error::other)?;
        let row = db
            .query_opt(
                "SELECT password_hash FROM dc_auth_users WHERE email=$1",
                &[email],
            )
            .await
            .map_err(std::io::Error::other)?;
        Ok(row.map(|row| {
            let password_hash: String = row.get(0);
            User {
                email: email.clone(),
                session_hash: Sha256::digest(password_hash.as_bytes()).into(),
                password_hash,
            }
        }))
    }

    async fn authenticate(&self, credentials: Credentials) -> Result<Option<User>, Self::Error> {
        let user = self.get_user(&credentials.email).await?;
        let hash = user
            .as_ref()
            .map_or(&self.dummy_hash, |user| &user.password_hash);
        let matches = verify(credentials.password, hash.clone())
            .await
            .map_err(std::io::Error::other)?;
        Ok(user.filter(|_| matches))
    }
}

pub(in crate::api) fn email(value: &str) -> Option<String> {
    let value = value.trim();
    let (local, domain) = value.split_once('@')?;
    if value.len() > 254
        || local.is_empty()
        || !value.bytes().all(|byte| byte.is_ascii_graphic())
        || domain.contains('@')
        || !domain.split('.').all(|label| {
            !label.is_empty()
                && label
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        })
        || !domain.contains('.')
    {
        return None;
    }
    Some(value.to_ascii_lowercase())
}

pub(super) fn valid_password_input(password: &str) -> bool {
    (1..=256).contains(&password.len()) && !password.contains(['\r', '\n', '\0'])
}

pub(super) const PASSWORD_REQUIREMENTS: &str =
    "Use at least 6 characters and at most 256 UTF-8 bytes on one line";

pub(super) fn valid_new_password(password: &str) -> bool {
    valid_password_input(password) && password.chars().count() >= 6
}

pub(super) async fn make_hash(password: String) -> Result<String, Failure> {
    Ok(tokio::task::spawn_blocking(move || password_auth::generate_hash(password)).await?)
}

async fn verify(password: String, hash: String) -> Result<bool, tokio::task::JoinError> {
    tokio::task::spawn_blocking(move || password_auth::verify_password(password, &hash).is_ok())
        .await
}

pub(super) async fn update_password(
    accounts: &Accounts,
    user: User,
    current: String,
    new: String,
) -> Result<bool, Failure> {
    if !verify(current, user.password_hash.clone()).await? {
        return Ok(false);
    }
    let hash = make_hash(new).await?;
    let db = accounts.pool.get().await?;
    let changed = db
        .execute(
            "UPDATE dc_auth_users SET password_hash=$3 WHERE email=$1 AND password_hash=$2",
            &[&user.email, &user.password_hash, &hash],
        )
        .await?;
    Ok(changed == 1)
}

pub(crate) async fn account_command(
    pool: &Pool,
    operation: &str,
    address: &str,
) -> Result<(), Failure> {
    let email = email(address).ok_or("Invalid email address")?;
    match operation {
        "set-password" => {
            let mut password = String::new();
            stdin().take(260).read_to_string(&mut password).await?;
            let password = password.trim_end_matches(['\r', '\n']);
            if !valid_new_password(password) {
                return Err(PASSWORD_REQUIREMENTS.into());
            }
            let hash = make_hash(password.to_owned()).await?;
            let mut db = pool.get().await?;
            let tx = db.transaction().await?;
            tx.execute("SELECT pg_advisory_xact_lock(718472103)", &[])
                .await?;
            tx.execute(
                "INSERT INTO dc_auth_users (email,password_hash) VALUES ($1,$2)
                 ON CONFLICT (email) DO UPDATE SET password_hash=EXCLUDED.password_hash",
                &[&email, &hash],
            )
            .await?;
            crate::infra::database::assign_initial_projects(&*tx).await?;
            tx.commit().await?;
        }
        "remove" => {
            let removed = pool
                .get()
                .await?
                .execute("DELETE FROM dc_auth_users WHERE email=$1", &[&email])
                .await?;
            if removed == 0 {
                return Err("Account not found".into());
            }
        }
        _ => return Err("Use account set-password or account remove".into()),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{valid_new_password, valid_password_input};

    #[test]
    fn accepts_short_stored_passwords_without_lowering_the_new_password_minimum() {
        assert!(valid_password_input("short"));
        assert!(!valid_new_password("short"));
        assert!(valid_new_password("abcdef"));
        for invalid in ["", "\0", "password\nextra"] {
            assert!(!valid_password_input(invalid));
            assert!(!valid_new_password(invalid));
        }
    }

    #[test]
    fn new_password_counts_unicode_characters_and_caps_utf8_bytes() {
        assert!(!valid_new_password("가나다라마"));
        assert!(valid_new_password("가나다라마바"));
        assert!(!valid_new_password("abcd😀"));
        assert!(valid_new_password("abcde😀"));
        assert!(valid_new_password(&"😀".repeat(64)));
        assert!(!valid_new_password(&"😀".repeat(65)));
    }
}
