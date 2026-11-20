package main

import (
	"bytes"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

type countingReader struct {
	io.ReaderAt
	bytesRead int
}

func (r *countingReader) ReadAt(p []byte, offset int64) (int, error) {
	n, err := r.ReaderAt.ReadAt(p, offset)
	r.bytesRead += n
	return n, err
}

func TestJJSONReadAfterReopen(t *testing.T) {
	for _, notesSize := range []int{10_000, 1_000_000} {
		t.Run(fmt.Sprintf("%d-byte notes", notesSize), func(t *testing.T) {
			path := filepath.Join(t.TempDir(), "report.jjson")
			file, err := os.Create(path)
			if err != nil {
				t.Fatal(err)
			}
			input := []byte(`{"status":"ok","notes":"` + strings.Repeat("x", notesSize) + `"}`)
			packErr := packJJSON(input, file)
			closeErr := file.Close()
			if packErr != nil {
				t.Fatal(packErr)
			}
			if closeErr != nil {
				t.Fatal(closeErr)
			}

			file, err = os.Open(path)
			if err != nil {
				t.Fatal(err)
			}
			defer file.Close()
			info, err := file.Stat()
			if err != nil {
				t.Fatal(err)
			}
			reader := &countingReader{ReaderAt: file}
			directory, err := readDirectory(reader, info.Size())
			if err != nil {
				t.Fatal(err)
			}
			value, err := getValue(reader, directory, "status")
			if err != nil {
				t.Fatal(err)
			}
			if string(value) != `"ok"` {
				t.Fatalf("status = %q, want %q", value, `"ok"`)
			}

			// Footer, two directory entries, their keys, and the requested value.
			const wantBytes = 8 + 2*24 + len("status") + len("notes") + len(`"ok"`)
			if reader.bytesRead != wantBytes {
				t.Fatalf("read %d bytes, want %d", reader.bytesRead, wantBytes)
			}
			t.Logf("read %d of %d bytes", reader.bytesRead, info.Size())
		})
	}
}

func TestSetValueAppendsReplacement(t *testing.T) {
	file, err := os.Create(filepath.Join(t.TempDir(), "inventory.jjson"))
	if err != nil {
		t.Fatal(err)
	}
	defer file.Close()
	if err := packJJSON([]byte(`{"status":"active","items":[1,2]}`), file); err != nil {
		t.Fatal(err)
	}
	original, err := os.ReadFile(file.Name())
	if err != nil {
		t.Fatal(err)
	}
	originalSize := int64(len(original))
	previous, err := readDirectory(file, originalSize)
	if err != nil {
		t.Fatal(err)
	}

	if err := setValue(file, "status", []byte(`"paused"`)); err != nil {
		t.Fatal(err)
	}
	updated, err := os.ReadFile(file.Name())
	if err != nil {
		t.Fatal(err)
	}
	if !bytes.HasPrefix(updated, original) {
		t.Fatal("set changed bytes in the original file")
	}
	directory, err := readDirectory(file, int64(len(updated)))
	if err != nil {
		t.Fatal(err)
	}
	if directory["items"] != previous["items"] || directory["status"].offset != originalSize {
		t.Fatalf("unexpected directory after set: %v", directory)
	}
	value, err := getValue(file, directory, "status")
	if err != nil {
		t.Fatal(err)
	}
	if string(value) != `"paused"` {
		t.Fatalf("status = %q, want %q", value, `"paused"`)
	}
}
