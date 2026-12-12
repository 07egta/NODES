//! Opt-in deterministic Boolean campaign; one case per seed, three operations per case.
use solidcraft_kernel::fuzz::boolean_case;
use std::io::{BufWriter, Write};
use std::time::Instant;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let start: u64 = args.next().ok_or("missing first seed")?.parse()?;
    let count: u64 = args.next().ok_or("missing case count")?.parse()?;
    let path = args.next().ok_or("missing JSONL output path")?;
    if args.next().is_some() || count == 0 {
        return Err("expected: start count output.jsonl; count must be positive".into());
    }
    let end = start.checked_add(count).ok_or("seed range overflow")?;
    let mut out = BufWriter::new(std::fs::File::create(path)?);
    let campaign = Instant::now();
    let mut passed = 0_u64;
    let mut failed = 0_u64;
    for seed in start..end {
        let begin = Instant::now();
        let case = std::panic::catch_unwind(|| boolean_case(seed));
        let elapsed_ms = begin.elapsed().as_secs_f64() * 1000.0;
        let record = match case {
            Ok(case) => {
                if case.outcome == "ok" && !case.boolean_reports_truncated {
                    passed += 1;
                } else {
                    failed += 1;
                }
                serde_json::json!({"seed": seed, "elapsed_ms": elapsed_ms, "case": case})
            }
            Err(_) => {
                failed += 1;
                serde_json::json!({"seed": seed, "elapsed_ms": elapsed_ms, "outcome": "panic"})
            }
        };
        serde_json::to_writer(&mut out, &record)?;
        writeln!(out)?;
        out.flush()?;
    }
    println!(
        "{}",
        serde_json::json!({
            "start": start, "count": count, "passed": passed, "failed": failed,
            "elapsed_seconds": campaign.elapsed().as_secs_f64(),
            "success_rate": passed as f64 / count as f64
        })
    );
    if failed > 0 {
        return Err(format!("{failed} cases failed; replay their seeds").into());
    }
    Ok(())
}
