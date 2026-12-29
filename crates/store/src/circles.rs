//! Circles: groups by invitation, with events only they see (ADR 0051).

use crate::{Result, Store};
use chrono::{DateTime, Utc};
use sqlx::FromRow;

/// A circle, seen by somebody in it.
#[derive(Debug, Clone, PartialEq, FromRow)]
pub struct Circle {
    pub id: i64,
    pub name: String,
    /// Who looks after it.
    pub profile_id: i64,
    pub code: String,
    pub members: i64,
    /// Those who do the same see where I go.
    pub i_show: bool,
}

#[derive(Debug, Clone, PartialEq, FromRow)]
pub struct Member {
    pub id: i64,
    pub name: String,
    pub joined_at: DateTime<Utc>,
}

const CIRCLE: &str = "SELECT c.id, c.name, c.profile_id, c.code, m.shows AS i_show,
    (SELECT count(*) FROM circle_member n WHERE n.circle_id = c.id) AS members
    FROM circle c JOIN circle_member m ON m.circle_id = c.id AND m.profile_id = ?";

impl Store {
    /// Those this person is in, by name.
    pub async fn circles(&self, profile: i64) -> Result<Vec<Circle>> {
        let sql = format!("{CIRCLE} ORDER BY lower(c.name), c.id");
        Ok(sqlx::query_as(&sql)
            .bind(profile)
            .fetch_all(&self.db)
            .await?)
    }

    /// `None` also if this person is not in it.
    pub async fn circle(&self, id: i64, profile: i64) -> Result<Option<Circle>> {
        let all = self.circles(profile).await?;
        Ok(all.into_iter().find(|c| c.id == id))
    }

    /// Who begins it looks after it and is the first in it.
    pub async fn add_circle(&self, profile: i64, name: &str) -> Result<i64> {
        let mut tx = self.db.begin().await?;
        let id = sqlx::query(
            "INSERT INTO circle (name, profile_id, code, created_at)
             VALUES (?, ?, lower(hex(randomblob(16))), ?)",
        )
        .bind(name)
        .bind(profile)
        .bind(Utc::now())
        .execute(&mut *tx)
        .await?
        .last_insert_rowid();
        sqlx::query(
            "INSERT INTO circle_member (circle_id, profile_id, joined_at) VALUES (?, ?, ?)",
        )
        .bind(id)
        .bind(profile)
        .bind(Utc::now())
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(id)
    }

    /// Whose link this is: id, name, and who looks after it.
    pub async fn circle_by_code(&self, code: &str) -> Result<Option<(i64, String, String)>> {
        Ok(sqlx::query_as(
            "SELECT c.id, c.name, p.name FROM circle c JOIN profile p ON p.id = c.profile_id
             WHERE c.code = ?",
        )
        .bind(code)
        .fetch_optional(&self.db)
        .await?)
    }

    pub async fn join_circle(&self, id: i64, profile: i64) -> Result<()> {
        sqlx::query(
            "INSERT INTO circle_member (circle_id, profile_id, joined_at) VALUES (?, ?, ?)
             ON CONFLICT DO NOTHING",
        )
        .bind(id)
        .bind(profile)
        .bind(Utc::now())
        .execute(&self.db)
        .await?;
        Ok(())
    }

    pub async fn circle_members(&self, id: i64) -> Result<Vec<Member>> {
        Ok(sqlx::query_as(
            "SELECT p.id, p.name, m.joined_at FROM circle_member m JOIN profile p ON p.id = m.profile_id
             WHERE m.circle_id = ? ORDER BY m.joined_at, p.id",
        )
        .bind(id)
        .fetch_all(&self.db)
        .await?)
    }

