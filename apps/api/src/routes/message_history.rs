//! Versions, optional references and changes of conversation messages.
//!
//! These handlers extend the canonical message model from
//! [`super::conversations`]. The database counts versions, keeps the earlier
//! texts of public contributions and assigns a change position to every write.
//! Every request checks the reader's current rights, also for earlier versions.

use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    Extension, Json,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{Postgres, Transaction};

use crate::{middleware::auth::AuthContext, state::ApiState};

use super::{
    conversations::{
        begin_consistent_conversation_read, database_error, load_message, message_from_row,
        parse_conversation_id, parse_message_id, require_conversation_read_access, require_pool,
        timestamp, ConversationApiError, MessageRow, MessageView, MESSAGE_COLUMNS,
    },
    query::{decode_cursor, encode_cursor},
};

const MAX_MESSAGE_REFERENCES: usize = 5;
const DEFAULT_CHANGE_PAGE_SIZE: usize = 50;
const MAX_CHANGE_PAGE_SIZE: usize = 50;

fn invalid_request(code: &'static str, message: &'static str) -> ConversationApiError {
    ConversationApiError::new(StatusCode::BAD_REQUEST, code, message)
}

pub(super) fn parse_purpose(
    purpose: Option<&str>,
) -> Result<Option<&'static str>, ConversationApiError> {
    match purpose {
        None => Ok(None),
        Some("frage") => Ok(Some("frage")),
        Some("quelle") => Ok(Some("quelle")),
        Some(_) => Err(invalid_request(
            "invalid_message_purpose",
            "purpose must be frage, quelle or null",
        )),
    }
}

/// Aspects are the marks authors chose plus contributions that object.
pub(super) fn parse_aspect(
    aspect: Option<&str>,
) -> Result<Option<&'static str>, ConversationApiError> {
    match aspect {
        Some("einwand") => Ok(Some("einwand")),
        other => parse_purpose(other).map_err(|_| {
            invalid_request("invalid_aspect", "aspect must be frage, quelle or einwand")
        }),
    }
}

/// How many visible contributions a reader finds under each aspect.
#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct ConversationAspects {
    pub frage: i64,
    pub quelle: i64,
    pub einwand: i64,
}

pub(super) async fn load_aspects(
    tx: &mut Transaction<'_, Postgres>,
    conversation_id: &str,
) -> Result<ConversationAspects, ConversationApiError> {
    // Removing a contribution also removes its mark and its references.
    sqlx::query_as(
        "SELECT count(*) FILTER (WHERE message.purpose = 'frage') AS frage,
                count(*) FILTER (WHERE message.purpose = 'quelle') AS quelle,
                count(*) FILTER (WHERE EXISTS (
                    SELECT 1 FROM domain_message_references AS objection
                    WHERE objection.message_id = message.id
                      AND objection.kind = 'wendet_ein_gegen')) AS einwand
         FROM domain_messages AS message
         WHERE message.conversation_id = $1::uuid AND message.deleted_at IS NULL",
    )
    .bind(conversation_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(|error| database_error("count conversation aspects", error))
}

/// One reference as sent by a client. The revision says what the author read.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct MessageReferenceInput {
    kind: String,
    message_id: String,
    revision: i32,
}

pub(super) fn validate_references(
    references: Vec<MessageReferenceInput>,
) -> Result<Vec<MessageReferenceInput>, ConversationApiError> {
    if references.len() > MAX_MESSAGE_REFERENCES {
        return Err(invalid_request(
            "too_many_message_references",
            "a message may carry at most 5 references",
        ));
    }
    let mut validated: Vec<MessageReferenceInput> = Vec::with_capacity(references.len());
    for mut reference in references {
        if !matches!(reference.kind.as_str(), "verweist_auf" | "wendet_ein_gegen")
            || reference.revision < 1
        {
            return Err(invalid_request(
                "invalid_message_reference",
                "a reference needs kind verweist_auf or wendet_ein_gegen, message_id and revision",
            ));
        }
        reference.message_id = parse_message_id(&reference.message_id)?;
        if validated
            .iter()
            .any(|known| known.kind == reference.kind && known.message_id == reference.message_id)
        {
            return Err(invalid_request(
                "duplicate_message_reference",
                "the same message may be referenced only once per kind",
            ));
        }
        validated.push(reference);
    }
    // The order carries no meaning, so a reordered retry is the same request.
    validated.sort_by(|left, right| {
        (&left.kind, &left.message_id).cmp(&(&right.kind, &right.message_id))
    });
    Ok(validated)
}

