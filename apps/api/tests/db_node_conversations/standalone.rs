//! Conversations without a map node, the public conversation list, and replay
//! protection that survives later changes.

use super::*;
use serde_json::{json, Value};

const PRIVATE_NODE_ID: &str = "61000000-0000-4000-8000-000000000006";
const UP: &str = include_str!("../../migrations/20261223000001_standalone_conversations.up.sql");
const TITLE_CHANGES_DOWN: &str =
    include_str!("../../migrations/20261224000001_conversation_title_changes.down.sql");
const DOWN: &str =
    include_str!("../../migrations/20261223000001_standalone_conversations.down.sql");

pub(super) struct Proof {
    pub(super) database: IsolatedTestDatabase,
    pub(super) pool: sqlx::PgPool,
    pub(super) app: Router,
    pub(super) author: String,
    pub(super) other: String,
    pub(super) admin: String,
    pub(super) guest: String,
}

pub(super) async fn proof() -> Proof {
    let database = pool().await;
    let pool = database.app_pool();
    seed_account(&pool, AUTHOR_ID, "Autorin", "weber").await;
    seed_account(&pool, OTHER_ID, "Anderer Weber", "weber").await;
    seed_account(&pool, ADMIN_ID, "Administration", "admin").await;
    seed_account(&pool, GUEST_ID, "Gast", "gast").await;
    let (app, author, other, admin, guest) = app(pool.clone()).await;
    Proof {
        database,
        pool,
        app,
        author,
        other,
        admin,
        guest,
    }
}

pub(super) async fn seed_node(pool: &sqlx::PgPool, id: &str, title: &str, visibility: &str) {
    sqlx::query(
        "INSERT INTO domain_nodes (id,kind,title,payload,search_visibility)
         VALUES ($1,'place',$2,$3::jsonb,$4)",
    )
    .bind(id)
    .bind(title)
    .bind(json!({ "created_by_account_id": AUTHOR_ID }))
    .bind(visibility)
    .execute(pool)
    .await
    .expect("seed node");
}

fn key(suffix: u32) -> String {
    format!("f1000000-0000-4000-8000-{suffix:012}")
}

impl Proof {
    pub(super) async fn send(
        &self,
        method: &str,
        path: &str,
        cookie: Option<&str>,
        body: Option<Value>,
        idempotency_key: Option<u32>,
        if_match: Option<&str>,
    ) -> (StatusCode, Value) {
        let body = body.map(|body| body.to_string());
        let idempotency_key = idempotency_key.map(key);
        json_response(
            &self.app,
            request(
                method,
                path,
                cookie,
                body.as_deref(),
                idempotency_key.as_deref(),
                if_match,
            ),
        )
        .await
    }

