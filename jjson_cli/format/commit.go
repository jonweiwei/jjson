package format

import (
	"encoding/binary"
	"errors"
	"hash/crc32"
	"io"
	"os"
)

// The format marker and commit records each have a separate 4 KiB block.
const (
	commitMagic        = "JJSON2\r\n"
	commitBlockSize    = 4096
	commitRecordSize   = 8 + 8 + 4
	versionedDataStart = 3 * commitBlockSize
)

type commitRecord struct {
	generation uint64
	size       int64
}

func commitSlot(generation uint64) int64 {
	return int64(1+(generation-1)%2) * commitBlockSize
}

func isVersioned(source io.ReaderAt, size int64) (bool, error) {
	if size < int64(len(commitMagic)) {
		return false, nil
	}
	var magic [len(commitMagic)]byte
	_, err := source.ReadAt(magic[:], 0)
	return string(magic[:]) == commitMagic, err
}

func readCommit(source io.ReaderAt, physicalSize int64) (commitRecord, error) {
	if physicalSize < versionedDataStart+directoryOffsetSize {
		return commitRecord{}, errors.New("incomplete JJSON header")
	}
	var latest commitRecord
	for _, slot := range []int64{commitBlockSize, 2 * commitBlockSize} {
		var raw [commitRecordSize]byte
		if _, err := source.ReadAt(raw[:], slot); err != nil {
			return commitRecord{}, err
		}
		if crc32.ChecksumIEEE(raw[:16]) != binary.LittleEndian.Uint32(raw[16:]) {
			continue
		}
		generation := binary.LittleEndian.Uint64(raw[:8])
		size := int64(binary.LittleEndian.Uint64(raw[8:16]))
		if generation > latest.generation && commitSlot(generation) == slot {
			latest = commitRecord{generation: generation, size: size}
		}
	}
	if latest.generation == 0 {
		return commitRecord{}, errors.New("no valid JJSON commit record")
	}
	if latest.size < versionedDataStart+directoryOffsetSize || latest.size > physicalSize {
		return commitRecord{}, errors.New("invalid committed JJSON file size")
	}
	return latest, nil
}

func writeCommit(out io.WriterAt, record commitRecord) error {
	var raw [commitRecordSize]byte
	binary.LittleEndian.PutUint64(raw[:8], record.generation)
	binary.LittleEndian.PutUint64(raw[8:16], uint64(record.size))
	binary.LittleEndian.PutUint32(raw[16:], crc32.ChecksumIEEE(raw[:16]))
	_, err := out.WriteAt(raw[:], commitSlot(record.generation))
	return err
}

// writeJJSONFile leaves space for the commit records in new-format files.
// The caller saves the complete file before publishing it in its folder.
func writeJJSONFile(file *os.File, versioned bool, write func(io.Writer, int64) error) error {
	if !versioned {
		return write(file, 0)
	}
	if _, err := file.WriteAt([]byte(commitMagic), 0); err != nil {
		return err
	}
	out := io.NewOffsetWriter(file, versionedDataStart)
	if err := write(out, versionedDataStart); err != nil {
		return err
	}
	size, err := out.Seek(0, io.SeekCurrent)
	if err != nil {
		return err
	}
	return writeCommit(file, commitRecord{generation: 1, size: versionedDataStart + size})
}
