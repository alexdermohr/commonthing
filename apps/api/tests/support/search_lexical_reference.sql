-- Reference for the lexical ranking contract (T003/T006): scores every authorized
-- projection without any prefilter. Production ranks staged
-- (`rank_lexical_candidates`); the proof compares both result lists exactly.
WITH query_terms AS (
    SELECT DISTINCT lower(debug.token) AS simple_term, lexeme AS german_term
      FROM ts_debug('german'::regconfig, coalesce($2, '')) AS debug
      CROSS JOIN LATERAL unnest(debug.lexemes) AS lexeme
     WHERE debug.alias IN (
         'asciiword', 'word', 'numword', 'hword', 'hword_part',
         'hword_asciipart', 'hword_numpart'
     )
       AND length(debug.token) >= 2
), query_stats AS (
    SELECT count(*)::INTEGER AS term_count FROM query_terms
), query_prefix AS (
    -- LIKE treats %, _ and the escape character as pattern syntax.
    -- Escape them so the raw query only ever matches as a literal prefix.
    SELECT replace(replace(replace(lower(btrim($2)),
               '\', '\\'), '%', '\%'), '_', '\_') || '%' AS pattern
), authorized AS (
    SELECT p.node_id, p.title, p.tags, p.searchable_text, p.language, p.kind,
           CASE WHEN $10::boolean THEN p.embedding ELSE NULL::DOUBLE PRECISION[] END AS embedding,
           p.search_vector, p.search_vector_simple,
           n.created_at, n.updated_at, n.lat, n.lon, n.payload::text AS payload,
           n.search_visibility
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
             AND cardinality(p.embedding) = $8)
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
), scored AS (
    SELECT authorized.*,
           CASE
             WHEN lower(btrim(authorized.title)) = lower(btrim($2)) THEN 0
             WHEN EXISTS (
                 SELECT 1 FROM unnest(authorized.tags) AS tag
                  WHERE lower(btrim(tag)) = lower(btrim($2))
             ) THEN 1
             WHEN lower(authorized.title) LIKE query_prefix.pattern ESCAPE '\' THEN 2
             WHEN trigram.score >= 0.30
                  AND lexical.matched_terms >= least(2, greatest(query_stats.term_count, 1)) THEN 3
             WHEN lexical.matched_terms >= CASE WHEN query_stats.term_count <= 2 THEN 1 ELSE 2 END THEN 4
             WHEN trigram.score >= 0.30 THEN 5
             ELSE NULL
           END AS rank_class,
           CASE
             WHEN lower(btrim(authorized.title)) = lower(btrim($2)) THEN 1.0
             WHEN EXISTS (
                 SELECT 1 FROM unnest(authorized.tags) AS tag
                  WHERE lower(btrim(tag)) = lower(btrim($2))
             ) THEN 1.0
             WHEN lower(authorized.title) LIKE query_prefix.pattern ESCAPE '\' THEN
                  length(btrim($2))::DOUBLE PRECISION / greatest(length(authorized.title), 1)
             WHEN lexical.matched_terms > 0 THEN
                  lexical.matched_terms::DOUBLE PRECISION / greatest(query_stats.term_count, 1)
                  + lexical.score / greatest(query_stats.term_count, 1)
                  + trigram.score / 10.0
             ELSE trigram.score
           END AS rank_score
      FROM authorized
      CROSS JOIN query_stats
      CROSS JOIN query_prefix
      CROSS JOIN LATERAL (
          SELECT greatest(
              similarity(authorized.title, $2),
              word_similarity($2, authorized.title),
              word_similarity($2, authorized.searchable_text),
              coalesce((
                  SELECT max(greatest(similarity(tag, $2), word_similarity($2, tag)))
                    FROM unnest(authorized.tags) AS tag
              ), 0)
          )::DOUBLE PRECISION AS score
      ) AS trigram
      CROSS JOIN LATERAL (
          SELECT count(*) FILTER (
                     WHERE authorized.search_vector_simple @@ plainto_tsquery('simple'::regconfig, simple_term)
                        OR authorized.search_vector @@ plainto_tsquery('german'::regconfig, german_term)
                 )::INTEGER AS matched_terms,
                 coalesce(sum(greatest(
                     ts_rank_cd(authorized.search_vector_simple, plainto_tsquery('simple'::regconfig, simple_term), 32),
                     ts_rank_cd(authorized.search_vector, plainto_tsquery('german'::regconfig, german_term), 32)
                 )), 0)::DOUBLE PRECISION AS score
            FROM query_terms
      ) AS lexical
), lexical_top AS (
    SELECT node_id, rank_class, rank_score
      FROM scored
     WHERE rank_class IS NOT NULL
     ORDER BY rank_class ASC, rank_score DESC, node_id ASC
     LIMIT 10
)
SELECT scored.node_id, scored.title, scored.tags, scored.searchable_text,
       scored.language, scored.kind,
       CASE
         WHEN $10::boolean
          AND ($11::bigint IS NULL OR (SELECT count(*) FROM lexical_top) < $11::bigint)
         THEN scored.embedding
         ELSE NULL::DOUBLE PRECISION[]
       END AS embedding,
       scored.created_at, scored.updated_at, scored.lat, scored.lon, scored.payload,
       scored.search_visibility, lexical_top.rank_class, lexical_top.rank_score
  FROM scored
  LEFT JOIN lexical_top ON lexical_top.node_id = scored.node_id
 WHERE NOT $12::boolean OR lexical_top.node_id IS NOT NULL
 ORDER BY lexical_top.rank_class ASC NULLS LAST,
          lexical_top.rank_score DESC NULLS LAST,
          scored.node_id ASC
 LIMIT $9
