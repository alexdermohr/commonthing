-- Without the name an access could no longer be told apart from a browser
-- session, so it ends here and has to be set up again.
DELETE FROM sessions WHERE access_name IS NOT NULL;
ALTER TABLE sessions DROP COLUMN access_name;
