ALTER TABLE search_node_projections DROP COLUMN IF EXISTS embedding_signature;
DROP FUNCTION IF EXISTS weltgewebe_search_embedding_signature(DOUBLE PRECISION[]);
