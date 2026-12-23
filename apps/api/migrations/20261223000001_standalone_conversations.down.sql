-- Rollback is safe only while no standalone conversation exists. Dropping them
-- would erase public contributions, so the migration fails closed instead.
LOCK TABLE domain_conversations IN SHARE ROW EXCLUSIVE MODE;

DO $$
BEGIN
    IF EXISTS (SELECT 1 FROM domain_conversations WHERE conversation_type='standalone') THEN
        RAISE EXCEPTION USING ERRCODE='55000',
            MESSAGE='cannot roll back standalone conversations while such conversations exist';
    END IF;
END;
$$;

DROP INDEX governance_proposals_create_key;
ALTER TABLE governance_proposals
    DROP CONSTRAINT governance_proposals_create_key_pair,
    DROP COLUMN create_request_fingerprint,
    DROP COLUMN create_idempotency_key;

DROP TRIGGER domain_messages_clear_removed_fingerprint ON domain_messages;
DROP FUNCTION weltgewebe_clear_removed_message_fingerprint();
ALTER TABLE domain_messages
    DROP CONSTRAINT domain_messages_request_fingerprint_shape,
    DROP COLUMN request_fingerprint;

DROP INDEX domain_conversations_related_node;
DROP INDEX domain_conversations_standalone_creator_rate_window;
DROP INDEX domain_conversations_standalone_create_key;

ALTER TABLE domain_conversations
    DROP CONSTRAINT domain_conversations_create_fingerprint_shape,
    DROP CONSTRAINT domain_conversations_standalone_fields,
    DROP CONSTRAINT domain_conversations_visibility_check,
    DROP CONSTRAINT domain_conversations_subject_kind,
    DROP COLUMN create_request_fingerprint,
    DROP COLUMN create_idempotency_key,
    DROP COLUMN related_node_id,
    DROP COLUMN created_by_title,
    DROP COLUMN created_by_account_id,
    DROP COLUMN title_moderated,
    DROP COLUMN title;

ALTER TABLE domain_conversations ADD CONSTRAINT domain_conversations_visibility_check CHECK (
    (conversation_type IN ('node','governance_proposal','webgemeindezentrum') AND visibility='public')
    OR (conversation_type IN ('direct','account_event') AND visibility='participants')
);

ALTER TABLE domain_conversations ADD CONSTRAINT domain_conversations_subject_kind CHECK (
    (
        conversation_type='node' AND visibility='public'
        AND proposal_id IS NULL AND webgemeindezentrum_id IS NULL AND direct_pair_key IS NULL
        AND account_event_owner_id IS NULL
        AND (
            (node_id IS NOT NULL AND node_id_snapshot IS NULL AND node_title_snapshot IS NULL AND archived_at IS NULL)
            OR (node_id IS NULL AND node_id_snapshot IS NOT NULL AND node_title_snapshot IS NOT NULL AND archived_at IS NOT NULL)
        )
    ) OR (
        conversation_type='governance_proposal' AND visibility='public'
        AND node_id IS NULL AND proposal_id IS NOT NULL AND webgemeindezentrum_id IS NULL
        AND direct_pair_key IS NULL AND account_event_owner_id IS NULL
        AND node_id_snapshot IS NULL AND node_title_snapshot IS NULL AND archived_at IS NULL
    ) OR (
        conversation_type='webgemeindezentrum' AND visibility='public'
        AND node_id IS NULL AND proposal_id IS NULL AND webgemeindezentrum_id IS NOT NULL
        AND direct_pair_key IS NULL AND account_event_owner_id IS NULL
        AND node_id_snapshot IS NULL AND node_title_snapshot IS NULL AND archived_at IS NULL
    ) OR (
        conversation_type='direct' AND visibility='participants'
        AND node_id IS NULL AND proposal_id IS NULL AND webgemeindezentrum_id IS NULL
        AND direct_pair_key IS NOT NULL AND char_length(direct_pair_key)>0
        AND account_event_owner_id IS NULL
        AND node_id_snapshot IS NULL AND node_title_snapshot IS NULL AND archived_at IS NULL
    ) OR (
        conversation_type='account_event' AND visibility='participants'
        AND node_id IS NULL AND proposal_id IS NULL AND webgemeindezentrum_id IS NULL
        AND direct_pair_key IS NULL
        AND node_id_snapshot IS NULL AND node_title_snapshot IS NULL AND archived_at IS NULL
    )
);
