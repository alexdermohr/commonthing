//! The canonical conversation model, backed exclusively by PostgreSQL.
//!
//! Conversations may belong to a node, a center or a proposal, connect two
//! accounts, or stand on their own (see [`super::standalone_conversations`]).
//! All of them share the message handlers in this module.
//!
//! Every PostgreSQL node owns exactly one conversation through the migration
//! trigger. Active private or hidden nodes restrict conversation reads to
//! their owner; deleted-node archives retain the existing public contract. Creating, editing and tombstoning
//! messages uses the existing Weber/Admin write gate in `routes::api_router`;
//! this module additionally enforces author-or-admin ownership.
//!
//! Message creation is limited by a PostgreSQL-backed rolling minute window.
//! A transaction-scoped advisory lock serializes the count-and-insert decision
//! per conversation and author across API replicas. Idempotent replays are
//! resolved before the limit is evaluated, so a safe retry never consumes a
//! second allowance or becomes spuriously rate-limited.

use axum::{
    extract::{rejection::JsonRejection, Path, Query, State},
    http::{
        header::{IF_MATCH, RETRY_AFTER},
        HeaderMap, HeaderValue, StatusCode,
    },
    response::{IntoResponse, Response},
    Extension, Json,
};
use chrono::{DateTime, SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx::{PgPool, Postgres, Transaction};
use std::borrow::Cow;
use tokio::{
    sync::SemaphorePermit,
    time::{Duration, Instant},
};
use uuid::Uuid;

use crate::{
    advisory_lock::node_mutation_lock_key, auth::role::Role, config::DomainReadSource, governance,
    middleware::auth::AuthContext, state::ApiState,
};

use super::{
    message_history::{self, MessageReferenceInput},
    nodes::{ensure_node_activity_faden, reader_account_id, repair_node_activity_faden},
    query::{decode_cursor, encode_cursor},
    webgemeindezentren::{
        ensure_webgemeindezentrum_activity_faden, repair_webgemeindezentrum_activity_faden,
    },
};

const DEFAULT_MESSAGE_PAGE_SIZE: usize = 20;
const MAX_MESSAGE_PAGE_SIZE: usize = 50;
const MAX_MESSAGE_LENGTH: usize = 4_000;
const MAX_MESSAGE_REVISIONS: i32 = 100;
const MESSAGE_RATE_LIMIT_PER_MINUTE: i64 = 10;
const DIRECT_MESSAGE_RATE_LIMIT_PER_MINUTE: i64 = 30;
const DIRECT_CONVERSATION_CREATE_LIMIT_PER_HOUR: i64 = 20;

#[derive(Debug, sqlx::FromRow)]
pub(super) struct ConversationRow {
    pub(super) id: String,
    conversation_type: String,
    title: Option<String>,
    title_moderated: bool,
    title_changes: sqlx::types::Json<Vec<TitleChange>>,
    node_id: Option<String>,
    node_access: Option<String>,
    node_id_snapshot: Option<String>,
    node_title_snapshot: Option<String>,
    webgemeindezentrum_id: Option<String>,
    proposal_id: Option<String>,
    related_node_id: Option<String>,
    related_node_title: Option<String>,
    created_by_account_id: Option<String>,
    created_by_title: Option<String>,
    visibility: String,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    archived_at: Option<DateTime<Utc>>,
    closed: bool,
    deleted_at: Option<DateTime<Utc>>,
}

/// The heading a reader sees: its own for standalone conversations, otherwise
/// the current one of the node, center or proposal. Needs
/// [`CONVERSATION_SUBJECT_JOINS`].
macro_rules! conversation_heading {
    () => {
        "CASE conversation.conversation_type
        WHEN 'standalone' THEN conversation.title
        WHEN 'node' THEN COALESCE(subject_node.title, conversation.node_title_snapshot)
        WHEN 'webgemeindezentrum' THEN subject_center.name
        WHEN 'governance_proposal' THEN left(COALESCE(
            subject_proposal.title,
            'Weberstatus für ' || subject_proposal.applicant_title), 200)
    END"
    };
}

macro_rules! conversation_subject_joins {
    () => {
        "\
    FROM domain_conversations AS conversation
    LEFT JOIN domain_nodes AS subject_node ON subject_node.id = conversation.node_id
    LEFT JOIN webgemeindezentren AS subject_center
      ON subject_center.id = conversation.webgemeindezentrum_id
    LEFT JOIN governance_proposals AS subject_proposal
      ON subject_proposal.id = conversation.proposal_id"
    };
}

pub(super) const CONVERSATION_HEADING: &str = conversation_heading!();
pub(super) const CONVERSATION_SUBJECT_JOINS: &str = conversation_subject_joins!();

/// One projection for every conversation kind.
pub(super) const CONVERSATION_COLUMNS: &str = concat!(
    "\
    conversation.id::text AS id,
    conversation.conversation_type,
    ",
    conversation_heading!(),
    " AS title,
    conversation.title_moderated,
    COALESCE((
        SELECT jsonb_agg(jsonb_build_object(
                   'changed_at', renamed.changed_at,
                   'previous_title', renamed.previous_title,
                   'moderated', renamed.moderated
               ) ORDER BY renamed.changed_at)
        FROM (
            SELECT * FROM domain_conversation_title_changes AS title_change
            WHERE title_change.conversation_id = conversation.id
            ORDER BY title_change.changed_at DESC
            LIMIT 20
        ) AS renamed
    ), '[]'::jsonb) AS title_changes,
    conversation.node_id,
    CASE
        WHEN conversation.conversation_type = 'standalone'
             AND related_node.search_visibility = 'public' THEN 'public'
        WHEN conversation.conversation_type <> 'node' OR conversation.node_id IS NULL THEN NULL
        WHEN subject_node.search_visibility = 'public' THEN 'public'
        WHEN subject_node.search_visibility IN ('private', 'hidden')
             AND weltgewebe_search_node_owner_account_id(subject_node.payload) = $1::text
             THEN 'private_author'
        ELSE 'private_reader'
    END AS node_access,
    conversation.node_id_snapshot,
    conversation.node_title_snapshot,
    conversation.webgemeindezentrum_id,
    conversation.proposal_id::text AS proposal_id,
    related_node.id AS related_node_id,
    related_node.title AS related_node_title,
    conversation.created_by_account_id,
    conversation.created_by_title,
    conversation.visibility,
    conversation.created_at,
    conversation.updated_at,
    conversation.archived_at,
    COALESCE(subject_proposal.status NOT IN ('consent', 'voting'), FALSE) AS closed,
    conversation.deleted_at"
);

/// `$1` binds the reading account. A referenced node stays invisible to anyone
/// who may not read it now, even if it was public when it was referenced.
pub(super) const CONVERSATION_JOINS: &str = concat!(
    conversation_subject_joins!(),
    "
    LEFT JOIN domain_nodes AS related_node
      ON related_node.id = conversation.related_node_id
     AND weltgewebe_node_readable_to(
             related_node.id, related_node.search_visibility,
             weltgewebe_search_node_owner_account_id(related_node.payload), $1::text)"
);

#[derive(Debug, sqlx::FromRow)]
pub(super) struct MessageRow {
    id: String,
    conversation_id: String,
    author_account_id: Option<String>,
    author_title: String,
    content: Option<String>,
    revision: i32,
    revised_at: Option<DateTime<Utc>>,
    purpose: Option<String>,
    removed_by: Option<String>,
    references: sqlx::types::Json<Vec<MessageReferenceView>>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    deleted_at: Option<DateTime<Utc>>,
}

/// One projection for every read of a message aliased as `message`.
///
/// A reference names the version it was written against. Its excerpt is that
/// version's text and disappears together with the removed contribution.
pub(super) const MESSAGE_COLUMNS: &str = "\
    message.id::text AS id,
    message.conversation_id::text AS conversation_id,
    message.author_account_id,
    message.author_title,
    message.content,
    message.revision,
    message.revised_at,
    message.purpose,
    message.removed_by,
    (
        SELECT COALESCE(jsonb_agg(jsonb_build_object(
                   'kind', reference.kind,
                   'message_id', target.id,
                   'revision', reference.target_revision,
                   'state', CASE
                       WHEN target.deleted_at IS NOT NULL THEN 'removed'
                       WHEN target.revision <> reference.target_revision THEN 'changed'
                       ELSE 'current' END,
                   'author_title', target.author_title,
                   'excerpt', left(CASE
                       WHEN target.deleted_at IS NOT NULL THEN NULL
                       WHEN target.revision = reference.target_revision THEN target.content
                       ELSE earlier.content END, 160)
               ) ORDER BY reference.kind DESC, target.created_at, target.id), '[]'::jsonb)
        FROM domain_message_references AS reference
        JOIN domain_messages AS target ON target.id = reference.target_message_id
        LEFT JOIN domain_message_revisions AS earlier
          ON earlier.message_id = target.id AND earlier.revision = reference.target_revision
        WHERE reference.message_id = message.id
    ) AS \"references\",
    message.created_at,
    message.updated_at,
    message.deleted_at";

type DirectConversationRow = (
    String,
    Option<String>,
    String,
    DateTime<Utc>,
    DateTime<Utc>,
    i64,
    Option<String>,
    Option<DateTime<Utc>>,
    bool,
    bool,
);

/// Projection of one private conversation as seen by exactly one participant.
///
/// `$1` binds the reading account. The counterpart is exposed as a live account
/// only while that account still exists and is active; a deleted or deactivated
/// counterpart collapses to the immutable title snapshot, which is the same
/// boundary [`require_direct_message_send_allowed`] enforces on the write path.
///
/// `can_send` folds every reason that blocks new messages — counterpart gone and
/// either side's block — into one flag, so the client never has to guess whether
/// the composer is usable. It deliberately does not disclose which side blocked.
const DIRECT_CONVERSATION_PROJECTION: &str = "\
         SELECT conversation.id::text,
                CASE WHEN counterpart_account.id IS NULL THEN NULL ELSE counterpart.account_id END,
                COALESCE(counterpart_account.title, counterpart.account_title_snapshot),
                conversation.created_at,
                conversation.updated_at,
                (
                    SELECT count(*)::bigint
                    FROM domain_messages AS unread
                    WHERE unread.conversation_id = conversation.id
                      AND unread.deleted_at IS NULL
                      AND unread.author_account_id IS DISTINCT FROM $1
                      AND unread.created_at > mine.last_read_at
                ),
                left(latest.content, 160),
                latest.created_at,
                mine.blocked_at IS NOT NULL,
                counterpart_account.id IS NOT NULL
                    AND mine.blocked_at IS NULL
                    AND counterpart.blocked_at IS NULL
         FROM domain_conversations AS conversation
         JOIN domain_direct_conversation_participants AS mine
           ON mine.conversation_id = conversation.id
         JOIN domain_direct_conversation_participants AS counterpart
           ON counterpart.conversation_id = conversation.id
          AND counterpart.slot <> mine.slot
         LEFT JOIN domain_accounts AS counterpart_account
           ON counterpart_account.id = counterpart.account_id
          AND counterpart_account.disabled = FALSE
         LEFT JOIN LATERAL (
             SELECT message.content, message.created_at
             FROM domain_messages AS message
             WHERE message.conversation_id = conversation.id
               AND message.deleted_at IS NULL
             ORDER BY message.created_at DESC, message.id DESC
             LIMIT 1
         ) AS latest ON TRUE
         WHERE conversation.conversation_type = 'direct'
           AND conversation.visibility = 'participants'
           AND conversation.deleted_at IS NULL
           AND mine.account_id = $1";

/// One rename of a standalone conversation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TitleChange {
    pub changed_at: DateTime<Utc>,
    /// Null after moderation, which also erases earlier headings.
    pub previous_title: Option<String>,
    pub moderated: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ConversationView {
    pub id: String,
    pub conversation_type: String,
    /// `active` takes contributions. `closed` belongs to a decided proposal and
    /// `archived` to a removed node; both stay readable.
    pub lifecycle_state: String,
    /// Heading for people; null for private conversations.
    pub title: Option<String>,
    /// An administrator replaced the title chosen by the creator.
    pub title_moderated: bool,
    /// Renames since others contributed, oldest first, at most the newest 20.
    pub title_changes: Vec<TitleChange>,
    pub node_id: Option<String>,
    /// Access to a live node or a public map reference, never a write authorization.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub node_access: Option<String>,
    pub node_id_snapshot: Option<String>,
    pub node_title_snapshot: Option<String>,
    pub webgemeindezentrum_id: Option<String>,
    pub proposal_id: Option<String>,
    /// Optional map reference of a standalone conversation.
    pub related_node_id: Option<String>,
    pub related_node_title: Option<String>,
    pub created_by_account_id: Option<String>,
    pub created_by_title: Option<String>,
    pub visibility: String,
    pub created_at: String,
    pub updated_at: String,
    pub archived_at: Option<String>,
    pub deleted_at: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct MessageView {
    pub id: String,
    pub conversation_id: String,
    pub author_account_id: Option<String>,
    pub author_title: String,
    pub content: Option<String>,
    /// Number of the current text, starting at 1.
    pub revision: i32,
    pub revised_at: Option<String>,
    /// Optional mark chosen by the author: `frage` or `quelle`.
    pub purpose: Option<String>,
    /// Who removed the contribution: `author` or `administration`. Null for
    /// removals from before this was recorded.
    pub removed_by: Option<String>,
    pub references: Vec<MessageReferenceView>,
    pub created_at: String,
    pub updated_at: String,
    pub deleted_at: Option<String>,
}

/// An optional reference to one version of an earlier contribution.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MessageReferenceView {
    /// `verweist_auf` or `wendet_ein_gegen`.
    pub kind: String,
    pub message_id: String,
    pub revision: i32,
    /// `current`, `changed` since then, or `removed`.
    pub state: String,
    pub author_title: String,
    /// First 160 characters of the referenced version, if it is still kept.
    pub excerpt: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct MessagePage {
    pub items: Vec<MessageView>,
    pub page: MessagePageMeta,
    /// Continue here with `GET /conversations/{id}/changes`.
    pub change_cursor: String,
    pub aspects: super::message_history::ConversationAspects,
}

#[derive(Debug, Serialize)]
pub struct MessagePageMeta {
    pub limit: usize,
    pub next_cursor: Option<String>,
    pub has_more: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct DirectConversationView {
    pub id: String,
    pub counterpart_account_id: Option<String>,
    pub counterpart_title: String,
    pub created_at: String,
    pub updated_at: String,
    pub unread_count: i64,
    pub last_message_preview: Option<String>,
    pub last_message_at: Option<String>,
    pub blocked_by_me: bool,
    pub can_send: bool,
}

#[derive(Debug, Serialize)]
pub struct DirectConversationList {
    pub items: Vec<DirectConversationView>,
}

#[derive(Debug)]
pub struct ConversationApiError {
    status: StatusCode,
    code: &'static str,
    message: Cow<'static, str>,
    current: Option<Value>,
    retry_after_seconds: Option<u64>,
}

impl ConversationApiError {
    pub(super) fn new(
        status: StatusCode,
        code: &'static str,
        message: impl Into<Cow<'static, str>>,
    ) -> Self {
        Self {
            status,
            code,
            message: message.into(),
            current: None,
            retry_after_seconds: None,
        }
    }

    pub fn status(&self) -> StatusCode {
        self.status
    }

    pub(super) fn message(&self) -> &str {
        &self.message
    }

    fn current(self, message: &MessageView) -> Self {
        self.current_value(json!(message))
    }

    pub(super) fn current_value(mut self, current: Value) -> Self {
        self.current = Some(current);
        self
    }

    pub(super) fn retry_after(mut self, seconds: u64) -> Self {
        self.retry_after_seconds = Some(seconds);
        self
    }
}

impl IntoResponse for ConversationApiError {
    fn into_response(self) -> Response {
        let retry_after_seconds = self.retry_after_seconds;
        let mut body = json!({
            "code": self.code,
            "message": self.message,
        });
        if let Some(current) = self.current {
            body["current"] = current;
        }
        let mut response = (self.status, Json(body)).into_response();
        if let Some(seconds) = retry_after_seconds {
            if let Ok(value) = HeaderValue::from_str(&seconds.to_string()) {
                response.headers_mut().insert(RETRY_AFTER, value);
            }
        }
        response
    }
}

pub(super) fn timestamp(value: DateTime<Utc>) -> String {
    value.to_rfc3339_opts(SecondsFormat::AutoSi, true)
}

pub(super) fn conversation_from_row(row: ConversationRow) -> ConversationView {
    let lifecycle_state = if row.archived_at.is_some() {
        "archived"
    } else if row.closed {
        "closed"
    } else {
        "active"
    };
    ConversationView {
        id: row.id,
        conversation_type: row.conversation_type,
        lifecycle_state: lifecycle_state.to_string(),
        title: row.title,
        title_moderated: row.title_moderated,
        title_changes: row.title_changes.0,
        node_id: row.node_id,
        node_access: row.node_access,
        node_id_snapshot: row.node_id_snapshot,
        node_title_snapshot: row.node_title_snapshot,
        webgemeindezentrum_id: row.webgemeindezentrum_id,
        proposal_id: row.proposal_id,
        related_node_id: row.related_node_id,
        related_node_title: row.related_node_title,
        created_by_account_id: row.created_by_account_id,
        created_by_title: row.created_by_title,
        visibility: row.visibility,
        created_at: timestamp(row.created_at),
        updated_at: timestamp(row.updated_at),
        archived_at: row.archived_at.map(timestamp),
        deleted_at: row.deleted_at.map(timestamp),
    }
}

pub(super) fn message_from_row(row: MessageRow) -> MessageView {
    MessageView {
        id: row.id,
        conversation_id: row.conversation_id,
        author_account_id: row.author_account_id,
        author_title: row.author_title,
        content: row.content,
        revision: row.revision,
        revised_at: row.revised_at.map(timestamp),
        purpose: row.purpose,
        removed_by: row.removed_by,
        references: row.references.0,
        created_at: timestamp(row.created_at),
        updated_at: timestamp(row.updated_at),
        deleted_at: row.deleted_at.map(timestamp),
    }
}

fn direct_conversation_from_row(row: DirectConversationRow) -> DirectConversationView {
    DirectConversationView {
        id: row.0,
        counterpart_account_id: row.1,
        counterpart_title: row.2,
        created_at: timestamp(row.3),
        updated_at: timestamp(row.4),
        unread_count: row.5,
        last_message_preview: row.6,
        last_message_at: row.7.map(timestamp),
        blocked_by_me: row.8,
        can_send: row.9,
    }
}

fn direct_pair_key(left: &str, right: &str) -> String {
    let (first, second) = if left <= right {
        (left, right)
    } else {
        (right, left)
    };
    format!("{}:{first}{second}", first.len())
}

pub(super) fn database_error(context: &'static str, error: sqlx::Error) -> ConversationApiError {
    tracing::error!(%error, context, "node conversation database operation failed");
    ConversationApiError::new(
        StatusCode::INTERNAL_SERVER_ERROR,
        "conversation_database_error",
        "the conversation store could not complete the request",
    )
}

// Every conversation writer that waits for PostgreSQL account or advisory
// locks must share the same five-connection SQLx admission budget as fenced
// privacy GETs, guest exit, and canonical account/node writers. Otherwise
// waiters hold all remaining connections and prevent a fenced GET's handler
// from releasing its generation FOR SHARE lock. Keep read-only snapshot
// transactions outside this helper: their outer fence already reserves slots.
pub(super) async fn reserve_conversation_pool_capacity(
    context: &'static str,
) -> Result<SemaphorePermit<'static>, ConversationApiError> {
    crate::state::reserve_postgres_domain_operation()
        .await
        .map_err(|error| database_error(context, error))
}

pub(super) fn require_pool(state: &ApiState) -> Result<&PgPool, ConversationApiError> {
    if state.config.domain_read_source != DomainReadSource::Postgres {
        return Err(ConversationApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "conversation_store_unavailable",
            "node conversations require the canonical PostgreSQL domain source",
        ));
    }
    state.db_pool.as_ref().ok_or_else(|| {
        ConversationApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "conversation_store_unavailable",
            "node conversations require an available PostgreSQL connection",
        )
    })
}

