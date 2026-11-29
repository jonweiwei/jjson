// Package format stores each field of a JSON object in a separate block.
// The directory maps keys to byte ranges for direct reads and updates.
package format

import (
	"encoding/binary"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"os"
)

// directoryOffsetSize is the size of the footer that points to the directory.
const directoryOffsetSize = 8

// directoryEntrySize counts the 3 int64 fields before the key bytes.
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

// packJJSON writes the value blocks, directory, and footer at dataStart.
func packJJSON(input []byte, out io.Writer, dataStart int64) error {
	directory, err := packValues(input, out, dataStart)
	if err != nil {
		return err
	}

	directoryOffset := dataStart
	for _, value := range directory {
		directoryOffset += value.length
	}
	return writeDirectory(out, directory, directoryOffset)
}

// writeDirectory writes the directory and its footer.
// The caller must position the output at directoryOffset before the call.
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

// readDirectory reads the directory for the file version that ends at size.
// Recovery can supply a size that ends at an earlier footer.
func readDirectory(source io.ReaderAt, size, dataStart int64) (map[string]block, error) {
	if size < dataStart+directoryOffsetSize {
		return nil, errors.New("missing JJSON footer")
	}

	directoryEnd := size - directoryOffsetSize
	footer := io.NewSectionReader(source, directoryEnd, directoryOffsetSize)

	var directoryOffset int64
	if err := binary.Read(footer, binary.LittleEndian, &directoryOffset); err != nil {
		return nil, fmt.Errorf("could not read directory offset from end of JJSON file: %w", err)
	}
	if directoryOffset < dataStart || directoryOffset > directoryEnd {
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
		if entry.Offset < dataStart || entry.Offset > directoryOffset || entry.Length <= 0 || entry.Length > directoryOffset-entry.Offset {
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

// packValues writes the JSON bytes for each key in the outer object.
// The returned map records each value's offset and length.
func packValues(input []byte, out io.Writer, offset int64) (map[string]block, error) {
	var fields map[string]json.RawMessage
	if err := json.Unmarshal(input, &fields); err != nil {
		return nil, err
	}
	if fields == nil {
		return nil, errors.New("expected a JSON object")
	}

	directory := make(map[string]block, len(fields))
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
	// ReadAt can return io.EOF after it fills the buffer.
	if n < len(value) {
		return nil, err
	}
	return value, nil
}

// setValue appends a replacement for an existing value.
// The caller must have exclusive access to the file until the update finishes.
func setValue(file *os.File, key string, value []byte) error {
	if !json.Valid(value) {
		return fmt.Errorf("invalid JSON value for key %q", key)
	}

	directory, state, err := readFileDirectory(file)
	if err != nil {
		return err
	}
	if _, ok := directory[key]; !ok {
		return fmt.Errorf("key %q not found", key)
	}
	if state.generation != 0 {
		return setVersionedValue(file, directory, state, key, value)
	}
	if state.pending {
		if err := restoreSet(file, state.size); err != nil {
			return fmt.Errorf("could not recover interrupted set: %w", err)
		}
	}
	// Save the original size so recovery can find the previous footer.
	if err := writeSetRecoveryFile(file.Name(), state.size); err != nil {
		return fmt.Errorf("could not save set recovery file: %w", err)
	}

	_, err = appendValue(file, directory, state.size, key, value)
	if err == nil {
		// Readers can use the new footer after this call removes the recovery file.
		if err := removeSetRecoveryFile(file.Name()); err != nil {
			return fmt.Errorf("could not finish set: %w", err)
		}
		return nil
	}

	updateErr := fmt.Errorf("could not set key %q: %w", key, err)
	if rollbackErr := restoreSet(file, state.size); rollbackErr != nil {
		return errors.Join(updateErr, fmt.Errorf("could not roll back set: %w", rollbackErr))
	}
	return updateErr
}

func setVersionedValue(file *os.File, directory map[string]block, state fileState, key string, value []byte) error {
	if state.generation == ^uint64(0) {
		return errors.New("JJSON commit number is too large")
	}
	if state.size < state.physicalSize {
		if err := file.Truncate(state.size); err != nil {
			return fmt.Errorf("could not discard incomplete JJSON update: %w", err)
		}
	}
	size, err := appendValue(file, directory, state.size, key, value)
	if err != nil {
		return fmt.Errorf("could not save JJSON value: %w", err)
	}
	// The new footer is durable before the next record can point to it.
	if err := writeCommit(file, commitRecord{generation: state.generation + 1, size: size}); err != nil {
		return fmt.Errorf("could not write JJSON commit record: %w", err)
	}
	return file.Sync()
}

func appendValue(file *os.File, directory map[string]block, start int64, key string, value []byte) (int64, error) {
	length := int64(len(value))
	directory[key] = block{offset: start, length: length}
	out := io.NewOffsetWriter(file, start)
	if _, err := out.Write(value); err != nil {
		return 0, err
	}
	if err := writeDirectory(out, directory, start+length); err != nil {
		return 0, err
	}
	if err := file.Sync(); err != nil {
		return 0, err
	}
	size, err := out.Seek(0, io.SeekCurrent)
	return start + size, err
}

// Vacuum replaces a JJSON file with a copy of its current values.
// It frees the space that old values and directories use.
func Vacuum(path string) error {
	file, err := openLockedJJSON(path, os.O_RDWR, true)
	if err != nil {
		return err
	}
	defer file.Close()

	directory, state, err := readFileDirectory(file)
	if err != nil {
		return err
	}
	if state.pending {
		if err := restoreSet(file, state.size); err != nil {
			return fmt.Errorf("could not recover interrupted set: %w", err)
		}
	}
	info, err := file.Stat()
	if err != nil {
		return err
	}

	copyValues := func(output io.Writer, offset int64) error {
		for key, value := range directory {
			reader := io.NewSectionReader(file, value.offset, value.length)
			if _, err := io.CopyN(output, reader, value.length); err != nil {
				return fmt.Errorf("could not copy value for key %q: %w", key, err)
			}
			directory[key] = block{offset: offset, length: value.length}
			offset += value.length
		}
		return writeDirectory(output, directory, offset)
	}
	return replaceFile(file.Name(), file, func(output *os.File) error {
		if err := writeJJSONFile(output, state.generation != 0, copyValues); err != nil {
			return err
		}
		return output.Chmod(info.Mode().Perm())
	})
}
