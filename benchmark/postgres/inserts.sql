\ir inventory.sql

-- Start each trial with a document that lacks the new field.
INSERT INTO jjson_inventory
SELECT trials.id, payload FROM jjson_inventory CROSS JOIN generate_series(2, 20) AS trials(id);
INSERT INTO jsonb_inventory
SELECT trials.id, payload FROM jsonb_inventory CROSS JOIN generate_series(2, 20) AS trials(id);
INSERT INTO field_inventory
SELECT trials.id, key, value FROM field_inventory CROSS JOIN generate_series(2, 20) AS trials(id);

ANALYZE jjson_inventory;
ANALYZE jsonb_inventory;
ANALYZE field_inventory;
SET enable_seqscan = off;

CREATE TEMP TABLE insert_replacement AS
SELECT pg_read_binary_file(:'fixture' || '/with-field.jjson') AS payload;

CREATE TEMP TABLE insert_samples (
    format text,
    execution_ms double precision NOT NULL,
    wal_bytes bigint NOT NULL
);

DO $benchmark$
DECLARE
    statements text[] := ARRAY[
        $$UPDATE jjson_inventory SET payload = $1 WHERE id = $2$$,
        $$UPDATE jsonb_inventory SET payload = jsonb_set(payload, '{reviewed}', 'true') WHERE id = $2$$,
        $$INSERT INTO field_inventory VALUES ($2, 'reviewed', 'true')$$
    ];
    formats text[] := ARRAY['jjson', 'jsonb', 'field'];
    statement_count integer := cardinality(statements);
    statement_index integer;
    replacement bytea;
    plan jsonb;
BEGIN
    SELECT substring(payload FROM 1) INTO STRICT replacement FROM insert_replacement;
    IF (SELECT jjson_get(payload, 'reviewed') FROM jjson_inventory WHERE id = 1) IS NOT NULL
        OR (SELECT payload ? 'reviewed' FROM jsonb_inventory WHERE id = 1)
        OR jjson_get(replacement, 'reviewed') IS DISTINCT FROM 'true'::jsonb
    THEN
        RAISE EXCEPTION 'unexpected reviewed field in benchmark fixtures';
    END IF;

    FOR trial IN 1..20 LOOP
        FOR slot IN 1..statement_count LOOP
            statement_index := 1 + (trial + slot - 2) % statement_count;
            EXECUTE 'EXPLAIN (ANALYZE, WAL, TIMING OFF, FORMAT JSON) ' || statements[statement_index]
                INTO plan USING replacement, trial;
            INSERT INTO insert_samples VALUES (
                formats[statement_index],
                (plan -> 0 ->> 'Execution Time')::double precision,
                (plan -> 0 -> 'Plan' ->> 'WAL Bytes')::bigint
            );
            COMMIT;
        END LOOP;
    END LOOP;

    IF (SELECT count(*) FROM jjson_inventory WHERE jjson_get(payload, 'reviewed') = 'true') <> 20
        OR (SELECT count(*) FROM jsonb_inventory WHERE payload -> 'reviewed' = 'true') <> 20
        OR (SELECT count(*) FROM field_inventory WHERE key = 'reviewed' AND value = 'true') <> 20
    THEN
        RAISE EXCEPTION 'unexpected reviewed field after inserts';
    END IF;
END;
$benchmark$;

SELECT format, count(*),
    round((percentile_cont(0.5) WITHIN GROUP (ORDER BY execution_ms))::numeric, 4),
    percentile_cont(0.5) WITHIN GROUP (ORDER BY wal_bytes)
FROM insert_samples
GROUP BY format
ORDER BY format;
