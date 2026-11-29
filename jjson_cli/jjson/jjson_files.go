package jjson

import (
	"encoding/binary"
	"errors"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"runtime"
)

// setRecoveryFilePrefix identifies a .pending file as a JJSON recovery record.
// The next 8 bytes store the file size before the update.
const setRecoveryFilePrefix = "JJSONSET"

// Pack reads a JSON object from inputPath and writes a JJSON file at outputPath.
// It replaces an existing output file after it saves the new file.
func Pack(inputPath, outputPath string) error {
	input, err := os.ReadFile(inputPath)
	if err != nil {
		return err
	}

	existing, err := openLockedJJSON(outputPath, os.O_RDONLY, true)
	if err != nil && !errors.Is(err, os.ErrNotExist) {
		return err
	}
	if existing != nil {
		defer existing.Close()
		if err := recoverPackDestination(existing); err != nil {
			return err
		}
	}
	return replaceFile(outputPath, existing, func(output *os.File) error {
		if err := writeJJSONFile(output, true, func(out io.Writer, dataStart int64) error {
			return packJJSON(input, out, dataStart)
		}); err != nil {
			return fmt.Errorf("could not pack %q: %w", inputPath, err)
		}
		return nil
	})
}

// Get returns the JSON bytes for the given key in the outer object.
// After an interrupted update, it reads from the last complete version.
func Get(path, key string) ([]byte, error) {
	file, err := openLockedJJSON(path, os.O_RDONLY, false)
	if err != nil {
		return nil, err
	}
	defer file.Close()

	directory, _, err := readFileDirectory(file)
	if err != nil {
		return nil, err
	}
	return getValue(file, directory, key)
}

// Set updates an existing key in the outer object.
// The input value must be valid JSON.
func Set(path, key string, value []byte) error {
	file, err := openLockedJJSON(path, os.O_RDWR, true)
	if err != nil {
		return err
	}
	defer file.Close()
	return setValue(file, key, value)
}

// openLockedJJSON opens the current file at path.
// On systems with file locks, the lock lasts until the caller closes the file.
func openLockedJJSON(path string, flags int, exclusive bool) (*os.File, error) {
	for {
		resolved, err := filepath.EvalSymlinks(path)
		if err != nil {
			return nil, err
		}
		file, err := os.OpenFile(resolved, flags, 0)
		if err != nil {
			return nil, err
		}
		if err := lockJJSON(file, exclusive); err != nil {
			file.Close()
			return nil, fmt.Errorf("could not lock %q: %w", path, err)
		}
		opened, err := file.Stat()
		if err != nil {
			file.Close()
			return nil, err
		}
		current, err := os.Stat(path)
		if err != nil {
			file.Close()
			return nil, err
		}
		if os.SameFile(opened, current) {
			return file, nil
		}
		// Retry if another command replaced the file while this command waited.
		file.Close()
	}
}

// replaceFile saves the new contents before it replaces the file at path.
// The temporary file shares the destination folder so the rename stays on the same file system.
func replaceFile(path string, previous *os.File, write func(*os.File) error) error {
	output, err := os.CreateTemp(filepath.Dir(path), ".jon-json-*")
	if err != nil {
		return err
	}
	defer os.Remove(output.Name())

	writeErr := write(output)
	if writeErr == nil {
		writeErr = output.Sync()
	}
	closeErr := output.Close()
	if writeErr != nil {
		return writeErr
	}
	if closeErr != nil {
		return closeErr
	}
	// Windows can block a rename if the destination file is open.
	if runtime.GOOS == "windows" && previous != nil {
		if err := previous.Close(); err != nil {
			return err
		}
	}
	if err := os.Rename(output.Name(), path); err != nil {
		return err
	}
	return syncParentDirectory(path)
}

// syncParentDirectory saves changes to the containing folder on supported systems.
func syncParentDirectory(path string) error {
	if runtime.GOOS == "windows" {
		return nil
	}
	parent, err := os.Open(filepath.Dir(path))
	if err != nil {
		return err
	}
	defer parent.Close()
	return parent.Sync()
}

func setRecoveryFilePath(path string) string {
	return path + ".pending"
}

func writeSetRecoveryFile(path string, size int64) error {
	return replaceFile(setRecoveryFilePath(path), nil, func(output *os.File) error {
		if _, err := io.WriteString(output, setRecoveryFilePrefix); err != nil {
			return err
		}
		return binary.Write(output, binary.LittleEndian, size)
	})
}

// committedSize returns the size at the last complete footer.
// A writer uses the pending result to decide whether to restore that size.
func committedSize(file *os.File, physicalSize int64) (size int64, pending bool, err error) {
	path := setRecoveryFilePath(file.Name())
	recoveryFile, err := os.Open(path)
	if errors.Is(err, os.ErrNotExist) {
		return physicalSize, false, nil
	}
	if err != nil {
		return 0, false, err
	}
	defer recoveryFile.Close()

	const recoveryFileSize = len(setRecoveryFilePrefix) + 8
	data, err := io.ReadAll(io.LimitReader(recoveryFile, int64(recoveryFileSize+1)))
	if err != nil {
		return 0, false, err
	}
	if len(data) != recoveryFileSize || string(data[:len(setRecoveryFilePrefix)]) != setRecoveryFilePrefix {
		return 0, false, fmt.Errorf("invalid set recovery file %q", path)
	}
	size = int64(binary.LittleEndian.Uint64(data[len(setRecoveryFilePrefix):]))
	if size < directoryOffsetSize || size > physicalSize {
		return 0, false, fmt.Errorf("invalid original file size in %q", path)
	}
	return size, true, nil
}

type fileState struct {
	commitRecord
	physicalSize int64
	pending      bool
}

func readFileDirectory(file *os.File) (map[string]block, fileState, error) {
	info, err := file.Stat()
	if err != nil {
		return nil, fileState{}, err
	}
	state := fileState{physicalSize: info.Size()}
	versioned, err := isVersioned(file, state.physicalSize)
	if err != nil {
		return nil, state, err
	}
	var dataStart int64
	if versioned {
		dataStart = versionedDataStart
		state.commitRecord, err = readCommit(file, state.physicalSize)
	} else {
		state.size, state.pending, err = committedSize(file, state.physicalSize)
	}
	if err != nil {
		return nil, state, err
	}
	directory, err := readDirectory(file, state.size, dataStart)
	return directory, state, err
}

func removeSetRecoveryFile(path string) error {
	if err := os.Remove(setRecoveryFilePath(path)); err != nil {
		return err
	}
	return syncParentDirectory(path)
}

// restoreSet discards an incomplete append. It keeps the recovery file until
// the restored size reaches disk.
func restoreSet(file *os.File, size int64) error {
	if err := file.Truncate(size); err != nil {
		return err
	}
	if err := file.Sync(); err != nil {
		return err
	}
	return removeSetRecoveryFile(file.Name())
}

// recoverPackDestination rolls back a pending update before Pack replaces the file.
func recoverPackDestination(file *os.File) error {
	info, err := file.Stat()
	if err != nil {
		return err
	}
	versioned, err := isVersioned(file, info.Size())
	if err != nil || versioned {
		return err
	}
	size, pending, err := committedSize(file, info.Size())
	if err != nil || !pending {
		return err
	}
	if _, err := readDirectory(file, size, 0); err != nil {
		return err
	}
	writable, err := os.OpenFile(file.Name(), os.O_RDWR, 0)
	if err != nil {
		return err
	}
	defer writable.Close()
	return restoreSet(writable, size)
}
