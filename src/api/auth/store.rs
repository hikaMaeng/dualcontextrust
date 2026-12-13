use axum_login::tower_sessions::{
    session::{Id, Record},
    session_store::{Error, ExpiredDeletion, Result},
    SessionStore,
};
use deadpool_postgres::Pool;
use sha2::{Digest, Sha256};

#[derive(Clone)]
pub(super) struct PostgresSessions(pub(super) Pool);

impl std::fmt::Debug for PostgresSessions {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("PostgresSessions")
    }
}

fn store_error(error: impl std::fmt::Display) -> Error {
    Error::Backend(error.to_string())
}

fn id_hash(id: &Id) -> Vec<u8> {
    Sha256::digest(id.to_string()).to_vec()
}

#[async_trait::async_trait]
impl SessionStore for PostgresSessions {
    async fn create(&self, record: &mut Record) -> Result<()> {
        let db = self.0.get().await.map_err(store_error)?;
        let data = serde_json::to_value(&record.data).map_err(store_error)?;
        let expires_at = record.expiry_date.unix_timestamp();
        loop {
            let inserted = db
                .execute(
                    "INSERT INTO dc_auth_sessions (id_hash,data,expires_at) VALUES ($1,$2,$3)
                 ON CONFLICT (id_hash) DO NOTHING",
                    &[&id_hash(&record.id), &data, &expires_at],
                )
                .await
                .map_err(store_error)?;
            if inserted == 1 {
                return Ok(());
            }
            record.id = Id::default();
        }
    }

    async fn save(&self, record: &Record) -> Result<()> {
        let db = self.0.get().await.map_err(store_error)?;
        let data = serde_json::to_value(&record.data).map_err(store_error)?;
        db.execute(
            "UPDATE dc_auth_sessions SET data=$2,expires_at=$3 WHERE id_hash=$1",
            &[
                &id_hash(&record.id),
                &data,
                &record.expiry_date.unix_timestamp(),
            ],
        )
        .await
        .map_err(store_error)?;
        Ok(())
    }

    async fn load(&self, id: &Id) -> Result<Option<Record>> {
        let db = self.0.get().await.map_err(store_error)?;
        let row = db
            .query_opt(
                "SELECT data,expires_at FROM dc_auth_sessions
             WHERE id_hash=$1 AND expires_at > extract(epoch FROM now())::bigint",
                &[&id_hash(id)],
            )
            .await
            .map_err(store_error)?;
        row.map(|row| {
            Ok(Record {
                id: *id,
                data: serde_json::from_value(row.get(0)).map_err(store_error)?,
                expiry_date:
                    axum_login::tower_sessions::cookie::time::OffsetDateTime::from_unix_timestamp(
                        row.get(1),
                    )
                    .map_err(store_error)?,
            })
        })
        .transpose()
    }

    async fn delete(&self, id: &Id) -> Result<()> {
        let db = self.0.get().await.map_err(store_error)?;
        db.execute(
            "DELETE FROM dc_auth_sessions WHERE id_hash=$1",
            &[&id_hash(id)],
        )
        .await
        .map_err(store_error)?;
        Ok(())
    }
}

#[async_trait::async_trait]
impl ExpiredDeletion for PostgresSessions {
    async fn delete_expired(&self) -> Result<()> {
        let db = self.0.get().await.map_err(store_error)?;
        db.execute(
            "DELETE FROM dc_auth_sessions WHERE expires_at <= extract(epoch FROM now())::bigint",
            &[],
        )
        .await
        .map_err(store_error)?;
        Ok(())
    }
}
