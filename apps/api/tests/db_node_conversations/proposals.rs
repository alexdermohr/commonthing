//! Proposal conversations use the canonical model: the move of existing
//! contributions, one set of write rules, and the end of a proposal.

use super::standalone::{proof, seed_node, text, Proof};
use super::*;
use serde_json::{json, Value};
use sqlx::Executor;

const UP: &str =
    include_str!("../../migrations/20261223000003_governance_conversation_cutover.up.sql");
const DOWN: &str =
    include_str!("../../migrations/20261223000003_governance_conversation_cutover.down.sql");
const PROPOSAL_ID: &str = "83000000-0000-4000-8000-0000000000a1";
const FIRST_ID: &str = "83000000-0000-4000-8000-0000000000b1";
const SECOND_ID: &str = "83000000-0000-4000-8000-0000000000b2";

/// An open proposal of the author. Returns the id of its conversation.
async fn seed_proposal(pool: &sqlx::PgPool) -> String {
    sqlx::query(
        "INSERT INTO governance_proposals (
             id, kind, webgemeindezentrum_id, title, applicant_account_id, applicant_title,
             status, created_at, consent_until
         ) VALUES ($1::uuid, 'sachantrag', 'webgemeindezentrum-hammer-park',
                   'Fahrradwerkstatt öffnen', $2, 'Autorin', 'consent',
                   NOW() - INTERVAL '1 day', NOW() + INTERVAL '6 days')",
    )
    .bind(PROPOSAL_ID)
    .bind(AUTHOR_ID)
    .execute(pool)
    .await
    .expect("seed proposal");
    sqlx::query_scalar("SELECT id::text FROM domain_conversations WHERE proposal_id = $1::uuid")
        .bind(PROPOSAL_ID)
        .fetch_one(pool)
        .await
        .expect("proposal conversation")
}

async fn run(pool: &sqlx::PgPool, migration: &'static str) -> Result<(), sqlx::Error> {
    let mut tx = pool.begin().await?;
    tx.execute(migration).await?;
    tx.commit().await
}

async fn seed_legacy_message(pool: &sqlx::PgPool, id: &str, author: Option<&str>, body: &str) {
    sqlx::query(
        "INSERT INTO governance_messages
             (id, proposal_id, author_account_id, author_title, body, created_at)
         VALUES ($1::uuid, $2::uuid, $3, 'Früherer Name', $4, '2026-12-01T10:00:00.123456Z')",
    )
    .bind(id)
    .bind(PROPOSAL_ID)
    .bind(author)
    .bind(body)
    .execute(pool)
    .await
    .expect("seed legacy message");
}

async fn count(pool: &sqlx::PgPool, sql: &str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(pool).await.expect(sql)
}

async fn set_deadline(pool: &sqlx::PgPool, sql: &str) {
    sqlx::query(sql)
        .bind(PROPOSAL_ID)
        .execute(pool)
        .await
        .expect("move proposal deadline");
}

