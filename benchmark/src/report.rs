use super::{
    compare_lookups, invalid_data, median, read_jjson_field, write_jjson, Lookup, Result, TRIALS,
};
use serde::de::{Error, IgnoredAny, MapAccess, Visitor};
use serde::Deserializer;
use serde_json::value::RawValue;
use std::ffi::OsString;
use std::fmt;
use std::fs::{self, File};
use std::io::{self, BufReader, Read};
use std::path::Path;
use std::time::Instant;

pub(super) fn run(input: &Path, output: &Path, keys: &[OsString]) -> Result<()> {
    write_jjson(output, &fs::read(input)?)?;
    let mut pack_times = Vec::with_capacity(TRIALS);
    for _ in 0..TRIALS {
        let start = Instant::now();
        write_jjson(output, &fs::read(input)?)?;
        pack_times.push(start.elapsed().as_secs_f64() * 1_000.0);
    }
    println!("json_file_bytes\tjjson_file_bytes\tpack_median_ms");
    println!(
        "{}\t{}\t{:.3}",
        fs::metadata(input)?.len(),
        fs::metadata(output)?.len(),
        median(&mut pack_times),
    );

    println!("key\tjson_read_bytes\tjjson_read_bytes\tjson_median_ns\tjjson_median_ns");
    for key in keys {
        let key = key
            .to_str()
            .ok_or_else(|| invalid_data("invalid key encoding"))?;
        let comparison = compare_lookups(
            || read_json_field(File::open(input)?, key),
            || read_jjson_field(output, key),
        )?;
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
}
