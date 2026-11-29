CREATE TABLE jjson_inventory (id integer PRIMARY KEY, payload bytea NOT NULL);
CREATE TABLE jsonb_inventory (id integer PRIMARY KEY, payload jsonb NOT NULL);
CREATE TABLE field_inventory (
    document_id integer,
    key text,
    value jsonb NOT NULL,
    PRIMARY KEY (document_id, key)
);

-- Store large JJSON values without compression so PostgreSQL can read byte ranges.
ALTER TABLE jjson_inventory ALTER COLUMN payload SET STORAGE EXTERNAL;
INSERT INTO jjson_inventory VALUES (1, pg_read_binary_file(:'fixture' || '/inventory.jjson'));
INSERT INTO jsonb_inventory VALUES (
    1, convert_from(pg_read_binary_file(:'fixture' || '/inventory.json'), 'UTF8')::jsonb
);
INSERT INTO field_inventory (document_id, key, value)
SELECT id, field.key, field.value
FROM jsonb_inventory CROSS JOIN LATERAL jsonb_each(payload) AS field;
ANALYZE jjson_inventory;
ANALYZE jsonb_inventory;
ANALYZE field_inventory;
