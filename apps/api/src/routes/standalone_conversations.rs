//! Conversations that exist without a map node, and the list that finds them.
//!
//! These handlers extend the one canonical conversation model from
//! [`super::conversations`]; reading, writing, editing and removing messages is
//! shared with every other conversation. A standalone conversation owns a title
//! and may reference one public node. The reference never contains the
//! conversation and is only shown to readers who may currently read that node.

use axum::{
    extract::{rejection::JsonRejection, Path, Query, State},
    http::{header::IF_MATCH, HeaderMap, StatusCode},
    Extension, Json,
};
use chrono::{DateTime, SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use crate::{
    advisory_lock::node_mutation_lock_key, auth::role::Role, middleware::auth::AuthContext,
    state::ApiState,
};

use super::{
    conversations::{
        account_id, begin_consistent_conversation_read, conversation_from_row, database_error,
        distinguish_null, idempotency_conflict, json_body, load_conversation,
        message_request_fingerprint, parse_conversation_id, parse_idempotency_key,
        request_fingerprint, require_conversation_read_access, require_pool,
        reserve_conversation_pool_capacity, timestamp, validate_author_title, validate_content,
        ConversationApiError, ConversationRow, ConversationView, CONVERSATION_COLUMNS,
        CONVERSATION_HEADING, CONVERSATION_JOINS, CONVERSATION_SUBJECT_JOINS,
    },
    nodes::reader_account_id,
    query::{decode_cursor, encode_cursor},
};

const DEFAULT_CONVERSATION_PAGE_SIZE: usize = 20;
const MAX_CONVERSATION_PAGE_SIZE: usize = 50;
const MAX_CONVERSATION_TITLE_LENGTH: usize = 160;
const MAX_CONVERSATION_QUERY_LENGTH: usize = 160;
const MAX_NODE_ID_LENGTH: usize = 200;
const CONVERSATION_CREATE_LIMIT_PER_HOUR: i64 = 10;

#[derive(Debug, Serialize)]
pub struct ConversationListItem {
    #[serde(flatten)]
    pub conversation: ConversationView,
    /// Latest visible contribution, or the creation time of an empty one.
    pub last_activity_at: String,
    pub message_count: i64,
    pub last_message: Option<ConversationListMessage>,
}

#[derive(Debug, Serialize)]
pub struct ConversationListMessage {
    pub author_title: String,
    /// At most the first 160 characters of the contribution.
    pub excerpt: String,
    pub created_at: String,
}

#[derive(Debug, Serialize)]
pub struct ConversationPage {
    pub items: Vec<ConversationListItem>,
    pub page: ConversationPageMeta,
}

#[derive(Debug, Serialize)]
pub struct ConversationPageMeta {
    pub limit: usize,
    pub next_cursor: Option<String>,
    pub has_more: bool,
}

#[derive(Debug, sqlx::FromRow)]
struct ConversationListRow {
    #[sqlx(flatten)]
    conversation: ConversationRow,
    activity_at: DateTime<Utc>,
    message_count: i64,
    latest_author_title: Option<String>,
    latest_excerpt: Option<String>,
    latest_created_at: Option<DateTime<Utc>>,
}

fn list_item_from_row(row: ConversationListRow) -> ConversationListItem {
    let last_message = match (
        row.latest_author_title,
        row.latest_excerpt,
        row.latest_created_at,
    ) {
        (Some(author_title), Some(excerpt), Some(created_at)) => Some(ConversationListMessage {
            author_title,
            excerpt,
            created_at: timestamp(created_at),
        }),
        _ => None,
    };
    ConversationListItem {
        conversation: conversation_from_row(row.conversation),
        last_activity_at: timestamp(row.activity_at),
        message_count: row.message_count,
        last_message,
    }
}

fn invalid_request(code: &'static str, message: &'static str) -> ConversationApiError {
    ConversationApiError::new(StatusCode::BAD_REQUEST, code, message)
}

fn conversation_not_found() -> ConversationApiError {
    ConversationApiError::new(
        StatusCode::NOT_FOUND,
        "conversation_not_found",
        "the conversation does not exist",
    )
}

fn invalid_cursor() -> ConversationApiError {
    invalid_request(
        "invalid_cursor",
        "cursor is malformed or does not belong to this list",
    )
}

fn validate_title(title: &str) -> Result<String, ConversationApiError> {
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    let length = title.chars().count();
    if length == 0 || length > MAX_CONVERSATION_TITLE_LENGTH {
        return Err(invalid_request(
            "invalid_conversation_title",
            "title must contain between 1 and 160 characters",
        ));
    }
    Ok(title)
}

fn validate_node_reference(value: Option<&str>) -> Result<Option<String>, ConversationApiError> {
    let Some(value) = value.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(None);
    };
    if value.chars().count() > MAX_NODE_ID_LENGTH {
        return Err(invalid_request(
            "invalid_related_node",
            "related_node_id must contain at most 200 characters",
        ));
    }
    Ok(Some(value.to_string()))
}