/// References stay inside one conversation. Whoever may read a contribution may
/// therefore read everything it refers to, without a second permission check.
pub(super) async fn require_reference_targets(
    tx: &mut Transaction<'_, Postgres>,
    conversation_id: &str,
    references: &[MessageReferenceInput],
) -> Result<(), ConversationApiError> {
    // An editor locks the message first and the change counter second. Take the
    // same order here, before the new message counts. A statement of its own
    // lets the check below see what an editor committed in the meantime.
    let target_ids: Vec<&str> = references
        .iter()
        .map(|reference| reference.message_id.as_str())
        .collect();
    sqlx::query(
        "SELECT 1 FROM domain_messages
         WHERE id = ANY($1::text[]::uuid[]) AND conversation_id = $2::uuid
         ORDER BY id FOR KEY SHARE",
    )
    .bind(&target_ids)
    .bind(conversation_id)
    .execute(&mut **tx)
    .await
    .map_err(|error| database_error("lock message reference targets", error))?;
    for reference in references {
        let target: Option<(bool, bool)> = sqlx::query_as(
            "SELECT target.deleted_at IS NOT NULL,
                    target.revision = $3 OR EXISTS (
                        SELECT 1 FROM domain_message_revisions AS earlier
                        WHERE earlier.message_id = target.id AND earlier.revision = $3)
             FROM domain_messages AS target
             WHERE target.id = $1::uuid AND target.conversation_id = $2::uuid",
        )
        .bind(&reference.message_id)
        .bind(conversation_id)
        .bind(reference.revision)
        .fetch_optional(&mut **tx)
        .await
        .map_err(|error| database_error("resolve message reference", error))?;
        match target {
            Some((false, true)) => {}
            Some((true, _)) => {
                return Err(ConversationApiError::new(
                    StatusCode::CONFLICT,
                    "reference_target_removed",
                    "a referenced message was removed",
                ));
            }
            Some((false, false)) | None => {
                return Err(ConversationApiError::new(
                    StatusCode::NOT_FOUND,
                    "reference_target_not_found",
                    "a referenced message or version does not exist in this conversation",
                ));
            }
        }
    }
    Ok(())
}

pub(super) async fn insert_references(
    tx: &mut Transaction<'_, Postgres>,
    message_id: &str,
    references: &[MessageReferenceInput],
) -> Result<(), ConversationApiError> {
    for reference in references {
        sqlx::query(
            "INSERT INTO domain_message_references
                 (message_id, kind, target_message_id, target_revision)
             VALUES ($1::uuid, $2, $3::uuid, $4)",
        )
        .bind(message_id)
        .bind(&reference.kind)
        .bind(&reference.message_id)
        .bind(reference.revision)
        .execute(&mut **tx)
        .await
        .map_err(|error| database_error("insert message reference", error))?;
    }
    Ok(())
}

fn encode_change_cursor(conversation_id: &str, position: i64) -> String {
    encode_cursor(&format!("{conversation_id}|{position}"))
}

fn decode_change_cursor(token: &str, conversation_id: &str) -> Result<i64, ConversationApiError> {
    decode_cursor(token)
        .ok()
        .as_deref()
        .and_then(|decoded| decoded.split_once('|'))
        .filter(|(conversation, _)| *conversation == conversation_id)
        .and_then(|(_, position)| position.parse::<i64>().ok())
        .filter(|position| *position >= 0)
        .ok_or_else(|| {
            invalid_request(
                "invalid_cursor",
                "since is malformed or does not belong to this conversation",
            )
        })
}

async fn last_change_position(
    tx: &mut Transaction<'_, Postgres>,
    conversation_id: &str,
) -> Result<i64, ConversationApiError> {
    sqlx::query_scalar::<_, i64>(
        "SELECT last_position FROM domain_conversation_change_counters
         WHERE conversation_id = $1::uuid",
    )
    .bind(conversation_id)
    .fetch_optional(&mut **tx)
    .await
    .map(Option::unwrap_or_default)
    .map_err(|error| database_error("load conversation change position", error))
}

