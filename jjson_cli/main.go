// The jjson command packs JSON files and reads or writes individual fields.
package main

import (
	"flag"
	"fmt"
	"os"

	"github.com/jonweiwei/jjson/format"
)

func main() {
	flag.Usage = func() {
		out := flag.CommandLine.Output()
		fmt.Fprintln(out, "Usage: jjson [-h]")
		fmt.Fprintln(out, "       jjson pack <input.json> <output.jjson>")
		fmt.Fprintln(out, "       jjson get <input.jjson> <key>")
		fmt.Fprintln(out, "       jjson set <file.jjson> <key> <json-value>")
		fmt.Fprintln(out, "       jjson vacuum <file.jjson>")
		fmt.Fprintln(out, "Pack JSON documents for direct field reads.")
		fmt.Fprintln(out, "Use set to add or replace a field.")
	}

	flag.Parse()

	if flag.NArg() == 0 {
		flag.Usage()
		return
	}

	command := flag.Arg(0)
	argumentCount := 2
	switch command {
	case "pack", "get":
	case "set":
		argumentCount = 3
	case "vacuum":
		argumentCount = 1
	default:
		fmt.Fprintf(os.Stderr, "Unexpected argument: %s\n", command)
		flag.Usage()
		os.Exit(2)
	}
	if flag.NArg() != argumentCount+1 {
		if command == "vacuum" {
			fmt.Fprintln(os.Stderr, "vacuum requires one file path")
		} else {
			fmt.Fprintf(os.Stderr, "%s requires exactly %d arguments\n", command, argumentCount)
		}
		flag.Usage()
		os.Exit(2)
	}

	var err error
	switch command {
	case "pack":
		err = format.Pack(flag.Arg(1), flag.Arg(2))
	case "get":
		err = printField(flag.Arg(1), flag.Arg(2))
	case "set":
		err = format.Set(flag.Arg(1), flag.Arg(2), []byte(flag.Arg(3)))
	case "vacuum":
		err = format.Vacuum(flag.Arg(1))
	}
	if err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
}

func printField(path, key string) error {
	value, err := format.Get(path, key)
	if err != nil {
		return err
	}

	// Use standard output for JSON so other commands can read the result.
	_, err = fmt.Fprintln(os.Stdout, string(value))
	return err
}
