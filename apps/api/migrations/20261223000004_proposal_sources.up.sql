-- A proposal can name the conversation it grew out of and the contributions it
-- builds on, each in the version its author had read. Nothing is copied:
-- readers see the referenced text only while they may read the conversation.
ALTER TABLE governance_proposals
    ADD COLUMN source_conversation_id UUID
        REFERENCES domain_conversations (id) ON DELETE SET NULL,
    ADD CONSTRAINT governance_proposals_source_kind
        CHECK (source_conversation_id IS NULL OR kind = 'sachantrag');

CREATE INDEX governance_proposals_source
    ON governance_proposals (source_conversation_id)
    WHERE source_conversation_id IS NOT NULL;

CREATE TABLE governance_proposal_references (
    proposal_id UUID NOT NULL REFERENCES governance_proposals (id) ON DELETE CASCADE,
    target_message_id UUID NOT NULL REFERENCES domain_messages (id) ON DELETE CASCADE,
    target_revision INTEGER NOT NULL CHECK (target_revision >= 1),
    PRIMARY KEY (proposal_id, target_message_id)
);

CREATE INDEX governance_proposal_references_target
    ON governance_proposal_references (target_message_id);
