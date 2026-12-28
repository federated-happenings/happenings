//! Vectors a model made of the texts of events (ADR 0046).

use crate::{EventRow, Result, Store};
use chrono::{DateTime, Utc};
use std::collections::{HashMap, HashSet};

impl Store {
    /// The vectors we have, by the hash of their text.
    pub async fn embeddings(&self) -> Result<HashMap<String, Vec<f32>>> {
        let rows: Vec<(String, Vec<u8>)> = sqlx::query_as("SELECT hash, vector FROM embedding")
            .fetch_all(&self.db)
            .await?;
        let floats = |bytes: Vec<u8>| {
            let four = bytes.chunks_exact(4);
            four.map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
                .collect()
        };
        Ok(rows.into_iter().map(|(h, v)| (h, floats(v))).collect())
    }

    pub async fn save_embeddings(&self, new: &[(String, Vec<f32>)]) -> Result<()> {
        let mut tx = self.db.begin().await?;
        for (hash, vector) in new {
            let bytes: Vec<u8> = vector.iter().flat_map(|x| x.to_le_bytes()).collect();
            sqlx::query("INSERT OR REPLACE INTO embedding (hash, vector) VALUES (?, ?)")
                .bind(hash)
                .bind(bytes)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Forgets all but these.
    pub async fn keep_embeddings(&self, wanted: &HashSet<String>) -> Result<()> {
        let all: Vec<String> = sqlx::query_scalar("SELECT hash FROM embedding")
            .fetch_all(&self.db)
            .await?;
        let mut tx = self.db.begin().await?;
        for hash in all.iter().filter(|h| !wanted.contains(*h)) {
            sqlx::query("DELETE FROM embedding WHERE hash = ?")
                .bind(hash)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Public events worth comparing: first those somebody answered, the latest answer first,
    /// then what is still to come.
    pub async fn comparable(&self, now: DateTime<Utc>) -> Result<Vec<EventRow>> {
        let mut all = self.answered_events().await?;
        let known: HashSet<i64> = all.iter().map(|e| e.id).collect();
        let upcoming = self.upcoming(now).await?;
        all.extend(upcoming.into_iter().filter(|e| !known.contains(&e.id)));
        all.retain(|e| e.visibility == "public");
        Ok(all)
    }
}