/// The position up to which this snapshot already shows every change.
pub(super) async fn current_change_cursor(
    tx: &mut Transaction<'_, Postgres>,
    conversation_id: &str,
) -> Result<String, ConversationApiError> {
    let position = last_change_position(tx, conversation_id).await?;
    Ok(encode_change_cursor(conversation_id, position))
}

#[derive(Debug, Deserialize)]
pub struct MessageChangesQuery {
    /// `change_cursor` or `next_since` of an earlier answer; absent starts at
    /// the beginning.
    since: Option<String>,
    limit: Option<usize>,
}

#[derive(Debug, Serialize)]
pub struct MessageChanges {
    /// Current state of every changed message, each at most once.
    pub items: Vec<MessageView>,
    pub next_since: String,
    pub has_more: bool,
    pub aspects: ConversationAspects,
}

/// GET /conversations/{id}/changes — everything written, edited or removed
/// since a known position, in the order in which it became visible.
pub async fn list_message_changes(
    State(state): State<ApiState>,
    Path(conversation_id): Path<String>,
    Query(query): Query<MessageChangesQuery>,
    Extension(auth): Extension<AuthContext>,
) -> Result<Json<MessageChanges>, ConversationApiError> {
    let pool = require_pool(&state)?;
    let conversation_id = parse_conversation_id(&conversation_id)?;
    let limit = query.limit.unwrap_or(DEFAULT_CHANGE_PAGE_SIZE);
    if limit == 0 || limit > MAX_CHANGE_PAGE_SIZE {
        return Err(invalid_request(
            "invalid_page_size",
            "limit must be between 1 and 50",
        ));
    }
    let mut tx = begin_consistent_conversation_read(pool).await?;
    require_conversation_read_access(&mut tx, &conversation_id, &auth).await?;
    let since = query
        .since
        .as_deref()
        .filter(|token| !token.is_empty())
        .map(|token| decode_change_cursor(token, &conversation_id))
        .transpose()?
        .unwrap_or(0);
    let last = last_change_position(&mut tx, &conversation_id).await?;
    if since > last {
        // Only a restored older database can know less than its reader.
        return Err(ConversationApiError::new(
            StatusCode::GONE,
            "change_cursor_expired",
            "this position is unknown; read the conversation again from the start",
        ));
    }

    // The unique index bounds the page; a message moves on with every change.
    let positions: Vec<i64> = sqlx::query_scalar(
        "SELECT change_position FROM domain_messages
         WHERE conversation_id = $1::uuid AND change_position > $2
         ORDER BY change_position LIMIT $3",
    )
    .bind(&conversation_id)
    .bind(since)
    .bind((limit + 1) as i64)
    .fetch_all(&mut *tx)
    .await
    .map_err(|error| database_error("list changed message positions", error))?;
    let has_more = positions.len() > limit;
    let through = if has_more { positions[limit - 1] } else { last };
    let rows: Vec<MessageRow> = sqlx::query_as(&format!(
        "SELECT {MESSAGE_COLUMNS} FROM domain_messages AS message
         WHERE message.conversation_id = $1::uuid
           AND message.change_position > $2 AND message.change_position <= $3
         ORDER BY message.change_position"
    ))
    .bind(&conversation_id)
    .bind(since)
    .bind(through)
    .fetch_all(&mut *tx)
    .await
    .map_err(|error| database_error("list changed messages", error))?;
    let aspects = load_aspects(&mut tx, &conversation_id).await?;
    tx.commit()
        .await
        .map_err(|error| database_error("commit change read snapshot", error))?;

    Ok(Json(MessageChanges {
        items: rows.into_iter().map(message_from_row).collect(),
        next_since: encode_change_cursor(&conversation_id, through),
        has_more,
        aspects,
    }))
}

/// GET /conversations/{conversation_id}/messages/{message_id}
pub async fn get_message(
    State(state): State<ApiState>,
    Path((conversation_id, message_id)): Path<(String, String)>,
    Extension(auth): Extension<AuthContext>,
) -> Result<Json<MessageView>, ConversationApiError> {
    let pool = require_pool(&state)?;
    let conversation_id = parse_conversation_id(&conversation_id)?;
    let message_id = parse_message_id(&message_id)?;
    let mut tx = begin_consistent_conversation_read(pool).await?;
    require_conversation_read_access(&mut tx, &conversation_id, &auth).await?;
    let message = load_message(&mut tx, &conversation_id, &message_id).await?;
    tx.commit()
        .await
        .map_err(|error| database_error("commit message read snapshot", error))?;
    Ok(Json(message))
}

