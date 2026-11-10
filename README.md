# jon-json

`jon-json` is a Go CLI that converts JSON documents into `.jjson` files so you can read or update individual JSON fields without processing the whole document.

## Motivation
Applications often read or update only a couple fields in a large JSON document. A field lookup can require scanning or decompressing a large portion of the document, and a small edit can require rewriting it. `jon-json` is a storage format that allows JSON operations to read or rewrite only the parts that it needs to.

## Goals
**1. Read one field without scanning the document.**
Regular JSON stores keys inline with their values, so a read might scan through unrelated bytes before reaching the actual target of the read.

`jon-json` uses a key-to-offset dictionary to jump to the block that holds the field.

**2. Update one field without rewriting unrelated blocks.**
If the updated value has a different length than the original, every byte after it in regular JSON has to be shifted.

`jon-json` appends the replacement block and updates its dictionary entry, so the other blocks stay in place.