pub(super) fn account_id(auth: &AuthContext) -> Result<&str, ConversationApiError> {
    auth.account_id.as_deref().ok_or_else(|| {
        ConversationApiError::new(
            StatusCode::UNAUTHORIZED,
            "authentication_required",
            "an authenticated account is required",
        )
    })
}

/// What a contribution belongs to, as far as its Faden needs to know.
#[derive(Debug, sqlx::FromRow)]
struct ConversationSubject {
    conversation_type: String,
    node_id: Option<String>,
    webgemeindezentrum_id: Option<String>,
    /// The proposal for its own conversation, otherwise the conversation.
    activity_id: String,
}

async fn project_message_participation_faden(
    state: &ApiState,
    auth: &AuthContext,
    subject: &ConversationSubject,
    message_id: &str,
    projection_mode: super::edges::FadenProjectionMode,
) {
    if let Some(node_id) = subject.node_id.as_deref() {
        let projection = match projection_mode {
            super::edges::FadenProjectionMode::Reactivate => {
                ensure_node_activity_faden(
                    state,
                    auth,
                    node_id,
                    super::edges::FadenType::Conversation,
                    &subject.activity_id,
                    message_id,
                )
                .await
            }
            super::edges::FadenProjectionMode::EnsureOnly => {
                repair_node_activity_faden(
                    state,
                    auth,
                    node_id,
                    super::edges::FadenType::Conversation,
                    &subject.activity_id,
                    message_id,
                )
                .await
            }
        };
        if let Err((status, message)) = projection {
            tracing::error!(
                event = "conversation.message_faden_projection.failed",
                node_id,
                message_id,
                %status,
                error = %message,
                "Message remains durable; the derived node Faden is missing"
            );
        }
        return;
    }

    if let Some(center_id) = subject.webgemeindezentrum_id.as_deref() {
        let projection = match projection_mode {
            super::edges::FadenProjectionMode::Reactivate => {
                ensure_webgemeindezentrum_activity_faden(
                    state,
                    auth,
                    center_id,
                    super::edges::FadenType::Conversation,
                    &subject.activity_id,
                )
                .await
            }
            super::edges::FadenProjectionMode::EnsureOnly => {
                repair_webgemeindezentrum_activity_faden(
                    state,
                    auth,
                    center_id,
                    super::edges::FadenType::Conversation,
                    &subject.activity_id,
                )
                .await
            }
        };
        if let Err((status, message)) = projection {
            tracing::error!(
                event = "conversation.center_message_faden_projection.failed",
                center_id,
                message_id,
                %status,
                error = %message,
                "Message remains durable; the derived center Faden is missing"
            );
        }
    }
}

/// Digest of the request an Idempotency-Key stands for, independent of later edits.
pub(super) fn request_fingerprint(request: &Value) -> String {
    digest_fingerprint(request.to_string().as_bytes())
}

/// Must equal the SQL expression that [`update_message`] uses for older rows.
pub(super) fn message_request_fingerprint(content: &str) -> String {
    digest_fingerprint(content.as_bytes())
}

fn digest_fingerprint(bytes: &[u8]) -> String {
    format!("v1:{}", hex::encode(Sha256::digest(bytes)))
}

pub(super) fn json_body<T>(
    payload: Result<Json<T>, JsonRejection>,
) -> Result<T, ConversationApiError> {
    payload.map(|Json(value)| value).map_err(|error| {
        tracing::debug!(%error, "rejected conversation request body");
        ConversationApiError::new(
            StatusCode::BAD_REQUEST,
            "invalid_request_body",
            "the request body must be JSON with exactly the documented fields",
        )
    })
}

/// Tells an absent field apart from an explicit `null`.
pub(super) fn distinguish_null<'de, D>(deserializer: D) -> Result<Option<Option<String>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Option::<String>::deserialize(deserializer).map(Some)
}

