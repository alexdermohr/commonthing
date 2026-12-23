//! Versions, references with a concrete version, aspects and the change feed.

use super::standalone::{proof, seed_node, text, Proof};
use super::*;
use serde_json::{json, Value};

const UP: &str = include_str!("../../migrations/20261223000002_message_versions_references.up.sql");
const DOWN: &str =
    include_str!("../../migrations/20261223000002_message_versions_references.down.sql");

/// One conversation as seen by its participants.
struct Room<'a> {
    proof: &'a Proof,
    id: String,
}

impl Room<'_> {
    async fn open(proof: &Proof) -> Room<'_> {
        let created = proof
            .open(&proof.author, json!({ "title": "Raum" }), 900)
            .await;
        Room {
            proof,
            id: text(&created, "id").to_string(),
        }
    }

    async fn get(&self, cookie: Option<&str>, suffix: &str) -> (StatusCode, Value) {
        self.proof
            .send(
                "GET",
                &format!("/conversations/{}{suffix}", self.id),
                cookie,
                None,
                None,
                None,
            )
            .await
    }

    async fn read(&self, suffix: &str) -> Value {
        let (status, body) = self.get(None, suffix).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body
    }

    async fn post(&self, cookie: &str, body: Value, key: u32) -> (StatusCode, Value) {
        self.proof
            .send(
                "POST",
                &format!("/conversations/{}/messages", self.id),
                Some(cookie),
                Some(body),
                Some(key),
                None,
            )
            .await
    }

    async fn change(
        &self,
        method: &str,
        cookie: &str,
        message: &Value,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        self.proof
            .send(
                method,
                &format!(
                    "/conversations/{}/messages/{}",
                    self.id,
                    text(message, "id")
                ),
                Some(cookie),
                body,
                None,
                Some(text(message, "updated_at")),
            )
            .await
    }

    async fn edit(&self, cookie: &str, message: &Value, body: Value) -> Value {
        let (status, edited) = self.change("PATCH", cookie, message, Some(body)).await;
        assert_eq!(status, StatusCode::OK, "{edited}");
        edited
    }

    async fn remove(&self, cookie: &str, message: &Value) -> Value {
        let (status, removed) = self.change("DELETE", cookie, message, None).await;
        assert_eq!(status, StatusCode::OK, "{removed}");
        removed
    }

    async fn revisions(&self, message: &Value) -> Value {
        self.read(&format!("/messages/{}/revisions", text(message, "id")))
            .await
    }
}

fn contents(page: &Value) -> Vec<Option<&str>> {
    page["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| item["content"].as_str())
        .collect()
}

#[tokio::test]
#[serial]
#[ignore = "requires direct PostgreSQL"]
async fn versions_stay_readable_until_removal_erases_every_text() {
    let proof = proof().await;
    let room = Room::open(&proof).await;
    let first = proof
        .write(&proof.other, &room.id, "Samstags offen", 1)
        .await;
    assert_eq!(first["revision"], 1);
    assert_eq!(first["revised_at"], Value::Null);

    // The same text or a mark alone is no new version.
    let same = room
        .edit(&proof.other, &first, json!({ "content": "Samstags offen" }))
        .await;
    let marked = room
        .edit(&proof.other, &same, json!({ "purpose": "frage" }))
        .await;
    assert_eq!(
        (&marked["revision"], &marked["purpose"]),
        (&json!(1), &json!("frage"))
    );
    let edited = room
        .edit(
            &proof.other,
            &marked,
            json!({ "content": "Sonntags offen" }),
        )
        .await;
    assert_eq!(edited["revision"], 2);
    assert_eq!(edited["purpose"], "frage", "an edit keeps the mark");

    let history = room.revisions(&edited).await;
    assert_eq!(
        contents(&history),
        [Some("Samstags offen"), Some("Sonntags offen")]
    );
    assert_eq!(history["items"][0]["created_at"], first["created_at"]);
    assert_eq!(history["items"][1]["created_at"], edited["revised_at"]);

    let (status, error) = room
        .change(
            "PATCH",
            &proof.author,
            &edited,
            Some(json!({ "content": "x" })),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{error}");
    for body in [
        json!({}),
        json!({ "purpose": "beschluss" }),
        json!({ "text": "x" }),
    ] {
        let (status, error) = room
            .change("PATCH", &proof.other, &edited, Some(body))
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(error["code"].is_string(), "{error}");
    }

    let removed = room.remove(&proof.admin, &edited).await;
    assert_eq!(removed["removed_by"], "administration");
    assert_eq!(removed["purpose"], Value::Null);
    let history = room.revisions(&removed).await;
    assert!(contents(&history).is_empty(), "{history}");
    let kept: i64 = sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM domain_message_revisions)
              + (SELECT count(*) FROM domain_messages WHERE content IS NOT NULL
                     OR request_fingerprint IS NOT NULL)",
    )
    .fetch_one(&proof.pool)
    .await
    .expect("count kept texts");
    assert_eq!(kept, 0, "no text of a removed contribution may remain");

    let own = proof.write(&proof.admin, &room.id, "Eigener Text", 2).await;
    assert_eq!(
        room.remove(&proof.admin, &own).await["removed_by"],
        "author"
    );
    proof.database.cleanup().await;
}

