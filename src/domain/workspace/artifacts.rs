use crate::domain::AppError;
use async_trait::async_trait;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{collections::HashMap, sync::Arc};

#[async_trait]
pub trait RunArtifacts: Send + Sync {
    async fn read(&self, key: &str) -> Result<Option<Value>, AppError>;
    async fn insert(&self, key: &str, value: &Value) -> Result<(), AppError>;

    async fn read_many(&self, keys: &[String]) -> Result<HashMap<String, Value>, AppError> {
        let mut values = HashMap::new();
        for key in keys {
            if let Some(value) = self.read(key).await? {
                values.insert(key.clone(), value);
            }
        }
        Ok(values)
    }

    async fn insert_many(&self, rows: &[(String, Value)]) -> Result<u64, AppError> {
        for (key, value) in rows {
            self.insert(key, value).await?;
        }
        Ok(0)
    }
}

pub(crate) fn key(namespace: &str, bytes: &[u8]) -> String {
    format!("{namespace}:{:x}", Sha256::digest(bytes))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum Artifact<T> {
    Stored(String),
    Inline(T),
}

impl<T: Serialize + DeserializeOwned> Artifact<T> {
    pub(super) async fn save(
        store: Option<&Arc<dyn RunArtifacts>>,
        namespace: &str,
        value: T,
    ) -> Result<Self, AppError> {
        let Some(store) = store else {
            return Ok(Self::Inline(value));
        };
        let bytes = serde_json::to_vec(&value).map_err(invalid)?;
        let key = key(namespace, &bytes);
        store
            .insert(&key, &serde_json::to_value(value).map_err(invalid)?)
            .await?;
        Ok(Self::Stored(key))
    }

    pub(super) async fn load(self, store: Option<&Arc<dyn RunArtifacts>>) -> Result<T, AppError> {
        match self {
            Self::Inline(value) => Ok(value),
            Self::Stored(key) => {
                let store = store.ok_or_else(|| invalid("Run artifact store is unavailable"))?;
                let value = store
                    .read(&key)
                    .await?
                    .ok_or_else(|| invalid("Run artifact is unavailable"))?;
                serde_json::from_value(value).map_err(invalid)
            }
        }
    }
}

pub(super) fn invalid(error: impl std::fmt::Display) -> AppError {
    AppError::Internal(error.to_string())
}