pub(super) fn idempotency_conflict() -> ConversationApiError {
    ConversationApiError::new(
        StatusCode::CONFLICT,
        "idempotency_key_conflict",
        "the Idempotency-Key was already used for a different request",
    )
}

pub(super) fn validate_content(content: &str) -> Result<String, ConversationApiError> {
    let content = content.trim();
    let length = content.chars().count();
    if length == 0 || length > MAX_MESSAGE_LENGTH {
        return Err(ConversationApiError::new(
            StatusCode::BAD_REQUEST,
            "invalid_message_content",
            "message content must contain between 1 and 4000 characters",
        ));
    }
    Ok(content.to_string())
}

pub(super) fn validate_author_title(title: &str) -> Result<String, ConversationApiError> {
    let title = title.trim();
    let length = title.chars().count();
    if length == 0 || length > 200 {
        return Err(ConversationApiError::new(
            StatusCode::CONFLICT,
            "author_title_invalid",
            "the canonical account title must contain between 1 and 200 characters",
        ));
    }
    Ok(title.to_string())
}

pub(super) fn parse_conversation_id(value: &str) -> Result<String, ConversationApiError> {
    Uuid::parse_str(value)
        .map(|id| id.to_string())
        .map_err(|_| {
            ConversationApiError::new(
                StatusCode::NOT_FOUND,
                "conversation_not_found",
                "the node conversation does not exist",
            )
        })
}

pub(super) fn parse_message_id(value: &str) -> Result<String, ConversationApiError> {
    Uuid::parse_str(value)
        .map(|id| id.to_string())
        .map_err(|_| {
            ConversationApiError::new(
                StatusCode::NOT_FOUND,
                "message_not_found",
                "the message does not exist in this conversation",
            )
        })
}

pub(super) fn parse_idempotency_key(headers: &HeaderMap) -> Result<String, ConversationApiError> {
    let raw = headers
        .get("Idempotency-Key")
        .and_then(|value| value.to_str().ok())
        .ok_or_else(|| {
            ConversationApiError::new(
                StatusCode::BAD_REQUEST,
                "idempotency_key_required",
                "Idempotency-Key must be a UUID",
            )
        })?;
    Uuid::parse_str(raw)
        .map(|value| value.to_string())
        .map_err(|_| {
            ConversationApiError::new(
                StatusCode::BAD_REQUEST,
                "invalid_idempotency_key",
                "Idempotency-Key must be a UUID",
            )
        })
}

fn check_precondition(
    headers: &HeaderMap,
    current: &MessageView,
) -> Result<(), ConversationApiError> {
    let expected = format!("\"{}\"", current.updated_at);
    match headers.get(IF_MATCH).and_then(|value| value.to_str().ok()) {
        Some(provided) if provided == expected => Ok(()),
        Some(_) => Err(ConversationApiError::new(
            StatusCode::PRECONDITION_FAILED,
            "message_version_conflict",
            "the message was changed by another request",
        )
        .current(current)),
        None => Err(ConversationApiError::new(
            StatusCode::PRECONDITION_REQUIRED,
            "message_version_required",
            "If-Match with the current message updated_at is required",
        )
        .current(current)),
    }
}

// Authorization and response projection MUST observe one PostgreSQL snapshot.
// Otherwise a node can become private and receive a new message between the
// public authorization query and the later message-page query.
pub(super) async fn begin_consistent_conversation_read(
    pool: &PgPool,
) -> Result<Transaction<'_, Postgres>, ConversationApiError> {
    let mut tx = pool
        .begin()
        .await
        .map_err(|error| database_error("begin conversation read snapshot", error))?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
        .execute(&mut *tx)
        .await
        .map_err(|error| database_error("configure conversation read snapshot", error))?;
    Ok(tx)
}

pub(super) async fn require_conversation_read_access(
    tx: &mut Transaction<'_, Postgres>,
    conversation_id: &str,
    auth: &AuthContext,
) -> Result<(), ConversationApiError> {
    let target: Option<(String, String, Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT conversation_type, visibility, node_id, archived_node_visibility FROM domain_conversations \
         WHERE id = $1::uuid AND deleted_at IS NULL",
    )
    .bind(conversation_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(|error| database_error("classify conversation read target", error))?;

    let Some((conversation_type, visibility, node_id, archived_node_visibility)) = target else {
        return Err(ConversationApiError::new(
            StatusCode::NOT_FOUND,
            "conversation_not_found",
            "the conversation does not exist",
        ));
    };

    // System events are account-private and only exposed through
    // /personal-events, never the generic conversation endpoint.
    if conversation_type == "account_event" {
        return Err(ConversationApiError::new(
            StatusCode::NOT_FOUND,
            "conversation_not_found",
            "the conversation does not exist",
        ));
    }

    if visibility == "public" {
        if conversation_type == "node" {
            if let Some(node_id) = node_id.as_deref() {
                let allowed: bool = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM domain_nodes n
                      WHERE n.id = $1
                        AND weltgewebe_node_readable_to(
                          n.id, n.search_visibility,
                          weltgewebe_search_node_owner_account_id(n.payload), $2::text))",
                )
                .bind(node_id)
                .bind(reader_account_id(Some(auth)))
                .fetch_one(&mut **tx)
                .await
                .map_err(|error| database_error("authorize node conversation read", error))?;
                if !allowed {
                    return Err(ConversationApiError::new(
                        StatusCode::NOT_FOUND,
                        "conversation_not_found",
                        "the conversation does not exist",
                    ));
                }
            } else if archived_node_visibility.as_deref() != Some("public") {
                // Public conversation metadata does not grant access to
                // history from a private/revoked deleted node.
                // Historical archives without provenance are fail-closed.
                return Err(ConversationApiError::new(
                    StatusCode::NOT_FOUND,
                    "conversation_not_found",
                    "the conversation does not exist",
                ));
            }
        }
        return Ok(());
    }

    if conversation_type == "direct" && visibility == "participants" {
        let Some(account_id) = auth.account_id.as_deref() else {
            return Err(ConversationApiError::new(
                StatusCode::NOT_FOUND,
                "conversation_not_found",
                "the conversation does not exist",
            ));
        };
        let participant: bool = sqlx::query_scalar(
            "SELECT EXISTS(\
                 SELECT 1 FROM domain_direct_conversation_participants \
                 WHERE conversation_id = $1::uuid AND account_id = $2\
             )",
        )
        .bind(conversation_id)
        .bind(account_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(|error| database_error("authorize direct conversation read", error))?;
        if participant {
            return Ok(());
        }
        return Err(ConversationApiError::new(
            StatusCode::NOT_FOUND,
            "conversation_not_found",
            "the conversation does not exist",
        ));
    }

    Err(ConversationApiError::new(
        StatusCode::INTERNAL_SERVER_ERROR,
        "conversation_visibility_invalid",
        "the conversation visibility contract is invalid",
    ))
}

/// Answered while a proposal conversation accepts no further contributions.
const CONVERSATION_CLOSED: &str = "conversation_closed";
const CONVERSATION_WRITE_BUSY: &str = "conversation_write_busy";

/// A private conversation only carries new messages while both sides are live.
///
/// "Live" means the same thing here as in [`DIRECT_CONVERSATION_PROJECTION`]: the
/// participant row still points at an account row *and* that account is active.
/// Account deletion severs the binding through `ON DELETE SET NULL`, deactivation
/// leaves it in place, and both are a factual exit — so both must reject the send.
/// Otherwise the read projection would hide the composer for a counterpart that
/// the write path still happily accepts.
async fn require_direct_message_send_allowed(
    tx: &mut Transaction<'_, Postgres>,
    conversation_id: &str,
) -> Result<(), ConversationApiError> {
    // Lock participant rows first, then their account rows in canonical id order.
    // The separate account query is deliberate: PostgreSQL cannot lock the nullable
    // side of an outer join, while locking only participants would let a concurrent
    // account deactivation commit after this check but before message delivery.
    let participant_states: Vec<(Option<String>, Option<DateTime<Utc>>)> = sqlx::query_as(
        "SELECT participant.account_id, participant.blocked_at \
         FROM domain_direct_conversation_participants AS participant \
         WHERE participant.conversation_id = $1::uuid \
         ORDER BY participant.slot FOR SHARE OF participant",
    )
    .bind(conversation_id)
    .fetch_all(&mut **tx)
    .await
    .map_err(|error| database_error("lock direct conversation participants", error))?;
    let account_ids: Vec<String> = participant_states
        .iter()
        .filter_map(|(account_id, _)| account_id.clone())
        .collect();
    if participant_states.len() != 2 || account_ids.len() != 2 {
        return Err(ConversationApiError::new(
            StatusCode::CONFLICT,
            "direct_conversation_counterpart_unavailable",
            "the private conversation no longer has two active accounts",
        ));
    }

    let active_account_ids: Vec<String> = sqlx::query_scalar(
        "SELECT id FROM domain_accounts \
         WHERE id IN ($1, $2) AND disabled = FALSE \
         ORDER BY id FOR SHARE",
    )
    .bind(&account_ids[0])
    .bind(&account_ids[1])
    .fetch_all(&mut **tx)
    .await
    .map_err(|error| database_error("lock direct conversation accounts", error))?;
    if active_account_ids.len() != 2 {
        return Err(ConversationApiError::new(
            StatusCode::CONFLICT,
            "direct_conversation_counterpart_unavailable",
            "the private conversation no longer has two active accounts",
        ));
    }
    if participant_states
        .iter()
        .any(|(_, blocked_at)| blocked_at.is_some())
    {
        return Err(ConversationApiError::new(
            StatusCode::FORBIDDEN,
            "direct_conversation_blocked",
            "new messages are disabled for this private conversation",
        ));
    }
    Ok(())
}

fn conversation_write_busy() -> ConversationApiError {
    ConversationApiError::new(
        StatusCode::SERVICE_UNAVAILABLE,
        CONVERSATION_WRITE_BUSY,
        "the conversation is temporarily busy; retry this request",
    )
    .retry_after(1)
}

/// How long a write waits for a node that somebody else is changing right now.
const BUSY_RETRY_BUDGET: Duration = Duration::from_millis(1_500);
const BUSY_RETRY_MIN_DELAY_MS: u64 = 20;
const BUSY_RETRY_MAX_DELAY_MS: u64 = 160;

#[derive(Clone, Copy)]
enum ConversationWrite {
    Contribute,
    Tombstone,
}

/// A transaction together with the pool capacity reserved for it.
struct ConversationWriteTransaction {
    tx: Transaction<'static, Postgres>,
    budget: SemaphorePermit<'static>,
}

/// Open the transaction of one message write and authorize its target.
///
/// Writing into a node conversation takes the node's mutation lock without
/// waiting, because a waiter would occupy pool connections that the lock holder
/// needs. Two people writing at the same moment are ordinary, though. So a busy
/// attempt gives back its connection and its budget, pauses and starts over.
/// Only a node that stays busy is reported to the client.
async fn begin_conversation_write(
    pool: &PgPool,
    conversation_id: &str,
    auth: &AuthContext,
    write: ConversationWrite,
) -> Result<
    (
        ConversationWriteTransaction,
        Result<(), ConversationApiError>,
    ),
    ConversationApiError,
