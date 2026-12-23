-- Rollback is safe only while nothing depends on versions. Earlier texts and
-- references would be lost without a trace, so the migration fails closed.
LOCK TABLE domain_messages IN SHARE ROW EXCLUSIVE MODE;

DO $$
BEGIN
    IF EXISTS (SELECT 1 FROM domain_message_revisions)
       OR EXISTS (SELECT 1 FROM domain_message_references)
       OR EXISTS (SELECT 1 FROM domain_messages WHERE purpose IS NOT NULL) THEN
        RAISE EXCEPTION USING ERRCODE='55000',
            MESSAGE='cannot roll back message versions while versions, references or purposes exist';
    END IF;
END;
$$;

DROP TRIGGER domain_messages_track_change ON domain_messages;
DROP FUNCTION weltgewebe_track_message_change();
DROP TABLE domain_conversation_change_counters;
DROP TABLE domain_message_references;
DROP TABLE domain_message_revisions;
DROP INDEX domain_messages_change_order;
ALTER TABLE domain_messages
    DROP CONSTRAINT domain_messages_removed_state,
    DROP CONSTRAINT domain_messages_revision_time,
    DROP COLUMN change_position,
    DROP COLUMN removed_by,
    DROP COLUMN purpose,
    DROP COLUMN revised_at,
    DROP COLUMN revision;
