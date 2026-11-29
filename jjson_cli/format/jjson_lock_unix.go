//go:build darwin || dragonfly || freebsd || illumos || linux || netbsd || openbsd

package format

import (
	"os"
	"syscall"
)

// lockJJSON takes a shared lock for reads or an exclusive lock for writes.
// The operating system releases the lock when the caller closes the file.
func lockJJSON(file *os.File, exclusive bool) error {
	mode := syscall.LOCK_SH
	if exclusive {
		mode = syscall.LOCK_EX
	}
	for {
		err := syscall.Flock(int(file.Fd()), mode)
		if err != syscall.EINTR {
			return err
		}
	}
}
