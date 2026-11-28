mod report;

use jon_json_benchmark::{find_range, invalid_data, read_u64, FOOTER_SIZE};
use serde::Deserialize;
use serde_json::{value::RawValue, Value};
use std::collections::BTreeMap;
use std::error::Error;
use std::fs::{self, File};
use std::hint::black_box;
use std::io::{BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const TRIALS: usize = 20;
const TRIAL_TIME: Duration = Duration::from_millis(100);

#[derive(Deserialize)]
struct Currency<'a> {
    #[serde(borrow)]
    currency: &'a RawValue,
}

struct Lookup {
    value: Vec<u8>,
    bytes_read: u64,
}

struct LookupComparison {
    json_bytes: u64,
    jjson_bytes: u64,
    json_ns: f64,
    jjson_ns: f64,
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    match args.as_slice() {
        [] => with_temp_dir(|folder| run_benchmark(folder, &inventory_sample()?)),
        [flag, folder, item_count] if flag == "--write-inventory" => {
            let count = item_count
                .to_str()
                .ok_or_else(|| invalid_data("invalid item count"))?;
            write_inventory(Path::new(folder), &inventory_sample()?, count.parse()?)?;
            Ok(())
        }
        [flag, path, keys @ ..] if flag == "--report" && !keys.is_empty() => {
            with_temp_dir(|folder| report::run(Path::new(path), &folder.join("report.jjson"), keys))
        }
        _ => Err(invalid_data(
            "expected --report <path> <key>... or --write-inventory <folder> <item count>",
        )
        .into()),
    }
}

fn inventory_sample() -> Result<Value> {
    Ok(serde_json::from_str(include_str!("../inventory.json"))?)
}

fn with_temp_dir(run: impl FnOnce(&Path) -> Result<()>) -> Result<()> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let folder = std::env::temp_dir().join(format!("jjson-bench-{}-{now}", std::process::id()));
    fs::create_dir(&folder)?;

    let result = run(&folder);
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
        let json_size = write_inventory(folder, sample, item_count)?;
        let json_path = folder.join("inventory.json");
        let jjson_path = folder.join("inventory.jjson");

        let comparison = compare_lookups(
            || read_json_currency(&json_path),
            || read_jjson_field(&jjson_path, "currency"),
        )?;

        println!(
            "{item_count}\t{}\t{}\t{}\t{}\t{:.0}\t{:.0}",
            json_size,
            fs::metadata(&jjson_path)?.len(),
            comparison.json_bytes,
            comparison.jjson_bytes,
            comparison.json_ns,
            comparison.jjson_ns
        );
    }
    Ok(())
}

fn write_inventory(folder: &Path, sample: &Value, count: usize) -> Result<usize> {
    let input = inventory_with_items(sample, count)?;
    fs::write(folder.join("inventory.json"), &input)?;
    write_jjson(&folder.join("inventory.jjson"), &input)?;
    Ok(input.len())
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

fn read_jjson_field(path: &Path, key: &str) -> Result<Lookup> {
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
    let (offset, length) = find_range(&directory, directory_offset, key.as_bytes())?
        .ok_or_else(|| format!("missing JJSON key {key:?}"))?;
    file.seek(SeekFrom::Start(offset))?;
    let mut value = vec![0; usize::try_from(length)?];
    file.read_exact(&mut value)?;
    Ok(Lookup {
        value,
        bytes_read: FOOTER_SIZE + directory_size + length,
    })
}

fn compare_lookups(
    json: impl Fn() -> Result<Lookup>,
    jjson: impl Fn() -> Result<Lookup>,
) -> Result<LookupComparison> {
    let json_result = json()?;
    let jjson_result = jjson()?;
    if json_result.value != jjson_result.value {
        return Err(invalid_data("JSON and JJSON returned different values").into());
    }

    let lookups: [&dyn Fn() -> Result<Lookup>; 2] = [&json, &jjson];
    let mut times = [Vec::with_capacity(TRIALS), Vec::with_capacity(TRIALS)];
    for trial in 0..TRIALS {
        // Give each format the first slot in half of the trials.
        let order = if trial % 2 == 0 { [0, 1] } else { [1, 0] };
        for index in order {
            times[index].push(time_lookup(lookups[index])?);
        }
    }
    Ok(LookupComparison {
        json_bytes: json_result.bytes_read,
        jjson_bytes: jjson_result.bytes_read,
        json_ns: median(&mut times[0]),
        jjson_ns: median(&mut times[1]),
    })
}

fn time_lookup(lookup: &dyn Fn() -> Result<Lookup>) -> Result<f64> {
    let start = Instant::now();
    let mut count = 0;
    loop {
        black_box(lookup()?);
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
        assert_eq!(
            find_range(directory.as_bytes(), 7, b"currency").unwrap(),
            Some((2, 5))
        );
        assert_eq!(
            find_range(directory.as_bytes(), 7, b"missing").unwrap(),
            None
        );
    }
}
