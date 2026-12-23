-- Where a decision came from would be lost without a trace, so the rollback
-- fails closed once a proposal names its source.
LOCK TABLE governance_proposals IN SHARE ROW EXCLUSIVE MODE;

DO $$
BEGIN
    IF EXISTS (SELECT 1 FROM governance_proposals WHERE source_conversation_id IS NOT NULL) THEN
        RAISE EXCEPTION USING ERRCODE = '55000',
            MESSAGE = 'cannot roll back proposal sources while proposals name one';
    END IF;
END;
$$;

DROP TABLE governance_proposal_references;
ALTER TABLE governance_proposals
    DROP CONSTRAINT governance_proposals_source_kind,
    DROP COLUMN source_conversation_id;
