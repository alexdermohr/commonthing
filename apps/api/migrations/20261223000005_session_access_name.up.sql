-- A named access is a session for use without a browser. It is presented as a
-- bearer token; its row holds only the hash of that token.
ALTER TABLE sessions
    ADD COLUMN access_name TEXT
        CHECK (char_length(access_name) BETWEEN 1 AND 80 AND access_name = btrim(access_name));
