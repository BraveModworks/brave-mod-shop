//! Offline geometry fixture tool. Reads one bounded synthetic JSON intent.
use bms_supervisor::row_layout::{plan_rows_json, MAX_INPUT_BYTES};
use std::io::{self, Read};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut bytes = Vec::new();
    io::stdin()
        .take((MAX_INPUT_BYTES + 1) as u64)
        .read_to_end(&mut bytes)?;
    let plan = plan_rows_json(&bytes)
        .map_err(|e| io::Error::other(format!("row plan rejected: {e:?}")))?;
    println!("{}", serde_json::to_string(&plan)?);
    Ok(())
}
