//go:build !darwin && !dragonfly && !freebsd && !illumos && !linux && !netbsd && !openbsd

package format

import "os"

// lockJJSON returns immediately on these systems.
// Commands on the same file must run one at a time.
func lockJJSON(_ *os.File, _ bool) error {
	return nil
}
