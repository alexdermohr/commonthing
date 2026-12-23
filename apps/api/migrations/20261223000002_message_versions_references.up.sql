-- Versions, optional references and a gap-free change position for messages.
--
-- Public contributions keep their earlier texts, so an objection or a proposal
-- can name exactly the version it means. Removing a contribution removes every
-- one of its texts. Private conversations count versions but store none.

ALTER TABLE domain_messages
    ADD COLUMN revision INTEGER NOT NULL DEFAULT 1 CHECK (revision >= 1),
    ADD COLUMN revised_at TIMESTAMPTZ,
    ADD COLUMN purpose TEXT CHECK (purpose IN ('frage', 'quelle')),
    ADD COLUMN removed_by TEXT CHECK (removed_by IN ('author', 'administration')),
    ADD COLUMN change_position BIGINT;

ALTER TABLE domain_messages ADD CONSTRAINT domain_messages_revision_time CHECK (
    (revision = 1 AND revised_at IS NULL)
    OR (revision > 1 AND revised_at IS NOT NULL AND revised_at >= created_at)
);
ALTER TABLE domain_messages ADD CONSTRAINT domain_messages_removed_state CHECK (
    deleted_at IS NOT NULL OR removed_by IS NULL
);

CREATE TABLE domain_message_revisions (
    message_id UUID NOT NULL REFERENCES domain_messages (id) ON DELETE CASCADE,
    revision INTEGER NOT NULL CHECK (revision >= 1),
    content TEXT NOT NULL CHECK (char_length(content) BETWEEN 1 AND 4000),
    created_at TIMESTAMPTZ NOT NULL,
    PRIMARY KEY (message_id, revision)
);

COMMENT ON TABLE domain_message_revisions IS
    'Superseded texts of public contributions; the current text stays in domain_messages.';

CREATE TABLE domain_message_references (
    message_id UUID NOT NULL REFERENCES domain_messages (id) ON DELETE CASCADE,
    kind TEXT NOT NULL CHECK (kind IN ('verweist_auf', 'wendet_ein_gegen')),
    target_message_id UUID NOT NULL REFERENCES domain_messages (id) ON DELETE CASCADE,
    target_revision INTEGER NOT NULL CHECK (target_revision >= 1),
    PRIMARY KEY (message_id, kind, target_message_id),
    CHECK (message_id <> target_message_id)
);

CREATE INDEX domain_message_references_target
    ON domain_message_references (target_message_id);

-- Messages from before this migration may have been edited. Their earlier text
-- is unknown; the higher number says so instead of claiming an original.
-- The lifecycle guard rejects ordinary updates in archives, and neither the
-- outbox nor private conversations may report this backfill as activity.
ALTER TABLE domain_messages DISABLE TRIGGER USER;
UPDATE domain_messages
SET revision = 2, revised_at = updated_at
WHERE deleted_at IS NULL AND updated_at > created_at;
UPDATE domain_messages AS message
SET change_position = ordered.position
FROM (
    SELECT id, row_number() OVER (
        PARTITION BY conversation_id ORDER BY updated_at, id
    ) AS position
    FROM domain_messages
) AS ordered
WHERE ordered.id = message.id;
ALTER TABLE domain_messages ENABLE TRIGGER USER;

ALTER TABLE domain_messages ALTER COLUMN change_position SET NOT NULL;

CREATE UNIQUE INDEX domain_messages_change_order
    ON domain_messages (conversation_id, change_position);

-- The counter has its own row: message writers hold the conversation row in
-- share mode, so counting there would deadlock two concurrent contributions.
-- Its lock lasts until commit, therefore positions become visible in order and
-- a reader who continues from a position never misses a change.
CREATE TABLE domain_conversation_change_counters (
    conversation_id UUID PRIMARY KEY REFERENCES domain_conversations (id) ON DELETE CASCADE,
    last_position BIGINT NOT NULL CHECK (last_position >= 1)
);

INSERT INTO domain_conversation_change_counters (conversation_id, last_position)
SELECT conversation_id, max(change_position) FROM domain_messages GROUP BY conversation_id;

CREATE FUNCTION weltgewebe_track_message_change()
RETURNS TRIGGER
LANGUAGE plpgsql
AS $$
BEGIN
    IF TG_OP = 'UPDATE' THEN
        -- Severing the author of a closed account is no change of the message.
        IF NEW.content IS NOT DISTINCT FROM OLD.content
           AND NEW.deleted_at IS NOT DISTINCT FROM OLD.deleted_at
           AND NEW.purpose IS NOT DISTINCT FROM OLD.purpose THEN
            RETURN NEW;
        END IF;

        IF NEW.deleted_at IS NOT NULL THEN
            NEW.purpose := NULL;
            DELETE FROM domain_message_revisions WHERE message_id = OLD.id;
            DELETE FROM domain_message_references WHERE message_id = OLD.id;
        ELSIF NEW.content IS DISTINCT FROM OLD.content THEN
            IF EXISTS (
                SELECT 1 FROM domain_conversations
                WHERE id = OLD.conversation_id AND visibility = 'public'
            ) THEN
                INSERT INTO domain_message_revisions (message_id, revision, content, created_at)
                VALUES (OLD.id, OLD.revision, OLD.content, COALESCE(OLD.revised_at, OLD.created_at));
            END IF;
            NEW.revision := OLD.revision + 1;
            NEW.revised_at := NEW.updated_at;
        END IF;
    END IF;

    INSERT INTO domain_conversation_change_counters AS counter (conversation_id, last_position)
    VALUES (NEW.conversation_id, 1)
    ON CONFLICT (conversation_id)
    DO UPDATE SET last_position = counter.last_position + 1
    RETURNING last_position INTO NEW.change_position;
    RETURN NEW;
END;
$$;

-- Named to run after the lifecycle guard has accepted the change.
CREATE TRIGGER domain_messages_track_change
BEFORE INSERT OR UPDATE ON domain_messages
FOR EACH ROW EXECUTE FUNCTION weltgewebe_track_message_change();
