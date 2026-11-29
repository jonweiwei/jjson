\ir inventory.sql

SET enable_seqscan = off;

CREATE TEMP TABLE replacements (currency text PRIMARY KEY, payload bytea NOT NULL);
ALTER TABLE replacements ALTER COLUMN payload SET STORAGE EXTERNAL;
INSERT INTO replacements VALUES
    ('USD', pg_read_binary_file(:'fixture' || '/inventory.jjson')),
    ('CAD', pg_read_binary_file(:'fixture' || '/alternate/inventory.jjson'));

CREATE TEMP TABLE update_sizes AS
SELECT format, pg_total_relation_size((format || '_inventory')::regclass) AS before_bytes,
    NULL::bigint AS after_updates_bytes
FROM unnest(ARRAY['jjson', 'jsonb', 'field']) AS formats(format);

CREATE TEMP TABLE update_samples (
    format text,
    execution_ms double precision NOT NULL,
    wal_bytes bigint NOT NULL
);

DO $benchmark$
DECLARE
    statements text[] := ARRAY[
        $$UPDATE jjson_inventory SET payload = $1 WHERE id = 1$$,
        $$UPDATE jsonb_inventory SET payload = jsonb_set(payload, '{currency}', $2) WHERE id = 1$$,
        $$UPDATE field_inventory SET value = $2 WHERE document_id = 1 AND key = 'currency'$$
    ];
    formats text[] := ARRAY['jjson', 'jsonb', 'field'];
    statement_count integer := cardinality(statements);
    statement_index integer;
    usd_payload bytea;
    cad_payload bytea;
    new_payload bytea;
    new_currency jsonb;
    plan jsonb;
BEGIN
    -- Load both packed documents into memory before timing the SQL updates.
    SELECT substring(payload FROM 1) INTO STRICT usd_payload FROM replacements WHERE currency = 'USD';
    SELECT substring(payload FROM 1) INTO STRICT cad_payload FROM replacements WHERE currency = 'CAD';
    IF jjson_get(usd_payload, 'currency') IS DISTINCT FROM '"USD"'::jsonb
        OR jjson_get(cad_payload, 'currency') IS DISTINCT FROM '"CAD"'::jsonb
    THEN
        RAISE EXCEPTION 'unexpected currency in replacement payloads';
    END IF;

    FOR trial IN 1..20 LOOP
        IF trial % 2 = 1 THEN
            new_payload := cad_payload;
            new_currency := '"CAD"';
        ELSE
            new_payload := usd_payload;
            new_currency := '"USD"';
        END IF;

        FOR slot IN 1..statement_count LOOP
            statement_index := 1 + (trial + slot - 2) % statement_count;
            EXECUTE 'EXPLAIN (ANALYZE, WAL, TIMING OFF, FORMAT JSON) ' || statements[statement_index]
                INTO plan USING new_payload, new_currency;
            INSERT INTO update_samples VALUES (
                formats[statement_index],
                (plan -> 0 ->> 'Execution Time')::double precision,
                (plan -> 0 -> 'Plan' ->> 'WAL Bytes')::bigint
            );
            COMMIT;
        END LOOP;

        IF trial IN (1, 20) AND (
            (SELECT jjson_get(payload, 'currency') FROM jjson_inventory WHERE id = 1)
                IS DISTINCT FROM new_currency
            OR (SELECT payload -> 'currency' FROM jsonb_inventory WHERE id = 1)
                IS DISTINCT FROM new_currency
            OR (SELECT value FROM field_inventory WHERE document_id = 1 AND key = 'currency')
                IS DISTINCT FROM new_currency
        ) THEN
            RAISE EXCEPTION 'unexpected currency after trial %', trial;
        END IF;
    END LOOP;
END;
$benchmark$;

UPDATE update_sizes
SET after_updates_bytes = pg_total_relation_size((format || '_inventory')::regclass);

VACUUM (FULL) jjson_inventory, jsonb_inventory, field_inventory;

SELECT format, count(*),
    round((percentile_cont(0.5) WITHIN GROUP (ORDER BY execution_ms))::numeric, 4),
    percentile_cont(0.5) WITHIN GROUP (ORDER BY wal_bytes), sum(wal_bytes),
    before_bytes, after_updates_bytes, pg_total_relation_size((format || '_inventory')::regclass)
FROM update_samples JOIN update_sizes USING (format)
GROUP BY format, before_bytes, after_updates_bytes
ORDER BY format;
