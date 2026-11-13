package main

import (
	"encoding/json"
	"errors"
	"fmt"
	"io"
)

type block struct {
	offset int64
	length int64
}

func packValues(input []byte, out io.Writer) (map[string]block, error) {
	var fields map[string]json.RawMessage
	if err := json.Unmarshal(input, &fields); err != nil {
		return nil, err
	}
	if fields == nil {
		return nil, errors.New("expected a JSON object")
	}

	directory := make(map[string]block, len(fields))
	var offset int64
	for key, value := range fields {
		n, err := out.Write(value)
		if err != nil {
			return nil, err
		}
		directory[key] = block{offset: offset, length: int64(n)}
		offset += int64(n)
	}
	return directory, nil
}

func getValue(source io.ReaderAt, directory map[string]block, key string) ([]byte, error) {
	entry, ok := directory[key]
	if !ok {
		return nil, fmt.Errorf("key %q not found", key)
	}

	value := make([]byte, entry.length)
	n, err := source.ReadAt(value, entry.offset)
	if n < len(value) {
		return nil, err
	}
	return value, nil
}