> {
    let started = Instant::now();
    let mut longest_delay = BUSY_RETRY_MIN_DELAY_MS;
    loop {
        let budget =
            reserve_conversation_pool_capacity("reserve conversation transaction pool").await?;
        let mut tx = pool
            .begin()
            .await
            .map_err(|error| database_error("begin conversation write", error))?;
        let allowed = match write {
            ConversationWrite::Contribute => {
                require_conversation_writable(&mut tx, conversation_id, auth).await
            }
            ConversationWrite::Tombstone => {
                require_conversation_tombstone_allowed(&mut tx, conversation_id, auth).await
            }
        };
        let busy = matches!(&allowed, Err(refusal) if refusal.code == CONVERSATION_WRITE_BUSY);
        if !busy || started.elapsed() >= BUSY_RETRY_BUDGET {
            return Ok((ConversationWriteTransaction { tx, budget }, allowed));
        }
        tx.rollback()
            .await
            .map_err(|error| database_error("release busy conversation write", error))?;
        drop(budget);
        // Different pauses keep competing writers from meeting again.
        let chance = u64::from(Uuid::new_v4().as_bytes()[0]);
        let delay = BUSY_RETRY_MIN_DELAY_MS
            + (longest_delay - BUSY_RETRY_MIN_DELAY_MS) * chance / u64::from(u8::MAX);
        tokio::time::sleep(Duration::from_millis(delay)).await;
        longest_delay = (longest_delay * 2).min(BUSY_RETRY_MAX_DELAY_MS);
    }
}

// Classify the current *locked* archive after a previously observed active
// node has disappeared. A node can be deleted between the initial conversation
// classification and the read-visibility precheck; only known-public archives
// may expose the existing 409 conflict. Every other target remains 404.
async fn unavailable_node_conversation_write_error(
    tx: &mut Transaction<'_, Postgres>,
    conversation_id: &str,
) -> Result<ConversationApiError, ConversationApiError> {
    let archived_public: bool = sqlx::query_scalar::<_, bool>(
        "SELECT (archived_at IS NOT NULL AND
                 archived_node_visibility = 'public') IS TRUE
         FROM domain_conversations
         WHERE id = $1::uuid AND deleted_at IS NULL
           AND conversation_type = 'node' AND node_id IS NULL
         FOR SHARE",
    )
    .bind(conversation_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(|error| database_error("verify archived node write contract", error))?
    .unwrap_or(false);
    Ok(if archived_public {
        ConversationApiError::new(
            StatusCode::CONFLICT,
            "conversation_archived",
            "the node conversation is archived and read-only",
        )
    } else {
        ConversationApiError::new(
            StatusCode::NOT_FOUND,
            "conversation_not_found",
            "the conversation does not exist",
        )
    })
}

