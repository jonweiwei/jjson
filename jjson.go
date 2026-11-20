package main

import (
	"encoding/binary"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"os"
)

const directoryOffsetSize = 8
const directoryEntrySize = 3 * 8

type block struct {
	offset int64
	length int64
}

type directoryEntry struct {
	KeyLength int64
	Offset    int64
	Length    int64
}

func packJJSON(input []byte, out io.Writer) error {
	directory, err := packValues(input, out)
	if err != nil {
		return err
	}

	var directoryOffset int64
	for _, value := range directory {
		directoryOffset += value.length
	}
	return writeDirectory(out, directory, directoryOffset)
}

func writeDirectory(out io.Writer, directory map[string]block, directoryOffset int64) error {
	for key, value := range directory {
		entry := directoryEntry{KeyLength: int64(len(key)), Offset: value.offset, Length: value.length}

		if err := binary.Write(out, binary.LittleEndian, entry); err != nil {
			return err
		}
		if _, err := io.WriteString(out, key); err != nil {
			return err
		}
	}

	return binary.Write(out, binary.LittleEndian, directoryOffset)
}

func readDirectory(source io.ReaderAt, size int64) (map[string]block, error) {
	if size < directoryOffsetSize {
		return nil, errors.New("missing JJSON footer")
	}

	directoryEnd := size - directoryOffsetSize
	footer := io.NewSectionReader(source, directoryEnd, directoryOffsetSize)

	var directoryOffset int64
	if err := binary.Read(footer, binary.LittleEndian, &directoryOffset); err != nil {
		return nil, fmt.Errorf("could not read directory offset from end of JJSON file: %w", err)
	}
	if directoryOffset < 0 || directoryOffset > directoryEnd {
		return nil, errors.New("invalid JJSON directory offset")
	}

	directorySize := directoryEnd - directoryOffset
	reader := io.NewSectionReader(source, directoryOffset, directorySize)
	directory := make(map[string]block)

	for remaining := directorySize; remaining > 0; {
		var entry directoryEntry
		if err := binary.Read(reader, binary.LittleEndian, &entry); err != nil {
			return nil, fmt.Errorf("could not read key length, value offset, and value length from JJSON directory: %w", err)
		}
		remaining -= directoryEntrySize
		if entry.KeyLength < 0 || entry.KeyLength > remaining {
			return nil, errors.New("invalid JJSON key length")
		}
		if entry.Offset < 0 || entry.Offset > directoryOffset || entry.Length <= 0 || entry.Length > directoryOffset-entry.Offset {
			return nil, errors.New("invalid JJSON value range")
		}

		name := make([]byte, entry.KeyLength)
		if _, err := io.ReadFull(reader, name); err != nil {
			return nil, fmt.Errorf("could not read key name from JJSON directory: %w", err)
		}
		directory[string(name)] = block{offset: entry.Offset, length: entry.Length}
		remaining -= entry.KeyLength
	}

	return directory, nil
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

func setValue(file *os.File, key string, value []byte) error {
	if !json.Valid(value) {
		return fmt.Errorf("invalid JSON value for key %q", key)
	}

	info, err := file.Stat()
	if err != nil {
		return err
	}

	originalSize := info.Size()
	directory, err := readDirectory(file, originalSize)
	if err != nil {
		return err
	}
	if _, ok := directory[key]; !ok {
		return fmt.Errorf("key %q not found", key)
	}

	valueLength := int64(len(value))
	directory[key] = block{offset: originalSize, length: valueLength}
	out := io.NewOffsetWriter(file, originalSize)
	_, err = out.Write(value)
	if err == nil {
		err = writeDirectory(out, directory, originalSize+valueLength)
	}
	if err == nil {
		err = file.Sync()
	}
	if err == nil {
		return nil
	}

	updateErr := fmt.Errorf("could not set key %q: %w", key, err)
	if rollbackErr := file.Truncate(originalSize); rollbackErr != nil {
		return errors.Join(updateErr, fmt.Errorf("could not restore original file size: %w", rollbackErr))
	}
	return updateErr
}
