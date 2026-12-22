//! Shows tests everything a search may consider for one viewer: the lexical
//! top ten followed by the semantic shortlist, loaded like production does.

use sqlx::PgPool;
use weltgewebe_api::{
    middleware::auth::AuthContext,
    routes::nodes::Node,
    search::{
        fetch_active_search_generation, fetch_authorized_nodes, fetch_semantic_shortlist,
        rank_lexical_candidates, SearchFilters, SearchRepositoryError, MAX_AUTHORIZED_CANDIDATES,
    },
};

#[derive(Debug)]
#[allow(dead_code)] // each test target reads a different subset
pub struct VisibleCandidate {
    pub node: Node,
    pub rank_class: u8,
    pub embedding: Option<Vec<f64>>,
}

/// `None` without an active generation.
pub async fn visible_candidates(
    pool: &PgPool,
    query: &str,
    filters: &SearchFilters,
    auth: &AuthContext,
) -> Result<Option<Vec<VisibleCandidate>>, SearchRepositoryError> {
    let Some(generation) = fetch_active_search_generation(pool).await? else {
        return Ok(None);
    };
    let mut ranked = rank_lexical_candidates(pool, &generation, query, filters, auth).await?;
    let query_vector = vec![1.0; generation.dimension as usize];
    let shortlist = fetch_semantic_shortlist(
        pool,
        &generation,
        &query_vector,
        &ranked,
        filters,
        auth,
        MAX_AUTHORIZED_CANDIDATES,
    )
    .await?;
    ranked.extend(shortlist);
    let nodes = fetch_authorized_nodes(pool, &generation, &ranked, filters, auth).await?;
    assert_eq!(nodes.len(), ranked.len(), "every ranked node is loadable");
    Ok(Some(
        nodes
            .into_iter()
            .zip(ranked)
            .map(|(node, ranked)| {
                assert_eq!(node.id, ranked.node_id, "loading keeps the ranking order");
                VisibleCandidate {
                    node,
                    rank_class: ranked.rank_class,
                    embedding: ranked.embedding,
                }
            })
            .collect(),
    ))
}