impl Proof {
    async fn proposal_messages(&self) -> Vec<Value> {
        let (status, body) = self
            .send(
                "GET",
                &format!("/proposals/{PROPOSAL_ID}/messages"),
                None,
                None,
                None,
                None,
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body.as_array().expect("messages").clone()
    }

    async fn say(
        &self,
        cookie: &str,
        conversation: &str,
        content: &str,
        key: u32,
    ) -> (StatusCode, Value) {
        self.send(
            "POST",
            &format!("/conversations/{conversation}/messages"),
            Some(cookie),
            Some(json!({ "content": content })),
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
        self.send(
            method,
            &format!(
                "/conversations/{}/messages/{}",
                text(message, "conversation_id"),
                text(message, "id")
            ),
            Some(cookie),
            body,
            None,
            Some(text(message, "updated_at")),
        )
        .await
    }
}

#[tokio::test]
#[serial]
#[ignore = "requires direct PostgreSQL"]
async fn cutover_moves_every_contribution_and_keeps_removed_text_out_of_the_evidence() {
    let proof = proof().await;
    let pool = &proof.pool;
    let conversation = seed_proposal(pool).await;
    run(pool, DOWN)
        .await
        .expect("an unused cutover is reversible");

    // The same instant twice, a severed author, Unicode and line breaks.
    let second = "Zweite Zeile\nmit „Zeichen“ 🚲 und \\ \"Anführung\"";
    seed_legacy_message(pool, SECOND_ID, Some(OTHER_ID), second).await;
    seed_legacy_message(pool, FIRST_ID, None, "Beitrag ohne Konto").await;

    // A differing row under the same id must stop everything.
    let mut tampered = pool.begin().await.expect("begin tampered copy");
    sqlx::query(
        "INSERT INTO domain_messages (id, conversation_id, author_title, content, idempotency_key)
         VALUES ($1::uuid, $2::uuid, 'Früherer Name', 'Anderer Text', $1::uuid)",
    )
    .bind(FIRST_ID)
    .bind(&conversation)
    .execute(&mut *tampered)
    .await
    .expect("seed deviating copy");
    let error = tampered
        .execute(UP)
        .await
        .expect_err("deviation must abort");
    assert!(error.to_string().contains("copy differs from its source"));
    tampered.rollback().await.expect("rollback tampered copy");

    let events = "SELECT count(*) FROM domain_outbox WHERE aggregate_type = 'message'";
    let events_before = count(pool, events).await;
    run(pool, UP).await.expect("move contributions");
    assert_eq!(count(pool, events).await, events_before);

    let (status, page) = proof
        .send(
            "GET",
            &format!("/conversations/{conversation}/messages"),
            None,
            None,
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{page}");
    let items = page["items"].as_array().expect("items");
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["id"], FIRST_ID);
    assert_eq!(items[0]["author_account_id"], Value::Null);
    assert_eq!(items[0]["author_title"], "Früherer Name");
    assert_eq!(items[1]["content"], second);
    assert_eq!(items[1]["created_at"], items[1]["updated_at"]);
    let compatible = proof.proposal_messages().await;
    assert_eq!(compatible.len(), 2);
    assert_eq!(compatible[1]["body"], second);
    assert_eq!(compatible[1]["author_account_id"], OTHER_ID);

    let refused = sqlx::query("UPDATE governance_messages SET body = 'neu'")
        .execute(pool)
        .await
        .expect_err("evidence is read-only");
    assert_eq!(
        refused
            .as_database_error()
            .and_then(|error| error.constraint()),
        Some("governance_messages_read_only")
    );

    // Unchanged content may go back and forth without loss.
    run(pool, DOWN)
        .await
        .expect("identical content is reversible");
    assert_eq!(count(pool, "SELECT count(*) FROM domain_messages").await, 0);
    run(pool, UP).await.expect("move contributions again");

    let (status, removed) = proof.change("DELETE", &proof.other, &items[1], None).await;
    assert_eq!(status, StatusCode::OK, "{removed}");
    assert_eq!(
        count(pool, "SELECT count(*) FROM governance_messages").await,
        1,
        "removed text must not survive in the old table"
    );
    assert_eq!(proof.proposal_messages().await.len(), 1);
    run(pool, DOWN)
        .await
        .expect_err("a removal must never be undone by a rollback");

    // The end of an account severs both copies.
    sqlx::query("UPDATE governance_messages SET author_account_id = NULL")
        .execute(pool)
        .await
        .expect("severing an author stays possible");
    proof.database.cleanup().await;
}

#[tokio::test]
#[serial]
#[ignore = "requires direct PostgreSQL"]
async fn proposal_conversation_follows_the_common_rules_and_ends_with_the_decision() {
    let proof = proof().await;
    let pool = &proof.pool;
    let conversation = seed_proposal(pool).await;

    let (status, first) = proof
        .say(&proof.guest, &conversation, "Ich helfe beim Aufbau.", 1)
        .await;
    assert_eq!(status, StatusCode::CREATED, "{first}");
    let (status, anonymous) = proof
        .send(
            "POST",
            &format!("/conversations/{conversation}/messages"),
            None,
            Some(json!({ "content": "Ohne Konto" })),
            Some(9),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{anonymous}");
    let (status, _) = proof
        .change(
            "PATCH",
            &proof.admin,
            &first,
            Some(json!({ "content": "Fremd" })),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // The former route writes into the same conversation and may be repeated.
    let compatible = format!("/proposals/{PROPOSAL_ID}/messages");
    for expected in [StatusCode::CREATED, StatusCode::OK] {
        let (status, body) = proof
            .send(
                "POST",
                &compatible,
                Some(&proof.other),
                Some(json!({ "body": "Wer hat Werkzeug?" })),
                Some(2),
                None,
            )
            .await;
        assert_eq!(status, expected, "{body}");
        assert_eq!(body["body"], "Wer hat Werkzeug?");
    }
    assert_eq!(proof.proposal_messages().await.len(), 2);
    assert_eq!(
        count(pool, "SELECT count(*) FROM governance_messages").await,
        0,
        "there is one truth"
    );

    let page = proof.list(None, "?q=fahrradwerkstatt").await;
    assert_eq!(page["items"][0]["id"], conversation.as_str());
    assert_eq!(page["items"][0]["message_count"], 2);
    let (status, detail) = proof
        .send(
            "GET",
            &format!("/proposals/{PROPOSAL_ID}"),
            None,
            None,
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{detail}");
    assert_eq!(detail["message_count"], 2);
    assert_eq!(detail["conversation_id"], conversation.as_str());
    let room = format!("/conversations/{conversation}");
    let (_, open) = proof.send("GET", &room, None, None, None, None).await;
    assert_eq!(open["lifecycle_state"], "active");
    assert_eq!(open["proposal_id"], PROPOSAL_ID);

    // A veto and a passed deadline open the vote. The conversation goes on
    // without waiting for the periodic evaluation.
    sqlx::query(
        "INSERT INTO governance_vetoes (proposal_id, weber_account_id, weber_title, reason)
         VALUES ($1::uuid, $2, 'Anderer Weber', 'Zu teuer')",
    )
    .bind(PROPOSAL_ID)
    .bind(OTHER_ID)
    .execute(pool)
    .await
    .expect("seed veto");
    set_deadline(
        pool,
        "UPDATE governance_proposals SET consent_until = NOW() - INTERVAL '1 hour'
         WHERE id = $1::uuid",
    )
    .await;
    let (status, voting) = proof
        .say(&proof.author, &conversation, "Dann stimmen wir ab.", 3)
        .await;
    assert_eq!(status, StatusCode::CREATED, "{voting}");

    set_deadline(
        pool,
        "UPDATE governance_proposals SET voting_until = NOW() - INTERVAL '1 minute'
         WHERE id = $1::uuid",
    )
    .await;
    let (status, closed) = proof
        .say(&proof.author, &conversation, "Noch ein Nachtrag", 4)
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{closed}");
    assert_eq!(closed["code"], "conversation_closed");
    let (_, decided) = proof.send("GET", &room, None, None, None, None).await;
    assert_eq!(decided["lifecycle_state"], "closed");
    // A lost answer still finds its contribution, another text does not.
    let (status, replayed) = proof
        .say(&proof.author, &conversation, "Dann stimmen wir ab.", 3)
        .await;
    assert_eq!(status, StatusCode::OK, "{replayed}");
    assert_eq!(replayed["id"], voting["id"]);
    let (status, _) = proof.say(&proof.author, &conversation, "Anders", 3).await;
    assert_eq!(status, StatusCode::CONFLICT);

    let (status, refused) = proof
        .change(
            "PATCH",
            &proof.guest,
            &first,
            Some(json!({ "content": "Später anders" })),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{refused}");
    assert_eq!(refused["code"], "conversation_closed");
    let (status, removed) = proof.change("DELETE", &proof.guest, &first, None).await;
    assert_eq!(status, StatusCode::OK, "{removed}");
    assert_eq!(removed["content"], Value::Null);
    proof.database.cleanup().await;
}

/// Account exit and finalization lock account before proposal. A contribution
/// has to follow the same order or both could wait for each other forever.
#[tokio::test]
#[serial]
#[ignore = "requires direct PostgreSQL"]
async fn proposal_message_locks_author_account_before_proposal() {
    let proof = proof().await;
    let conversation = seed_proposal(&proof.pool).await;
    let mut account_blocker = proof.pool.begin().await.expect("begin author blocker");
    sqlx::query("SELECT id FROM domain_accounts WHERE id = $1 FOR UPDATE")
        .bind(GUEST_ID)
        .execute(&mut *account_blocker)
        .await
        .expect("lock author account");

    let writer = tokio::spawn(json_response_owned(
        proof.app.clone(),
        request(
            "POST",
            &format!("/conversations/{conversation}/messages"),
            Some(&proof.guest),
            Some(r#"{"content":"Lock-order proof"}"#),
            Some("83000000-0000-4000-8000-0000000000c1"),
            None,
        ),
    ));
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(
        !writer.is_finished(),
        "the writer must wait for the account"
    );
    let mut probe = proof.pool.begin().await.expect("begin proposal probe");
    sqlx::query("SELECT id FROM governance_proposals WHERE id = $1::uuid FOR UPDATE NOWAIT")
        .bind(PROPOSAL_ID)
        .execute(&mut *probe)
        .await
        .expect("the proposal stays unlocked meanwhile");
    probe.rollback().await.expect("release proposal probe");
    account_blocker.commit().await.expect("release author");
    let (status, body) = tokio::time::timeout(Duration::from_secs(5), writer)
        .await
        .expect("writer completes")
        .expect("writer task");
    assert_eq!(status, StatusCode::CREATED, "{body}");
    proof.database.cleanup().await;
}

async fn json_response_owned(app: Router, request: Request<body::Body>) -> (StatusCode, Value) {
    json_response(&app, request).await
}

/// Every answer and refusal on the way is compared with the published contract
/// by `json_response`.
#[tokio::test]
#[serial]
#[ignore = "requires direct PostgreSQL"]
async fn the_whole_procedure_answers_as_its_contract_says() {
    let proof = proof().await;
    let act = async |method: &str, path: &str, cookie: &str, body: Option<Value>| {
        proof
            .send(method, path, Some(cookie), body, None, None)
            .await
    };
    seed_proposal(&proof.pool).await;
    let path = format!("/proposals/{PROPOSAL_ID}");
    let (veto, vote) = (format!("{path}/veto"), format!("{path}/vote"));
    let (repeal, withdraw) = (format!("{path}/repeal"), format!("{path}/withdraw"));
    let reason = Some(json!({ "reason": "Zu teuer" }));
    let yes = Some(json!({ "choice": "ja" }));

    for (cookie, code) in [
        (&proof.guest, "weber_required"),
        (&proof.author, "own_proposal"),
    ] {
        let (status, refused) = act("POST", &veto, cookie, reason.clone()).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{refused}");
        assert_eq!(refused["code"], code);
    }
    let (status, early) = act("PUT", &vote, &proof.other, yes.clone()).await;
    assert_eq!(status, StatusCode::CONFLICT, "{early}");
    let (status, given) = act("POST", &veto, &proof.other, reason.clone()).await;
    assert_eq!(status, StatusCode::CREATED, "{given}");
    let (status, second) = act("POST", &veto, &proof.other, reason).await;
    assert_eq!(status, StatusCode::CONFLICT, "{second}");
    assert_eq!(second["code"], "already_vetoed");
    assert_eq!(
        proof.read_json(None, &path).await["vetoes"][0]["reason"],
        "Zu teuer"
    );

    set_deadline(
        &proof.pool,
        "UPDATE governance_proposals SET consent_until = NOW() - INTERVAL '1 hour'
         WHERE id = $1::uuid",
    )
    .await;
    // Reading applies the due deadline; otherwise the sweeper does within a minute.
    assert_eq!(proof.read_json(None, &path).await["status"], "voting");
    let (status, voted) = act("PUT", &vote, &proof.other, yes).await;
    assert_eq!(status, StatusCode::OK, "{voted}");
    assert_eq!(voted["choice"], "ja");
    let (status, _) = act("POST", &repeal, &proof.other, Some(json!({}))).await;
    assert_eq!(status, StatusCode::CONFLICT);

    set_deadline(
        &proof.pool,
        "UPDATE governance_proposals SET voting_until = NOW() - INTERVAL '1 minute'
         WHERE id = $1::uuid",
    )
    .await;
    assert_eq!(proof.read_json(None, &path).await["status"], "accepted");
    let (status, _) = act("POST", &withdraw, &proof.author, None).await;
    assert_eq!(status, StatusCode::CONFLICT);

    let again = Some(json!({ "summary": "Hat sich nicht bewährt" }));
    let (status, repealing) = act("POST", &repeal, &proof.other, again.clone()).await;
    assert_eq!(status, StatusCode::CREATED, "{repealing}");
    let (status, twice) = act("POST", &repeal, &proof.other, again).await;
    assert_eq!(status, StatusCode::CONFLICT, "{twice}");
    let withdraw = format!("/proposals/{}/withdraw", text(&repealing, "id"));
    let (status, _) = act("POST", &withdraw, &proof.author, None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, withdrawn) = act("POST", &withdraw, &proof.other, None).await;
    assert_eq!(status, StatusCode::OK, "{withdrawn}");
    assert_eq!(withdrawn["status"], "withdrawn");
    proof.database.cleanup().await;
}

const SOURCE_DOWN: &str = include_str!("../../migrations/20261223000004_proposal_sources.down.sql");

impl Proof {
    /// The error of this older route is plain text; only the status is stable.
    async fn propose_status(&self, cookie: &str, body: Value) -> StatusCode {
        self.app
            .clone()
            .oneshot(request(
                "POST",
                "/proposals",
                Some(cookie),
                Some(&body.to_string()),
                None,
                None,
            ))
            .await
            .expect("response")
            .status()
    }

    async fn read_json(&self, cookie: Option<&str>, path: &str) -> Value {
        let (status, body) = self.send("GET", path, cookie, None, None, None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body
    }
}

#[tokio::test]
#[serial]
#[ignore = "requires direct PostgreSQL"]
async fn a_proposal_names_the_read_versions_and_follows_change_and_removal() {
    let proof = proof().await;
    let room = proof
        .open(&proof.guest, json!({ "title": "Öffnungszeiten" }), 900)
        .await;
    let room = text(&room, "id");
    let idea = proof.write(&proof.author, room, "Sonntags öffnen", 1).await;
    let (_, objection) = proof
        .send(
            "POST",
            &format!("/conversations/{room}/messages"),
            Some(&proof.other),
            Some(json!({ "content": "Sonntags fehlen Leute", "references": [
                { "kind": "wendet_ein_gegen", "message_id": idea["id"], "revision": 1 }] })),
            Some(2),
            None,
        )
        .await;
    let (_, edited) = proof
        .change(
            "PATCH",
            &proof.author,
            &idea,
            Some(json!({ "content": "Samstags öffnen" })),
        )
        .await;

    let named = |references: Value| {
        json!({ "kind": "sachantrag", "title": "Sonntags öffnen",
                "source": { "conversation_id": room, "references": references } })
    };
    let body = named(json!([
        { "message_id": idea["id"], "revision": 1 },
        { "message_id": objection["id"], "revision": 1 }
    ]));
    let (status, proposal) = proof
        .send(
            "POST",
            "/proposals",
            Some(&proof.author),
            Some(body),
            Some(7),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{proposal}");
    // The same request in another order is still the same request.
    let reordered = named(json!([
        { "message_id": objection["id"], "revision": 1 },
        { "message_id": idea["id"], "revision": 1 }
    ]));
    let (status, replay) = proof
        .send(
            "POST",
            "/proposals",
            Some(&proof.author),
            Some(reordered),
            Some(7),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{replay}");
    assert_eq!(replay["id"], proposal["id"]);

    let path = format!("/proposals/{}", text(&proposal, "id"));
    let source = proof.read_json(None, &path).await["source"].clone();
    assert_eq!(source["conversation_id"], room);
    assert_eq!(source["conversation_title"], "Öffnungszeiten");
    assert_eq!(
        source["references"],
        json!([
            { "message_id": idea["id"], "revision": 1, "state": "changed", "objection": false,
              "author_title": idea["author_title"], "excerpt": "Sonntags öffnen" },
            { "message_id": objection["id"], "revision": 1, "state": "current", "objection": true,
              "author_title": objection["author_title"], "excerpt": "Sonntags fehlen Leute" }
        ])
    );

    // The conversation leads to its proposals and to no others.
    assert_eq!(
        proof
            .propose_status(
                &proof.author,
                json!({ "kind": "sachantrag", "title": "Anderes" })
            )
            .await,
        StatusCode::CREATED
    );
    let listed = proof
        .read_json(None, &format!("/proposals?source_conversation_id={room}"))
        .await;
    assert_eq!(listed.as_array().expect("list").len(), 1);
    assert_eq!(listed[0]["id"], proposal["id"]);
    assert_eq!(
        proof
            .read_json(None, "/proposals")
            .await
            .as_array()
            .expect("all")
            .len(),
        2
    );

    let (status, _) = proof.change("DELETE", &proof.author, &edited, None).await;
    assert_eq!(status, StatusCode::OK);
    let source = proof.read_json(None, &path).await["source"].clone();
    assert_eq!(source["references"][0]["state"], "removed");
    assert_eq!(source["references"][0]["excerpt"], Value::Null);

    // Removed, unknown and never written versions cannot be named.
    for (message, revision, expected) in [
        (&idea["id"], 1, StatusCode::CONFLICT),
        (&objection["id"], 2, StatusCode::CONFLICT),
        (&objection["id"], 0, StatusCode::BAD_REQUEST),
        (&json!(PROPOSAL_ID), 1, StatusCode::CONFLICT),
    ] {
        let body = named(json!([{ "message_id": message, "revision": revision }]));
        assert_eq!(proof.propose_status(&proof.author, body).await, expected);
    }
    assert_eq!(
        proof.propose_status(&proof.guest, named(json!([]))).await,
        StatusCode::FORBIDDEN,
        "naming a source grants no right to propose"
    );
    assert_eq!(
        count(&proof.pool, "SELECT count(*) FROM governance_proposals").await,
        2
    );
    run(&proof.pool, SOURCE_DOWN)
        .await
        .expect_err("a named source must not be dropped silently");
    proof.database.cleanup().await;
}

#[tokio::test]
#[serial]
#[ignore = "requires direct PostgreSQL"]
async fn a_source_must_be_public_and_later_follows_the_readers_rights() {
    let proof = proof().await;
    seed_node(&proof.pool, "werkstatt", "Fahrradwerkstatt", "public").await;
    let room = proof.read_json(None, "/nodes/werkstatt/conversation").await;
    let room = text(&room, "id");
    let body = json!({ "kind": "sachantrag", "title": "Werkzeug kaufen",
                       "source": { "conversation_id": room } });
    let (status, proposal) = proof
        .send(
            "POST",
            "/proposals",
            Some(&proof.author),
            Some(body.clone()),
            Some(1),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{proposal}");
    let path = format!("/proposals/{}", text(&proposal, "id"));
    let listing = format!("/proposals?source_conversation_id={room}");
    assert_eq!(
        proof.read_json(None, &path).await["source"]["conversation_id"],
        room
    );

    sqlx::query("UPDATE domain_nodes SET search_visibility = 'private' WHERE id = 'werkstatt'")
        .execute(&proof.pool)
        .await
        .expect("make node private");
    // The decision stays public, the link to the private place does not.
    let detail = proof.read_json(Some(&proof.other), &path).await;
    assert_eq!(detail["title"], "Werkzeug kaufen");
    assert!(detail.get("source").is_none(), "{detail}");
    let hidden = proof
        .app
        .clone()
        .oneshot(request("GET", &listing, None, None, None, None))
        .await
        .expect("response");
    assert_eq!(hidden.status(), StatusCode::NOT_FOUND);
    assert_eq!(
        proof.propose_status(&proof.author, body).await,
        StatusCode::NOT_FOUND
    );
    proof.database.cleanup().await;
}