/// Lock one node that everybody may read. The conversation is public, so even
/// the owner of a private node must not publish its title through a reference.
async fn lock_public_node(
    tx: &mut Transaction<'_, Postgres>,
    node_id: &str,
) -> Result<(), ConversationApiError> {
    sqlx::query("SELECT pg_advisory_xact_lock($1::bigint)")
        .bind(node_mutation_lock_key(node_id))
        .execute(&mut **tx)
        .await
        .map_err(|error| database_error("lock related node", error))?;
    let found: Option<String> = sqlx::query_scalar(
        "SELECT id FROM domain_nodes WHERE id = $1 AND search_visibility = 'public' FOR SHARE",
    )
    .bind(node_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(|error| database_error("authorize related node", error))?;
    found.map(|_| ()).ok_or_else(|| {
        ConversationApiError::new(
            StatusCode::NOT_FOUND,
            "related_node_not_found",
            "the related node does not exist or is not public",
        )
    })
}

fn encode_list_cursor(activity_at: DateTime<Utc>, id: &str) -> String {
    encode_cursor(&format!(
        "{}|{id}",
        activity_at.to_rfc3339_opts(SecondsFormat::Micros, true)
    ))
}

fn decode_list_cursor(token: &str) -> Result<(DateTime<Utc>, String), ConversationApiError> {
    let decoded = decode_cursor(token).map_err(|_| invalid_cursor())?;
    let (activity_at, id) = decoded.split_once('|').ok_or_else(invalid_cursor)?;
    let activity_at = DateTime::parse_from_rfc3339(activity_at)
        .map_err(|_| invalid_cursor())?
        .with_timezone(&Utc);
    let id = Uuid::parse_str(id).map_err(|_| invalid_cursor())?;
    Ok((activity_at, id.to_string()))
}

fn like_pattern(query: &str) -> String {
    let mut pattern = String::with_capacity(query.len() + 2);
    pattern.push('%');
    for character in query.chars() {
        if matches!(character, '%' | '_' | '\\') {
            pattern.push('\\');
        }
        pattern.push(character);
    }
    pattern.push('%');
    pattern
}

#[derive(Debug, Deserialize)]
pub struct ConversationListQuery {
    limit: Option<usize>,
    cursor: Option<String>,
    /// Case-insensitive part of the conversation heading.
    q: Option<String>,
    /// Conversations that belong to or refer to this node.
    node_id: Option<String>,
}

/// GET /conversations — public conversations, latest contribution first.
///
/// Automatically created node and center conversations appear once somebody has
/// contributed. Private messages, personal events, archives and proposal
/// procedures keep their own entry points.
pub async fn list_conversations(
    State(state): State<ApiState>,
    Query(query): Query<ConversationListQuery>,
    Extension(auth): Extension<AuthContext>,
) -> Result<Json<ConversationPage>, ConversationApiError> {
    let pool = require_pool(&state)?;
    let limit = query.limit.unwrap_or(DEFAULT_CONVERSATION_PAGE_SIZE);
    if limit == 0 || limit > MAX_CONVERSATION_PAGE_SIZE {
        return Err(invalid_request(
            "invalid_page_size",
            "limit must be between 1 and 50",
        ));
    }
    let (cursor_at, cursor_id) = match query.cursor.as_deref().filter(|token| !token.is_empty()) {
        Some(token) => {
            let (activity_at, id) = decode_list_cursor(token)?;
            (Some(activity_at), Some(id))
        }
        None => (None, None),
    };
    let search = query.q.as_deref().map(str::trim).filter(|q| !q.is_empty());
    if search.is_some_and(|q| q.chars().count() > MAX_CONVERSATION_QUERY_LENGTH) {
        return Err(invalid_request(
            "invalid_conversation_query",
            "q must contain at most 160 characters",
        ));
    }
    let node_id = validate_node_reference(query.node_id.as_deref())?;

    let mut tx = begin_consistent_conversation_read(pool).await?;
    let rows: Vec<ConversationListRow> = sqlx::query_as(&format!(
        "SELECT {CONVERSATION_COLUMNS},
                page.activity_at,
                page.latest_author_title,
                page.latest_excerpt,
                page.latest_created_at,
                (SELECT count(*)::bigint FROM domain_messages AS counted
                 WHERE counted.conversation_id = page.id
                   AND counted.deleted_at IS NULL) AS message_count
         {CONVERSATION_JOINS}
         JOIN (
             SELECT conversation.id,
                    COALESCE(latest.created_at, conversation.created_at) AS activity_at,
                    latest.author_title AS latest_author_title,
                    latest.excerpt AS latest_excerpt,
                    latest.created_at AS latest_created_at
             {CONVERSATION_SUBJECT_JOINS}
             LEFT JOIN LATERAL (
                 SELECT message.author_title, left(message.content, 160) AS excerpt,
                        message.created_at
                 FROM domain_messages AS message
                 WHERE message.conversation_id = conversation.id
                   AND message.deleted_at IS NULL
                 ORDER BY message.created_at DESC, message.id DESC
                 LIMIT 1
             ) AS latest ON TRUE
             WHERE conversation.deleted_at IS NULL
               AND conversation.archived_at IS NULL
               AND conversation.visibility = 'public'
               AND conversation.conversation_type IN
                   ('standalone', 'webgemeindezentrum', 'governance_proposal', 'node')
               -- Every node owns a conversation, but few were ever written in.
               -- Only those have a change counter; drop the others first.
               AND (conversation.conversation_type = 'standalone'
                    OR conversation.id IN (
                        SELECT written.conversation_id
                        FROM domain_conversation_change_counters AS written))
               AND (conversation.conversation_type = 'standalone'
                    OR latest.created_at IS NOT NULL)
               -- The rule itself starts with 'public'. Naming it here saves one
               -- function call for almost every row.
               AND (conversation.conversation_type <> 'node'
                    OR subject_node.search_visibility = 'public'
                    OR weltgewebe_node_readable_to(
                        subject_node.id, subject_node.search_visibility,
                        weltgewebe_search_node_owner_account_id(subject_node.payload),
                        $1::text))
               AND ($2::timestamptz IS NULL
                    OR (COALESCE(latest.created_at, conversation.created_at), conversation.id)
                       < ($2, $3::uuid))
               AND ($4::text IS NULL OR {CONVERSATION_HEADING} ILIKE $4)
               -- A reference that the reader may not see must not be findable.
               AND ($5::text IS NULL
                    OR conversation.node_id = $5
                    OR (conversation.related_node_id = $5 AND EXISTS (
                        SELECT 1 FROM domain_nodes AS referenced
                        WHERE referenced.id = $5
                          AND weltgewebe_node_readable_to(
                              referenced.id, referenced.search_visibility,
                              weltgewebe_search_node_owner_account_id(referenced.payload),
                              $1::text))))
             ORDER BY activity_at DESC, conversation.id DESC
             LIMIT $6
         ) AS page ON page.id = conversation.id
         ORDER BY page.activity_at DESC, page.id DESC"
    ))
    .bind(reader_account_id(Some(&auth)))
    .bind(cursor_at)
    .bind(cursor_id)
    .bind(search.map(like_pattern))
    .bind(node_id)
    .bind((limit + 1) as i64)
    .fetch_all(&mut *tx)
    .await
    .map_err(|error| database_error("list conversations", error))?;
    tx.commit()
        .await
        .map_err(|error| database_error("commit conversation list snapshot", error))?;

    let has_more = rows.len() > limit;
    let rows: Vec<ConversationListRow> = rows.into_iter().take(limit).collect();
    let next_cursor = if has_more {
        rows.last()
            .map(|row| encode_list_cursor(row.activity_at, &row.conversation.id))
    } else {
        None
    };
    Ok(Json(ConversationPage {
        items: rows.into_iter().map(list_item_from_row).collect(),
        page: ConversationPageMeta {
            limit,
            next_cursor,
            has_more,
        },
    }))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateConversationRequest {
    title: String,
    /// Optional first contribution, written together with the conversation.
    content: Option<String>,
    related_node_id: Option<String>,
}

/// POST /conversations — open a conversation that needs no map node.
pub async fn create_conversation(
    State(state): State<ApiState>,
    Extension(auth): Extension<AuthContext>,
    headers: HeaderMap,
    payload: Result<Json<CreateConversationRequest>, JsonRejection>,
) -> Result<(StatusCode, Json<ConversationView>), ConversationApiError> {
    let pool = require_pool(&state)?;
    let creator_id = account_id(&auth)?.to_string();
    let idempotency_key = parse_idempotency_key(&headers)?;
    let request = json_body(payload)?;
    let title = validate_title(&request.title)?;
    let content = request
        .content
        .as_deref()
        .filter(|content| !content.trim().is_empty())
        .map(validate_content)
        .transpose()?;
    let related_node_id = validate_node_reference(request.related_node_id.as_deref())?;
    // The first contribution carries its own fingerprint, which disappears when
    // that contribution is removed. Never fold its text into this digest; only
    // record that there was one, because a later message may reuse this key.
    let fingerprint = request_fingerprint(&json!({
        "title": title,
        "related_node_id": related_node_id,
        "with_contribution": content.is_some(),
    }));

    let conversation_budget =
        reserve_conversation_pool_capacity("reserve conversation transaction pool").await?;
    let mut tx = pool
        .begin()
        .await
        .map_err(|error| database_error("begin conversation create", error))?;
    let creator_title: Option<String> = sqlx::query_scalar(
        "SELECT title FROM domain_accounts WHERE id = $1 AND disabled = FALSE FOR SHARE",
    )
    .bind(&creator_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|error| database_error("lock conversation creator", error))?;
    let creator_title = validate_author_title(&creator_title.ok_or_else(|| {
        ConversationApiError::new(
            StatusCode::CONFLICT,
            "author_account_not_persisted",
            "the authenticated account is not present in the canonical domain store",
        )
    })?)?;

    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
        .bind(format!("standalone-conversation-create:{creator_id}"))
        .execute(&mut *tx)
        .await
        .map_err(|error| database_error("lock conversation create window", error))?;

    let existing: Option<(String, Option<String>)> = sqlx::query_as(
        "SELECT id::text, create_request_fingerprint FROM domain_conversations
         WHERE conversation_type = 'standalone'
           AND created_by_account_id = $1
           AND create_idempotency_key = $2::uuid",
    )
    .bind(&creator_id)
    .bind(&idempotency_key)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|error| database_error("load idempotent conversation", error))?;
    if let Some((existing_id, existing_fingerprint)) = existing {
        let opening: Option<(Option<String>, bool)> = sqlx::query_as(
            "SELECT request_fingerprint, deleted_at IS NOT NULL FROM domain_messages
             WHERE conversation_id = $1::uuid
               AND author_account_id = $2
               AND idempotency_key = $3::uuid",
        )
        .bind(&existing_id)
        .bind(&creator_id)
        .bind(&idempotency_key)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|error| database_error("load idempotent first contribution", error))?;
        let same_opening = match (&content, &opening) {
            // The digest already proves that this request had no contribution.
            (None, _) => true,
            // A removed contribution has no comparable request left.
            (Some(_), Some((_, true))) => true,
            (Some(content), Some((stored, false))) => {
                stored.as_deref() == Some(message_request_fingerprint(content).as_str())
            }
            _ => false,
        };
        let same_request = existing_fingerprint
            .as_deref()
            .is_none_or(|stored| stored == fingerprint);
        if !same_request || !same_opening {
            return Err(idempotency_conflict());
        }
        let view = load_conversation(&mut tx, &existing_id, &auth).await?;
        tx.commit()
            .await
            .map_err(|error| database_error("commit conversation replay", error))?;
        return Ok((StatusCode::OK, Json(view)));
    }

    let recent: i64 = sqlx::query_scalar(
        "SELECT count(*)::bigint FROM domain_conversations
         WHERE conversation_type = 'standalone'
           AND created_by_account_id = $1
           AND created_at > NOW() - INTERVAL '1 hour'",
    )
    .bind(&creator_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(|error| database_error("count recent conversations", error))?;
    if recent >= CONVERSATION_CREATE_LIMIT_PER_HOUR {
        return Err(ConversationApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "conversation_create_rate_limited",
            "at most 10 new conversations per hour are allowed",
        )
        .retry_after(3600));
    }

    if let Some(node_id) = related_node_id.as_deref() {
        lock_public_node(&mut tx, node_id).await?;
    }

    let conversation_id = Uuid::new_v4().to_string();
    sqlx::query(
        "INSERT INTO domain_conversations (
             id, conversation_type, visibility, title, created_by_account_id, created_by_title,
             related_node_id, create_idempotency_key, create_request_fingerprint
         ) VALUES ($1::uuid, 'standalone', 'public', $2, $3, $4, $5, $6::uuid, $7)",
    )
    .bind(&conversation_id)
    .bind(&title)
    .bind(&creator_id)
    .bind(&creator_title)
    .bind(&related_node_id)
    .bind(&idempotency_key)
    .bind(&fingerprint)
    .execute(&mut *tx)
    .await
    .map_err(|error| database_error("insert conversation", error))?;
    if let Some(content) = content {
        sqlx::query(
            "INSERT INTO domain_messages (
                 id, conversation_id, author_account_id, author_title, content,
                 idempotency_key, request_fingerprint
             ) VALUES ($1::uuid, $2::uuid, $3, $4, $5, $6::uuid, $7)",
        )
        .bind(Uuid::new_v4().to_string())
        .bind(&conversation_id)
        .bind(&creator_id)
        .bind(&creator_title)
        .bind(&content)
        .bind(&idempotency_key)
        .bind(message_request_fingerprint(&content))
        .execute(&mut *tx)
        .await
        .map_err(|error| database_error("insert first contribution", error))?;
    }
    let view = load_conversation(&mut tx, &conversation_id, &auth).await?;
    tx.commit()
        .await
        .map_err(|error| database_error("commit conversation create", error))?;
    drop(conversation_budget);
    tracing::info!(
        event = "conversation.standalone.created",
        conversation_id = %view.id,
        "Standalone conversation created"
    );
    Ok((StatusCode::CREATED, Json(view)))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateConversationRequest {
    title: Option<String>,
    /// Absent keeps the reference, `null` clears it.
    #[serde(default, deserialize_with = "distinguish_null")]
    related_node_id: Option<Option<String>>,
}

