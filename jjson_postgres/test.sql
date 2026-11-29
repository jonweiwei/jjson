CREATE EXTENSION jjson;

CREATE TEMP TABLE extension_test (payload bytea NOT NULL);
ALTER TABLE extension_test ALTER COLUMN payload SET STORAGE EXTERNAL;
INSERT INTO extension_test VALUES (pg_read_binary_file(:'fixture' || '/inventory.jjson'));

DO $$
DECLARE
    inline_payload bytea := convert_to('"ok"', 'UTF8')
        || '\x0600000000000000'::bytea  -- Key length.
        || '\x0000000000000000'::bytea  -- Value offset.
        || '\x0400000000000000'::bytea  -- Value length.
        || convert_to('status', 'UTF8')
        || '\x0400000000000000'::bytea; -- Directory offset.
    bad_payload bytea;
BEGIN
    IF (SELECT octet_length(payload) FROM extension_test) < 1000000
        OR (SELECT jjson_get(payload, 'currency') FROM extension_test) IS DISTINCT FROM '"USD"'::jsonb
        OR (SELECT jsonb_array_length(jjson_get(payload, 'items')) FROM extension_test)
            IS DISTINCT FROM 100000
        OR (SELECT jjson_get(payload || convert_to('incomplete append', 'UTF8'), 'currency')
            FROM extension_test) IS DISTINCT FROM '"USD"'::jsonb
    THEN
        RAISE EXCEPTION 'large JJSON lookup failed';
    END IF;

    IF jjson_get(inline_payload, 'status') IS DISTINCT FROM '"ok"'::jsonb
        OR jjson_get(inline_payload, 'missing') IS NOT NULL
        OR jjson_get(NULL::bytea, 'status') IS NOT NULL
        OR jjson_get(convert_to('null', 'UTF8') || substring(inline_payload FROM 5), 'status')
            IS DISTINCT FROM 'null'::jsonb
    THEN
        RAISE EXCEPTION 'small JJSON lookup, missing key, or null handling failed';
    END IF;

    FOREACH bad_payload IN ARRAY ARRAY[
        '\x'::bytea,
        '\xffffffffffffffff'::bytea,
        set_byte(inline_payload, 4, 255),
        set_byte(inline_payload, 20, 255),
        set_byte(inline_payload, 0, 120),
        set_byte(inline_payload, 1, 255)
    ] LOOP
        BEGIN
            PERFORM jjson_get(bad_payload, 'status');
            RAISE EXCEPTION 'malformed JJSON was accepted';
        EXCEPTION WHEN invalid_binary_representation OR invalid_text_representation
            OR character_not_in_repertoire THEN
            NULL;
        END;
    END LOOP;
END;
$$;

CREATE DATABASE jjson_latin1 TEMPLATE template0 ENCODING 'LATIN1';
\connect jjson_latin1
CREATE EXTENSION jjson;

DO $$
DECLARE
    utf8_payload bytea := '\x22c3a922'::bytea  -- JSON string "é".
        || '\x0200000000000000'::bytea
        || '\x0000000000000000'::bytea
        || '\x0400000000000000'::bytea
        || '\xc3a9'::bytea                    -- Key "é".
        || '\x0400000000000000'::bytea;
BEGIN
    IF jjson_get(utf8_payload, U&'\00e9') IS DISTINCT FROM to_jsonb(U&'\00e9'::text) THEN
        RAISE EXCEPTION 'UTF-8 field lookup in LATIN1 failed';
    END IF;
END;
$$;
