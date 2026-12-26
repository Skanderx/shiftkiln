BEGIN IMMEDIATE;
CREATE TABLE IF NOT EXISTS records (
    id INTEGER PRIMARY KEY,
    project BLOB NOT NULL,
    title TEXT NOT NULL,
    body TEXT NOT NULL,
    source TEXT,
    created_at INTEGER NOT NULL,
    spec_key TEXT,
    previous INTEGER UNIQUE REFERENCES records(id),
    retired INTEGER NOT NULL DEFAULT 0,
    CHECK ((source IS NULL) <> (spec_key IS NULL)),
    UNIQUE(project,source)
) STRICT;
CREATE UNIQUE INDEX IF NOT EXISTS first_version ON records(project,spec_key) WHERE previous IS NULL;
CREATE INDEX IF NOT EXISTS recent ON records(project,id);
CREATE INDEX IF NOT EXISTS versions ON records(project,spec_key,id);
CREATE TABLE IF NOT EXISTS citations (
    spec INTEGER REFERENCES records(id),
    original INTEGER REFERENCES records(id),
    PRIMARY KEY(spec, original)
) STRICT;
CREATE INDEX IF NOT EXISTS backlinks ON citations(original,spec);
CREATE VIEW IF NOT EXISTS catalog AS
    SELECT r.*, next.id AS replaced_by,
        CASE WHEN r.spec_key IS NULL THEN 'source'
             WHEN next.id IS NOT NULL THEN 'superseded'
             WHEN r.retired THEN 'retired' ELSE 'current' END AS state
    FROM records r LEFT JOIN records next ON r.id=next.previous AND r.project=next.project;
CREATE VIRTUAL TABLE IF NOT EXISTS lookup USING fts5(title,body,source,spec_key,content=records,content_rowid=id);
CREATE TRIGGER IF NOT EXISTS remember AFTER INSERT ON records BEGIN
    INSERT INTO lookup(rowid,title,body,source,spec_key) VALUES(new.id,new.title,new.body,new.source,new.spec_key);
END;
PRAGMA user_version=1;
COMMIT;