async fn require_conversation_writable(
    tx: &mut Transaction<'_, Postgres>,
    conversation_id: &str,
    auth: &AuthContext,
) -> Result<(), ConversationApiError> {
    // Fast-path node conversations without touching the global governance cutover row.
    // The first read is only a classification hint; the row is locked and re-read below
    // before the write is authorized, so deletion or an unexpected type change cannot race.
    // Initial classification does not lock the conversation yet: the node
    // mutation advisory lock and node row lock must be acquired FIRST.
    let observed: Option<(String, Option<String>)> = sqlx::query_as(
        "SELECT conversation_type, node_id FROM domain_conversations
         WHERE id = $1::uuid AND deleted_at IS NULL",
    )
    .bind(conversation_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(|error| database_error("classify conversation write target", error))?;

    let (observed_type, observed_node_id) = observed.ok_or_else(|| {
        ConversationApiError::new(
            StatusCode::NOT_FOUND,
            "conversation_not_found",
            "the conversation does not exist",
        )
    })?;

    if observed_type == "node" {
        // Account exit locks the author first, then the node. Do not occupy
        // PostgreSQL pool connections while waiting for this account lock;
        // a node mutation can need another connection to finish.
        let author_account_id = reader_account_id(Some(auth)).ok_or_else(|| {
            ConversationApiError::new(
                StatusCode::NOT_FOUND,
                "conversation_not_found",
                "the conversation does not exist",
            )
        })?;
        // A deleted node has no active advisory key. Preserve the explicit
        // public-archive 409 contract without consulting or locking the author;
        // private/revoked/unknown archives remain indistinguishable from absent.
        if observed_node_id.is_none() {
            return Err(unavailable_node_conversation_write_error(tx, conversation_id).await?);
        }
        // Only known readable nodes may receive a retryable busy response:
        // private/hidden/revoked nodes must continue to look nonexistent.
        // The definitive authorization below is repeated after the node lock.
        let preliminarily_readable = if let Some(node_id) = observed_node_id.as_deref() {
            sqlx::query_scalar::<_, bool>(
                "SELECT (search_visibility = 'public' OR
                   (search_visibility IN ('private','hidden')
                    AND weltgewebe_search_node_owner_account_id(payload) = $2::text)) IS TRUE
                 FROM domain_nodes WHERE id = $1",
            )
            .bind(node_id)
            .bind(author_account_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(|error| database_error("precheck node message privacy", error))?
            .unwrap_or(false)
        } else {
            false
        };
        if !preliminarily_readable {
            // Re-read the conversation under a row lock, not the original
            // classification hint. This distinguishes a concurrently deleted
            // public node from an unreadable, still-active protected node.
            return Err(unavailable_node_conversation_write_error(tx, conversation_id).await?);
        }
        let active_author: Option<String> = sqlx::query_scalar(
            "SELECT id FROM domain_accounts
             WHERE id = $1 AND disabled = FALSE FOR SHARE NOWAIT",
        )
        .bind(author_account_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(|error| {
            if error
                .as_database_error()
                .and_then(|db| db.code())
                .as_deref()
                == Some("55P03")
            {
                conversation_write_busy()
            } else {
                database_error("lock node message author before node", error)
            }
        })?;
        if active_author.is_none() {
            return Err(ConversationApiError::new(
                StatusCode::NOT_FOUND,
                "conversation_not_found",
                "the conversation does not exist",
            ));
        }
        // Canonical node writes acquire the same advisory key. A FOR SHARE
        // row lock also serializes visibility changes by other DB writers.
        // This respects the node -> conversation lock order of node deletion.
        let allowed_node = if let Some(node_id) = observed_node_id.as_deref() {
            let acquired: bool = sqlx::query_scalar("SELECT pg_try_advisory_xact_lock($1::bigint)")
                .bind(node_mutation_lock_key(node_id))
                .fetch_one(&mut **tx)
                .await
                .map_err(|error| database_error("try lock conversation target node", error))?;
            if !acquired {
                return Err(conversation_write_busy());
            }
            sqlx::query_scalar::<_, bool>(
                "SELECT (search_visibility = 'public' OR
                   (search_visibility IN ('private','hidden')
                    AND $2::text IS NOT NULL
                    AND weltgewebe_search_node_owner_account_id(payload) = $2::text)) IS TRUE
                 FROM domain_nodes WHERE id = $1 FOR SHARE",
            )
            .bind(node_id)
            .bind(reader_account_id(Some(auth)))
            .fetch_optional(&mut **tx)
            .await
            .map_err(|error| database_error("authorize conversation message node", error))?
            .unwrap_or(false)
        } else {
            false
        };
        // Preserve the established tuple row mapping without Clippy's nested
        // generic type-complexity warning or an extra persistence abstraction.
        type LockedNodeTarget = (
            String,
            Option<String>,
            Option<DateTime<Utc>>,
            Option<String>,
        );
        let locked_target: Option<LockedNodeTarget> = sqlx::query_as(
            "SELECT conversation_type, node_id, archived_at, archived_node_visibility
                 FROM domain_conversations
                 WHERE id = $1::uuid AND deleted_at IS NULL FOR SHARE",
        )
        .bind(conversation_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(|error| database_error("lock node conversation write target", error))?;

        return match locked_target {
            Some((conversation_type, Some(node_id), None, _)) if conversation_type == "node" => {
                if !allowed_node || observed_node_id.as_deref() != Some(node_id.as_str()) {
                    Err(ConversationApiError::new(
                        StatusCode::NOT_FOUND,
                        "conversation_not_found",
                        "the conversation does not exist",
                    ))
                } else {
                    Ok(())
                }
            }
            Some((conversation_type, None, Some(_), archived_visibility))
                if conversation_type == "node" =>
            {
                if archived_visibility.as_deref() != Some("public") {
                    Err(ConversationApiError::new(
                        StatusCode::NOT_FOUND,
                        "conversation_not_found",
                        "the conversation does not exist",
                    ))
                } else {
                    Err(ConversationApiError::new(
                        StatusCode::CONFLICT,
                        "conversation_archived",
                        "the node conversation is archived and read-only",
                    ))
                }
            }
            None => Err(ConversationApiError::new(
                StatusCode::NOT_FOUND,
                "conversation_not_found",
                "the conversation does not exist",
            )),
            Some(_) => Err(ConversationApiError::new(
                StatusCode::CONFLICT,
                "conversation_write_target_changed",
                "the conversation write target changed while the request was in flight",
            )),
        };
    }

    if matches!(observed_type.as_str(), "webgemeindezentrum" | "standalone") {
        let locked_target: Option<(String, Option<String>, Option<DateTime<Utc>>)> =
            sqlx::query_as(
                "SELECT conversation_type, webgemeindezentrum_id, archived_at \
                 FROM domain_conversations \
                 WHERE id = $1::uuid AND deleted_at IS NULL FOR SHARE",
            )
            .bind(conversation_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(|error| database_error("lock public conversation write target", error))?;

        return match locked_target {
            Some((conversation_type, center_id, None))
                if conversation_type == observed_type
                    && (observed_type == "standalone" || center_id.is_some()) =>
            {
                Ok(())
            }
            None => Err(ConversationApiError::new(
                StatusCode::NOT_FOUND,
                "conversation_not_found",
                "the conversation does not exist",
            )),
            Some(_) => Err(ConversationApiError::new(
                StatusCode::CONFLICT,
                "conversation_write_target_changed",
                "the conversation write target changed while the request was in flight",
            )),
        };
    }

    if observed_type == "governance_proposal" {
        // Account exit and finalization lock account before proposal, too.
        sqlx::query("SELECT id FROM domain_accounts WHERE id = $1 FOR SHARE")
            .bind(account_id(auth)?)
            .execute(&mut **tx)
            .await
            .map_err(|error| database_error("lock proposal message author", error))?;
        let open: Option<bool> = sqlx::query_scalar(
            "SELECT (proposal.status = 'consent' AND proposal.consent_until > NOW())
                 OR (proposal.status = 'voting' AND proposal.voting_until > NOW())
             FROM domain_conversations AS conversation
             JOIN governance_proposals AS proposal ON proposal.id = conversation.proposal_id
             WHERE conversation.id = $1::uuid
             FOR SHARE OF proposal",
        )
        .bind(conversation_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(|error| database_error("lock proposal phase for message", error))?;
        require_canonical_governance_conversation(tx, conversation_id).await?;
        return if open == Some(true) {
            Ok(())
        } else {
            Err(ConversationApiError::new(
                StatusCode::CONFLICT,
                CONVERSATION_CLOSED,
                "the proposal is decided; its conversation stays readable",
            ))
        };
    }

    if observed_type == "direct" {
        let locked_target: Option<(String, String, Option<DateTime<Utc>>)> = sqlx::query_as(
            "SELECT conversation_type, visibility, archived_at \
                 FROM domain_conversations \
                 WHERE id = $1::uuid AND deleted_at IS NULL FOR SHARE",
        )
        .bind(conversation_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(|error| database_error("lock direct conversation write target", error))?;

        match locked_target {
            Some((conversation_type, visibility, None))
                if conversation_type == "direct" && visibility == "participants" => {}
            None => {
                return Err(ConversationApiError::new(
                    StatusCode::NOT_FOUND,
                    "conversation_not_found",
                    "the conversation does not exist",
                ));
            }
            Some(_) => {
                return Err(ConversationApiError::new(
                    StatusCode::CONFLICT,
                    "conversation_write_target_changed",
                    "the conversation write target changed while the request was in flight",
                ));
            }
        }

        let Some(account_id) = auth.account_id.as_deref() else {
            return Err(ConversationApiError::new(
                StatusCode::NOT_FOUND,
                "conversation_not_found",
                "the conversation does not exist",
            ));
        };
        let participant: Option<Option<DateTime<Utc>>> = sqlx::query_scalar(
            "SELECT blocked_at FROM domain_direct_conversation_participants \
             WHERE conversation_id = $1::uuid AND account_id = $2 FOR SHARE",
        )
        .bind(conversation_id)
        .bind(account_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(|error| database_error("authorize direct conversation write", error))?;
        if participant.is_none() {
            return Err(ConversationApiError::new(
                StatusCode::NOT_FOUND,
                "conversation_not_found",
                "the conversation does not exist",
            ));
        }
        return Ok(());
    }

    Err(ConversationApiError::new(
        StatusCode::NOT_FOUND,
        "conversation_not_found",
        "the conversation does not exist",
    ))
}

/// Governance writes use one lock order everywhere: cutover singleton first,
/// conversation row second. This keeps the source stable through commit and
/// prevents a rollback to legacy while an authorized canonical write is in flight.
async fn require_canonical_governance_conversation(
    tx: &mut Transaction<'_, Postgres>,
    conversation_id: &str,
) -> Result<(), ConversationApiError> {
    let governance_source: Option<String> = sqlx::query_scalar(
        "SELECT governance_source FROM domain_conversation_cutover_state WHERE singleton FOR SHARE",
    )
    .fetch_optional(&mut **tx)
    .await
    .map_err(|error| database_error("lock conversation write cutover", error))?;
    let locked: Option<String> = sqlx::query_scalar(
        "SELECT id::text FROM domain_conversations
         WHERE id = $1::uuid AND deleted_at IS NULL FOR SHARE",
    )
    .bind(conversation_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(|error| database_error("lock governance conversation", error))?;
    if locked.is_none() {
        return Err(ConversationApiError::new(
            StatusCode::NOT_FOUND,
            "conversation_not_found",
            "the conversation does not exist",
        ));
    }
    if governance_source.as_deref() != Some("canonical") {
        return Err(ConversationApiError::new(
            StatusCode::CONFLICT,
            "conversation_write_not_active",
            "governance conversation writes are not active before canonical cutover",
        ));
    }
    Ok(())
}

async fn require_conversation_tombstone_allowed(
    tx: &mut Transaction<'_, Postgres>,
    conversation_id: &str,
    auth: &AuthContext,
) -> Result<(), ConversationApiError> {
    let observed: Option<(String, Option<String>)> = sqlx::query_as(
        "SELECT conversation_type, node_id FROM domain_conversations
         WHERE id = $1::uuid AND deleted_at IS NULL",
    )
    .bind(conversation_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(|error| database_error("classify conversation tombstone target", error))?;
    let (conversation_type, node_id) = observed.ok_or_else(|| {
        ConversationApiError::new(
            StatusCode::NOT_FOUND,
            "conversation_not_found",
            "the conversation does not exist",
        )
    })?;

    if conversation_type == "node" {
        if node_id.is_some() {
            // Reuse the same transaction-scoped node advisory/row lock and
            // visibility check as POST/PATCH. This must run BEFORE loading
            // the message or returning an If-Match precondition body.
            return require_conversation_writable(tx, conversation_id, auth).await;
        }

        // Archived node histories deliberately allow their original public
        // message authors to tombstone; private/unknown historical archives
        // have no such ordinary public capability.
        let archived_visibility: Option<Option<String>> = sqlx::query_scalar(
            "SELECT archived_node_visibility FROM domain_conversations
             WHERE id = $1::uuid AND conversation_type = 'node'
               AND node_id IS NULL AND archived_at IS NOT NULL
               AND deleted_at IS NULL FOR SHARE",
        )
        .bind(conversation_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(|error| database_error("authorize archived node message tombstone", error))?;
        if archived_visibility.flatten().as_deref() == Some("public") {
            return Ok(());
        }
        return Err(ConversationApiError::new(
            StatusCode::NOT_FOUND,
            "conversation_not_found",
            "the conversation does not exist",
        ));
    }

    if conversation_type == "governance_proposal" {
        // Withdrawing a contribution stays possible after the decision.
        return require_canonical_governance_conversation(tx, conversation_id).await;
    }

    require_conversation_writable(tx, conversation_id, auth).await
}

async fn load_message_for_update(
    tx: &mut Transaction<'_, Postgres>,
    conversation_id: &str,
    message_id: &str,
) -> Result<MessageView, ConversationApiError> {
    sqlx::query(
        "SELECT 1 FROM domain_messages \
         WHERE id = $1::uuid AND conversation_id = $2::uuid FOR UPDATE",
    )
    .bind(message_id)
    .bind(conversation_id)
    .execute(&mut **tx)
    .await
    .map_err(|error| database_error("lock message for update", error))?;
    load_message(tx, conversation_id, message_id).await
}

pub(super) async fn load_message(
    tx: &mut Transaction<'_, Postgres>,
    conversation_id: &str,
    message_id: &str,
) -> Result<MessageView, ConversationApiError> {
    let row: Option<MessageRow> = sqlx::query_as(&format!(
        "SELECT {MESSAGE_COLUMNS} FROM domain_messages AS message \
         WHERE message.id = $1::uuid AND message.conversation_id = $2::uuid"
    ))
    .bind(message_id)
    .bind(conversation_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(|error| database_error("load message", error))?;

    row.map(message_from_row).ok_or_else(|| {
        ConversationApiError::new(
            StatusCode::NOT_FOUND,
            "message_not_found",
            "the message does not exist in this conversation",
        )
    })
}

fn require_author(auth: &AuthContext, message: &MessageView) -> Result<(), ConversationApiError> {
    if auth
        .account_id
        .as_deref()
        .is_some_and(|account_id| message.author_account_id.as_deref() == Some(account_id))
    {
        return Ok(());
    }
    Err(ConversationApiError::new(
        StatusCode::FORBIDDEN,
        "message_author_required",
        "only the message author may edit this message",
    ))
}

fn require_author_or_admin(
    auth: &AuthContext,
    message: &MessageView,
) -> Result<(), ConversationApiError> {
    if auth.role == Role::Admin
        || auth
            .account_id
            .as_deref()
            .is_some_and(|account_id| message.author_account_id.as_deref() == Some(account_id))
    {
        return Ok(());
    }
    Err(ConversationApiError::new(
        StatusCode::FORBIDDEN,
        "message_owner_required",
        "only the message author or an administrator may remove this message",
    ))
}

/// Load one conversation for display. The caller has already authorized reading.
pub(super) async fn load_conversation(
    tx: &mut Transaction<'_, Postgres>,
    conversation_id: &str,
    auth: &AuthContext,
) -> Result<ConversationView, ConversationApiError> {
    let row: Option<ConversationRow> = sqlx::query_as(&format!(
        "SELECT {CONVERSATION_COLUMNS} {CONVERSATION_JOINS}
         WHERE conversation.id = $2::uuid AND conversation.deleted_at IS NULL"
    ))
    .bind(reader_account_id(Some(auth)))
    .bind(conversation_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(|error| database_error("load conversation", error))?;
    row.map(conversation_from_row).ok_or_else(|| {
        ConversationApiError::new(
            StatusCode::NOT_FOUND,
            "conversation_not_found",
            "the conversation does not exist",
        )
    })
}

pub async fn get_node_conversation(
    State(state): State<ApiState>,
    Path(node_id): Path<String>,
    Extension(auth): Extension<AuthContext>,
) -> Result<Json<ConversationView>, ConversationApiError> {
    let pool = require_pool(&state)?;
    let mut tx = begin_consistent_conversation_read(pool).await?;
    let id: Option<String> = sqlx::query_scalar(
        "SELECT id::text FROM domain_conversations WHERE node_id = $1 AND deleted_at IS NULL",
    )
    .bind(node_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|error| database_error("get node conversation", error))?;

    let id = id.ok_or_else(|| {
        ConversationApiError::new(
            StatusCode::NOT_FOUND,
            "conversation_not_found",
            "the node conversation does not exist",
        )
    })?;
    require_conversation_read_access(&mut tx, &id, &auth).await?;
    let view = load_conversation(&mut tx, &id, &auth).await?;
    tx.commit()
        .await
        .map_err(|error| database_error("commit node conversation read snapshot", error))?;
    Ok(Json(view))
}

pub async fn get_conversation(
    State(state): State<ApiState>,
    Path(id): Path<String>,
    Extension(auth): Extension<AuthContext>,
) -> Result<Json<ConversationView>, ConversationApiError> {
    let pool = require_pool(&state)?;
    let id = parse_conversation_id(&id)?;
    let mut tx = begin_consistent_conversation_read(pool).await?;
    require_conversation_read_access(&mut tx, &id, &auth).await?;
    let view = load_conversation(&mut tx, &id, &auth).await?;
    tx.commit()
        .await
        .map_err(|error| database_error("commit conversation read snapshot", error))?;
    Ok(Json(view))
}

#[derive(Debug, Deserialize)]
pub struct MessageListQuery {
    limit: Option<usize>,
    cursor: Option<String>,
    /// Only contributions of one kind: `frage`, `quelle` or `einwand`.
    aspect: Option<String>,
}

pub async fn list_messages(
    State(state): State<ApiState>,
    Path(conversation_id): Path<String>,
    Query(query): Query<MessageListQuery>,
    Extension(auth): Extension<AuthContext>,
) -> Result<Json<MessagePage>, ConversationApiError> {
    let pool = require_pool(&state)?;
    let conversation_id = parse_conversation_id(&conversation_id)?;
    let mut tx = begin_consistent_conversation_read(pool).await?;
    // This already checks existence/deletion in the SAME snapshot.
    require_conversation_read_access(&mut tx, &conversation_id, &auth).await?;

    let limit = query.limit.unwrap_or(DEFAULT_MESSAGE_PAGE_SIZE);
    if limit == 0 || limit > MAX_MESSAGE_PAGE_SIZE {
        return Err(ConversationApiError::new(
            StatusCode::BAD_REQUEST,
            "invalid_page_size",
            "limit must be between 1 and 50",
        ));
    }

    let aspect = message_history::parse_aspect(query.aspect.as_deref())?;

    let cursor_id = match query.cursor.as_deref() {
        Some(token) if !token.is_empty() => {
            let decoded = decode_cursor(token).map_err(|_| {
                ConversationApiError::new(
                    StatusCode::BAD_REQUEST,
                    "invalid_cursor",
                    "cursor is malformed or does not belong to this conversation",
                )
            })?;
            let canonical = Uuid::parse_str(&decoded).map_err(|_| {
                ConversationApiError::new(
                    StatusCode::BAD_REQUEST,
                    "invalid_cursor",
                    "cursor is malformed or does not belong to this conversation",
                )
            })?;
            Some(canonical.to_string())
        }
        _ => None,
    };

    let boundary: Option<(DateTime<Utc>, String)> = if let Some(cursor_id) = cursor_id {
        let position = sqlx::query_as(
            "SELECT created_at, id::text FROM domain_messages \
             WHERE id = $1::uuid AND conversation_id = $2::uuid",
        )
        .bind(cursor_id)
        .bind(&conversation_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|error| database_error("resolve message cursor", error))?;
        Some(position.ok_or_else(|| {
            ConversationApiError::new(
                StatusCode::BAD_REQUEST,
                "invalid_cursor",
                "cursor is malformed or does not belong to this conversation",
            )
        })?)
    } else {
        None
    };
    let (boundary_at, boundary_id) = boundary.unzip();
    let rows: Vec<MessageRow> = sqlx::query_as(&format!(
        "SELECT {MESSAGE_COLUMNS} FROM domain_messages AS message \
         WHERE message.conversation_id = $1::uuid \
           AND ($2::timestamptz IS NULL OR (message.created_at, message.id) < ($2, $3::uuid)) \
           AND ($4::text IS NULL OR message.purpose = $4 \
                OR ($4 = 'einwand' AND EXISTS ( \
                    SELECT 1 FROM domain_message_references AS objection \
                    WHERE objection.message_id = message.id \
                      AND objection.kind = 'wendet_ein_gegen'))) \
         ORDER BY message.created_at DESC, message.id DESC LIMIT $5"
    ))
    .bind(&conversation_id)
    .bind(boundary_at)
    .bind(boundary_id)
    .bind(aspect)
    .bind((limit + 1) as i64)
    .fetch_all(&mut *tx)
    .await
    .map_err(|error| database_error("list messages", error))?;
    let change_cursor = message_history::current_change_cursor(&mut tx, &conversation_id).await?;
    let aspects = message_history::load_aspects(&mut tx, &conversation_id).await?;

    tx.commit()
        .await
        .map_err(|error| database_error("commit message page read snapshot", error))?;
    let has_more = rows.len() > limit;
    let mut items: Vec<MessageView> = rows.into_iter().take(limit).map(message_from_row).collect();
    items.reverse();
    // The page is returned oldest-first for the UI, so the first item is the
    // oldest row in this page and therefore the boundary for the next older page.
    let next_cursor = if has_more {
        items.first().map(|message| encode_cursor(&message.id))
    } else {
        None
    };

    Ok(Json(MessagePage {
        items,
        page: MessagePageMeta {
            limit,
            next_cursor,
            has_more,
        },
        change_cursor,
        aspects,
    }))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateMessageRequest {
    content: String,
    purpose: Option<String>,
    #[serde(default)]
    references: Vec<MessageReferenceInput>,
}

impl CreateMessageRequest {
    pub(super) fn text(content: String) -> Self {
        Self {
            content,
            purpose: None,
            references: Vec::new(),
        }
    }
}

pub async fn create_message(
    State(state): State<ApiState>,
    Path(conversation_id): Path<String>,
    Extension(auth): Extension<AuthContext>,
    headers: HeaderMap,
    payload: Result<Json<CreateMessageRequest>, JsonRejection>,
) -> Result<(StatusCode, Json<MessageView>), ConversationApiError> {
    require_pool(&state)?;
    account_id(&auth)?;
    let idempotency_key = parse_idempotency_key(&headers)?;
    let request = json_body(payload)?;
    let conversation_id = parse_conversation_id(&conversation_id)?;
    let (status, message) =
        post_message(&state, &auth, &conversation_id, idempotency_key, request).await?;
    Ok((status, Json(message)))
}

/// The one way a contribution enters any conversation, whatever route asked.
pub(super) async fn post_message(
    state: &ApiState,
    auth: &AuthContext,
    conversation_id: &str,
    idempotency_key: String,
    request: CreateMessageRequest,
) -> Result<(StatusCode, MessageView), ConversationApiError> {
    let pool = require_pool(state)?;
    let author_account_id = account_id(auth)?.to_string();
    let content = validate_content(&request.content)?;
    let purpose = message_history::parse_purpose(request.purpose.as_deref())?;
    let references = message_history::validate_references(request.references)?;
    let fingerprint = if purpose.is_none() && references.is_empty() {
        message_request_fingerprint(&content)
    } else {
        request_fingerprint(&json!({
            "content": content,
            "purpose": purpose,
            "references": references,
        }))
    };

    settle_due_proposal(state, pool, conversation_id).await?;
    let (write, allowed) =
        begin_conversation_write(pool, conversation_id, auth, ConversationWrite::Contribute)
            .await?;
    let ConversationWriteTransaction {
        mut tx,
        budget: _conversation_budget,
    } = write;
    if let Err(refusal) = allowed {
        // The proposal may have closed between a lost answer and its retry.
        if refusal.code == CONVERSATION_CLOSED {
            let earlier = find_idempotent_message(
                &mut tx,
                conversation_id,
                &author_account_id,
                &idempotency_key,
            )
            .await?;
            if let Some(earlier) = earlier {
                return replayed_message(&mut tx, earlier, &fingerprint, &content)
                    .await
                    .map(|message| (StatusCode::OK, message));
            }
        }
        return Err(refusal);
    }
    let subject: ConversationSubject = sqlx::query_as(
        "SELECT conversation.conversation_type, conversation.node_id,
                COALESCE(conversation.webgemeindezentrum_id, proposal.webgemeindezentrum_id)
                    AS webgemeindezentrum_id,
                COALESCE(conversation.proposal_id, conversation.id)::text AS activity_id
         FROM domain_conversations AS conversation
         LEFT JOIN governance_proposals AS proposal ON proposal.id = conversation.proposal_id
         WHERE conversation.id = $1::uuid",
    )
    .bind(conversation_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(|error| database_error("load conversation subject for message create", error))?;

    let author_title: Option<String> =
        sqlx::query_scalar("SELECT title FROM domain_accounts WHERE id = $1")
            .bind(&author_account_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(|error| database_error("load message author", error))?;
    let author_title = author_title.ok_or_else(|| {
        ConversationApiError::new(
            StatusCode::CONFLICT,
            "author_account_not_persisted",
            "the authenticated account is not present in the canonical domain store",
        )
    })?;
    let author_title = validate_author_title(&author_title)?;

    let rate_limit_key = format!("conversation-message-rate:{conversation_id}:{author_account_id}");
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
        .bind(&rate_limit_key)
        .fetch_one(&mut *tx)
        .await
        .map_err(|error| database_error("lock message rate window", error))?;

    if let Some(existing) = find_idempotent_message(
        &mut tx,
        conversation_id,
        &author_account_id,
        &idempotency_key,
    )
    .await?
    {
        let existing = replayed_message(&mut tx, existing, &fingerprint, &content).await?;
        tx.commit()
            .await
            .map_err(|error| database_error("commit idempotent message replay", error))?;
        // The post-commit Faden projection acquires the same shared budget.
        drop(_conversation_budget);
        if existing.deleted_at.is_none() {
            project_message_participation_faden(
                state,
                auth,
                &subject,
                &existing.id,
                super::edges::FadenProjectionMode::EnsureOnly,
            )
            .await;
        }
        return Ok((StatusCode::OK, existing));
    }

    if subject.conversation_type == "direct" {
        let delivery_lock_key = format!("direct-conversation-delivery:{conversation_id}");
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
            .bind(&delivery_lock_key)
            .fetch_one(&mut *tx)
            .await
            .map_err(|error| database_error("lock private conversation delivery", error))?;
        require_direct_message_send_allowed(&mut tx, conversation_id).await?;
        let global_rate_key = format!("direct-message-global-rate:{author_account_id}");
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
            .bind(&global_rate_key)
            .fetch_one(&mut *tx)
            .await
            .map_err(|error| database_error("lock global private message rate window", error))?;
        let global_recent_count: i64 = sqlx::query_scalar(
            "SELECT count(*)::bigint
             FROM domain_messages AS message
             JOIN domain_conversations AS conversation
               ON conversation.id = message.conversation_id
             WHERE conversation.conversation_type = 'direct'
               AND message.author_account_id = $1
               AND message.created_at > NOW() - INTERVAL '1 minute'",
        )
        .bind(&author_account_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(|error| database_error("count global private message rate", error))?;
        if global_recent_count >= DIRECT_MESSAGE_RATE_LIMIT_PER_MINUTE {
            return Err(ConversationApiError::new(
                StatusCode::TOO_MANY_REQUESTS,
                "direct_message_rate_limited",
                "at most 30 private messages per minute are allowed across conversations",
            )
            .retry_after(60));
        }
    }

    let recent_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM domain_messages
         WHERE conversation_id = $1::uuid
           AND author_account_id = $2
           AND created_at > NOW() - INTERVAL '1 minute'",
    )
    .bind(conversation_id)
    .bind(&author_account_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(|error| database_error("count recent messages", error))?;
    if recent_count >= MESSAGE_RATE_LIMIT_PER_MINUTE {
        return Err(ConversationApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "message_rate_limited",
            "at most 10 new messages per minute are allowed in one conversation",
        )
        .retry_after(60));
    }

    message_history::require_reference_targets(&mut tx, conversation_id, &references).await?;

    let message_id = Uuid::new_v4().to_string();
    // Dated once the locks are held: read markers and title changes rely on
    // the order in which writes took effect, not in which they began.
    let dated_under_lock = matches!(subject.conversation_type.as_str(), "direct" | "standalone");
    sqlx::query(
        "WITH message_stamp AS (
             SELECT CASE WHEN $7 THEN clock_timestamp() ELSE NOW() END AS value
         )
         INSERT INTO domain_messages (
             id, conversation_id, author_account_id, author_title, content, idempotency_key,
             created_at, updated_at, request_fingerprint, purpose
         )
         SELECT $1::uuid, $2::uuid, $3, $4, $5, $6::uuid,
                message_stamp.value, message_stamp.value, $8, $9
         FROM message_stamp",
    )
    .bind(&message_id)
    .bind(conversation_id)
    .bind(&author_account_id)
    .bind(&author_title)
    .bind(&content)
    .bind(&idempotency_key)
    .bind(dated_under_lock)
    .bind(&fingerprint)
    .bind(purpose)
    .execute(&mut *tx)
    .await
    .map_err(|error| database_error("insert message", error))?;
    message_history::insert_references(&mut tx, &message_id, &references).await?;
    let message = load_message(&mut tx, conversation_id, &message_id).await?;

    tx.commit()
        .await
        .map_err(|error| database_error("commit message create", error))?;
    // The post-commit Faden projection acquires the same shared budget.
    drop(_conversation_budget);
    project_message_participation_faden(
        state,
        auth,
        &subject,
        &message.id,
        super::edges::FadenProjectionMode::Reactivate,
    )
    .await;
    Ok((StatusCode::CREATED, message))
}

async fn find_idempotent_message(
    tx: &mut Transaction<'_, Postgres>,
    conversation_id: &str,
    author_account_id: &str,
    idempotency_key: &str,
) -> Result<Option<MessageView>, ConversationApiError> {
    let row: Option<MessageRow> = sqlx::query_as(&format!(
        "SELECT {MESSAGE_COLUMNS}
         FROM domain_messages AS message
         WHERE message.conversation_id = $1::uuid
           AND message.author_account_id = $2
           AND message.idempotency_key = $3::uuid"
    ))
    .bind(conversation_id)
    .bind(author_account_id)
    .bind(idempotency_key)
    .fetch_optional(&mut **tx)
    .await
    .map_err(|error| database_error("load idempotent message", error))?;
    Ok(row.map(message_from_row))
}

/// The key stands for the original request, so a later edit or removal still
/// answers with the current message and never creates a second one. A removed
/// message keeps neither its text nor anything comparable.
async fn replayed_message(
    tx: &mut Transaction<'_, Postgres>,
    existing: MessageView,
    fingerprint: &str,
    content: &str,
) -> Result<MessageView, ConversationApiError> {
    let stored_fingerprint: Option<String> =
        sqlx::query_scalar("SELECT request_fingerprint FROM domain_messages WHERE id = $1::uuid")
            .bind(&existing.id)
            .fetch_one(&mut **tx)
            .await
            .map_err(|error| database_error("load message request fingerprint", error))?;
    let same_request = existing.deleted_at.is_some()
        || match stored_fingerprint {
            Some(stored) => stored == fingerprint,
            None => existing.content.as_deref() == Some(content),
        };
    if same_request {
        Ok(existing)
    } else {
        Err(idempotency_conflict())
    }
}

/// A passed deadline changes the phase only once it is evaluated. Do that first,
/// so that a conversation does not look closed between two proposal phases.
async fn settle_due_proposal(
    state: &ApiState,
    pool: &PgPool,
    conversation_id: &str,
) -> Result<(), ConversationApiError> {
    let due: bool = sqlx::query_scalar(
        "SELECT EXISTS (
             SELECT 1 FROM domain_conversations AS conversation
             JOIN governance_proposals AS proposal ON proposal.id = conversation.proposal_id
             WHERE conversation.id = $1::uuid
               AND ((proposal.status = 'consent' AND proposal.consent_until <= NOW())
                 OR (proposal.status = 'voting' AND proposal.voting_until <= NOW())))",
    )
    .bind(conversation_id)
    .fetch_one(pool)
    .await
    .map_err(|error| database_error("check proposal deadline", error))?;
    if !due {
        return Ok(());
    }
    let outcomes = governance::finalize_due_proposals(pool, Utc::now())
        .await
        .map_err(|error| database_error("evaluate proposal deadline", error))?;
    governance::apply_promotions_to_store(&state.accounts, &outcomes).await;
    Ok(())
}

/// Absent fields stay as they are; `"purpose": null` clears the mark.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateMessageRequest {
    content: Option<String>,
    #[serde(default, deserialize_with = "distinguish_null")]
    purpose: Option<Option<String>>,
}

pub async fn update_message(
    State(state): State<ApiState>,
    Path((conversation_id, message_id)): Path<(String, String)>,
    Extension(auth): Extension<AuthContext>,
    headers: HeaderMap,
    payload: Result<Json<UpdateMessageRequest>, JsonRejection>,
) -> Result<Json<MessageView>, ConversationApiError> {
    let pool = require_pool(&state)?;
    let request = json_body(payload)?;
    let content = request
        .content
        .as_deref()
        .map(validate_content)
        .transpose()?;
    let purpose = request
        .purpose
        .map(|purpose| message_history::parse_purpose(purpose.as_deref()))
        .transpose()?;
    if content.is_none() && purpose.is_none() {
        return Err(ConversationApiError::new(
            StatusCode::BAD_REQUEST,
            "invalid_request_body",
            "at least one of content and purpose is required",
        ));
    }
    let conversation_id = parse_conversation_id(&conversation_id)?;
    let message_id = parse_message_id(&message_id)?;
    settle_due_proposal(&state, pool, &conversation_id).await?;
    let (write, allowed) =
        begin_conversation_write(pool, &conversation_id, &auth, ConversationWrite::Contribute)
            .await?;
    let ConversationWriteTransaction {
        mut tx,
        budget: _conversation_budget,
    } = write;
    allowed?;
    let current = load_message_for_update(&mut tx, &conversation_id, &message_id).await?;
    require_author(&auth, &current)?;
    check_precondition(&headers, &current)?;
    if current.deleted_at.is_some() {
        return Err(ConversationApiError::new(
            StatusCode::CONFLICT,
            "message_deleted",
            "a tombstoned message cannot be edited",
        ));
    }
    let new_text = content.is_some() && content != current.content;
    let new_purpose = purpose
        .as_ref()
        .is_some_and(|purpose| *purpose != current.purpose.as_deref());
    // Nothing new keeps its version token, so no reader needs to hear of it.
    if !new_text && !new_purpose {
        tx.commit()
            .await
            .map_err(|error| database_error("commit unchanged message", error))?;
        return Ok(Json(current));
    }
    if current.revision >= MAX_MESSAGE_REVISIONS && new_text {
        return Err(ConversationApiError::new(
            StatusCode::CONFLICT,
            "message_revision_limit",
            "this message reached its 100 versions; write a new contribution instead",
        ));
    }

    sqlx::query(
        "UPDATE domain_messages
         SET content = COALESCE($1, content),
             purpose = CASE WHEN $3 THEN $4 ELSE purpose END,
             -- Messages from before request fingerprints still know their
             -- original text until this first edit.
             request_fingerprint = COALESCE(request_fingerprint, CASE
                 WHEN updated_at = created_at
                 THEN 'v1:' || encode(sha256(convert_to(content, 'UTF8')), 'hex') END),
             updated_at = GREATEST(NOW(), updated_at + INTERVAL '1 microsecond')
         WHERE id = $2::uuid",
    )
    .bind(content)
    .bind(&message_id)
    .bind(purpose.is_some())
    .bind(purpose.flatten())
    .execute(&mut *tx)
    .await
    .map_err(|error| database_error("update message", error))?;
    let message = load_message(&mut tx, &conversation_id, &message_id).await?;
    tx.commit()
        .await
        .map_err(|error| database_error("commit message update", error))?;
    Ok(Json(message))
}

pub async fn delete_message(
    State(state): State<ApiState>,
    Path((conversation_id, message_id)): Path<(String, String)>,
    Extension(auth): Extension<AuthContext>,
    headers: HeaderMap,
) -> Result<Json<MessageView>, ConversationApiError> {
    let pool = require_pool(&state)?;
    let conversation_id = parse_conversation_id(&conversation_id)?;
    let message_id = parse_message_id(&message_id)?;
    let (write, allowed) =
        begin_conversation_write(pool, &conversation_id, &auth, ConversationWrite::Tombstone)
            .await?;
    let ConversationWriteTransaction {
        mut tx,
        budget: _conversation_budget,
    } = write;
    allowed?;
    let conversation_type: String = sqlx::query_scalar(
        "SELECT conversation_type FROM domain_conversations WHERE id = $1::uuid",
    )
    .bind(&conversation_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(|error| database_error("load conversation type for message tombstone", error))?;
    let current = load_message_for_update(&mut tx, &conversation_id, &message_id).await?;
    if conversation_type == "direct" {
        require_author(&auth, &current)?;
    } else {
        require_author_or_admin(&auth, &current)?;
    }
    check_precondition(&headers, &current)?;
    if current.deleted_at.is_some() {
        tx.commit()
            .await
            .map_err(|error| database_error("commit existing tombstone", error))?;
        return Ok(Json(current));
    }

    // Removing one's own contribution is a withdrawal, also for administrators.
    let removed_by = if require_author(&auth, &current).is_ok() {
        "author"
    } else {
        "administration"
    };
    sqlx::query(
        "UPDATE domain_messages
         SET content = NULL,
             removed_by = $2,
             deleted_at = GREATEST(NOW(), updated_at + INTERVAL '1 microsecond'),
             updated_at = GREATEST(NOW(), updated_at + INTERVAL '1 microsecond')
         WHERE id = $1::uuid",
    )
    .bind(&message_id)
    .bind(removed_by)
    .execute(&mut *tx)
    .await
    .map_err(|error| database_error("tombstone message", error))?;
    let message = load_message(&mut tx, &conversation_id, &message_id).await?;
    tx.commit()
        .await
        .map_err(|error| database_error("commit message tombstone", error))?;
    Ok(Json(message))
}

async fn load_direct_conversation_for_account(
    pool: &PgPool,
    conversation_id: &str,
    account_id: &str,
) -> Result<DirectConversationView, ConversationApiError> {
    let row: Option<DirectConversationRow> = sqlx::query_as(&format!(
        "{DIRECT_CONVERSATION_PROJECTION}
           AND conversation.id = $2::uuid"
    ))
    .bind(account_id)
    .bind(conversation_id)
    .fetch_optional(pool)
    .await
    .map_err(|error| database_error("load private conversation", error))?;

    row.map(direct_conversation_from_row).ok_or_else(|| {
        ConversationApiError::new(
            StatusCode::NOT_FOUND,
            "conversation_not_found",
            "the conversation does not exist",
        )
    })
}

pub async fn list_direct_conversations(
    State(state): State<ApiState>,
    Extension(auth): Extension<AuthContext>,
) -> Result<Json<DirectConversationList>, ConversationApiError> {
    let pool = require_pool(&state)?;
    let account_id = account_id(&auth)?;
    let rows: Vec<DirectConversationRow> = sqlx::query_as(&format!(
        "{DIRECT_CONVERSATION_PROJECTION}
         ORDER BY conversation.updated_at DESC, conversation.id DESC"
    ))
    .bind(account_id)
    .fetch_all(pool)
    .await
    .map_err(|error| database_error("list private conversations", error))?;

    Ok(Json(DirectConversationList {
        items: rows.into_iter().map(direct_conversation_from_row).collect(),
    }))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateDirectConversationRequest {
    recipient_account_id: String,
}

pub async fn create_direct_conversation(
    State(state): State<ApiState>,
    Extension(auth): Extension<AuthContext>,
    Json(request): Json<CreateDirectConversationRequest>,
) -> Result<(StatusCode, Json<DirectConversationView>), ConversationApiError> {
    let pool = require_pool(&state)?;
    let sender_id = account_id(&auth)?.to_string();
    let recipient_id = request.recipient_account_id.trim().to_string();
    if recipient_id.is_empty() {
        return Err(ConversationApiError::new(
            StatusCode::BAD_REQUEST,
            "recipient_required",
            "recipient_account_id is required",
        ));
    }
    if recipient_id == sender_id {
        return Err(ConversationApiError::new(
            StatusCode::BAD_REQUEST,
            "direct_message_self_recipient",
            "a private conversation requires another account",
        ));
    }

    let pair_key = direct_pair_key(&sender_id, &recipient_id);
    let _conversation_budget =
        reserve_conversation_pool_capacity("reserve conversation transaction pool").await?;
    let mut tx = pool
        .begin()
        .await
        .map_err(|error| database_error("begin private conversation create", error))?;

    // Lock both accounts in canonical id order. Concurrent A→B and B→A requests
    // therefore cannot deadlock while creating the same pair.
    let account_rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT id, title FROM domain_accounts
         WHERE id IN ($1, $2) AND disabled = FALSE
         ORDER BY id
         FOR SHARE",
    )
    .bind(&sender_id)
    .bind(&recipient_id)
    .fetch_all(&mut *tx)
    .await
    .map_err(|error| database_error("lock private conversation accounts", error))?;

    let sender_title = account_rows
        .iter()
        .find(|(id, _)| id == &sender_id)
        .map(|(_, title)| title.clone())
        .ok_or_else(|| {
            ConversationApiError::new(
                StatusCode::CONFLICT,
                "author_account_not_persisted",
                "the authenticated account is not present in the canonical domain store",
            )
        })?;
    let recipient_title = account_rows
        .iter()
        .find(|(id, _)| id == &recipient_id)
        .map(|(_, title)| title.clone())
        .ok_or_else(|| {
            ConversationApiError::new(
                StatusCode::NOT_FOUND,
                "recipient_not_found",
                "the recipient account does not exist",
            )
        })?;
    let sender_title = validate_author_title(&sender_title)?;
    let recipient_title = validate_author_title(&recipient_title)?;

    let pair_lock_key = format!("direct-conversation-pair:{pair_key}");
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
        .bind(&pair_lock_key)
        .fetch_one(&mut *tx)
        .await
        .map_err(|error| database_error("lock private conversation pair", error))?;

    let existing_id: Option<String> = sqlx::query_scalar(
        "SELECT id::text FROM domain_conversations
         WHERE conversation_type = 'direct'
           AND direct_pair_key = $1
           AND deleted_at IS NULL
         FOR SHARE",
    )
    .bind(&pair_key)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|error| database_error("load existing private conversation", error))?;

    if let Some(existing_id) = existing_id {
        let active_participants: i64 = sqlx::query_scalar(
            "SELECT count(*)::bigint
             FROM domain_direct_conversation_participants
             WHERE conversation_id = $1::uuid
               AND account_id IN ($2, $3)",
        )
        .bind(&existing_id)
        .bind(&sender_id)
        .bind(&recipient_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(|error| database_error("verify existing private participants", error))?;
        if active_participants != 2 {
            return Err(ConversationApiError::new(
                StatusCode::CONFLICT,
                "direct_conversation_pair_retired",
                "this account pair cannot inherit a retired private conversation",
            ));
        }
        tx.commit()
            .await
            .map_err(|error| database_error("commit private conversation lookup", error))?;
        let view = load_direct_conversation_for_account(pool, &existing_id, &sender_id).await?;
        return Ok((StatusCode::OK, Json(view)));
    }

    let creator_rate_key = format!("direct-conversation-create-rate:{sender_id}");
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
        .bind(&creator_rate_key)
        .fetch_one(&mut *tx)
        .await
        .map_err(|error| database_error("lock private conversation create rate", error))?;
    let recent_created_count: i64 = sqlx::query_scalar(
        "SELECT count(*)::bigint FROM domain_conversations
         WHERE conversation_type = 'direct'
           AND direct_created_by_account_id = $1
           AND created_at > NOW() - INTERVAL '1 hour'",
    )
    .bind(&sender_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(|error| database_error("count private conversations created recently", error))?;
    if recent_created_count >= DIRECT_CONVERSATION_CREATE_LIMIT_PER_HOUR {
        return Err(ConversationApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "direct_conversation_create_rate_limited",
            "at most 20 new private conversations per hour are allowed",
        )
        .retry_after(3600));
    }

    let conversation_id = Uuid::new_v4().to_string();
    sqlx::query(
        "INSERT INTO domain_conversations (
             id, conversation_type, visibility, direct_pair_key, direct_created_by_account_id
         ) VALUES ($1::uuid, 'direct', 'participants', $2, $3)",
    )
    .bind(&conversation_id)
    .bind(&pair_key)
    .bind(&sender_id)
    .execute(&mut *tx)
    .await
    .map_err(|error| database_error("insert private conversation", error))?;

    let (slot_one_id, slot_one_title, slot_two_id, slot_two_title) = if sender_id <= recipient_id {
        (&sender_id, &sender_title, &recipient_id, &recipient_title)
    } else {
        (&recipient_id, &recipient_title, &sender_id, &sender_title)
    };
    sqlx::query(
        "INSERT INTO domain_direct_conversation_participants (
             conversation_id, slot, account_id, account_title_snapshot
         ) VALUES
             ($1::uuid, 1, $2, $3),
             ($1::uuid, 2, $4, $5)",
    )
    .bind(&conversation_id)
    .bind(slot_one_id)
    .bind(slot_one_title)
    .bind(slot_two_id)
    .bind(slot_two_title)
    .execute(&mut *tx)
    .await
    .map_err(|error| database_error("insert private conversation participants", error))?;

    tx.commit()
        .await
        .map_err(|error| database_error("commit private conversation create", error))?;
    let view = load_direct_conversation_for_account(pool, &conversation_id, &sender_id).await?;
    Ok((StatusCode::CREATED, Json(view)))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MarkDirectConversationReadRequest {
    through_message_id: String,
}

pub async fn mark_direct_conversation_read(
    State(state): State<ApiState>,
    Path(conversation_id): Path<String>,
    Extension(auth): Extension<AuthContext>,
    Json(request): Json<MarkDirectConversationReadRequest>,
) -> Result<StatusCode, ConversationApiError> {
    let pool = require_pool(&state)?;
    let account_id = account_id(&auth)?;
    let conversation_id = parse_conversation_id(&conversation_id)?;
    let through_message_id = parse_message_id(&request.through_message_id)?;
    let _conversation_budget =
        reserve_conversation_pool_capacity("reserve conversation transaction pool").await?;
    let mut tx = pool
        .begin()
        .await
        .map_err(|error| database_error("begin private conversation read marker", error))?;

    let delivery_lock_key = format!("direct-conversation-delivery:{conversation_id}");
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
        .bind(&delivery_lock_key)
        .fetch_one(&mut *tx)
        .await
        .map_err(|error| database_error("lock private conversation read marker", error))?;

    let through_created_at: Option<DateTime<Utc>> = sqlx::query_scalar(
        "SELECT message.created_at
         FROM domain_messages AS message
         JOIN domain_conversations AS conversation
           ON conversation.id = message.conversation_id
         JOIN domain_direct_conversation_participants AS participant
           ON participant.conversation_id = conversation.id
         WHERE conversation.id = $1::uuid
           AND conversation.conversation_type = 'direct'
           AND conversation.visibility = 'participants'
           AND conversation.deleted_at IS NULL
           AND participant.account_id = $2
           AND message.id = $3::uuid
         FOR SHARE OF conversation, participant, message",
    )
    .bind(&conversation_id)
    .bind(account_id)
    .bind(&through_message_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|error| database_error("load private conversation read boundary", error))?;
    let through_created_at = through_created_at.ok_or_else(|| {
        ConversationApiError::new(
            StatusCode::NOT_FOUND,
            "conversation_not_found",
            "the conversation or read boundary does not exist",
        )
    })?;

    let result = sqlx::query(
        "UPDATE domain_direct_conversation_participants
         SET last_read_at = GREATEST(last_read_at, $3)
         WHERE conversation_id = $1::uuid
           AND account_id = $2",
    )
    .bind(&conversation_id)
    .bind(account_id)
    .bind(through_created_at)
    .execute(&mut *tx)
    .await
    .map_err(|error| database_error("mark private conversation read", error))?;
    if result.rows_affected() == 0 {
        return Err(ConversationApiError::new(
            StatusCode::NOT_FOUND,
            "conversation_not_found",
            "the conversation does not exist",
        ));
    }
    tx.commit()
        .await
        .map_err(|error| database_error("commit private conversation read marker", error))?;
    Ok(StatusCode::NO_CONTENT)
}

/// Toggle the caller's own block flag and answer with the refreshed projection.
///
/// The full view is returned instead of a bare `blocked` flag because releasing
/// one's own block does not necessarily restore `can_send`: the counterpart may
/// still block, or may have left. The client would otherwise re-enable its
/// composer on a state the server rejects.
async fn set_direct_conversation_block(
    state: &ApiState,
    auth: &AuthContext,
    conversation_id: &str,
    blocked: bool,
) -> Result<Json<DirectConversationView>, ConversationApiError> {
    let pool = require_pool(state)?;
    let account_id = account_id(auth)?;
    let conversation_id = parse_conversation_id(conversation_id)?;
    let _conversation_budget =
        reserve_conversation_pool_capacity("reserve direct conversation block pool").await?;
    let result = if blocked {
        sqlx::query(
            "UPDATE domain_direct_conversation_participants AS participant
             SET blocked_at = COALESCE(participant.blocked_at, clock_timestamp())
             FROM domain_conversations AS conversation
             WHERE participant.conversation_id = conversation.id
               AND conversation.id = $1::uuid
               AND conversation.conversation_type = 'direct'
               AND conversation.deleted_at IS NULL
               AND participant.account_id = $2",
        )
        .bind(&conversation_id)
        .bind(account_id)
        .execute(pool)
        .await
    } else {
        sqlx::query(
            "UPDATE domain_direct_conversation_participants AS participant
             SET blocked_at = NULL
             FROM domain_conversations AS conversation
             WHERE participant.conversation_id = conversation.id
               AND conversation.id = $1::uuid
               AND conversation.conversation_type = 'direct'
               AND conversation.deleted_at IS NULL
               AND participant.account_id = $2",
        )
        .bind(&conversation_id)
        .bind(account_id)
        .execute(pool)
        .await
    }
    .map_err(|error| database_error("update private conversation block state", error))?;

    if result.rows_affected() == 0 {
        return Err(ConversationApiError::new(
            StatusCode::NOT_FOUND,
            "conversation_not_found",
            "the conversation does not exist",
        ));
    }
    load_direct_conversation_for_account(pool, &conversation_id, account_id)
        .await
        .map(Json)
}

pub async fn block_direct_conversation(
    State(state): State<ApiState>,
    Path(conversation_id): Path<String>,
    Extension(auth): Extension<AuthContext>,
) -> Result<Json<DirectConversationView>, ConversationApiError> {
    set_direct_conversation_block(&state, &auth, &conversation_id, true).await
}

pub async fn unblock_direct_conversation(
    State(state): State<ApiState>,
    Path(conversation_id): Path<String>,
    Extension(auth): Extension<AuthContext>,
) -> Result<Json<DirectConversationView>, ConversationApiError> {
    set_direct_conversation_block(&state, &auth, &conversation_id, false).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_validation_trims_and_bounds_plain_text() {
        assert_eq!(validate_content("  Hallo  ").unwrap(), "Hallo");
        assert_eq!(
            validate_content("   ").unwrap_err().code,
            "invalid_message_content"
        );
        assert_eq!(
            validate_content(&"x".repeat(MAX_MESSAGE_LENGTH + 1))
                .unwrap_err()
                .code,
            "invalid_message_content"
        );
    }

    #[test]
    fn direct_pair_key_is_symmetric_and_unambiguous() {
        assert_eq!(
            direct_pair_key("account-a", "account-b"),
            direct_pair_key("account-b", "account-a")
        );
        assert_ne!(direct_pair_key("ab", "c"), direct_pair_key("a", "bc"));
    }

    fn empty_conversation_row(at: DateTime<Utc>) -> ConversationRow {
        ConversationRow {
            id: String::new(),
            node_id: None,
            node_access: None,
            node_id_snapshot: None,
            node_title_snapshot: None,
            conversation_type: String::new(),
            visibility: "public".to_string(),
            created_at: at,
            updated_at: at,
            archived_at: None,
            closed: false,
            deleted_at: None,
            title: None,
            title_moderated: false,
            title_changes: sqlx::types::Json(Vec::new()),
            webgemeindezentrum_id: None,
            proposal_id: None,
            related_node_id: None,
            related_node_title: None,
            created_by_account_id: None,
            created_by_title: None,
        }
    }

    #[test]
    fn conversation_view_exposes_active_node_lifecycle() {
        let created_at = DateTime::parse_from_rfc3339("2026-07-27T08:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let view = conversation_from_row(ConversationRow {
            id: Uuid::new_v4().to_string(),
            node_id: Some("active-node".to_string()),
            conversation_type: "node".to_string(),
            created_at,
            updated_at: created_at,
            ..empty_conversation_row(created_at)
        });

        assert_eq!(view.lifecycle_state, "active");
        assert_eq!(view.node_id.as_deref(), Some("active-node"));
        assert_eq!(view.node_id_snapshot, None);
        assert_eq!(view.archived_at, None);
    }

    #[test]
    fn conversation_view_accepts_governance_target_without_node() {
        let created_at = DateTime::parse_from_rfc3339("2026-07-22T12:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let updated_at = DateTime::parse_from_rfc3339("2026-07-22T12:00:01Z")
            .unwrap()
            .with_timezone(&Utc);
        let view = conversation_from_row(ConversationRow {
            id: Uuid::new_v4().to_string(),
            node_id: None,
            conversation_type: "governance_proposal".to_string(),
            created_at,
            updated_at,
            ..empty_conversation_row(created_at)
        });

        assert_eq!(view.conversation_type, "governance_proposal");
        assert_eq!(view.lifecycle_state, "active");
        assert_eq!(view.node_id, None);
        assert_eq!(view.node_id_snapshot, None);
        assert_eq!(view.archived_at, None);
    }

    #[test]
    fn conversation_view_exposes_archived_node_context() {
        let created_at = DateTime::parse_from_rfc3339("2026-07-27T09:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let archived_at = DateTime::parse_from_rfc3339("2026-07-27T09:05:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let view = conversation_from_row(ConversationRow {
            id: Uuid::new_v4().to_string(),
            node_id: None,
            node_id_snapshot: Some("deleted-node".to_string()),
            node_title_snapshot: Some("Gelöschter Knoten".to_string()),
            conversation_type: "node".to_string(),
            created_at,
            updated_at: archived_at,
            archived_at: Some(archived_at),
            ..empty_conversation_row(created_at)
        });

        assert_eq!(view.lifecycle_state, "archived");
        assert_eq!(view.node_id, None);
        assert_eq!(view.node_id_snapshot.as_deref(), Some("deleted-node"));
        assert_eq!(
            view.node_title_snapshot.as_deref(),
            Some("Gelöschter Knoten")
        );
        assert_eq!(view.archived_at.as_deref(), Some("2026-07-27T09:05:00Z"));
    }

    #[test]
    fn precondition_uses_the_public_updated_at_value() {
        let message = MessageView {
            id: Uuid::new_v4().to_string(),
            conversation_id: Uuid::new_v4().to_string(),
            author_account_id: Some("account-a".to_string()),
            author_title: "A".to_string(),
            content: Some("Hallo".to_string()),
            revision: 1,
            revised_at: None,
            purpose: None,
            removed_by: None,
            references: Vec::new(),
            created_at: "2026-07-19T12:00:00Z".to_string(),
            updated_at: "2026-07-19T12:00:00.123456Z".to_string(),
            deleted_at: None,
        };
        let mut headers = HeaderMap::new();
        headers.insert(IF_MATCH, "\"2026-07-19T12:00:00.123456Z\"".parse().unwrap());
        assert!(check_precondition(&headers, &message).is_ok());
        headers.insert(IF_MATCH, "\"stale\"".parse().unwrap());
        assert_eq!(
            check_precondition(&headers, &message).unwrap_err().code,
            "message_version_conflict"
        );
    }
}
