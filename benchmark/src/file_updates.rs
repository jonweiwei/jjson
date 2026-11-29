use super::{median, Result, TRIALS};
use serde_json::{value::RawValue, Value};
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::Write;
use std::path::Path;
use std::process::Command;
use std::time::Instant;

// Each successful Go set writes the JJSONSET marker and the previous file size.
const RECOVERY_BYTES: u64 = b"JJSONSET".len() as u64 + 8;

pub(super) fn run(
    cli: &Path,
    input: &Path,
    output: &Path,
    key: &OsStr,
    values: &[&OsStr],
) -> Result<()> {
    let json_path = output.with_extension("json");
    let original_jjson = output.with_extension("original.jjson");
    let benchmark = std::env::current_exe()?;
    let key = key.to_str().ok_or("invalid field name encoding")?;
    let inserting = values.len() == 1;
    let input_bytes = fs::read(input)?;
    let fields: BTreeMap<String, &RawValue> = serde_json::from_slice(&input_bytes)?;
    if fields.contains_key(key) == inserting {
        let requirement = if inserting { "must be new" } else { "must exist" };
        return Err(format!("field {key:?} {requirement}").into());
    }
    let json_before = fs::copy(input, &json_path)?;
    run_command(Command::new(cli).arg("pack").arg(input).arg(output))?;
    let jjson_before = fs::metadata(output)?.len();
    if inserting {
        fs::copy(output, &original_jjson)?;
    }
    let mut times = [Vec::with_capacity(TRIALS), Vec::with_capacity(TRIALS)];
    let mut json_bytes_written = 0;
    let mut jjson_bytes_written = 0;
    for trial in 0..TRIALS {
        if inserting {
            // Save both starting files before timing the insert and its own syncs.
            fs::copy(input, &json_path)?;
            fs::copy(&original_jjson, output)?;
            File::open(&json_path)?.sync_all()?;
            File::open(output)?.sync_all()?;
        }
        let jjson_start = fs::metadata(output)?.len();
        let value = values[trial % values.len()];
        let mut commands = [Command::new(&benchmark), Command::new(cli)];
        commands[0]
            .arg("--rewrite-json")
            .arg(&json_path)
            .arg(key)
            .arg(value);
        commands[1].arg("set").arg(output).arg(key).arg(value);
        let order = if trial % 2 == 0 { [0, 1] } else { [1, 0] };
        for index in order {
            times[index].push(time_command(&mut commands[index])?);
        }
        json_bytes_written += fs::metadata(&json_path)?.len();
        let appended = fs::metadata(output)?
            .len()
            .checked_sub(jjson_start)
            .ok_or("set shortened the file")?;
        jjson_bytes_written += appended + RECOVERY_BYTES;

        if trial == 0 || trial == TRIALS - 1 {
            let wanted: Value =
                serde_json::from_str(value.to_str().ok_or("invalid update value encoding")?)?;
            let json: Value = serde_json::from_slice(&fs::read(&json_path)?)?;
            if json.get(key) != Some(&wanted) {
                return Err("updated JSON field has the wrong value".into());
            }
            check_value(cli, output, key, &wanted)?;
        }
    }
    let json_after = fs::metadata(&json_path)?.len();
    let jjson_after = fs::metadata(output)?.len();
    let vacuum_ms = time_command(Command::new(cli).arg("vacuum").arg(output))?;
    let vacuumed_size = fs::metadata(output)?.len();
    let final_value = values[(TRIALS - 1) % values.len()]
        .to_str()
        .ok_or("invalid update value encoding")?;
    check_value(cli, output, key, &serde_json::from_str(final_value)?)?;

    let operation = if inserting { "inserts" } else { "updates" };
    println!("format\t{operation}\tmedian_ms\ttotal_bytes_written\tbefore_bytes\tafter_bytes");
    println!(
        "json_rewrite\t{TRIALS}\t{:.3}\t{json_bytes_written}\t{json_before}\t{json_after}",
        median(&mut times[0]),
    );
    println!(
        "jjson_set\t{TRIALS}\t{:.3}\t{jjson_bytes_written}\t{jjson_before}\t{jjson_after}",
        median(&mut times[1]),
    );
    println!("vacuum_ms\tafter_vacuum_bytes\n{vacuum_ms:.3}\t{vacuumed_size}");
    Ok(())
}

