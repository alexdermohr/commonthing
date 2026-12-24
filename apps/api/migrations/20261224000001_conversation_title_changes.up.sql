-- A heading frames what people wrote below it. Once somebody else has
-- contributed, a rename leaves a trace that readers can see.
CREATE TABLE domain_conversation_title_changes (
    conversation_id UUID NOT NULL REFERENCES domain_conversations (id) ON DELETE CASCADE,
    changed_at TIMESTAMPTZ NOT NULL,
    -- NULL once an administrator replaced a heading: moderated text is erased.
    previous_title TEXT CHECK (char_length(previous_title) BETWEEN 1 AND 160),
    moderated BOOLEAN NOT NULL,
    PRIMARY KEY (conversation_id, changed_at),
    CONSTRAINT domain_conversation_title_changes_moderated_text
        CHECK (NOT moderated OR previous_title IS NULL)
);