#[derive(Debug, Serialize)]
pub struct MessageRevisions {
    /// Oldest first. Versions from before they were recorded are missing, a
    /// removed contribution has none.
    pub items: Vec<MessageRevisionView>,
    pub message: MessageView,
}

#[derive(Debug, Serialize)]
pub struct MessageRevisionView {
    pub revision: i32,
    pub content: String,
    pub created_at: String,
}

/// GET /conversations/{conversation_id}/messages/{message_id}/revisions
pub async fn list_message_revisions(
    State(state): State<ApiState>,
    Path((conversation_id, message_id)): Path<(String, String)>,
    Extension(auth): Extension<AuthContext>,
) -> Result<Json<MessageRevisions>, ConversationApiError> {
    let pool = require_pool(&state)?;
    let conversation_id = parse_conversation_id(&conversation_id)?;
    let message_id = parse_message_id(&message_id)?;
    let mut tx = begin_consistent_conversation_read(pool).await?;
    require_conversation_read_access(&mut tx, &conversation_id, &auth).await?;
    let message = load_message(&mut tx, &conversation_id, &message_id).await?;
    let earlier: Vec<(i32, String, DateTime<Utc>)> = sqlx::query_as(
        "SELECT revision, content, created_at FROM domain_message_revisions
         WHERE message_id = $1::uuid ORDER BY revision",
    )
    .bind(&message_id)
    .fetch_all(&mut *tx)
    .await
    .map_err(|error| database_error("list message revisions", error))?;
    tx.commit()
        .await
        .map_err(|error| database_error("commit revision read snapshot", error))?;

    let mut items: Vec<MessageRevisionView> = earlier
        .into_iter()
        .map(|(revision, content, created_at)| MessageRevisionView {
            revision,
            content,
            created_at: timestamp(created_at),
        })
        .collect();
    if let Some(content) = &message.content {
        items.push(MessageRevisionView {
            revision: message.revision,
            content: content.clone(),
            created_at: message
                .revised_at
                .clone()
                .unwrap_or_else(|| message.created_at.clone()),
        });
    }
    Ok(Json(MessageRevisions { items, message }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONVERSATION: &str = "61000000-0000-4000-8000-000000000001";
    const OTHER: &str = "61000000-0000-4000-8000-000000000002";

    fn reference(kind: &str, message_id: &str, revision: i32) -> MessageReferenceInput {
        MessageReferenceInput {
            kind: kind.to_string(),
            message_id: message_id.to_string(),
            revision,
        }
    }

    #[test]
    fn change_cursor_belongs_to_one_conversation() {
        let token = encode_change_cursor(CONVERSATION, 7);
        assert_eq!(decode_change_cursor(&token, CONVERSATION).expect("own"), 7);
        assert!(decode_change_cursor(&token, OTHER).is_err());
        assert!(decode_change_cursor("zz", CONVERSATION).is_err());
        let negative = encode_change_cursor(CONVERSATION, -1);
        assert!(decode_change_cursor(&negative, CONVERSATION).is_err());
    }

    #[test]
    fn references_are_bounded_unique_and_order_free() {
        let left = reference("verweist_auf", CONVERSATION, 1);
        let right = reference("wendet_ein_gegen", OTHER, 2);
        assert_eq!(
            validate_references(vec![left.clone(), right.clone()]).expect("valid"),
            validate_references(vec![right, left.clone()]).expect("reordered")
        );
        for invalid in [
            vec![left.clone(), left.clone()],
            vec![left.clone(); 6],
            vec![reference("stimmt_zu", OTHER, 1)],
            vec![reference("verweist_auf", "kein-beitrag", 1)],
            vec![reference("verweist_auf", OTHER, 0)],
        ] {
            assert!(validate_references(invalid).is_err());
        }
    }

    #[test]
    fn objection_is_an_aspect_but_no_purpose() {
        assert_eq!(
            parse_aspect(Some("einwand")).expect("aspect"),
            Some("einwand")
        );
        assert!(parse_purpose(Some("einwand")).is_err());
        assert_eq!(parse_purpose(None).expect("none"), None);
    }
}