#[tokio::test]
#[serial]
#[ignore = "requires direct PostgreSQL"]
async fn objection_names_its_version_and_follows_the_target() {
    let proof = proof().await;
    let room = Room::open(&proof).await;
    let claim = proof
        .write(&proof.author, &room.id, "Wir öffnen täglich", 1)
        .await;
    let objection = json!({
        "content": "Dafür fehlen Leute",
        "references": [
            { "kind": "wendet_ein_gegen", "message_id": claim["id"], "revision": 1 }
        ]
    });
    let (status, posted) = room.post(&proof.other, objection.clone(), 2).await;
    assert_eq!(status, StatusCode::CREATED, "{posted}");
    let expected = |state: &str, excerpt: Value| {
        json!([{
            "kind": "wendet_ein_gegen", "message_id": claim["id"], "revision": 1,
            "state": state, "author_title": "Autorin", "excerpt": excerpt
        }])
    };
    assert_eq!(
        posted["references"],
        expected("current", json!("Wir öffnen täglich"))
    );

    // A repeated request finds the same contribution, another target does not.
    let (status, replay) = room.post(&proof.other, objection.clone(), 2).await;
    assert_eq!((status, &replay["id"]), (StatusCode::OK, &posted["id"]));
    let (status, _) = room
        .post(&proof.other, json!({ "content": "Dafür fehlen Leute" }), 2)
        .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // After an edit the objection still shows the text it was raised against.
    let claim_edited = room
        .edit(
            &proof.author,
            &claim,
            json!({ "content": "Wir öffnen samstags" }),
        )
        .await;
    let shown = room.read("/messages?aspect=einwand").await;
    assert_eq!(contents(&shown), [Some("Dafür fehlen Leute")]);
    assert_eq!(
        shown["aspects"],
        json!({ "frage": 0, "quelle": 0, "einwand": 1 })
    );
    assert_eq!(
        shown["items"][0]["references"],
        expected("changed", json!("Wir öffnen täglich"))
    );

    let refer = |kind: &str, id: &Value, revision: i32| {
        json!({ "content": "Bezug", "references": [
            { "kind": kind, "message_id": id, "revision": revision }
        ]})
    };
    let elsewhere = proof
        .open(
            &proof.author,
            json!({ "title": "Anderswo", "content": "Text" }),
            901,
        )
        .await;
    let foreign: String =
        sqlx::query_scalar("SELECT id::text FROM domain_messages WHERE conversation_id=$1::uuid")
            .bind(text(&elsewhere, "id"))
            .fetch_one(&proof.pool)
            .await
            .expect("foreign message");
    for (key, body, status, code) in [
        (
            3,
            refer("verweist_auf", &claim["id"], 3),
            StatusCode::NOT_FOUND,
            "reference_target_not_found",
        ),
        (
            4,
            refer("verweist_auf", &json!(foreign), 1),
            StatusCode::NOT_FOUND,
            "reference_target_not_found",
        ),
        (
            5,
            refer("stimmt_zu", &claim["id"], 1),
            StatusCode::BAD_REQUEST,
            "invalid_message_reference",
        ),
    ] {
        let (actual, error) = room.post(&proof.other, body, key).await;
        assert_eq!(
            (actual, error["code"].as_str()),
            (status, Some(code)),
            "{error}"
        );
    }

    room.remove(&proof.author, &claim_edited).await;
    let shown = room.read("/messages?aspect=einwand").await;
    assert_eq!(
        shown["items"][0]["references"],
        expected("removed", Value::Null)
    );
    let (status, error) = room
        .post(&proof.other, refer("verweist_auf", &claim["id"], 2), 6)
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(error["code"], "reference_target_removed");

    // Withdrawing the objection withdraws it from the aspect as well.
    let current = shown["items"][0].clone();
    let withdrawn = room.remove(&proof.other, &current).await;
    assert_eq!(withdrawn["references"], json!([]));
    assert_eq!(room.read("/messages").await["aspects"]["einwand"], 0);
    proof.database.cleanup().await;
}