/// Lock a standalone conversation and check that the caller may change it.
/// Returns the current view and whether the caller created the conversation.
async fn lock_own_or_moderated_conversation(
    tx: &mut Transaction<'_, Postgres>,
    conversation_id: &str,
    auth: &AuthContext,
    headers: &HeaderMap,
) -> Result<(ConversationView, bool), ConversationApiError> {
    let locked: Option<(String, Option<String>)> = sqlx::query_as(
        "SELECT conversation_type, created_by_account_id FROM domain_conversations
         WHERE id = $1::uuid AND deleted_at IS NULL AND visibility = 'public'
         FOR UPDATE",
    )
    .bind(conversation_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(|error| database_error("lock conversation for change", error))?;
    let (conversation_type, created_by) = locked.ok_or_else(conversation_not_found)?;
    // An unreadable node conversation must keep looking nonexistent.
    require_conversation_read_access(tx, conversation_id, auth).await?;
    let current = load_conversation(tx, conversation_id, auth).await?;
    if conversation_type != "standalone" {
        return Err(ConversationApiError::new(
            StatusCode::CONFLICT,
            "conversation_not_standalone",
            "this conversation takes its heading from its node, center or proposal",
        ));
    }
    let caller = account_id(auth)?;
    let is_creator = created_by.as_deref() == Some(caller);
    if !is_creator && auth.role != Role::Admin {
        return Err(ConversationApiError::new(
            StatusCode::FORBIDDEN,
            "conversation_owner_required",
            "only the creator or an administrator may change this conversation",
        ));
    }
    let expected = format!("\"{}\"", current.updated_at);
    match headers.get(IF_MATCH).and_then(|value| value.to_str().ok()) {
        Some(provided) if provided == expected => Ok((current, is_creator)),
        Some(_) => Err(ConversationApiError::new(
            StatusCode::PRECONDITION_FAILED,
            "conversation_version_conflict",
            "the conversation was changed by another request",
        )
        .current_value(json!(current))),
        None => Err(ConversationApiError::new(
            StatusCode::PRECONDITION_REQUIRED,
            "conversation_version_required",
            "If-Match with the current conversation updated_at is required",
        )
        .current_value(json!(current))),
    }
}

/// Leave a trace when a heading changes above what other people wrote.
///
/// Renames nobody has answered since count as one, so the trace names the
/// heading people saw when they contributed and grows only with the
/// conversation. Moderation erases earlier headings, because they may carry
/// the very text that had to go.
async fn record_title_change(
    tx: &mut Transaction<'_, Postgres>,
    conversation_id: &str,
    previous: &str,
    title: &str,
    moderated: bool,
) -> Result<(), ConversationApiError> {
    if moderated {
        sqlx::query(
            "UPDATE domain_conversation_title_changes SET previous_title = NULL
             WHERE conversation_id = $1::uuid",
        )
        .bind(conversation_id)
        .execute(&mut **tx)
        .await
        .map_err(|error| database_error("erase moderated headings", error))?;
    }
    if previous == title {
        return Ok(());
    }
    let unanswered: Option<(DateTime<Utc>, Option<String>)> = sqlx::query_as(
        "SELECT latest.changed_at, latest.previous_title
         FROM (
             SELECT * FROM domain_conversation_title_changes
             WHERE conversation_id = $1::uuid
             ORDER BY changed_at DESC LIMIT 1
         ) AS latest
         JOIN domain_conversations AS conversation ON conversation.id = latest.conversation_id
         WHERE NOT latest.moderated AND NOT $2
           AND NOT EXISTS (
               SELECT 1 FROM domain_messages AS message
               WHERE message.conversation_id = latest.conversation_id
                 AND message.created_at > latest.changed_at
                 AND (message.author_account_id IS NULL
                      OR message.author_account_id
                         IS DISTINCT FROM conversation.created_by_account_id))",
    )
    .bind(conversation_id)
    .bind(moderated)
    .fetch_optional(&mut **tx)
    .await
    .map_err(|error| database_error("read latest title change", error))?;
    if let Some((changed_at, seen)) = unanswered {
        // Back to what people saw: nothing is left to tell.
        if seen.as_deref() == Some(title) {
            sqlx::query(
                "DELETE FROM domain_conversation_title_changes
                 WHERE conversation_id = $1::uuid AND changed_at = $2",
            )
            .bind(conversation_id)
            .bind(changed_at)
            .execute(&mut **tx)
            .await
            .map_err(|error| database_error("drop reverted title change", error))?;
        }
        return Ok(());
    }
    sqlx::query(
        "INSERT INTO domain_conversation_title_changes
             (conversation_id, changed_at, previous_title, moderated)
         SELECT conversation.id, conversation.updated_at,
                CASE WHEN $3 THEN NULL ELSE $2 END, $3
         FROM domain_conversations AS conversation
         WHERE conversation.id = $1::uuid
           AND EXISTS (
               SELECT 1 FROM domain_messages AS message
               WHERE message.conversation_id = conversation.id
                 AND (message.author_account_id IS NULL
                      OR message.author_account_id
                         IS DISTINCT FROM conversation.created_by_account_id))",
    )
    .bind(conversation_id)
    .bind(previous)
    .bind(moderated)
    .execute(&mut **tx)
    .await
    .map_err(|error| database_error("record title change", error))?;
    Ok(())
}

/// PATCH /conversations/{id} — rename or change the optional node reference.
pub async fn update_conversation(
    State(state): State<ApiState>,
    Path(id): Path<String>,
    Extension(auth): Extension<AuthContext>,
    headers: HeaderMap,
    payload: Result<Json<UpdateConversationRequest>, JsonRejection>,
) -> Result<Json<ConversationView>, ConversationApiError> {
    let pool = require_pool(&state)?;
    let id = parse_conversation_id(&id)?;
    let request = json_body(payload)?;
    let title = request.title.as_deref().map(validate_title).transpose()?;
    let related_node_id = request
        .related_node_id
        .map(|value| validate_node_reference(value.as_deref()))
        .transpose()?;
    if title.is_none() && related_node_id.is_none() {
        return Err(invalid_request(
            "invalid_request_body",
            "at least one of title and related_node_id is required",
        ));
    }

    let _conversation_budget =
        reserve_conversation_pool_capacity("reserve conversation transaction pool").await?;
    let mut tx = pool
        .begin()
        .await
        .map_err(|error| database_error("begin conversation update", error))?;
    // Node before conversation, the same order node removal uses.
    if let Some(Some(node_id)) = &related_node_id {
        lock_public_node(&mut tx, node_id).await?;
    }
    let (current, is_creator) =
        lock_own_or_moderated_conversation(&mut tx, &id, &auth, &headers).await?;
    // A moderated heading must not stay comparable through the old request.
    let moderated = title.is_some() && !is_creator;
    // The clock is read under the row lock, so a rename is dated after every
    // contribution written under the old title.
    sqlx::query(
        "UPDATE domain_conversations
         SET title = COALESCE($2, title),
             title_moderated = CASE WHEN $2::text IS NULL THEN title_moderated ELSE $3 END,
             create_request_fingerprint = CASE WHEN $3 THEN NULL
                                               ELSE create_request_fingerprint END,
             related_node_id = CASE WHEN $4 THEN $5 ELSE related_node_id END,
             updated_at = GREATEST(clock_timestamp(), updated_at + INTERVAL '1 microsecond')
         WHERE id = $1::uuid",
    )
    .bind(&id)
    .bind(&title)
    .bind(moderated)
    .bind(related_node_id.is_some())
    .bind(related_node_id.flatten())
    .execute(&mut *tx)
    .await
    .map_err(|error| database_error("update conversation", error))?;
    if let (Some(previous), Some(title)) = (&current.title, &title) {
        record_title_change(&mut tx, &id, previous, title, moderated).await?;
    }
    let view = load_conversation(&mut tx, &id, &auth).await?;
    tx.commit()
        .await
        .map_err(|error| database_error("commit conversation update", error))?;
    Ok(Json(view))
}

/// DELETE /conversations/{id} — discard a conversation nobody has written in.
///
/// Public contributions are only ever removed one by one through their
/// tombstone, so a conversation with any contribution is kept.
pub async fn delete_conversation(
    State(state): State<ApiState>,
    Path(id): Path<String>,
    Extension(auth): Extension<AuthContext>,
    headers: HeaderMap,
) -> Result<Json<Value>, ConversationApiError> {
    let pool = require_pool(&state)?;
    let id = parse_conversation_id(&id)?;
    let _conversation_budget =
        reserve_conversation_pool_capacity("reserve conversation transaction pool").await?;
    let mut tx = pool
        .begin()
        .await
        .map_err(|error| database_error("begin conversation removal", error))?;
    lock_own_or_moderated_conversation(&mut tx, &id, &auth, &headers).await?;
    let has_history: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM domain_messages WHERE conversation_id = $1::uuid)",
    )
    .bind(&id)
    .fetch_one(&mut *tx)
    .await
    .map_err(|error| database_error("check conversation history", error))?;
    if has_history {
        return Err(ConversationApiError::new(
            StatusCode::CONFLICT,
            "conversation_not_empty",
            "a conversation with contributions cannot be removed",
        ));
    }
    sqlx::query("DELETE FROM domain_conversations WHERE id = $1::uuid")
        .bind(&id)
        .execute(&mut *tx)
        .await
        .map_err(|error| database_error("remove empty conversation", error))?;
    tx.commit()
        .await
        .map_err(|error| database_error("commit conversation removal", error))?;
    Ok(Json(json!({ "id": id, "effect": "deleted_empty" })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_cursor_round_trips_and_rejects_foreign_tokens() {
        let at = DateTime::parse_from_rfc3339("2026-12-23T12:00:00.123456Z")
            .expect("timestamp")
            .with_timezone(&Utc);
        let id = "61000000-0000-4000-8000-000000000001";
        let token = encode_list_cursor(at, id);
        assert_eq!(
            decode_list_cursor(&token).expect("cursor"),
            (at, id.to_string())
        );
        for foreign in ["zz", &encode_cursor(id), &encode_cursor("2026|x")] {
            assert!(decode_list_cursor(foreign).is_err(), "{foreign}");
        }
    }

    #[test]
    fn search_text_never_acts_as_a_wildcard() {
        assert_eq!(like_pattern(r"50%_\"), r"%50\%\_\\%");
    }

    #[test]
    fn titles_are_normalized_and_bounded() {
        assert_eq!(
            validate_title("  Wie   heizen wir\nweniger? ").expect("title"),
            "Wie heizen wir weniger?"
        );
        assert!(validate_title(" \n ").is_err());
        assert!(validate_title(&"ä".repeat(161)).is_err());
        assert!(validate_title(&"ä".repeat(160)).is_ok());
    }

    #[test]
    fn update_distinguishes_absent_and_cleared_node_reference() {
        let absent: UpdateConversationRequest =
            serde_json::from_str(r#"{"title":"A"}"#).expect("absent");
        assert!(absent.related_node_id.is_none());
        let cleared: UpdateConversationRequest =
            serde_json::from_str(r#"{"related_node_id":null}"#).expect("cleared");
        assert_eq!(cleared.related_node_id, Some(None));
    }
}
