#include "postgres.h"
#include "access/detoast.h"
#include "fmgr.h"
#include "mb/pg_wchar.h"
#include "utils/fmgrprotos.h"
#include "varatt.h"

PG_MODULE_MAGIC;

#define JJSON_FOOTER_SIZE 8
#define JJSON_COMMIT_MAGIC "JJSON2\r\n"
#define JJSON_COMMIT_MAGIC_SIZE 8
#define JJSON_COMMIT_RECORD_SIZE 20
#define JJSON_COMMIT_BLOCK_SIZE 4096
#define JJSON_VERSIONED_DATA_START (3 * JJSON_COMMIT_BLOCK_SIZE)

extern uint64 jjson_committed_end(const unsigned char *first, const unsigned char *second,
                                 uint64 physical_size);
extern int32 jjson_find_key(const unsigned char *directory, size_t directory_size,
                            uint64 data_start, uint64 directory_offset, const unsigned char *key,
                            size_t key_size, uint64 *value_offset, uint64 *value_size);

PG_FUNCTION_INFO_V1(jjson_get);

Datum
jjson_get(PG_FUNCTION_ARGS)
{
    Datum payload = PG_GETARG_DATUM(0);
    text *key = PG_GETARG_TEXT_PP(1);
    Size payload_size = toast_raw_datum_size(payload) - VARHDRSZ;

    if (payload_size < JJSON_FOOTER_SIZE)
        ereport(ERROR, (errcode(ERRCODE_INVALID_BINARY_REPRESENTATION),
                        errmsg("missing JJSON footer")));

    bytea *magic = DatumGetByteaPSlice(payload, 0, JJSON_COMMIT_MAGIC_SIZE);
    bool versioned = memcmp(VARDATA_ANY(magic), JJSON_COMMIT_MAGIC, JJSON_COMMIT_MAGIC_SIZE) == 0;
    pfree(magic);
    uint64 data_start = 0;
    uint64 committed_size = payload_size;
    if (versioned)
    {
        data_start = JJSON_VERSIONED_DATA_START;
        if (payload_size < data_start + JJSON_FOOTER_SIZE)
            ereport(ERROR, (errcode(ERRCODE_INVALID_BINARY_REPRESENTATION),
                            errmsg("incomplete JJSON header")));
        bytea *first = DatumGetByteaPSlice(payload, JJSON_COMMIT_BLOCK_SIZE, JJSON_COMMIT_RECORD_SIZE);
        bytea *second = DatumGetByteaPSlice(payload, 2 * JJSON_COMMIT_BLOCK_SIZE, JJSON_COMMIT_RECORD_SIZE);
        committed_size = jjson_committed_end((const unsigned char *) VARDATA_ANY(first),
                                             (const unsigned char *) VARDATA_ANY(second), payload_size);
        pfree(first);
        pfree(second);
        if (committed_size == 0)
            ereport(ERROR, (errcode(ERRCODE_INVALID_BINARY_REPRESENTATION),
                            errmsg("no valid JJSON commit record")));
    }

    int32 footer_offset = (int32) (committed_size - JJSON_FOOTER_SIZE);
    bytea *footer = DatumGetByteaPSlice(payload, footer_offset, JJSON_FOOTER_SIZE);
    const unsigned char *bytes = (const unsigned char *) VARDATA_ANY(footer);
    uint64 directory_offset = 0;
    for (int i = JJSON_FOOTER_SIZE - 1; i >= 0; i--)
        directory_offset = (directory_offset << 8) | bytes[i];
    pfree(footer);

    if (directory_offset < data_start || directory_offset > (uint64) footer_offset)
        ereport(ERROR, (errcode(ERRCODE_INVALID_BINARY_REPRESENTATION),
                        errmsg("invalid JJSON directory offset")));

    bytea *directory = DatumGetByteaPSlice(payload, (int32) directory_offset,
                                          footer_offset - (int32) directory_offset);
    const char *key_data = VARDATA_ANY(key);
    int key_size = VARSIZE_ANY_EXHDR(key);
    char *utf8_key = pg_server_to_any(key_data, key_size, PG_UTF8);
    size_t utf8_key_size = utf8_key == key_data ? (size_t) key_size : strlen(utf8_key);
    uint64 value_offset, value_size;
    int32 found = jjson_find_key((const unsigned char *) VARDATA_ANY(directory),
                                VARSIZE_ANY_EXHDR(directory), data_start, directory_offset,
                                (const unsigned char *) utf8_key, utf8_key_size,
                                &value_offset, &value_size);
    pfree(directory);
    if (utf8_key != key_data)
        pfree(utf8_key);
    PG_FREE_IF_COPY(key, 1);
    if (found < 0)
        ereport(ERROR, (errcode(ERRCODE_INVALID_BINARY_REPRESENTATION),
                        errmsg("invalid JJSON directory entry")));
    if (!found)
        PG_RETURN_NULL();

    bytea *value = DatumGetByteaPSlice(payload, (int32) value_offset, (int32) value_size);
    const char *value_data = VARDATA_ANY(value);
    char *server_json = pg_any_to_server(value_data, (int) value_size, PG_UTF8);
    char *json = server_json == value_data ? pnstrdup(value_data, value_size) : server_json;
    pfree(value);
    Datum result = DirectFunctionCall1(jsonb_in, CStringGetDatum(json));
    pfree(json);
    PG_RETURN_DATUM(result);
}