#[tokio::test]
#[serial]
#[ignore = "requires direct PostgreSQL"]
async fn change_feed_reports_every_write_edit_and_removal_once() {
    let proof = proof().await;
    let room = Room::open(&proof).await;
    let empty = room.read("/messages").await;
    let start = text(&empty, "change_cursor").to_string();
    let nothing = room.read(&format!("/changes?since={start}")).await;
    assert!(contents(&nothing).is_empty());
    assert_eq!(nothing["next_since"], json!(start));

    let mut written = Vec::new();
    for index in 1..=5 {
        written.push(
            proof
                .write(&proof.author, &room.id, &format!("Beitrag {index}"), index)
                .await,
        );
    }
    let mut seen = Vec::new();
    let mut since = start;
    loop {
        let page = room.read(&format!("/changes?limit=2&since={since}")).await;
        seen.extend(
            contents(&page)
                .into_iter()
                .map(|text| text.unwrap().to_string()),
        );
        since = text(&page, "next_since").to_string();
        if page["has_more"] == false {
            break;
        }
    }
    assert_eq!(
        seen,
        [
            "Beitrag 1",
            "Beitrag 2",
            "Beitrag 3",
            "Beitrag 4",
            "Beitrag 5"
        ]
    );
    assert_eq!(room.read("/messages").await["change_cursor"], json!(since));

    // An old contribution that nobody would page back to is still reported.
    room.edit(
        &proof.author,
        &written[0],
        json!({ "content": "Beitrag 1, neu" }),
    )
    .await;
    room.remove(&proof.author, &written[1]).await;
    let page = room.read(&format!("/changes?since={since}")).await;
    assert_eq!(contents(&page), [Some("Beitrag 1, neu"), None]);
    assert_eq!(page["items"][1]["removed_by"], "author");

    // Saving what is already there changes nothing, so the token a following
    // reader holds stays valid.
    for body in [
        json!({ "content": "Beitrag 3" }),
        json!({ "purpose": null }),
    ] {
        let same = room.edit(&proof.author, &written[2], body).await;
        assert_eq!(same, written[2]);
    }
    let quiet = room
        .read(&format!("/changes?since={}", text(&page, "next_since")))
        .await;
    assert!(contents(&quiet).is_empty(), "{quiet}");

    // A closed account severs authorship without pretending a new change.
    sqlx::query("UPDATE domain_messages SET author_account_id=NULL")
        .execute(&proof.pool)
        .await
        .expect("sever author");
    let after = room
        .read(&format!("/changes?since={}", text(&page, "next_since")))
        .await;
    assert!(contents(&after).is_empty(), "{after}");

    let other = proof
        .open(&proof.author, json!({ "title": "Anderswo" }), 902)
        .await;
    let (status, error) = proof
        .send(
            "GET",
            &format!(
                "/conversations/{}/changes?since={since}",
                text(&other, "id")
            ),
            None,
            None,
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(error["code"], "invalid_cursor");
    sqlx::query("UPDATE domain_conversation_change_counters SET last_position=1")
        .execute(&proof.pool)
        .await
        .expect("restore an older position");
    let (status, error) = room.get(None, &format!("/changes?since={since}")).await;
    assert_eq!(status, StatusCode::GONE);
    assert_eq!(error["code"], "change_cursor_expired");
    proof.database.cleanup().await;
}

#[tokio::test]
#[serial]
#[ignore = "requires direct PostgreSQL"]
async fn concurrent_writers_never_hide_a_change_from_a_following_reader() {
    let proof = proof().await;
    let room = Room::open(&proof).await;
    let write = |cookie: String, base: u32| {
        let (proof, id) = (&proof, room.id.as_str());
        async move {
            for index in 0..9 {
                proof
                    .write(&cookie, id, &format!("{base}-{index}"), base + index)
                    .await;
            }
        }
    };
    let read = async {
        let mut seen = std::collections::BTreeSet::new();
        let mut suffix = "/changes".to_string();
        while seen.len() < 27 {
            let page = room.read(&suffix).await;
            for content in contents(&page) {
                assert!(
                    seen.insert(content.expect("text").to_string()),
                    "a single write is reported once"
                );
            }
            suffix = format!("/changes?since={}", text(&page, "next_since"));
        }
        seen.len()
    };
    let (_, _, _, seen) = tokio::time::timeout(std::time::Duration::from_secs(30), async {
        tokio::join!(
            write(proof.author.clone(), 100),
            write(proof.other.clone(), 200),
            write(proof.guest.clone(), 300),
            read
        )
    })
    .await
    .expect("neither a deadlock nor a missed change");
    assert_eq!(seen, 27);
    proof.database.cleanup().await;
}

#[tokio::test]
#[serial]
#[ignore = "requires direct PostgreSQL"]
async fn a_reference_waits_for_an_editor_of_its_target_without_a_deadlock() {
    let proof = proof().await;
    let room = Room::open(&proof).await;
    let (_, target) = room
        .post(&proof.author, json!({ "content": "Erste Fassung" }), 1)
        .await;
    let target_id = text(&target, "id");

    // The same lock order as an edit: the message, then the change counter.
    let mut editor = proof.pool.begin().await.expect("begin edit");
    sqlx::query("SELECT 1 FROM domain_messages WHERE id = $1::uuid FOR UPDATE")
        .bind(target_id)
        .execute(&mut *editor)
        .await
        .expect("lock target");
    let objection = room.post(
        &proof.other,
        json!({ "content": "Einspruch", "references": [
            { "kind": "wendet_ein_gegen", "message_id": target_id, "revision": 1 }] }),
        2,
    );
    let edit = async {
        loop {
            let waiting: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM pg_stat_activity
                 WHERE datname = current_database() AND wait_event_type = 'Lock')",
            )
            .fetch_one(&proof.pool)
            .await
            .expect("observe waiting reference");
            if waiting {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        sqlx::query(
            "UPDATE domain_messages SET content = 'Zweite Fassung', updated_at = NOW()
             WHERE id = $1::uuid",
        )
        .bind(target_id)
        .execute(&mut *editor)
        .await
        .expect("the editor never waits for the reference");
        editor.commit().await.expect("commit edit");
    };
    let ((status, objection), ()) =
        tokio::time::timeout(std::time::Duration::from_secs(20), async {
            tokio::join!(objection, edit)
        })
        .await
        .expect("both finish");
    assert_eq!(status, StatusCode::CREATED, "{objection}");
    assert_eq!(objection["references"][0]["state"], "changed");
    assert_eq!(objection["references"][0]["excerpt"], "Erste Fassung");
    proof.database.cleanup().await;
}

#[tokio::test]
#[serial]
#[ignore = "requires direct PostgreSQL"]
async fn history_follows_current_rights_and_private_talk_keeps_none() {
    let proof = proof().await;
    seed_node(&proof.pool, NODE_ID, "Fairschenkbox", "public").await;
    let id: String = sqlx::query_scalar("SELECT weltgewebe_node_conversation_id($1)::text")
        .bind(NODE_ID)
        .fetch_one(&proof.pool)
        .await
        .expect("node conversation");
    let room = Room { proof: &proof, id };
    let message = proof.write(&proof.author, &room.id, "Alt", 1).await;
    let message = room
        .edit(&proof.author, &message, json!({ "content": "Neu" }))
        .await;
    assert_eq!(
        contents(&room.revisions(&message).await),
        [Some("Alt"), Some("Neu")]
    );

    sqlx::query("UPDATE domain_nodes SET search_visibility='private' WHERE id=$1")
        .bind(NODE_ID)
        .execute(&proof.pool)
        .await
        .expect("hide node");
    let path = format!("/messages/{}", text(&message, "id"));
    for suffix in ["/changes", &path, &format!("{path}/revisions")] {
        for cookie in [None, Some(proof.other.as_str())] {
            let (status, body) = room.get(cookie, suffix).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{suffix}: {body}");
            assert!(!body.to_string().contains("Alt"));
        }
        let (status, _) = room.get(Some(&proof.author), suffix).await;
        assert_eq!(status, StatusCode::OK, "the owner still reads {suffix}");
    }

    let (_, direct) = proof
        .send(
            "POST",
            "/direct-conversations",
            Some(&proof.author),
            Some(json!({ "recipient_account_id": OTHER_ID })),
            None,
            None,
        )
        .await;
    let room = Room {
        proof: &proof,
        id: text(&direct, "id").to_string(),
    };
    let message = proof.write(&proof.author, &room.id, "Vertippt", 2).await;
    let message = room
        .edit(&proof.author, &message, json!({ "content": "Richtig" }))
        .await;
    assert_eq!(message["revision"], 2);
    let (_, history) = room
        .get(
            Some(&proof.other),
            &format!("/messages/{}/revisions", text(&message, "id")),
        )
        .await;
    assert_eq!(contents(&history), [Some("Richtig")]);
    proof.database.cleanup().await;
}

#[tokio::test]
#[serial]
#[ignore = "requires direct PostgreSQL"]
async fn version_migration_keeps_existing_messages_and_refuses_lossy_rollback() {
    let proof = proof().await;
    let room = Room::open(&proof).await;
    let first = proof.write(&proof.author, &room.id, "Unverändert", 1).await;
    let second = proof.write(&proof.author, &room.id, "Vorher", 2).await;
    let third = proof.write(&proof.author, &room.id, "Weg", 3).await;
    room.remove(&proof.author, &third).await;
    let run = |sql: &'static str| {
        let pool = proof.pool.clone();
        async move {
            let mut tx = pool.begin().await.expect("begin migration");
            sqlx::raw_sql(sql).execute(&mut *tx).await?;
            tx.commit().await
        }
    };
    let events = || async {
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM domain_outbox")
            .fetch_one(&proof.pool)
            .await
            .expect("count events")
    };

    run(DOWN)
        .await
        .expect("roll back while nothing depends on versions");
    sqlx::query(
        "UPDATE domain_messages SET content='Nachher', updated_at=updated_at + INTERVAL '1 second'
         WHERE id=$1::uuid",
    )
    .bind(text(&second, "id"))
    .execute(&proof.pool)
    .await
    .expect("edit before the migration");
    let before = events().await;
    run(UP).await.expect("migrate existing messages");
    assert_eq!(events().await, before, "the backfill is no activity");

    let changes = room.read("/changes").await;
    let mut state: Vec<(Option<&str>, i64)> = contents(&changes)
        .into_iter()
        .zip(changes["items"].as_array().expect("items"))
        .map(|(content, item)| (content, item["revision"].as_i64().expect("revision")))
        .collect();
    state.sort();
    assert_eq!(
        state,
        [(None, 1), (Some("Nachher"), 2), (Some("Unverändert"), 1)]
    );
    let history = room.revisions(&second).await;
    assert_eq!(
        contents(&history),
        [Some("Nachher")],
        "an unknown text is not invented"
    );
    let (status, error) = room
        .post(
            &proof.other,
            json!({ "content": "Bezug", "references": [
                { "kind": "verweist_auf", "message_id": second["id"], "revision": 1 }
            ]}),
            4,
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{error}");

    room.edit(&proof.author, &first, json!({ "content": "Geändert" }))
        .await;
    let error = run(DOWN).await.expect_err("must not erase versions");
    assert!(
        error
            .to_string()
            .contains("cannot roll back message versions"),
        "{error}"
    );
    assert_eq!(contents(&room.revisions(&first).await).len(), 2);
    proof.database.cleanup().await;
}
