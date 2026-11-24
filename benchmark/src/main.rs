use serde::Deserialize;
use serde_json::{value::RawValue, Value};
use std::collections::BTreeMap;
use std::error::Error;
use std::fs::{self, File};
use std::hint::black_box;
use std::io::{self, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
type LookupFn = fn(&Path) -> Result<Lookup>;

const TRIALS: usize = 20;
const TRIAL_TIME: Duration = Duration::from_millis(100);
const FOOTER_SIZE: u64 = 8;

#[derive(Deserialize)]
struct Currency<'a> {
    #[serde(borrow)]
    currency: &'a RawValue,
}

struct Lookup {
    value: Vec<u8>,
    bytes_read: u64,
}

fn main() -> Result<()> {
    let sample = serde_json::from_str(include_str!("../inventory.json"))?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let folder = std::env::temp_dir().join(format!("jjson-bench-{}-{now}", std::process::id()));
    fs::create_dir(&folder)?;

    let result = run_benchmark(&folder, &sample);
    let cleanup = fs::remove_dir_all(&folder);
    result?;
    cleanup?;
    Ok(())
}

fn run_benchmark(folder: &Path, sample: &Value) -> Result<()> {
    println!(concat!(
        "items\tjson_file_bytes\tjjson_file_bytes\t",
        "json_read_bytes\tjjson_read_bytes\tjson_median_ns\tjjson_median_ns"
    ));
    for item_count in [100, 10_000, 100_000] {
        let input = inventory_with_items(sample, item_count)?;
        let json_path = folder.join("inventory.json");
        let jjson_path = folder.join("inventory.jjson");
        fs::write(&json_path, &input)?;
        write_jjson(&jjson_path, &input)?;

        let json = read_json_currency(&json_path)?;
        let jjson = read_jjson_currency(&jjson_path)?;
        if json.value != jjson.value {
            return Err(invalid_data("JSON and JJSON returned different values").into());
        }

        let lookups: [(&Path, LookupFn); 2] = [
            (&json_path, read_json_currency),
            (&jjson_path, read_jjson_currency),
        ];
        let mut times = [Vec::with_capacity(TRIALS), Vec::with_capacity(TRIALS)];
        for trial in 0..TRIALS {
            // Give each format the first slot in half of the trials.
            let order = if trial % 2 == 0 { [0, 1] } else { [1, 0] };
            for index in order {
                let (path, lookup) = lookups[index];
                times[index].push(time_lookup(path, lookup)?);
            }
        }

        println!(
            "{item_count}\t{}\t{}\t{}\t{}\t{:.0}\t{:.0}",
            input.len(),
            fs::metadata(&jjson_path)?.len(),
            json.bytes_read,
            jjson.bytes_read,
            median(&mut times[0]),
            median(&mut times[1])
        );
    }
    Ok(())
}

fn inventory_with_items(sample: &Value, count: usize) -> Result<Vec<u8>> {
    let examples = sample["items"]
        .as_array()
        .filter(|items| !items.is_empty())
        .ok_or_else(|| invalid_data("sample inventory has no items"))?;

    let mut items = Vec::with_capacity(count);
    for i in 0..count {
        let mut item = examples[i % examples.len()].clone();
        item["id"] = Value::from(i + 1);
        items.push(item);
    }
    let mut inventory = sample.clone();
    inventory["items"] = Value::Array(items);
    Ok(serde_json::to_vec(&inventory)?)
}

fn write_jjson(path: &Path, input: &[u8]) -> Result<()> {
    let fields: BTreeMap<String, &RawValue> = serde_json::from_slice(input)?;
    let mut file = BufWriter::new(File::create(path)?);
    let mut directory = Vec::new();
    let mut offset = 0u64;
    for (key, value) in fields {
        let bytes = value.get().as_bytes();
        file.write_all(bytes)?;
        directory.extend_from_slice(&(key.len() as u64).to_le_bytes());
        directory.extend_from_slice(&offset.to_le_bytes());
        directory.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
        directory.extend_from_slice(key.as_bytes());
        offset += bytes.len() as u64;
    }
    file.write_all(&directory)?;
    file.write_all(&offset.to_le_bytes())?;
    file.flush()?;
    Ok(())
}

