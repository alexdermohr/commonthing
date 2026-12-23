-- The old table cannot express edits, removals or later contributions. The
-- switch is therefore reversible only while both sides are still identical.
LOCK TABLE governance_messages IN ACCESS EXCLUSIVE MODE;
LOCK TABLE domain_messages IN SHARE ROW EXCLUSIVE MODE;
SELECT governance_source FROM domain_conversation_cutover_state WHERE singleton FOR UPDATE;

DO $$
BEGIN
    IF EXISTS (
        SELECT 1
        FROM (
            SELECT message.id, conversation.proposal_id, message.author_account_id,
                   message.author_title, message.content, message.created_at,
                   message.revision, message.purpose
            FROM domain_messages AS message
            JOIN domain_conversations AS conversation ON conversation.id = message.conversation_id
            WHERE conversation.conversation_type = 'governance_proposal'
        ) AS canonical
        FULL JOIN governance_messages AS legacy ON legacy.id = canonical.id
        WHERE canonical.id IS NULL OR legacy.id IS NULL
           OR canonical.revision <> 1 OR canonical.purpose IS NOT NULL
           OR (canonical.proposal_id, canonical.author_account_id, canonical.author_title,
               canonical.content, canonical.created_at)
              IS DISTINCT FROM
              (legacy.proposal_id, legacy.author_account_id, legacy.author_title,
               legacy.body, legacy.created_at)
    ) OR EXISTS (
        SELECT 1
        FROM domain_message_references AS reference
        JOIN governance_messages AS legacy ON legacy.id = reference.message_id
    ) THEN
        RAISE EXCEPTION USING ERRCODE = '55000',
            MESSAGE = 'cannot roll back the governance cutover after canonical activity';
    END IF;
END;
$$;

DROP TRIGGER domain_messages_erase_legacy_governance_message ON domain_messages;
DROP FUNCTION weltgewebe_erase_legacy_governance_message();
DROP TRIGGER governance_messages_read_only ON governance_messages;
DROP FUNCTION weltgewebe_protect_legacy_governance_messages();

UPDATE domain_conversation_cutover_state
SET governance_source = 'legacy', updated_at = NOW()
WHERE singleton;

-- Only the proven duplicates go; the old table keeps every contribution.
ALTER TABLE domain_messages
    DISABLE TRIGGER domain_messages_outbox,
    DISABLE TRIGGER domain_messages_conversation_lifecycle_guard;
DELETE FROM domain_messages AS message
USING governance_messages AS legacy
WHERE message.id = legacy.id;
ALTER TABLE domain_messages
    ENABLE TRIGGER domain_messages_outbox,
    ENABLE TRIGGER domain_messages_conversation_lifecycle_guard;
