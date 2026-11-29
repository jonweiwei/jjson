use super::{
    append_directory_entry, compare_lookups, find_range, invalid_data, median, read_jjson_field,
    read_value, write_jjson, Lookup, Result, TRIALS,
};
use serde::de::{Error, IgnoredAny, MapAccess, Visitor};
use serde::Deserializer;
use serde_json::value::RawValue;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fmt;
use std::fs::{self, File};
use std::io::{self, BufReader, Read};
use std::path::Path;
use std::time::Instant;

pub(super) fn run(input: &Path, output: &Path, keys: &[OsString]) -> Result<()> {
    let pack_ms = build_time(|| write_jjson(output, &fs::read(input)?))?;
    println!("json_file_bytes\tjjson_file_bytes\tpack_median_ms");
    println!(
        "{}\t{}\t{pack_ms:.3}",
        fs::metadata(input)?.len(),
        fs::metadata(output)?.len(),
    );
    report_lookups(output, keys, |key| read_json_field(File::open(input)?, key))
}

pub(super) fn run_index(input: &Path, output: &Path, keys: &[OsString]) -> Result<()> {
    let index = output.with_extension("index");
    let index_ms = build_time(|| Ok(fs::write(&index, json_index(&fs::read(input)?)?)?))?;
    let pack_ms = build_time(|| write_jjson(output, &fs::read(input)?))?;
    println!(
        "json_file_bytes\tjson_index_bytes\tjjson_file_bytes\tindex_median_ms\tpack_median_ms"
    );
    println!(
        "{}\t{}\t{}\t{index_ms:.3}\t{pack_ms:.3}",
        fs::metadata(input)?.len(),
        fs::metadata(&index)?.len(),
        fs::metadata(output)?.len(),
    );
    report_lookups(output, keys, |key| read_indexed_json(input, &index, key))
}

fn build_time(build: impl Fn() -> Result<()>) -> Result<f64> {
    build()?;
    let mut times = Vec::with_capacity(TRIALS);
    for _ in 0..TRIALS {
        let start = Instant::now();
        build()?;
        times.push(start.elapsed().as_secs_f64() * 1_000.0);
    }
    Ok(median(&mut times))
}

fn json_index(input: &[u8]) -> Result<Vec<u8>> {
    let fields: BTreeMap<String, &RawValue> = serde_json::from_slice(input)?;
    let mut directory = Vec::new();
    for (key, value) in fields {
        let raw = value.get();
        // RawValue borrows the original bytes, including any whitespace in the value.
        let offset = raw.as_ptr().addr() - input.as_ptr().addr();
        append_directory_entry(&mut directory, &key, offset as u64, raw.len() as u64);
    }
    Ok(directory)
}

fn read_indexed_json(input: &Path, index: &Path, key: &str) -> Result<Lookup> {
    let directory = fs::read(index)?;
    let mut file = File::open(input)?;
    let (offset, length) = find_range(&directory, 0, file.metadata()?.len(), key.as_bytes())?
        .ok_or_else(|| format!("missing indexed JSON key {key:?}"))?;
    Ok(Lookup {
        value: read_value(&mut file, offset, length)?,
        bytes_read: directory.len() as u64 + length,
    })
}

fn report_lookups(
    output: &Path,
    keys: &[OsString],
    read_json: impl Fn(&str) -> Result<Lookup>,
) -> Result<()> {
    println!("key\tjson_read_bytes\tjjson_read_bytes\tjson_median_ns\tjjson_median_ns");
    for key in keys {
        let key = key
            .to_str()
            .ok_or_else(|| invalid_data("invalid key encoding"))?;
        let comparison = compare_lookups(|| read_json(key), || read_jjson_field(output, key))?;
        println!(
            "{key}\t{}\t{}\t{:.0}\t{:.0}",
            comparison.json_bytes, comparison.jjson_bytes, comparison.json_ns, comparison.jjson_ns,
        );
    }
    Ok(())
}

fn read_json_field(reader: impl Read, key: &str) -> Result<Lookup> {
    let mut reader = CountingReader {
        reader,
        bytes_read: 0,
    };
    let mut value = None;
    let mut parser = serde_json::Deserializer::from_reader(BufReader::new(&mut reader));
    let result = parser.deserialize_map(FindField {
        key,
        value: &mut value,
    });
    if let Some(value) = value {
        return Ok(Lookup {
            value: value.get().as_bytes().to_vec(),
            bytes_read: reader.bytes_read,
        });
    }
    result?;
    Err(format!("missing JSON key {key:?}").into())
}

struct CountingReader<R> {
    reader: R,
    bytes_read: u64,
}

impl<R: Read> Read for CountingReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let count = self.reader.read(buf)?;
        self.bytes_read += count as u64;
        Ok(count)
    }
}

struct FindField<'a> {
    key: &'a str,
    value: &'a mut Option<Box<RawValue>>,
}

impl<'de> Visitor<'de> for FindField<'_> {
    type Value = ();

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a top-level JSON object")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> std::result::Result<(), A::Error> {
        while let Some(key) = map.next_key::<String>()? {
            if key == self.key {
                *self.value = Some(map.next_value()?);
                // Stop Serde before it checks for the rest of the object.
                return Err(A::Error::custom("found requested field"));
            }
            map.next_value::<IgnoredAny>()?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stops_after_the_top_level_field() {
        let mut input = br#"{"nested":{"target":0},"target":[1, 2],"large":""#.to_vec();
        input.extend(std::iter::repeat_n(b'x', 32_768));
        input.extend_from_slice(b"\"}");
        let lookup = read_json_field(input.as_slice(), "target").unwrap();
        assert_eq!(lookup.value, b"[1, 2]");
        assert!(lookup.bytes_read < input.len() as u64);
    }

    #[test]
    fn reports_invalid_json_before_the_field() {
        let input = br#"{"nested":invalid,"target":true}"#;
        assert!(read_json_field(input.as_slice(), "target").is_err());
    }

    #[test]
    fn indexes_value_bytes_in_original_json() {
        let input = br#"{ "outer": {"k": 0}, "\u006b" : [1, 2] }"#;
        let index = json_index(input).unwrap();
        let (offset, length) = find_range(&index, 0, input.len() as u64, b"k")
            .unwrap()
            .unwrap();
        assert_eq!(
            &input[offset as usize..(offset + length) as usize],
            b"[1, 2]"
        );
    }
}
