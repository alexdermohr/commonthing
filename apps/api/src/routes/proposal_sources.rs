//! Where a proposal came from: the conversation and the contributions it names.
//!
//! A proposal stores only ids and versions. The text always comes from the
//! conversation, under the reader's current rights and without anything that
//! was removed since.

use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{types::Json, Postgres, Transaction};

use crate::{
    governance::{ProposalSource, ProposalSourceReference},
    middleware::auth::AuthContext,
};

use super::conversations::{
    database_error, load_conversation, parse_conversation_id, parse_message_id,
    require_conversation_read_access, ConversationApiError,
};

const MAX_SOURCE_REFERENCES: usize = 20;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SourceInput {
    conversation_id: String,
    #[serde(default)]
    references: Vec<ReferenceInput>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReferenceInput {
    message_id: String,
    revision: i32,
}

pub(super) fn parse_source(
    source: Option<&Value>,
) -> Result<Option<ProposalSource>, ConversationApiError> {
    let Some(source) = source else {
        return Ok(None);
    };
    let invalid = |message| {
        ConversationApiError::new(StatusCode::BAD_REQUEST, "invalid_proposal_source", message)
    };
    let input = SourceInput::deserialize(source).map_err(|_| {
        invalid("source needs conversation_id and optional references with message_id and revision")
    })?;
    if input.references.len() > MAX_SOURCE_REFERENCES {
        return Err(invalid("source may name at most 20 contributions"));
    }
    let mut references = Vec::with_capacity(input.references.len());
    for reference in input.references {
        if reference.revision < 1 {
            return Err(invalid("a referenced revision starts at 1"));
        }
        references.push(ProposalSourceReference {
            message_id: parse_message_id(&reference.message_id)?,
            revision: reference.revision,
        });
    }
    // The order carries no meaning, so a reordered retry is the same request.
    references.sort_by(|left, right| left.message_id.cmp(&right.message_id));
    if references
        .windows(2)
        .any(|pair| pair[0].message_id == pair[1].message_id)
    {
        return Err(invalid("source may name each contribution only once"));
    }
    Ok(Some(ProposalSource {
        conversation_id: parse_conversation_id(&input.conversation_id)?,
        references,
    }))
}

#[derive(Debug, Serialize)]
pub struct ProposalSourceView {
    pub conversation_id: String,
    pub conversation_title: Option<String>,
    /// In the order in which the contributions were written.
    pub references: Vec<ProposalSourceReferenceView>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ProposalSourceReferenceView {
    pub message_id: String,
    pub revision: i32,
    /// `current`, `changed` since then, or `removed`.
    pub state: String,
    /// The contribution objects to another one.
    pub objection: bool,
    pub author_title: String,
    /// First 160 characters of the referenced version, if it is still kept.
    pub excerpt: Option<String>,
}

/// `None` when the proposal names no source or the reader may not read it.
pub(super) async fn load_source(
    tx: &mut Transaction<'_, Postgres>,
    proposal_id: &str,
    auth: &AuthContext,
) -> Result<Option<ProposalSourceView>, ConversationApiError> {
    let conversation_id: Option<String> = sqlx::query_scalar(
        "SELECT source_conversation_id::text FROM governance_proposals WHERE id = $1::uuid",
    )
    .bind(proposal_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(|error| database_error("load proposal source", error))?
    .flatten();
    let Some(conversation_id) = conversation_id else {
        return Ok(None);
    };
    match require_conversation_read_access(tx, &conversation_id, auth).await {
        Err(error) if error.status() == StatusCode::NOT_FOUND => return Ok(None),
        result => result?,
    }
    let conversation = load_conversation(tx, &conversation_id, auth).await?;
    let Json(references): Json<Vec<ProposalSourceReferenceView>> = sqlx::query_scalar(
        "SELECT COALESCE(jsonb_agg(jsonb_build_object(
                    'message_id', target.id,
                    'revision', reference.target_revision,
                    'state', CASE
                        WHEN target.deleted_at IS NOT NULL THEN 'removed'
                        WHEN target.revision <> reference.target_revision THEN 'changed'
                        ELSE 'current' END,
                    'objection', EXISTS (
                        SELECT 1 FROM domain_message_references AS objection
                        WHERE objection.message_id = target.id
                          AND objection.kind = 'wendet_ein_gegen'),
                    'author_title', target.author_title,
                    'excerpt', left(CASE
                        WHEN target.deleted_at IS NOT NULL THEN NULL
                        WHEN target.revision = reference.target_revision THEN target.content
                        ELSE earlier.content END, 160)
                ) ORDER BY target.created_at, target.id), '[]'::jsonb)
         FROM governance_proposal_references AS reference
         JOIN domain_messages AS target ON target.id = reference.target_message_id
         LEFT JOIN domain_message_revisions AS earlier
           ON earlier.message_id = target.id AND earlier.revision = reference.target_revision
         WHERE reference.proposal_id = $1::uuid",
    )
    .bind(proposal_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(|error| database_error("load proposal references", error))?;
    Ok(Some(ProposalSourceView {
        conversation_id,
        conversation_title: conversation.title,
        references,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const ROOM: &str = "61000000-0000-4000-8000-000000000001";
    const FIRST: &str = "61000000-0000-4000-8000-000000000002";
    const SECOND: &str = "61000000-0000-4000-8000-000000000003";

    #[test]
    fn source_is_optional_bounded_and_order_free() {
        assert!(parse_source(None).expect("absent").is_none());
        let named = |ids: &[&str]| {
            let references: Vec<Value> = ids
                .iter()
                .map(|id| json!({ "message_id": id, "revision": 1 }))
                .collect();
            parse_source(Some(
                &json!({ "conversation_id": ROOM, "references": references }),
            ))
        };
        assert_eq!(
            named(&[FIRST, SECOND]).expect("valid"),
            named(&[SECOND, FIRST]).expect("reordered")
        );
        assert!(named(&[]).expect("conversation only").is_some());
        assert!(named(&[FIRST, FIRST]).is_err());
        assert!(named(&["kein-beitrag"]).is_err());
        assert!(named(&[FIRST; 21]).is_err());
        for invalid in [
            json!(null),
            json!(ROOM),
            json!({ "references": [] }),
            json!({ "conversation_id": ROOM, "herkunft": "x" }),
            json!({ "conversation_id": ROOM,
                    "references": [{ "message_id": FIRST, "revision": 0 }] }),
        ] {
            assert!(parse_source(Some(&invalid)).is_err(), "{invalid}");
        }
    }
}