    /// The link from before lets nobody in any more.
    pub async fn renew_circle_link(&self, id: i64) -> Result<()> {
        sqlx::query("UPDATE circle SET code = lower(hex(randomblob(16))) WHERE id = ?")
            .bind(id)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    pub async fn show_to_circle(&self, id: i64, profile: i64, on: bool) -> Result<()> {
        sqlx::query("UPDATE circle_member SET shows = ? WHERE circle_id = ? AND profile_id = ?")
            .bind(on)
            .bind(id)
            .bind(profile)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    /// Somebody goes or is removed. Their events there are their own again. If they looked after
    /// the circle, whoever has been in it the longest does; without anybody it is gone.
    pub async fn leave_circle(&self, id: i64, profile: i64) -> Result<()> {
        let mut tx = self.db.begin().await?;
        for sql in [
            "UPDATE event SET circle_id = NULL WHERE circle_id = ?1 AND profile_id = ?2",
            "DELETE FROM circle_member WHERE circle_id = ?1 AND profile_id = ?2",
            "UPDATE circle SET profile_id = (SELECT profile_id FROM circle_member
                    WHERE circle_id = ?1 ORDER BY joined_at, profile_id LIMIT 1)
                WHERE id = ?1 AND profile_id = ?2
                    AND EXISTS (SELECT 1 FROM circle_member WHERE circle_id = ?1)",
            "DELETE FROM circle WHERE id = ?1 AND ?2 = ?2
                AND NOT EXISTS (SELECT 1 FROM circle_member WHERE circle_id = ?1)",
        ] {
            sqlx::query(sql)
                .bind(id)
                .bind(profile)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        self.forget_outsiders().await
    }

    /// Its events belong to whoever entered them again.
    pub async fn close_circle(&self, id: i64) -> Result<()> {
        sqlx::query("DELETE FROM circle WHERE id = ?")
            .bind(id)
            .execute(&self.db)
            .await?;
        self.forget_outsiders().await
    }

    /// For which circle a private event is. `None`: for nobody else.
    pub async fn set_circle(&self, event: i64, circle: Option<i64>) -> Result<()> {
        sqlx::query(
            "UPDATE event SET circle_id = CASE visibility WHEN 'private' THEN ?1 END WHERE id = ?2",
        )
        .bind(circle)
        .bind(event)
        .execute(&self.db)
        .await?;
        self.forget_outsiders().await
    }

    /// What people said about private events they may no longer see. It would go on naming them,
    /// under *Dabei* for example.
    async fn forget_outsiders(&self) -> Result<()> {
        for table in ["feedback", "purchase", "seen", "saw", "discreet"] {
            sqlx::query(&format!(
                "DELETE FROM {table} WHERE EXISTS (SELECT 1 FROM event e
                    WHERE e.id = {table}.event_id AND e.visibility = 'private'
                        AND e.profile_id IS NOT {table}.profile_id
                        AND NOT EXISTS (SELECT 1 FROM circle_member m
                            WHERE m.circle_id = e.circle_id AND m.profile_id = {table}.profile_id))"
            ))
            .execute(&self.db)
            .await?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Venue;
    use chrono::Duration;
    use happenings_core::{Answer, EventCandidate, Visibility};

    #[tokio::test]
    async fn only_the_circle_knows() {
        let s = Store::in_memory().await.unwrap();
        let mut ids = Vec::new();
        for name in ["Anna", "Ben", "Cleo"] {
            ids.push(s.create_profile(name, name == "Anna").await.unwrap().id);
        }
        let (anna, ben, cleo) = (ids[0], ids[1], ids[2]);
        let circle = s.add_circle(ben, "Stammtisch").await.unwrap();
        let code = s.circle(circle, ben).await.unwrap().unwrap().code;
        assert_eq!(s.circle(circle, anna).await.unwrap(), None);
        let (found, ..) = s.circle_by_code(&code).await.unwrap().unwrap();
        s.join_circle(found, cleo).await.unwrap();

        let place = Venue {
            id: "privat-1".into(),
            name: "Bei Ben".into(),
            ..Venue::default()
        };
        s.save_place(ben, &place).await.unwrap();
        let c = EventCandidate {
            visibility: Visibility::Private,
            ..EventCandidate::new("Geburtstag", Utc::now() + Duration::days(2))
        };
        let event = s.enter(ben, "privat-1", &c).await.unwrap();
        let sees = |who: i64| {
            let s = &s;
            async move {
                let event = s.event_for(event, who).await.unwrap().is_some();
                let place = s.venue_for("privat-1", who).await.unwrap().is_some();
                let listed = s.upcoming_for(Utc::now(), Some(who)).await.unwrap().len() == 1;
                let places = s.venues_for(Some(who)).await.unwrap().len() == 1;
                assert_eq!([event; 3], [place, listed, places]);
                event
            }
        };
        assert!(sees(ben).await && !sees(cleo).await);
        s.set_circle(event, Some(circle)).await.unwrap();
        assert!(sees(ben).await && sees(cleo).await && !sees(anna).await);
        assert!(s.event(event).await.unwrap().is_none());
        assert!(s.shared_events(Utc::now()).await.unwrap().is_empty());

        // In the circle people see who comes, and nobody else does.
        s.answer(cleo, event, Answer::Yes, "web").await.unwrap();
        s.befriend(anna, cleo).await.unwrap();
        s.befriend(cleo, anna).await.unwrap();
        assert_eq!(s.company(ben, Utc::now()).await.unwrap()[0].name, "Cleo");
        assert!(s.company(anna, Utc::now()).await.unwrap().is_empty());

        // Ben hands it on by leaving, and takes his event along.
        s.leave_circle(circle, ben).await.unwrap();
        assert_eq!(
            s.circle(circle, cleo).await.unwrap().unwrap().profile_id,
            cleo
        );
        assert!(sees(ben).await && !sees(cleo).await);
        assert!(s.answers(cleo).await.unwrap().is_empty());
        s.leave_circle(circle, cleo).await.unwrap();
        assert!(s.circle_by_code(&code).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn a_circle_may_see_where_somebody_goes() {
        let s = Store::in_memory().await.unwrap();
        let anna = s.create_profile("Anna", true).await.unwrap().id;
        let ben = s.create_profile("Ben", false).await.unwrap().id;
        let circle = s.add_circle(anna, "Chor").await.unwrap();
        s.join_circle(circle, ben).await.unwrap();
        let venue = Venue {
            id: "hof".into(),
            name: "Hof".into(),
            ..Venue::default()
        };
        s.save_venue(&venue).await.unwrap();
        let c = EventCandidate::new("Konzert", Utc::now() + Duration::days(2));
        let event = s.enter(anna, "hof", &c).await.unwrap();
        s.answer(ben, event, Answer::Yes, "web").await.unwrap();
        let sees = || async { s.company(anna, Utc::now()).await.unwrap().len() };
        assert_eq!(sees().await, 0);
        s.show_to_circle(circle, ben, true).await.unwrap();
        assert_eq!(sees().await, 0, "she does not show it where she goes");
        s.show_to_circle(circle, anna, true).await.unwrap();
        assert_eq!(sees().await, 1);
        // Friends as well: still one person.
        s.befriend(anna, ben).await.unwrap();
        s.befriend(ben, anna).await.unwrap();
        assert_eq!(sees().await, 1);
        s.set_discreet(ben, event, true).await.unwrap();
        assert_eq!(sees().await, 0);
        // A public event never belongs to a circle.
        s.set_circle(event, Some(circle)).await.unwrap();
        assert_eq!(s.event(event).await.unwrap().unwrap().circle_id, None);

        // Whoever deletes their account hands their circles on.
        let his = s.add_circle(ben, "Band").await.unwrap();
        s.join_circle(his, anna).await.unwrap();
        s.delete_profile(ben).await.unwrap();
        let band = s.circle(his, anna).await.unwrap().unwrap();
        assert_eq!((band.profile_id, band.members), (anna, 1));
    }
}
