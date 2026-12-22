-- One sign bit per embedding component, kept inline next to the TOASTed vector.
--
-- Ranking every authorized vector exactly means reading 8 bytes * dimension per
-- node (20 KB at 2560 dimensions) for every search. The signature is 1/64 of
-- that, so PostgreSQL can scan it for all authorized nodes and hand only a
-- bounded shortlist of full vectors to the exact cosine gate. It is derived
-- state: the generated column can never disagree with `embedding`, and
-- redacting the embedding removes the signature in the same write.
CREATE FUNCTION weltgewebe_search_embedding_signature(p_embedding DOUBLE PRECISION[])
RETURNS VARBIT LANGUAGE sql IMMUTABLE STRICT PARALLEL SAFE AS $$
SELECT string_agg(CASE WHEN component >= 0 THEN '1' ELSE '0' END, '' ORDER BY position)::VARBIT
  FROM unnest(p_embedding) WITH ORDINALITY AS signed(component, position);
$$;

-- Rewrites the regenerable projection table once under an exclusive lock.
ALTER TABLE search_node_projections
    ADD COLUMN embedding_signature VARBIT
    GENERATED ALWAYS AS (weltgewebe_search_embedding_signature(embedding)) STORED;
