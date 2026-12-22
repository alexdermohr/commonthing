//! PostgreSQL-backed search candidate retrieval for T006.
//!
//! Authorization is derived from the canonical domain row and request auth context
//! before any lexical or semantic candidate can enter the result set. The search
//! projection is treated as regenerable data, never as an authorization source.
//!
//! Retrieval is split so that its cost does not decide how long domain writes
//! wait: ranking returns node ids only and may take as long as the corpus
//! requires; `fetch_authorized_nodes` then re-authorizes and loads the few
//! ranked rows, and is the only part that needs the search privacy fence.
use std::collections::HashMap;

use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::{PgPool, Row};

/// Upper bound on embeddings that leave PostgreSQL for one search. It bounds
/// the semantic shortlist, not the number of searchable nodes: up to this many
/// authorized nodes the semantic ranking is exact, beyond it the signature
/// scan selects which vectors are compared exactly.
pub const MAX_AUTHORIZED_CANDIDATES: usize = 1000;

/// Size of the authoritative lexical prefix (T003).
pub const LEXICAL_RESULT_LIMIT: usize = 10;

#[derive(Debug, thiserror::Error)]
pub enum SearchRepositoryError {
    #[error(transparent)]
    Database(#[from] sqlx::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error("invalid canonical search visibility: {0}")]
    InvalidVisibility(String),
}

use crate::{
    middleware::auth::AuthContext,
    routes::nodes::{normalize_account_id, Location, Node, SearchVisibility},
    search::ranking::RankedNode,
};

#[derive(Debug, Clone, Default)]
pub struct SearchFilters {
    pub kinds: Vec<String>,
    pub tags: Vec<String>,
    pub languages: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct ActiveSearchGeneration {
    pub generation_id: String,
    pub provider: String,
    pub model_id: String,
    pub model_revision: String,
    pub runtime_identity: String,
    pub dimension: i32,
    pub document_revision: String,
    pub normalization_revision: String,
    pub ranking_revision: String,
}

/// Fetches exactly one active search generation. Candidate retrieval is kept
/// separate so callers can decide whether semantic vector payloads are needed.
pub async fn fetch_active_search_generation(
    pool: &PgPool,
) -> Result<Option<ActiveSearchGeneration>, SearchRepositoryError> {
    let generation_row = sqlx::query(
        "SELECT generation_id, provider, model_id, model_revision, runtime_identity, dimension, \
                document_revision, normalization_revision, ranking_revision \
         FROM search_index_generations WHERE state = 'active'",
    )
    .fetch_optional(pool)
    .await?;

    let Some(generation_row) = generation_row else {
        return Ok(None);
    };

    let generation = ActiveSearchGeneration {
        generation_id: generation_row.try_get("generation_id")?,
        provider: generation_row.try_get("provider")?,
        model_id: generation_row.try_get("model_id")?,
        model_revision: generation_row.try_get("model_revision")?,
        runtime_identity: generation_row.try_get("runtime_identity")?,
        dimension: generation_row.try_get("dimension")?,
        document_revision: generation_row.try_get("document_revision")?,
        normalization_revision: generation_row.try_get("normalization_revision")?,
        ranking_revision: generation_row.try_get("ranking_revision")?,
    };

    Ok(Some(generation))
}

/// The single authorization rule for search, shared verbatim by ranking and by
/// the final row load. Unknown or legacy visibility values fail closed, and
/// stale projections are excluded by exact source version/revision equality.
///
/// Parameters: $1 generation, $2 dimension, $3 account id, $4 authenticated,
/// $5 kinds, $6 tags, $7 languages. The signature has one bit per embedding
/// component, so its length proves the dimension without reading the vector.
macro_rules! authorized_projections {
    () => {
        r#"
              FROM search_node_projections p
              JOIN search_node_versions v
                ON v.node_id = p.node_id
               AND v.source_version = p.source_version
               AND v.source_revision = p.source_revision
               AND v.deleted_at IS NULL
              JOIN domain_nodes n ON n.id = p.node_id
             WHERE p.generation_id = $1
               AND n.created_at IS NOT NULL
               AND n.updated_at IS NOT NULL
               AND (
                    (n.search_visibility = 'public'
                     AND p.status = 'active'
                     AND p.semantic_state = 'ready'
                     AND p.visibility_scopes = ARRAY['public']::TEXT[]
                     AND length(p.embedding_signature) = $2)
                    OR
                    (n.search_visibility = 'private'
                     AND $4::boolean
                     AND $3::text IS NOT NULL
                     AND weltgewebe_node_readable_to(
                         n.id, n.search_visibility,
                         weltgewebe_search_node_owner_account_id(n.payload), trim($3::text))
                     AND p.status = 'active'
                     AND p.semantic_state = 'unavailable'
                     AND p.visibility_scopes = ARRAY['owner']::TEXT[]
                     AND p.embedding IS NULL)
               )
               AND (cardinality($5::text[]) = 0 OR p.kind = ANY($5::text[]))
               AND (cardinality($6::text[]) = 0 OR p.tags && $6::text[])
               AND (cardinality($7::text[]) = 0 OR p.language = ANY($7::text[]))
"#
    };
}

/// Highest trigram similarity of the query ($8) to title, text or any tag.
macro_rules! trigram_score {
    () => {
        r#"greatest(
                       similarity(candidate.title, $8),
                       word_similarity($8, candidate.title),
                       word_similarity($8, candidate.searchable_text),
                       coalesce((
                           SELECT max(greatest(similarity(tag, $8), word_similarity($8, tag)))
                             FROM unnest(candidate.tags) AS tag
                       ), 0)
                   )::DOUBLE PRECISION"#
    };
}

/// Ranks every authorized row, but computes the expensive trigram similarity
/// only where it can matter:
///
/// - `matched` finds rows with a title, tag, prefix or full-text match. Only
///   these can reach rank classes 0 to 4.
/// - `typo` scans the remaining rows for class 5 (trigram only). Class 5 sorts
///   behind every other class, so the scan is skipped once ten better hits
///   exist. That cannot change the top ten.
const LEXICAL_RANKING_SQL: &str = concat!(
    r#"
        WITH query_terms AS MATERIALIZED (
            SELECT DISTINCT lower(debug.token) AS simple_term, lexeme AS german_term
              FROM ts_debug('german'::regconfig, coalesce($8, '')) AS debug
              CROSS JOIN LATERAL unnest(debug.lexemes) AS lexeme
             WHERE debug.alias IN (
                 'asciiword', 'word', 'numword', 'hword', 'hword_part',
                 'hword_asciipart', 'hword_numpart'
             )
               AND length(debug.token) >= 2
        ), query AS MATERIALIZED (
            SELECT count(*)::INTEGER AS term_count,
                   string_agg('(' || nullif(plainto_tsquery('simple'::regconfig, simple_term)::text, '') || ')',
                              ' | ')::tsquery AS any_simple_term,
                   string_agg('(' || nullif(plainto_tsquery('german'::regconfig, german_term)::text, '') || ')',
                              ' | ')::tsquery AS any_german_term,
                   lower(btrim($8)) AS needle,
                   -- LIKE treats %, _ and the escape character as pattern syntax.
                   -- Escape them so the raw query only ever matches as a literal prefix.
                   replace(replace(replace(lower(btrim($8)),
                       '\', '\\'), '%', '\%'), '_', '\_') || '%' AS prefix_pattern
              FROM query_terms
        ), matched AS MATERIALIZED (
            SELECT p.node_id, p.title, p.tags, p.searchable_text,
                   p.search_vector, p.search_vector_simple"#,
    authorized_projections!(),
    r#"
               AND (p.search_vector_simple @@ (SELECT any_simple_term FROM query)
                    OR p.search_vector @@ (SELECT any_german_term FROM query)
                    OR lower(btrim(p.title)) = (SELECT needle FROM query)
                    OR lower(p.title) LIKE (SELECT prefix_pattern FROM query) ESCAPE '\'
                    OR EXISTS (
                        SELECT 1 FROM unnest(p.tags) AS tag
                         WHERE lower(btrim(tag)) = (SELECT needle FROM query)
                    ))
        ), measured AS MATERIALIZED (
            -- Materialized so each similarity is computed once per row instead
            -- of once per reference in the CASE expressions below.
            SELECT candidate.node_id, candidate.title,
                   lexical.matched_terms, lexical.score AS lexical_score,
                   EXISTS (
                       SELECT 1 FROM unnest(candidate.tags) AS tag
                        WHERE lower(btrim(tag)) = (SELECT needle FROM query)
                   ) AS tag_matches,
                   "#,
    trigram_score!(),
    r#" AS trigram_score
              FROM matched AS candidate
              CROSS JOIN LATERAL (
                  SELECT count(*) FILTER (
                             WHERE candidate.search_vector_simple @@ plainto_tsquery('simple'::regconfig, simple_term)
                                OR candidate.search_vector @@ plainto_tsquery('german'::regconfig, german_term)
                         )::INTEGER AS matched_terms,
                         coalesce(sum(greatest(
                             ts_rank_cd(candidate.search_vector_simple, plainto_tsquery('simple'::regconfig, simple_term), 32),
                             ts_rank_cd(candidate.search_vector, plainto_tsquery('german'::regconfig, german_term), 32)
                         )), 0)::DOUBLE PRECISION AS score
                    FROM query_terms
              ) AS lexical
        ), classified AS MATERIALIZED (
            SELECT measured.node_id,
                   CASE
                     WHEN lower(btrim(title)) = needle THEN 0
                     WHEN tag_matches THEN 1
                     WHEN lower(title) LIKE prefix_pattern ESCAPE '\' THEN 2
                     WHEN trigram_score >= 0.30
                          AND matched_terms >= least(2, greatest(term_count, 1)) THEN 3
                     WHEN matched_terms >= CASE WHEN term_count <= 2 THEN 1 ELSE 2 END THEN 4
                     WHEN trigram_score >= 0.30 THEN 5
                     ELSE NULL
                   END AS rank_class,
                   CASE
                     WHEN lower(btrim(title)) = needle OR tag_matches THEN 1.0
                     WHEN lower(title) LIKE prefix_pattern ESCAPE '\' THEN
                          length(btrim($8))::DOUBLE PRECISION / greatest(length(title), 1)
                     WHEN matched_terms > 0 THEN
                          matched_terms::DOUBLE PRECISION / greatest(term_count, 1)
                          + lexical_score / greatest(term_count, 1)
                          + trigram_score / 10.0
                     ELSE trigram_score
                   END AS rank_score
              FROM measured CROSS JOIN query
        ), typo AS (
            SELECT scored.node_id, 5 AS rank_class, scored.trigram_score AS rank_score
              FROM (
                SELECT candidate.node_id, "#,
    trigram_score!(),
    r#" AS trigram_score
                  FROM (
                    SELECT p.node_id, p.title, p.tags, p.searchable_text"#,
    authorized_projections!(),
    r#"
                       AND (SELECT count(*) FROM classified WHERE rank_class <= 4) < $9
                       -- NOT IN is hashed. As NOT EXISTS this became a nested loop over
                       -- `matched`, whose size the planner cannot know. node_id is never null.
                       AND p.node_id NOT IN (SELECT matched.node_id FROM matched)
                  ) AS candidate
                OFFSET 0 -- keeps the score from being evaluated again by the filter
              ) AS scored
             WHERE scored.trigram_score >= 0.30
        )
        SELECT node_id, rank_class, rank_score
          FROM (
            SELECT node_id, rank_class, rank_score FROM classified WHERE rank_class IS NOT NULL
            UNION ALL
            SELECT node_id, rank_class, rank_score FROM typo
          ) AS ranked
         ORDER BY rank_class ASC, rank_score DESC, node_id ASC
         LIMIT $9
        "#
);

/// Orders all authorized vectors by Hamming distance of their sign bits, which
/// approximates the angle between them, and returns the closest ones for exact
/// comparison. Private rows never carry a signature and cannot appear here.
const SEMANTIC_SHORTLIST_SQL: &str = concat!(
    r#"
        SELECT p.node_id, p.embedding"#,
    authorized_projections!(),
    r#"
               AND p.embedding_signature IS NOT NULL
               AND p.node_id <> ALL($8::text[])
             ORDER BY bit_count(p.embedding_signature # weltgewebe_search_embedding_signature($9)) ASC,
                      p.node_id ASC
             LIMIT $10
        "#
);

const AUTHORIZED_NODES_SQL: &str = concat!(
    r#"
        SELECT p.node_id, p.title, p.tags, p.kind,
               n.created_at, n.updated_at, n.lat, n.lon, n.payload::text AS payload,
               n.search_visibility"#,
    authorized_projections!(),
    r#"
               AND p.node_id = ANY($8::text[])
        "#
);

/// Binds the seven parameters of `authorized_projections!`.
fn bind_authorization<'q>(
    sql: &'static str,
    generation: &'q ActiveSearchGeneration,
    filters: &'q SearchFilters,
    auth: &'q AuthContext,
) -> sqlx::query::Query<'q, sqlx::Postgres, sqlx::postgres::PgArguments> {
    sqlx::query(sql)
        .bind(&generation.generation_id)
        .bind(generation.dimension)
        .bind(auth.account_id.as_deref().filter(|_| auth.authenticated))
        .bind(auth.authenticated)
        .bind(&filters.kinds)
        .bind(&filters.tags)
        .bind(&filters.languages)
}

/// Returns the authoritative lexical top ten in T003 order.
pub async fn rank_lexical_candidates(
    pool: &PgPool,
    generation: &ActiveSearchGeneration,
    query: &str,
    filters: &SearchFilters,
    auth: &AuthContext,
) -> Result<Vec<RankedNode>, SearchRepositoryError> {
    let rows = bind_authorization(LEXICAL_RANKING_SQL, generation, filters, auth)
        .bind(query)
        .bind(LEXICAL_RESULT_LIMIT as i64)
        .fetch_all(pool)
        .await?;
    rows.into_iter()
        .map(|row| {
            let rank_class: i32 = row.try_get("rank_class")?;
            Ok(RankedNode {
                node_id: row.try_get("node_id")?,
                rank_class: u8::try_from(rank_class).unwrap_or(u8::MAX),
                rank_score: row.try_get("rank_score")?,
                embedding: None,
            })
        })
        .collect()
}

/// Returns up to `limit` authorized embeddings closest to the query, leaving
/// out nodes that already rank lexically.
pub async fn fetch_semantic_shortlist(
    pool: &PgPool,
    generation: &ActiveSearchGeneration,
    query_vector: &[f64],
    lexical: &[RankedNode],
    filters: &SearchFilters,
    auth: &AuthContext,
    limit: usize,
) -> Result<Vec<RankedNode>, SearchRepositoryError> {
    let excluded = lexical
        .iter()
        .map(|candidate| candidate.node_id.as_str())
        .collect::<Vec<_>>();
    let rows = bind_authorization(SEMANTIC_SHORTLIST_SQL, generation, filters, auth)
        .bind(excluded)
        .bind(query_vector)
        .bind(limit.min(MAX_AUTHORIZED_CANDIDATES) as i64)
        .fetch_all(pool)
        .await?;
    rows.into_iter()
        .map(|row| {
            Ok(RankedNode {
                node_id: row.try_get("node_id")?,
                rank_class: u8::MAX,
                rank_score: 0.0,
                embedding: row.try_get("embedding")?,
            })
        })
        .collect()
}

/// Loads the ranked nodes in ranking order, applying the authorization rule
/// again to current canonical state. A node that was hidden, deleted, edited
/// or reassigned since it was ranked is dropped.
pub async fn fetch_authorized_nodes(
    pool: &PgPool,
    generation: &ActiveSearchGeneration,
    ranked: &[RankedNode],
    filters: &SearchFilters,
    auth: &AuthContext,
) -> Result<Vec<Node>, SearchRepositoryError> {
    if ranked.is_empty() {
        return Ok(Vec::new());
    }
    let ids = ranked
        .iter()
        .map(|candidate| candidate.node_id.as_str())
        .collect::<Vec<_>>();
    let rows = bind_authorization(AUTHORIZED_NODES_SQL, generation, filters, auth)
        .bind(ids)
        .fetch_all(pool)
        .await?;

    let mut nodes = HashMap::with_capacity(rows.len());
    for row in rows {
        let payload_text: String = row.try_get("payload")?;
        let payload: Value = serde_json::from_str(&payload_text)?;
        let created_at: DateTime<Utc> = row.try_get("created_at")?;
        let updated_at: DateTime<Utc> = row.try_get("updated_at")?;
        let lat: Option<f64> = row.try_get("lat")?;
        let lon: Option<f64> = row.try_get("lon")?;
        let location = match (lat, lon) {
            (None, None) => None,
            (Some(lat), Some(lon)) if (Location { lat, lon }).is_valid() => {
                Some(Location { lat, lon })
            }
            _ => continue, // malformed legacy coordinates remain fail-closed
        };
        let tags: Vec<String> = row.try_get("tags")?;
        let search_visibility_raw: String = row.try_get("search_visibility")?;
        let search_visibility = match search_visibility_raw.parse::<SearchVisibility>() {
            Ok(value) => value,
            Err(_) => {
                return Err(SearchRepositoryError::InvalidVisibility(
                    search_visibility_raw,
                ))
            }
        };

        let node = Node {
            id: row.try_get("node_id")?,
            kind: row.try_get("kind")?,
            title: row.try_get("title")?,
            created_at: created_at.to_rfc3339(),
            updated_at: updated_at.to_rfc3339(),
            has_authoritative_created_at: true,
            event_time: None,
            created_by_account_id: normalize_account_id(
                payload.get("created_by_account_id").and_then(Value::as_str),
            ),
            search_visibility,
            summary: payload
                .get("summary")
                .and_then(Value::as_str)
                .map(str::to_owned),
            info: payload
                .get("info")
                .and_then(Value::as_str)
                .map(str::to_owned),
            tags,
            address: payload
                .get("address")
                .and_then(Value::as_str)
                .map(str::to_owned),
            location,
        };
        nodes.insert(node.id.clone(), node);
    }

    Ok(ranked
        .iter()
        .filter_map(|candidate| nodes.remove(&candidate.node_id))
        .collect())
}