fn read_json_currency(path: &Path) -> Result<Lookup> {
    let data = fs::read(path)?;
    let inventory: Currency<'_> = serde_json::from_slice(&data)?;
    Ok(Lookup {
        value: inventory.currency.get().as_bytes().to_vec(),
        bytes_read: data.len() as u64,
    })
}

fn read_jjson_currency(path: &Path) -> Result<Lookup> {
    let mut file = File::open(path)?;
    let footer_offset = file
        .metadata()?
        .len()
        .checked_sub(FOOTER_SIZE)
        .ok_or_else(|| invalid_data("missing JJSON footer"))?;
    file.seek(SeekFrom::Start(footer_offset))?;
    let directory_offset = read_u64(&mut file)?;
    let directory_size = footer_offset
        .checked_sub(directory_offset)
        .ok_or_else(|| invalid_data("invalid JJSON directory offset"))?;

    file.seek(SeekFrom::Start(directory_offset))?;
    let mut directory = vec![0; usize::try_from(directory_size)?];
    file.read_exact(&mut directory)?;
    let (offset, length) = currency_range(&directory, directory_offset)?;
    file.seek(SeekFrom::Start(offset))?;
    let mut value = vec![0; usize::try_from(length)?];
    file.read_exact(&mut value)?;
    Ok(Lookup {
        value,
        bytes_read: FOOTER_SIZE + directory_size + length,
    })
}

fn currency_range(mut directory: &[u8], directory_offset: u64) -> Result<(u64, u64)> {
    let mut currency = None;
    while !directory.is_empty() {
        let key_length = usize::try_from(read_u64(&mut directory)?)?;
        let offset = read_u64(&mut directory)?;
        let length = read_u64(&mut directory)?;
        let (key, next) = directory
            .split_at_checked(key_length)
            .ok_or_else(|| invalid_data("invalid JJSON key length"))?;
        if offset > directory_offset || length == 0 || length > directory_offset - offset {
            return Err(invalid_data("invalid JJSON value range").into());
        }
        if key == b"currency" {
            currency = Some((offset, length));
        }
        directory = next;
    }
    currency.ok_or_else(|| invalid_data("missing currency key").into())
}

fn read_u64(reader: &mut impl Read) -> io::Result<u64> {
    let mut bytes = [0; 8];
    reader.read_exact(&mut bytes)?;
    Ok(u64::from_le_bytes(bytes))
}

fn invalid_data(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn time_lookup(path: &Path, lookup: LookupFn) -> Result<f64> {
    let start = Instant::now();
    let mut count = 0;
    loop {
        black_box(lookup(path)?);
        count += 1;
        let elapsed = start.elapsed();
        if elapsed >= TRIAL_TIME {
            return Ok(elapsed.as_nanos() as f64 / f64::from(count));
        }
    }
}

fn median(times: &mut [f64]) -> f64 {
    times.sort_by(f64::total_cmp);
    let lower = (times.len() - 1) / 2;
    let upper = times.len() / 2;
    (times[lower] + times[upper]) / 2.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_currency_after_another_entry() {
        let directory = concat!(
            "\x05\0\0\0\0\0\0\0",
            "\0\0\0\0\0\0\0\0",
            "\x02\0\0\0\0\0\0\0",
            "items",
            "\x08\0\0\0\0\0\0\0",
            "\x02\0\0\0\0\0\0\0",
            "\x05\0\0\0\0\0\0\0",
            "currency",
        );
        assert_eq!(currency_range(directory.as_bytes(), 7).unwrap(), (2, 5));
    }
}
