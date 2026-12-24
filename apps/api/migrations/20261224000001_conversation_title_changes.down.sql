-- Readers rely on seeing that a heading changed, so the rollback fails closed
-- once such a trace exists.
LOCK TABLE domain_conversations IN SHARE ROW EXCLUSIVE MODE;

DO $$
BEGIN
    IF EXISTS (SELECT 1 FROM domain_conversation_title_changes) THEN
        RAISE EXCEPTION USING ERRCODE = '55000',
            MESSAGE = 'cannot roll back title changes while conversations were renamed';
    END IF;
END;
$$;

DROP TABLE domain_conversation_title_changes;
