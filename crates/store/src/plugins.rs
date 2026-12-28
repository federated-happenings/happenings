//! Installed plugins and what they say about events (ADR 0007, 0023).

use crate::{Result, Store};
use chrono::{DateTime, Duration, Utc};
use sqlx::FromRow;
use std::collections::HashMap;

#[derive(Debug, Clone, FromRow)]
pub struct PluginRow {
    pub name: String,
    pub version: String,
    pub module: Vec<u8>,
    pub digest: String,
    pub listed: bool,
    pub enabled: bool,
    pub last_error: Option<String>,
    pub installed_at: DateTime<Utc>,
}

#[derive(Debug, Clone, FromRow)]
pub struct NoteRow {
    pub event_id: i64,
    pub namespace: String,
    pub plugin: String,
    pub body_json: String,
}

impl Store {
    pub async fn plugins(&self) -> Result<Vec<PluginRow>> {
        Ok(sqlx::query_as("SELECT * FROM plugin ORDER BY name")
            .fetch_all(&self.db)
            .await?)
    }

    /// Installs or updates.
    pub async fn save_plugin(
        &self,
        name: &str,
        version: &str,
        module: &[u8],
        digest: &str,
        listed: bool,
    ) -> Result<()> {
        sqlx::query(
            "INSERT INTO plugin (name, version, module, digest, listed, installed_at)
             VALUES (?, ?, ?, ?, ?, ?)
             ON CONFLICT (name) DO UPDATE SET version = excluded.version, module = excluded.module,
                digest = excluded.digest, listed = excluded.listed, enabled = 1, last_error = NULL,
                installed_at = excluded.installed_at",
        )
        .bind(name)
        .bind(version)
        .bind(module)
        .bind(digest)
        .bind(listed)
        .bind(Utc::now())
        .execute(&self.db)
        .await?;
        Ok(())
    }

    /// Takes its notes along.
    pub async fn remove_plugin(&self, name: &str) -> Result<()> {
        for sql in [
            "DELETE FROM annotation WHERE plugin = ?",
            "DELETE FROM plugin WHERE name = ?",
        ] {
            sqlx::query(sql).bind(name).execute(&self.db).await?;
        }
        Ok(())
    }

    pub async fn set_plugin_state(
        &self,
        name: &str,
        enabled: bool,
        error: Option<&str>,
    ) -> Result<()> {
        sqlx::query("UPDATE plugin SET enabled = ?, last_error = ? WHERE name = ?")
            .bind(enabled)
            .bind(error)
            .bind(name)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    /// Event → what the plugin was asked about it last time.
    pub async fn annotated(&self, plugin: &str) -> Result<HashMap<i64, String>> {
        let rows: Vec<(i64, String)> =
            sqlx::query_as("SELECT event_id, input FROM annotation WHERE plugin = ?")
                .bind(plugin)
                .fetch_all(&self.db)
                .await?;
        Ok(rows.into_iter().collect())
    }

    /// `body` is JSON; `null` means: asked, nothing to say.
    pub async fn annotate(
        &self,
        event: i64,
        (plugin, version, namespace): (&str, &str, &str),
        input: &str,
        body: &str,
    ) -> Result<()> {
        // The event may be gone by now, which is no reason to complain.
        sqlx::query(
            "INSERT INTO annotation (event_id, namespace, body_json, plugin, plugin_version, created_at, input)
             SELECT id, ?2, ?3, ?4, ?5, ?6, ?7 FROM event WHERE id = ?1
             ON CONFLICT (event_id, namespace) DO UPDATE SET body_json = excluded.body_json,
                plugin = excluded.plugin, plugin_version = excluded.plugin_version,
                created_at = excluded.created_at, input = excluded.input",
        )
        .bind(event)
        .bind(namespace)
        .bind(body)
        .bind(plugin)
        .bind(version)
        .bind(Utc::now())
        .bind(input)
        .execute(&self.db)
        .await?;
        Ok(())
    }

    /// Notes about an event by plugins that are switched on: (plugin, body).
    pub async fn notes(&self, event: i64) -> Result<Vec<(String, String)>> {
        Ok(sqlx::query_as(
            "SELECT a.plugin, a.body_json FROM annotation a JOIN plugin p ON p.name = a.plugin
             WHERE a.event_id = ? AND p.enabled = 1 AND a.body_json != 'null' ORDER BY a.plugin",
        )
        .bind(event)
        .fetch_all(&self.db)
        .await?)
    }

    /// Notes about everything that is not over, by plugins that are switched on.
    pub async fn all_notes(&self, now: DateTime<Utc>) -> Result<Vec<NoteRow>> {
        Ok(sqlx::query_as(
            "SELECT a.event_id, a.namespace, a.plugin, a.body_json FROM annotation a
             JOIN plugin p ON p.name = a.plugin JOIN event e ON e.id = a.event_id
             WHERE p.enabled = 1 AND a.body_json != 'null'
                AND (e.start_date >= ?1 OR e.end_date >= ?2) ORDER BY a.plugin, a.event_id",
        )
        .bind(now - Duration::hours(24))
        .bind(now)
        .fetch_all(&self.db)
        .await?)
    }

    /// Notes about what somebody said yes to, long over or not, by plugins that are switched on.
    pub async fn notes_of(&self, profile: i64) -> Result<Vec<NoteRow>> {
        Ok(sqlx::query_as(
            "SELECT a.event_id, a.namespace, a.plugin, a.body_json FROM annotation a
             JOIN plugin p ON p.name = a.plugin JOIN event e ON e.id = a.event_id
             JOIN feedback f ON f.event_id = a.event_id AND f.profile_id = ? AND f.answer = 'yes'
             WHERE p.enabled = 1 AND a.body_json != 'null' AND e.status != 'cancelled'
             ORDER BY a.plugin, a.event_id",
        )
        .bind(profile)
        .fetch_all(&self.db)
        .await?)
    }

    /// Name and digest of what is installed, without the modules.
    pub async fn plugin_digests(&self) -> Result<Vec<(String, String)>> {
        Ok(
            sqlx::query_as("SELECT name, digest FROM plugin ORDER BY name")
                .fetch_all(&self.db)
                .await?,
        )
    }

    /// Plugin → upcoming events it has a note about.
    pub async fn note_counts(&self, now: DateTime<Utc>) -> Result<HashMap<String, i64>> {
        let rows: Vec<(String, i64)> = sqlx::query_as(
            "SELECT a.plugin, count(*) FROM annotation a JOIN event e ON e.id = a.event_id
             WHERE a.body_json != 'null' AND coalesce(e.end_date, e.start_date) >= ? GROUP BY 1",
        )
        .bind(now)
        .fetch_all(&self.db)
        .await?;
        Ok(rows.into_iter().collect())
    }
}
