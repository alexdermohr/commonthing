-- T018 release B: proposal conversations move into the canonical message model.
--
-- The copy, its proof and the switch happen in one transaction. Any deviation
-- in count, identity or content aborts the migration and leaves the old table
-- as the only truth. governance_messages stays as read-only evidence until a
-- later, separate migration removes it.
LOCK TABLE governance_messages IN ACCESS EXCLUSIVE MODE;
LOCK TABLE domain_messages IN SHARE ROW EXCLUSIVE MODE;
SELECT governance_source FROM domain_conversation_cutover_state WHERE singleton FOR UPDATE;

INSERT INTO domain_conversations (
    id, proposal_id, conversation_type, visibility, created_at, updated_at
)
SELECT weltgewebe_governance_proposal_conversation_id(proposal.id), proposal.id,
       'governance_proposal', 'public', proposal.created_at, proposal.created_at
FROM governance_proposals AS proposal
ON CONFLICT (proposal_id) DO NOTHING;

-- History was public before; copying it is no new activity to announce.
ALTER TABLE domain_messages DISABLE TRIGGER domain_messages_outbox;

-- The key only satisfies the canonical shape. Its own namespace keeps it apart
-- from keys chosen by clients.
INSERT INTO domain_messages (
    id, conversation_id, author_account_id, author_title, content, idempotency_key,
    created_at, updated_at
)
SELECT legacy.id, conversation.id, legacy.author_account_id, legacy.author_title, legacy.body,
       md5('weltgewebe:governance-message-migration:v1:' || legacy.id::text)::uuid,
       legacy.created_at, legacy.created_at
FROM governance_messages AS legacy
JOIN domain_conversations AS conversation ON conversation.proposal_id = legacy.proposal_id
ORDER BY legacy.created_at, legacy.id
ON CONFLICT (id) DO NOTHING;

ALTER TABLE domain_messages ENABLE TRIGGER domain_messages_outbox;

DO $$
DECLARE
    source_count BIGINT;
    source_digest TEXT;
    target_count BIGINT;
    target_digest TEXT;
BEGIN
    IF EXISTS (
        SELECT 1 FROM governance_proposals AS proposal
        WHERE NOT EXISTS (
            SELECT 1 FROM domain_conversations AS conversation
            WHERE conversation.proposal_id = proposal.id
        )
    ) THEN
        RAISE EXCEPTION USING ERRCODE = '55000',
            MESSAGE = 'governance cutover: a proposal has no canonical conversation';
    END IF;

    SELECT count(*),
           encode(sha256(convert_to(COALESCE(string_agg(jsonb_build_array(
               id, proposal_id, COALESCE(author_account_id, ''), author_title, body,
               to_char(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.US"Z"')
           )::text, E'\n' ORDER BY created_at, id), ''), 'UTF8')), 'hex')
    INTO source_count, source_digest
    FROM governance_messages;

    SELECT count(*),
           encode(sha256(convert_to(COALESCE(string_agg(jsonb_build_array(
               message.id, conversation.proposal_id, COALESCE(message.author_account_id, ''),
               message.author_title, message.content,
               to_char(message.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.US"Z"')
           )::text, E'\n' ORDER BY message.created_at, message.id), ''), 'UTF8')), 'hex')
    INTO target_count, target_digest
    FROM domain_messages AS message
    JOIN domain_conversations AS conversation ON conversation.id = message.conversation_id
    WHERE conversation.conversation_type = 'governance_proposal';

    IF source_count <> target_count OR source_digest <> target_digest THEN
        RAISE EXCEPTION USING ERRCODE = '55000',
            MESSAGE = format(
                'governance cutover: copy differs from its source (%s/%s rows, %s/%s)',
                source_count, target_count, source_digest, target_digest);
    END IF;
END;
$$;

UPDATE domain_conversation_cutover_state
SET governance_source = 'canonical', updated_at = NOW()
WHERE singleton;

-- Evidence must neither grow nor change. Only the end of an account may still
-- sever its author, and a removal may still erase a row.
CREATE FUNCTION weltgewebe_protect_legacy_governance_messages()
RETURNS TRIGGER LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'UPDATE'
       AND NEW.author_account_id IS NULL
       AND (NEW.id, NEW.proposal_id, NEW.author_title, NEW.body, NEW.created_at)
           IS NOT DISTINCT FROM
           (OLD.id, OLD.proposal_id, OLD.author_title, OLD.body, OLD.created_at) THEN
        RETURN NEW;
    END IF;
    RAISE EXCEPTION USING
        ERRCODE = '55000',
        CONSTRAINT = 'governance_messages_read_only',
        MESSAGE = 'governance_messages is read-only; proposal conversations live in domain_messages';
END;
$$;

CREATE TRIGGER governance_messages_read_only
BEFORE INSERT OR UPDATE ON governance_messages
FOR EACH ROW EXECUTE FUNCTION weltgewebe_protect_legacy_governance_messages();

-- A removed contribution must not survive in the evidence copy.
CREATE FUNCTION weltgewebe_erase_legacy_governance_message()
RETURNS TRIGGER LANGUAGE plpgsql AS $$
BEGIN
    DELETE FROM governance_messages WHERE id = NEW.id;
    RETURN NULL;
END;
$$;

CREATE TRIGGER domain_messages_erase_legacy_governance_message
AFTER UPDATE ON domain_messages
FOR EACH ROW
WHEN (OLD.deleted_at IS NULL AND NEW.deleted_at IS NOT NULL)
EXECUTE FUNCTION weltgewebe_erase_legacy_governance_message();
