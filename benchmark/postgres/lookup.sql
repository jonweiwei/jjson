BEGIN;

CREATE FUNCTION jjson_get(bytea, text) RETURNS jsonb
AS :'library', 'jjson_get' LANGUAGE C IMMUTABLE STRICT;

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

-- Exercise the primary-key access path even though each table is small.
SET LOCAL enable_seqscan = off;

CREATE TEMP TABLE samples (
    format text,
    execution_ms double precision,
    shared_hits integer,
    shared_reads integer
);

DO $benchmark$
DECLARE
    expected_currency jsonb := '"USD"';
    lookups text[] := ARRAY[
        $$SELECT jjson_get(payload, 'currency') FROM jjson_inventory WHERE id = 1$$,
        $$SELECT payload -> 'currency' FROM jsonb_inventory WHERE id = 1$$,
        $$SELECT value FROM field_inventory WHERE document_id = 1 AND key = 'currency'$$
    ];
    formats text[] := ARRAY['jjson', 'jsonb', 'field'];
    lookup_count integer := cardinality(lookups);
    lookup_index integer;
    plan jsonb;
BEGIN
    -- These lookups check the results and warm the data before timing.
    IF (SELECT jjson_get(payload, 'currency') FROM jjson_inventory) IS DISTINCT FROM expected_currency
        OR (SELECT payload -> 'currency' FROM jsonb_inventory) IS DISTINCT FROM expected_currency
        OR (SELECT value FROM field_inventory WHERE document_id = 1 AND key = 'currency')
            IS DISTINCT FROM expected_currency
        OR (SELECT jjson_get(payload, 'warehouse') FROM jjson_inventory)
            IS DISTINCT FROM (SELECT payload -> 'warehouse' FROM jsonb_inventory)
        OR (SELECT jjson_get(payload, 'missing') FROM jjson_inventory) IS NOT NULL
    THEN
        RAISE EXCEPTION 'unexpected lookup result';
    END IF;

    FOR trial IN 1..20 LOOP
        FOR slot IN 1..lookup_count LOOP
            lookup_index := 1 + (trial + slot - 2) % lookup_count;
            EXECUTE 'EXPLAIN (ANALYZE, BUFFERS, TIMING OFF, FORMAT JSON) ' || lookups[lookup_index]
                INTO plan;
            IF (plan -> 0 -> 'Plan' ->> 'Index Name')
                IS DISTINCT FROM (formats[lookup_index] || '_inventory_pkey')
            THEN
                RAISE EXCEPTION 'expected a primary-key lookup for %', formats[lookup_index];
            END IF;
            INSERT INTO samples VALUES (
                formats[lookup_index],
                (plan -> 0 ->> 'Execution Time')::double precision,
                (plan -> 0 -> 'Plan' ->> 'Shared Hit Blocks')::integer,
                (plan -> 0 -> 'Plan' ->> 'Shared Read Blocks')::integer
            );
        END LOOP;
    END LOOP;
END;
$benchmark$;

SELECT :'items', format, pg_total_relation_size((format || '_inventory')::regclass),
    percentile_cont(0.5) WITHIN GROUP (ORDER BY shared_hits),
    percentile_cont(0.5) WITHIN GROUP (ORDER BY shared_reads),
    round((percentile_cont(0.5) WITHIN GROUP (ORDER BY execution_ms))::numeric, 4)
FROM samples
GROUP BY format
ORDER BY format;

ROLLBACK;