    pub(super) async fn open(&self, cookie: &str, body: Value, suffix: u32) -> Value {
        let (status, created) = self
            .send(
                "POST",
                "/conversations",
                Some(cookie),
                Some(body),
                Some(suffix),
                None,
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{created}");
        created
    }

    pub(super) async fn write(&self, cookie: &str, id: &str, content: &str, suffix: u32) -> Value {
        let (status, message) = self
            .send(
                "POST",
                &format!("/conversations/{id}/messages"),
                Some(cookie),
                Some(json!({ "content": content })),
                Some(suffix),
                None,
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{message}");
        message
    }

    pub(super) async fn list(&self, cookie: Option<&str>, query: &str) -> Value {
        let (status, page) = self
            .send(
                "GET",
                &format!("/conversations{query}"),
                cookie,
                None,
                None,
                None,
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{page}");
        page
    }
}

fn ids(page: &Value) -> Vec<&str> {
    page["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| item["id"].as_str().expect("id"))
        .collect()
}

pub(super) fn text<'a>(value: &'a Value, field: &str) -> &'a str {
    value[field].as_str().unwrap_or_else(|| panic!("{field}"))
}

#[tokio::test]
#[serial]
#[ignore = "requires direct PostgreSQL"]
async fn standalone_conversation_needs_no_node_and_is_found_and_addressed() {
    let proof = proof().await;
    let body =
        json!({ "title": "  Wie   heizen wir weniger? ", "content": "Mein erster Gedanke." });

    let (status, _) = proof
        .send(
            "POST",
            "/conversations",
            None,
            Some(body.clone()),
            Some(1),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, error) = proof
        .send(
            "POST",
            "/conversations",
            Some(&proof.author),
            Some(body.clone()),
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{error}");
    let (status, error) = proof
        .send(
            "POST",
            "/conversations",
            Some(&proof.author),
            Some(json!({ "title": "A", "node": "x" })),
            Some(1),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(error["code"], "invalid_request_body");

    let created = proof.open(&proof.author, body.clone(), 1).await;
    let id = text(&created, "id").to_string();
    assert_eq!(created["conversation_type"], "standalone");
    assert_eq!(created["title"], "Wie heizen wir weniger?");
    assert_eq!(created["created_by_title"], "Autorin");
    assert_eq!(created["node_id"], Value::Null);
    let nodes: i64 = sqlx::query_scalar("SELECT count(*) FROM domain_nodes")
        .fetch_one(&proof.pool)
        .await
        .expect("count nodes");
    assert_eq!(nodes, 0, "no artificial node may appear");

    // Addressable and readable without an account.
    let (status, read) = proof
        .send(
            "GET",
            &format!("/conversations/{id}"),
            None,
            None,
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(read["title"], created["title"]);

    // Everybody with an account contributes, guests included.
    proof.write(&proof.guest, &id, "Ich frage nach.", 2).await;
    let page = proof.list(None, "?q=HEIZEN").await;
    assert_eq!(ids(&page), [id.as_str()]);
    assert_eq!(page["items"][0]["message_count"], 2);
    assert_eq!(
        page["items"][0]["last_message"]["excerpt"],
        "Ich frage nach."
    );
    assert!(ids(&proof.list(None, "?q=%25").await).is_empty());
    proof.database.cleanup().await;
}

#[tokio::test]
#[serial]
#[ignore = "requires direct PostgreSQL"]
async fn standalone_create_replays_exactly_one_conversation() {
    let proof = proof().await;
    let body = json!({ "title": "Forschungsfrage", "content": "Start" });
    let send = |cookie| {
        proof.send(
            "POST",
            "/conversations",
            Some(cookie),
            Some(body.clone()),
            Some(1),
            None,
        )
    };
    let author = proof.author.as_str();
    let (a, b, c) = tokio::join!(send(author), send(author), send(author));
    let mut statuses = [a.0, b.0, c.0];
    statuses.sort();
    assert_eq!(
        statuses,
        [StatusCode::OK, StatusCode::OK, StatusCode::CREATED],
        "{a:?} {b:?} {c:?}"
    );
    assert_eq!(a.1["id"], b.1["id"]);
    assert_eq!(b.1["id"], c.1["id"]);
    let id = text(&a.1, "id").to_string();
    let messages: i64 = sqlx::query_scalar("SELECT count(*) FROM domain_messages")
        .fetch_one(&proof.pool)
        .await
        .expect("count messages");
    assert_eq!(messages, 1);

    // The key belongs to one account and to one request.
    let (status, foreign) = send(proof.other.as_str()).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_ne!(foreign["id"], a.1["id"]);
    for changed in [
        json!({ "title": "Andere Frage", "content": "Start" }),
        json!({ "title": "Forschungsfrage", "content": "Anders" }),
        json!({ "title": "Forschungsfrage" }),
    ] {
        let (status, error) = proof
            .send(
                "POST",
                "/conversations",
                Some(&proof.author),
                Some(changed),
                Some(1),
                None,
            )
            .await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(error["code"], "idempotency_key_conflict");
    }

    // A later rename does not turn the original request into a conflict.
    let (status, renamed) = proof
        .send(
            "PATCH",
            &format!("/conversations/{id}"),
            Some(&proof.author),
            Some(json!({ "title": "Geschärfte Frage" })),
            None,
            Some(text(&a.1, "updated_at")),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{renamed}");
    let (status, replay) = send(author).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(replay["title"], "Geschärfte Frage");
    proof.database.cleanup().await;
}

#[tokio::test]
#[serial]
#[ignore = "requires direct PostgreSQL"]
async fn standalone_change_and_removal_follow_owner_version_and_history() {
    let proof = proof().await;
    let created = proof
        .open(&proof.author, json!({ "title": "Alt" }), 1)
        .await;
    let id = text(&created, "id").to_string();
    let path = format!("/conversations/{id}");
    let version = text(&created, "updated_at").to_string();
    let title = |value: &str| Some(json!({ "title": value }));

    for (cookie, body, if_match, expected, code) in [
        (
            &proof.other,
            title("X"),
            Some(version.as_str()),
            403,
            "conversation_owner_required",
        ),
        (
            &proof.author,
            title("X"),
            None,
            428,
            "conversation_version_required",
        ),
        (
            &proof.author,
            title("X"),
            Some("2020-01-01T00:00:00Z"),
            412,
            "conversation_version_conflict",
        ),
        (
            &proof.author,
            Some(json!({})),
            Some(version.as_str()),
            400,
            "invalid_request_body",
        ),
    ] {
        let (status, error) = proof
            .send("PATCH", &path, Some(cookie), body, None, if_match)
            .await;
        assert_eq!(status.as_u16(), expected, "{error}");
        assert_eq!(error["code"], code);
        if matches!(expected, 412 | 428) {
            assert_eq!(error["current"]["title"], "Alt");
        }
    }

    // Two concurrent renames from one version: exactly one wins.
    let (first, second) = tokio::join!(
        proof.send(
            "PATCH",
            &path,
            Some(&proof.author),
            title("Eins"),
            None,
            Some(&version)
        ),
        proof.send(
            "PATCH",
            &path,
            Some(&proof.author),
            title("Zwei"),
            None,
            Some(&version)
        ),
    );
    let mut statuses = [first.0, second.0];
    statuses.sort();
    assert_eq!(statuses, [StatusCode::OK, StatusCode::PRECONDITION_FAILED]);

    let (_, current) = proof.send("GET", &path, None, None, None, None).await;
    let (status, moderated) = proof
        .send(
            "PATCH",
            &path,
            Some(&proof.admin),
            title("Moderierter Titel"),
            None,
            Some(text(&current, "updated_at")),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{moderated}");
    assert_eq!(moderated["title_moderated"], true);
    let fingerprint: Option<String> = sqlx::query_scalar(
        "SELECT create_request_fingerprint FROM domain_conversations WHERE id=$1::uuid",
    )
    .bind(&id)
    .fetch_one(&proof.pool)
    .await
    .expect("read fingerprint");
    assert_eq!(fingerprint, None, "moderated text must not stay guessable");

    // Written history is kept, even when its only contribution was removed.
    let version = text(&moderated, "updated_at").to_string();
    let message = proof.write(&proof.other, &id, "Beitrag", 2).await;
    let (status, _) = proof
        .send(
            "DELETE",
            &format!("{path}/messages/{}", text(&message, "id")),
            Some(&proof.other),
            None,
            None,
            Some(text(&message, "updated_at")),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (status, error) = proof
        .send(
            "DELETE",
            &path,
            Some(&proof.author),
            None,
            None,
            Some(&version),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(error["code"], "conversation_not_empty");

    let empty = proof
        .open(&proof.author, json!({ "title": "Leer" }), 3)
        .await;
    let empty_path = format!("/conversations/{}", text(&empty, "id"));
    let (status, removed) = proof
        .send(
            "DELETE",
            &empty_path,
            Some(&proof.author),
            None,
            None,
            Some(text(&empty, "updated_at")),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{removed}");
    let (status, _) = proof.send("GET", &empty_path, None, None, None, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    proof.database.cleanup().await;
}

#[tokio::test]
#[serial]
#[ignore = "requires direct PostgreSQL"]
async fn a_rename_after_foreign_contributions_leaves_a_trace_until_moderation() {
    let proof = proof().await;
    let created = proof
        .open(
            &proof.author,
            json!({ "title": "Eins", "content": "Anfang" }),
            1,
        )
        .await;
    let id = text(&created, "id").to_string();
    let path = format!("/conversations/{id}");
    let rename = |cookie: String, title: &'static str| {
        let (proof, path) = (&proof, path.clone());
        async move {
            let (_, current) = proof.send("GET", &path, None, None, None, None).await;
            let (status, changed) = proof
                .send(
                    "PATCH",
                    &path,
                    Some(&cookie),
                    Some(json!({ "title": title })),
                    None,
                    Some(text(&current, "updated_at")),
                )
                .await;
            assert_eq!(status, StatusCode::OK, "{changed}");
            changed["title_changes"]
                .as_array()
                .expect("title changes")
                .iter()
                .map(|change| {
                    (
                        change["previous_title"].as_str().map(str::to_string),
                        change["moderated"].as_bool().expect("moderated"),
                    )
                })
                .collect::<Vec<_>>()
        }
    };
    let own = |title: &str| (Some(title.to_string()), false);
    let author = proof.author.clone();

    assert_eq!(rename(author.clone(), "Zwei").await, [], "nobody answered");
    proof.write(&proof.other, &id, "Zu Zwei", 2).await;
    assert_eq!(rename(author.clone(), "Drei").await, [own("Zwei")]);
    assert_eq!(rename(author.clone(), "Vier").await, [own("Zwei")]);
    assert_eq!(rename(author.clone(), "Zwei").await, [], "taken back");
    assert_eq!(rename(author.clone(), "Vier").await, [own("Zwei")]);
    proof.write(&proof.author, &id, "Eigenes", 3).await;
    assert_eq!(rename(author.clone(), "Vier").await, [own("Zwei")]);
    assert_eq!(rename(author.clone(), "Fuenf").await, [own("Zwei")]);
    proof.write(&proof.other, &id, "Zu Fuenf", 4).await;
    let both = [own("Zwei"), own("Fuenf")];
    assert_eq!(rename(author.clone(), "Sechs").await, both);

    let moderated = [(None, false), (None, false), (None, true)];
    assert_eq!(rename(proof.admin.clone(), "Sachlich").await, moderated);
    let texts: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM domain_conversation_title_changes WHERE previous_title IS NOT NULL",
    )
    .fetch_one(&proof.pool)
    .await
    .expect("count kept headings");
    assert_eq!(texts, 0, "moderated text must be gone");

    let error = sqlx::raw_sql(TITLE_CHANGES_DOWN)
        .execute(&proof.pool)
        .await
        .expect_err("must not erase the trace");
    assert!(
        error.to_string().contains("cannot roll back title changes"),
        "{error}"
    );
    proof.database.cleanup().await;
}

/// Wait until another backend waits for a lock that `holder` has.
async fn wait_until_blocked_by(pool: &sqlx::PgPool, holder: i32) {
    for _ in 0..200 {
        let blocked: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM pg_stat_activity
                            WHERE $1 = ANY(pg_blocking_pids(pid)))",
        )
        .bind(holder)
        .fetch_one(pool)
        .await
        .expect("inspect lock waiters");
        if blocked {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    panic!("no request waited for the lock");
}

#[tokio::test]
#[serial]
#[ignore = "requires direct PostgreSQL"]
async fn renames_and_contributions_are_dated_in_the_order_they_took_effect() {
    let proof = proof().await;
    seed_node(&proof.pool, NODE_ID, "Fahrradwerkstatt", "public").await;
    let created = proof
        .open(&proof.author, json!({ "title": "Eins" }), 1)
        .await;
    let id = text(&created, "id").to_string();
    let path = format!("/conversations/{id}");

    // The rename begins first, but a contribution lands while it still waits.
    let mut holder = proof.pool.begin().await.expect("begin node holder");
    let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *holder)
        .await
        .expect("node holder pid");
    sqlx::query("SELECT id FROM domain_nodes WHERE id = $1 FOR UPDATE")
        .bind(NODE_ID)
        .execute(&mut *holder)
        .await
        .expect("hold node");
    let rename = proof.send(
        "PATCH",
        &path,
        Some(&proof.author),
        Some(json!({ "title": "Zwei", "related_node_id": NODE_ID })),
        None,
        Some(text(&created, "updated_at")),
    );
    let contribution = async {
        wait_until_blocked_by(&proof.pool, pid).await;
        proof.write(&proof.other, &id, "Zu Eins", 2).await;
        holder.commit().await.expect("release node");
    };
    let ((status, renamed), ()) = tokio::join!(rename, contribution);
    assert_eq!(status, StatusCode::OK, "{renamed}");
    let trace_follows: bool = sqlx::query_scalar(
        "SELECT change.changed_at > message.created_at
         FROM domain_conversation_title_changes AS change
         JOIN domain_messages AS message USING (conversation_id)
         WHERE conversation_id = $1::uuid",
    )
    .bind(&id)
    .fetch_one(&proof.pool)
    .await
    .expect("compare rename with contribution");
    assert!(trace_follows, "the contribution was written under Eins");

    // A contribution that waits for a rename is dated after it.
    let mut holder = proof.pool.begin().await.expect("begin rename holder");
    let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *holder)
        .await
        .expect("rename holder pid");
    sqlx::query("SELECT id FROM domain_conversations WHERE id = $1::uuid FOR UPDATE")
        .bind(&id)
        .execute(&mut *holder)
        .await
        .expect("hold conversation");
    let release = async {
        wait_until_blocked_by(&proof.pool, pid).await;
        let released: chrono::DateTime<chrono::Utc> =
            sqlx::query_scalar("SELECT clock_timestamp()")
                .fetch_one(&mut *holder)
                .await
                .expect("release time");
        holder.commit().await.expect("release conversation");
        released
    };
    let (message, released) = tokio::join!(proof.write(&proof.other, &id, "Zu Zwei", 3), release);
    let created_at: chrono::DateTime<chrono::Utc> =
        text(&message, "created_at").parse().expect("created_at");
    assert!(created_at > released, "{created_at} must follow {released}");
    proof.database.cleanup().await;
}

#[tokio::test]
#[serial]
#[ignore = "requires direct PostgreSQL"]
async fn node_reference_never_leaks_and_never_owns_the_conversation() {
    let proof = proof().await;
    seed_node(&proof.pool, NODE_ID, "Fahrradwerkstatt", "public").await;
    seed_node(&proof.pool, PRIVATE_NODE_ID, "Geheimer Ort", "private").await;

    // Even the owner cannot publish a private node through a reference.
    let (status, error) = proof
        .send(
            "POST",
            "/conversations",
            Some(&proof.author),
            Some(json!({ "title": "A", "related_node_id": PRIVATE_NODE_ID })),
            Some(1),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(error["code"], "related_node_not_found");

    let created = proof
        .open(
            &proof.author,
            json!({ "title": "Öffnungszeiten", "content": "Samstags?", "related_node_id": NODE_ID }),
            2,
        )
        .await;
    let id = text(&created, "id").to_string();
    let path = format!("/conversations/{id}");
    assert_eq!(created["related_node_title"], "Fahrradwerkstatt");
    let query = format!("?node_id={NODE_ID}");
    assert_eq!(ids(&proof.list(None, &query).await), [id.as_str()]);

    // Once the node is private, only its owner still sees the reference.
    sqlx::query("UPDATE domain_nodes SET search_visibility='private' WHERE id=$1")
        .bind(NODE_ID)
        .execute(&proof.pool)
        .await
        .expect("hide node");
    for cookie in [None, Some(proof.other.as_str())] {
        let (status, view) = proof.send("GET", &path, cookie, None, None, None).await;
        assert_eq!(
            status,
            StatusCode::OK,
            "the conversation itself stays public"
        );
        assert_eq!(view["related_node_id"], Value::Null, "{view}");
        assert_eq!(view["related_node_title"], Value::Null);
        assert!(ids(&proof.list(cookie, &query).await).is_empty());
    }

    sqlx::query("DELETE FROM domain_nodes WHERE id=$1")
        .bind(NODE_ID)
        .execute(&proof.pool)
        .await
        .expect("remove node");
    let (status, view) = proof
        .send("GET", &path, Some(&proof.author), None, None, None)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(view["lifecycle_state"], "active");
    assert_eq!(view["related_node_id"], Value::Null);
    proof.write(&proof.other, &id, "Geht weiter.", 3).await;
    proof.database.cleanup().await;
}

#[tokio::test]
#[serial]
#[ignore = "requires direct PostgreSQL"]
async fn list_pages_by_activity_and_keeps_private_conversations_out() {
    let proof = proof().await;
    seed_node(&proof.pool, NODE_ID, "Fairschenkbox", "public").await;
    seed_node(&proof.pool, PRIVATE_NODE_ID, "Geheimer Ort", "private").await;
    let mut opened = Vec::new();
    for index in 1..=5 {
        let created = proof
            .open(
                &proof.author,
                json!({ "title": format!("Raum {index}") }),
                index,
            )
            .await;
        opened.push(text(&created, "id").to_string());
    }
    let mut node_conversations = Vec::new();
    for node in [NODE_ID, PRIVATE_NODE_ID] {
        let id: String = sqlx::query_scalar("SELECT weltgewebe_node_conversation_id($1)::text")
            .bind(node)
            .fetch_one(&proof.pool)
            .await
            .expect("node conversation");
        node_conversations.push(id);
    }
    assert_eq!(
        ids(&proof.list(None, "").await).len(),
        5,
        "untouched node conversations stay out of the list"
    );
    proof
        .write(&proof.other, &node_conversations[0], "Regal ist voll.", 20)
        .await;
    proof
        .write(&proof.author, &node_conversations[1], "Privat.", 21)
        .await;
    let (status, direct) = proof
        .send(
            "POST",
            "/direct-conversations",
            Some(&proof.author),
            Some(json!({ "recipient_account_id": OTHER_ID })),
            None,
            None,
        )
        .await;
    assert!(status.is_success(), "{direct}");
    proof
        .write(&proof.author, text(&direct, "id"), "Nur für dich.", 22)
        .await;

    let everything = proof.list(Some(&proof.author), "?limit=50").await;
    assert_eq!(
        ids(&everything).len(),
        7,
        "owner also sees the private node"
    );
    let shown = proof.list(Some(&proof.other), "?limit=50").await;
    assert!(!shown.to_string().contains("Privat."), "{shown}");
    assert!(!shown.to_string().contains("Nur für dich."), "{shown}");
    assert_eq!(ids(&shown)[0], node_conversations[0]);
    assert_eq!(shown["items"][0]["title"], "Fairschenkbox");

    let mut seen = Vec::new();
    let mut query = "?limit=2".to_string();
    loop {
        let page = proof.list(None, &query).await;
        seen.extend(ids(&page).into_iter().map(str::to_string));
        match page["page"]["next_cursor"].as_str() {
            Some(cursor) => query = format!("?limit=2&cursor={cursor}"),
            None => break,
        }
    }
    let mut expected = vec![node_conversations[0].clone()];
    expected.extend(opened.into_iter().rev());
    assert_eq!(
        seen, expected,
        "every conversation exactly once, newest first"
    );

    for (query, code) in [
        ("?limit=0", "invalid_page_size"),
        ("?limit=51", "invalid_page_size"),
        ("?cursor=zz", "invalid_cursor"),
    ] {
        let (status, error) = proof
            .send(
                "GET",
                &format!("/conversations{query}"),
                None,
                None,
                None,
                None,
            )
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(error["code"], code);
    }
    proof.database.cleanup().await;
}

#[tokio::test]
#[serial]
#[ignore = "requires direct PostgreSQL"]
async fn standalone_creation_is_limited_but_replays_stay_available() {
    let proof = proof().await;
    for index in 1..=10 {
        proof
            .open(
                &proof.author,
                json!({ "title": format!("Raum {index}") }),
                index,
            )
            .await;
    }
    let send = |title: &str, suffix| {
        proof.send(
            "POST",
            "/conversations",
            Some(&proof.author),
            Some(json!({ "title": title })),
            Some(suffix),
            None,
        )
    };
    let (status, error) = send("Raum 11", 11).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(error["code"], "conversation_create_rate_limited");
    let (status, _) = send("Raum 10", 10).await;
    assert_eq!(status, StatusCode::OK);
    proof.database.cleanup().await;
}

#[tokio::test]
#[serial]
#[ignore = "requires direct PostgreSQL"]
async fn message_replay_survives_edit_and_never_revives_removed_text() {
    let proof = proof().await;
    let created = proof
        .open(&proof.author, json!({ "title": "Raum" }), 1)
        .await;
    let messages = format!("/conversations/{}/messages", text(&created, "id"));
    let post = |content: &str, suffix| {
        proof.send(
            "POST",
            &messages,
            Some(&proof.author),
            Some(json!({ "content": content })),
            Some(suffix),
            None,
        )
    };
    let edit = |message: Value, content: &'static str| {
        let path = format!("{messages}/{}", text(&message, "id"));
        let version = text(&message, "updated_at").to_string();
        let (app, author) = (&proof, &proof.author);
        async move {
            let (status, edited) = app
                .send(
                    "PATCH",
                    &path,
                    Some(author),
                    Some(json!({ "content": content })),
                    None,
                    Some(&version),
                )
                .await;
            assert_eq!(status, StatusCode::OK, "{edited}");
            edited
        }
    };

    let (_, message) = post("Erste Fassung", 2).await;
    let edited = edit(message, "Zweite Fassung").await;
    let (status, replay) = post("Erste Fassung", 2).await;
    assert_eq!(status, StatusCode::OK, "{replay}");
    assert_eq!(replay["content"], "Zweite Fassung");
    let (status, _) = post("Zweite Fassung", 2).await;
    assert_eq!(status, StatusCode::CONFLICT, "this was never the request");

    let (status, _) = proof
        .send(
            "DELETE",
            &format!("{messages}/{}", text(&edited, "id")),
            Some(&proof.author),
            None,
            None,
            Some(text(&edited, "updated_at")),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (status, replay) = post("Erste Fassung", 2).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(replay["content"], Value::Null);
    assert!(replay["deleted_at"].is_string());
    let (rows, fingerprints): (i64, i64) =
        sqlx::query_as("SELECT count(*), count(request_fingerprint) FROM domain_messages")
            .fetch_one(&proof.pool)
            .await
            .expect("count messages");
    assert_eq!((rows, fingerprints), (1, 0));

    // A row written before the migration has no fingerprint yet.
    let (_, legacy) = post("Altbestand", 3).await;
    sqlx::query("UPDATE domain_messages SET request_fingerprint=NULL WHERE id=$1::uuid")
        .bind(text(&legacy, "id"))
        .execute(&proof.pool)
        .await
        .expect("restore legacy shape");
    let (status, _) = post("Altbestand", 3).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = post("Anderer Text", 3).await;
    assert_eq!(status, StatusCode::CONFLICT);
    edit(legacy, "Altbestand, geändert").await;
    let (status, replay) = post("Altbestand", 3).await;
    assert_eq!(status, StatusCode::OK, "{replay}");
    assert_eq!(replay["content"], "Altbestand, geändert");
    proof.database.cleanup().await;
}

#[tokio::test]
#[serial]
#[ignore = "requires direct PostgreSQL"]
async fn proposal_replay_creates_one_proposal_and_stays_optional() {
    let proof = proof().await;
    let post = |body: Value, suffix: Option<u32>| {
        proof.send(
            "POST",
            "/proposals",
            Some(&proof.author),
            Some(body),
            suffix,
            None,
        )
    };
    let body = json!({ "kind": "sachantrag", "title": "Regal bauen", "summary": "Für die Box" });
    let (first, second) = tokio::join!(post(body.clone(), Some(1)), post(body.clone(), Some(1)));
    let mut statuses = [first.0, second.0];
    statuses.sort();
    assert_eq!(
        statuses,
        [StatusCode::OK, StatusCode::CREATED],
        "{first:?} {second:?}"
    );
    assert_eq!(first.1["id"], second.1["id"]);
    let count = || async {
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM governance_proposals")
            .fetch_one(&proof.pool)
            .await
            .expect("count proposals")
    };
    assert_eq!(count().await, 1);

    // The error of this older route is plain text; only the status is stable.
    let changed = json!({ "kind": "sachantrag", "title": "Anderes Regal" });
    let changed = changed.to_string();
    let conflict_key = key(1);
    let response = proof
        .app
        .clone()
        .oneshot(request(
            "POST",
            "/proposals",
            Some(&proof.author),
            Some(&changed),
            Some(&conflict_key),
            None,
        ))
        .await
        .expect("response");
    assert_eq!(response.status(), StatusCode::CONFLICT);

    // Clients that send no key keep working as before.
    let (status, _) = post(body, None).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(count().await, 2);
    proof.database.cleanup().await;
}

#[tokio::test]
#[serial]
#[ignore = "requires direct PostgreSQL"]
async fn standalone_migration_keeps_existing_data_and_refuses_lossy_rollback() {
    let proof = proof().await;
    seed_node(&proof.pool, NODE_ID, "Fahrradwerkstatt", "public").await;
    let conversation: String =
        sqlx::query_scalar("SELECT weltgewebe_node_conversation_id($1)::text")
            .bind(NODE_ID)
            .fetch_one(&proof.pool)
            .await
            .expect("node conversation");
    proof
        .write(&proof.author, &conversation, "Bestandsbeitrag", 1)
        .await;
    let snapshot = || async {
        sqlx::query_as::<_, (String, Option<String>, String)>(
            "SELECT message.id::text, message.content, conversation.conversation_type
             FROM domain_messages message
             JOIN domain_conversations conversation ON conversation.id=message.conversation_id
             ORDER BY message.id",
        )
        .fetch_all(&proof.pool)
        .await
        .expect("snapshot")
    };
    let before = snapshot().await;
    let pool = &proof.pool;
    let run = |sql: &'static str| async move {
        let mut tx = pool.begin().await.expect("begin");
        let result = sqlx::raw_sql(sql).execute(&mut *tx).await;
        match result {
            Ok(_) => tx.commit().await,
            Err(error) => {
                tx.rollback().await.expect("rollback");
                Err(error)
            }
        }
    };

    run(DOWN).await.expect("roll back without standalone data");
    assert_eq!(snapshot().await, before);
    run(UP).await.expect("migrate existing data");
    assert_eq!(snapshot().await, before);
    let page = proof.list(None, "").await;
    assert_eq!(ids(&page), [conversation.as_str()]);

    proof
        .open(&proof.author, json!({ "title": "Neu" }), 2)
        .await;
    let error = run(DOWN).await.expect_err("must not erase conversations");
    assert!(
        error
            .to_string()
            .contains("cannot roll back standalone conversations"),
        "{error}"
    );
    assert_eq!(ids(&proof.list(None, "").await).len(), 2);
    proof.database.cleanup().await;
}

#[tokio::test]
#[serial]
#[ignore = "requires direct PostgreSQL"]
async fn a_later_message_with_the_creation_key_is_not_the_opening_contribution() {
    let proof = proof().await;
    let empty = json!({ "title": "Ohne ersten Beitrag" });
    let created = proof.open(&proof.author, empty.clone(), 71).await;
    let id = text(&created, "id").to_string();
    proof
        .write(&proof.author, &id, "Später geschrieben", 71)
        .await;

    let (status, replayed) = proof
        .send(
            "POST",
            "/conversations",
            Some(&proof.author),
            Some(empty),
            Some(71),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{replayed}");
    assert_eq!(replayed["id"], id);

    let (status, conflict) = proof
        .send(
            "POST",
            "/conversations",
            Some(&proof.author),
            Some(json!({ "title": "Ohne ersten Beitrag", "content": "Später geschrieben" })),
            Some(71),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{conflict}");
    assert_eq!(conflict["code"], "idempotency_key_conflict");
    proof.database.cleanup().await;
}