pub(super) fn rewrite_json(path: &Path, key: &OsStr, value: &OsStr) -> Result<()> {
    let key = key.to_str().ok_or("invalid field name encoding")?;
    let value = value.to_str().ok_or("invalid update value encoding")?;
    let replacement: &RawValue = serde_json::from_str(value)?;
    let input = fs::read(path)?;
    let fields: BTreeMap<String, &RawValue> = serde_json::from_slice(&input)?;
    let mut entry = Vec::new();
    let (start, end, bytes) = if let Some(raw) = fields.get(key) {
        let raw = raw.get();
        let start = raw.as_ptr().addr() - input.as_ptr().addr();
        (start, start + raw.len(), replacement.get().as_bytes())
    } else {
        if !fields.is_empty() {
            entry.push(b',');
        }
        serde_json::to_writer(&mut entry, key)?;
        entry.push(b':');
        entry.extend_from_slice(replacement.get().as_bytes());
        let closing_brace = input.trim_ascii_end().len() - 1;
        (closing_brace, closing_brace, entry.as_slice())
    };

    // Save the replacement in the same directory before renaming it over the original.
    let pending = path.with_extension(format!("{}.tmp", std::process::id()));
    let mut file = File::options()
        .write(true)
        .create_new(true)
        .open(&pending)?;
    let result = (|| -> std::io::Result<()> {
        file.write_all(&input[..start])?;
        file.write_all(bytes)?;
        file.write_all(&input[end..])?;
        file.set_permissions(fs::metadata(path)?.permissions())?;
        file.sync_all()?;
        drop(file);
        fs::rename(&pending, path)?;
        if !cfg!(windows) {
            let parent = path
                .parent()
                .filter(|parent| !parent.as_os_str().is_empty());
            File::open(parent.unwrap_or_else(|| Path::new(".")))?.sync_all()?;
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&pending);
    }
    Ok(result?)
}

fn time_command(command: &mut Command) -> Result<f64> {
    let start = Instant::now();
    run_command(command)?;
    Ok(start.elapsed().as_secs_f64() * 1_000.0)
}

fn run_command(command: &mut Command) -> Result<()> {
    let status = command.status()?;
    if !status.success() {
        return Err(format!("{command:?} failed with {status}").into());
    }
    Ok(())
}

fn check_value(cli: &Path, path: &Path, key: &str, expected: &Value) -> Result<()> {
    let result = Command::new(cli).arg("get").arg(path).arg(key).output()?;
    if !result.status.success() {
        return Err(format!("get failed: {}", String::from_utf8_lossy(&result.stderr)).into());
    }
    let actual: Value = serde_json::from_slice(&result.stdout)?;
    if &actual != expected {
        return Err("updated field has the wrong value".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewrite_preserves_unrelated_bytes() {
        crate::with_temp_dir(|folder| {
            let path = folder.join("report.json");
            fs::write(&path, br#"{ "nested": { "score": 0 }, "scor\u0065" : 25 }"#)?;
            rewrite_json(&path, OsStr::new("score"), OsStr::new("100"))?;
            assert_eq!(
                fs::read(&path)?,
                br#"{ "nested": { "score": 0 }, "scor\u0065" : 100 }"#
            );
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn rewrite_adds_missing_field() {
        crate::with_temp_dir(|folder| {
            let path = folder.join("report.json");
            fs::write(&path, b"{\"score\":25}\n")?;
            rewrite_json(&path, OsStr::new("reviewed"), OsStr::new("true"))?;
            assert_eq!(fs::read(&path)?, b"{\"score\":25,\"reviewed\":true}\n");
            Ok(())
        })
        .unwrap();
    }
}
