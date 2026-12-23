-- Conversations that exist on their own, without a map node.
--
-- A standalone conversation is an ordinary row of the one canonical
-- conversation model. It owns a title and may point at a public node, but the
-- node is only a reference: it never contains the conversation, and removing
-- the node only clears the reference.
--
-- The same migration binds idempotency keys to the original request instead of
-- the mutable current content, for messages, conversations and proposals.

ALTER TABLE domain_conversations
    ADD COLUMN title TEXT,
    ADD COLUMN title_moderated BOOLEAN NOT NULL DEFAULT FALSE,
    ADD COLUMN created_by_account_id TEXT
        REFERENCES domain_accounts (id) ON DELETE SET NULL,
    ADD COLUMN created_by_title TEXT,
    ADD COLUMN related_node_id TEXT
        REFERENCES domain_nodes (id) ON DELETE SET NULL,
    ADD COLUMN create_idempotency_key UUID,
    ADD COLUMN create_request_fingerprint TEXT;

ALTER TABLE domain_conversations
    DROP CONSTRAINT domain_conversations_visibility_check,
    DROP CONSTRAINT domain_conversations_subject_kind;

ALTER TABLE domain_conversations ADD CONSTRAINT domain_conversations_visibility_check CHECK (
    (conversation_type IN ('node','governance_proposal','webgemeindezentrum','standalone') AND visibility='public')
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
    ) OR (
        conversation_type='standalone' AND visibility='public'
        AND node_id IS NULL AND proposal_id IS NULL AND webgemeindezentrum_id IS NULL
        AND direct_pair_key IS NULL AND account_event_owner_id IS NULL
        AND node_id_snapshot IS NULL AND node_title_snapshot IS NULL AND archived_at IS NULL
    )
);

-- Title, creator and creation key belong to standalone conversations only. All
-- other kinds keep deriving their heading from the node, center or proposal.
ALTER TABLE domain_conversations ADD CONSTRAINT domain_conversations_standalone_fields CHECK (
    (
        conversation_type='standalone'
        AND title IS NOT NULL
        AND char_length(title) BETWEEN 1 AND 160
        AND title ~ '[^[:space:]]'
        AND created_by_title IS NOT NULL
        AND char_length(btrim(created_by_title)) BETWEEN 1 AND 200
        AND create_idempotency_key IS NOT NULL
    ) OR (
        conversation_type<>'standalone'
        AND title IS NULL
        AND NOT title_moderated
        AND created_by_account_id IS NULL
        AND created_by_title IS NULL
        AND related_node_id IS NULL
        AND create_idempotency_key IS NULL
        AND create_request_fingerprint IS NULL
    )
);

ALTER TABLE domain_conversations ADD CONSTRAINT domain_conversations_create_fingerprint_shape CHECK (
    create_request_fingerprint IS NULL OR create_request_fingerprint ~ '^v[0-9]+:[0-9a-f]{64}$'
);

CREATE UNIQUE INDEX domain_conversations_standalone_create_key
    ON domain_conversations (created_by_account_id, create_idempotency_key)
    WHERE conversation_type='standalone' AND created_by_account_id IS NOT NULL;

CREATE INDEX domain_conversations_standalone_creator_rate_window
    ON domain_conversations (created_by_account_id, created_at DESC)
    WHERE conversation_type='standalone' AND created_by_account_id IS NOT NULL;

CREATE INDEX domain_conversations_related_node
    ON domain_conversations (related_node_id)
    WHERE related_node_id IS NOT NULL;

-- The fingerprint identifies the original request of an Idempotency-Key. Rows
-- written before this migration keep NULL; the API then compares the current
-- content exactly as before and records the fingerprint on the next edit.
ALTER TABLE domain_messages
    ADD COLUMN request_fingerprint TEXT;

ALTER TABLE domain_messages ADD CONSTRAINT domain_messages_request_fingerprint_shape CHECK (
    request_fingerprint IS NULL OR request_fingerprint ~ '^v[0-9]+:[0-9a-f]{64}$'
);

-- Removed content must not stay guessable through its digest.
CREATE FUNCTION weltgewebe_clear_removed_message_fingerprint()
RETURNS TRIGGER
LANGUAGE plpgsql
AS $$
BEGIN
    NEW.request_fingerprint := NULL;
    RETURN NEW;
END;
$$;

CREATE TRIGGER domain_messages_clear_removed_fingerprint
BEFORE UPDATE ON domain_messages
FOR EACH ROW
WHEN (NEW.deleted_at IS NOT NULL AND NEW.request_fingerprint IS NOT NULL)
EXECUTE FUNCTION weltgewebe_clear_removed_message_fingerprint();

-- Proposals accept an optional Idempotency-Key. Proposal texts are public
-- procedural history and cannot be removed, so their fingerprint may stay.
ALTER TABLE governance_proposals
    ADD COLUMN create_idempotency_key UUID,
    ADD COLUMN create_request_fingerprint TEXT;

ALTER TABLE governance_proposals ADD CONSTRAINT governance_proposals_create_key_pair CHECK (
    (create_idempotency_key IS NULL AND create_request_fingerprint IS NULL)
    OR (
        create_idempotency_key IS NOT NULL
        AND create_request_fingerprint IS NOT NULL
        AND create_request_fingerprint ~ '^v[0-9]+:[0-9a-f]{64}$'
    )
);

CREATE UNIQUE INDEX governance_proposals_create_key
    ON governance_proposals (applicant_account_id, create_idempotency_key)
    WHERE applicant_account_id IS NOT NULL AND create_idempotency_key IS NOT NULL;
