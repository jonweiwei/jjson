package main

import (
	"flag"
	"fmt"
	"os"
	"path/filepath"
)

func main() {
	flag.Usage = func() {
		out := flag.CommandLine.Output()
		fmt.Fprintln(out, "Usage: jon-json [-h]")
		fmt.Fprintln(out, "       jon-json pack <input.json> <output.jjson>")
		fmt.Fprintln(out, "       jon-json get <input.jjson> <key>")
		fmt.Fprintln(out, "       jon-json set <file.jjson> <key> <json-value>")
		fmt.Fprintln(out, "Pack JSON documents for direct field reads.")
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
	default:
		fmt.Fprintf(os.Stderr, "Unexpected argument: %s\n", command)
		flag.Usage()
		os.Exit(2)
	}
	if flag.NArg() != argumentCount+1 {
		fmt.Fprintf(os.Stderr, "%s requires exactly %d arguments\n", command, argumentCount)
		flag.Usage()
		os.Exit(2)
	}

	var err error
	switch command {
	case "pack":
		err = packFile(flag.Arg(1), flag.Arg(2))
	case "get":
		err = printField(flag.Arg(1), flag.Arg(2))
	case "set":
		err = setField(flag.Arg(1), flag.Arg(2), []byte(flag.Arg(3)))
	}
	if err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
}

func packFile(inputPath, outputPath string) error {
	input, err := os.ReadFile(inputPath)
	if err != nil {
		return err
	}

	output, err := os.CreateTemp(filepath.Dir(outputPath), ".jon-json-*")
	if err != nil {
		return err
	}
	defer os.Remove(output.Name())

	packErr := packJJSON(input, output)
	closeErr := output.Close()
	if packErr != nil {
		return fmt.Errorf("could not pack %q: %w", inputPath, packErr)
	}
	if closeErr != nil {
		return closeErr
	}
	return os.Rename(output.Name(), outputPath)
}

func printField(path, key string) error {
	file, err := os.Open(path)
	if err != nil {
		return err
	}
	defer file.Close()

	info, err := file.Stat()
	if err != nil {
		return err
	}
	directory, err := readDirectory(file, info.Size())
	if err != nil {
		return err
	}
	value, err := getValue(file, directory, key)
	if err != nil {
		return err
	}

	_, err = fmt.Fprintln(os.Stdout, string(value))
	return err
}

func setField(path, key string, value []byte) error {
	file, err := os.OpenFile(path, os.O_RDWR, 0)
	if err != nil {
		return err
	}
	defer file.Close()
	return setValue(file, key, value)
}
